//! Run only via the opt-in offline operator command. No configured server or keys.
use larp_net::{Client, Event, Identity, ObjectKind, PlayerState};
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Host(Child);
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait(label: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < deadline, "missing {label}");
        thread::sleep(Duration::from_millis(25));
    }
}

fn connect(addr: SocketAddr, n: u32) -> Client {
    let c = Client::connect_build(
        &addr.to_string(),
        &format!("fixture{n}"),
        Identity::generate().unwrap(),
        None,
        Some(larp_net::BUILD),
    )
    .unwrap();
    wait("join", || c.joined());
    c
}

fn sample(c: &Client, owner: u32, guest: u32, round: usize) {
    let mut chat = None;
    wait("sample", || {
        for e in c.events() {
            if let Event::Script { name, args } = e {
                if name == "chat:add" {
                    chat = Some(args[0]["text"].clone());
                }
                if name != "mt:sample" {
                    continue;
                }
                assert_eq!(args[1].as_f64(), Some(round as f64));
                assert_eq!(args[2].as_f64(), Some(owner as f64));
                assert_eq!(args[3].as_f64(), Some(guest as f64));
                let v = c.view();
                let other = if v.id.unwrap() == owner { guest } else { owner };
                let peer = if v.players.contains_key(&other) {
                    other
                } else {
                    0
                };
                let object = match v.objects.len() {
                    0 => 0,
                    1 => {
                        let o = v.objects.values().next().unwrap();
                        assert_eq!(o.owner, owner);
                        assert_eq!(o.kind, ObjectKind::Vehicle);
                        assert_eq!(o.model, 0x3d45_e1e6_9ec0_9232);
                        o.id
                    }
                    _ => panic!("leftover object"),
                };
                let report = vec![
                    args[0].clone(),
                    json!(peer),
                    chat.take().unwrap(),
                    json!(object),
                ];
                c.emit("mt:report", report.clone());
                if round == 1 && other == guest {
                    // A duplicate is not an independent observation.
                    c.emit("mt:report", report);
                }
                return true;
            }
        }
        false
    });
}

#[test]
#[ignore = "operator only: ephemeral loopback server and two bots"]
fn modtest() {
    assert_eq!(std::env::var("SIXM_MODTEST").as_deref(), Ok("loopback"));
    assert!(std::env::var_os("SIXM_INTRODUCER").is_none());
    let dir = std::env::temp_dir().join(format!("sixm-mt-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let temp = Temp(dir);
    let resources = temp.0.join("resources");
    let dest = resources.join("modtest");
    fs::create_dir_all(&dest).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/modtest");
    for file in ["resource.toml", "server.luau", "client.luau"] {
        fs::copy(src.join(file), dest.join(file)).unwrap();
    }
    let bind = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let mut h = Host(
        Command::new(env!("CARGO_BIN_EXE_sixm-server"))
            .current_dir(&temp.0)
            .args(["--who", "home", "--no-open-port", "--no-ambient", "--bind"])
            .arg(bind.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let stdout = h.0.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let _reader = thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut counts = [0usize; 3];
    let mut totals = false;
    let mut line = |needle: &str| {
        let mut result = None;
        wait(needle, || {
            for s in rx.try_iter().take(64) {
                if let Some((_, row)) = s.split_once("[modtest] modtest ") {
                    let mut words = row.split_whitespace();
                    match words.next().unwrap() {
                        "TOTAL" => {
                            assert!(!totals);
                            for count in counts {
                                assert_eq!(
                                    words.next().unwrap().parse::<f64>().unwrap(),
                                    count as f64
                                );
                            }
                            totals = true;
                        }
                        tag => {
                            assert!(!totals);
                            counts[["PASS", "FAIL", "SKIP"]
                                .iter()
                                .position(|x| *x == tag)
                                .unwrap()] += 1;
                            println!("modtest {row}");
                        }
                    }
                }
                assert!(!s.contains("[modtest] error"), "resource error");
                if s.contains(needle) {
                    result = Some(s);
                    return true;
                }
            }
            false
        });
        result.unwrap()
    };
    let greeting = line("sixm-server on ");
    let local: SocketAddr = greeting
        .split_once("sixm-server on ")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(local.ip(), bind.ip());
    assert_ne!(local.port(), 0);
    line("modtest 1 started:");
    let a = connect(local, 1);
    let mut seq = 0;
    loop {
        seq += 1;
        assert!(seq <= 30, "position never accepted");
        a.send_state(PlayerState {
            seq,
            time: seq * 100,
            pos: [1., 1., 1.],
            health: 100,
            ..Default::default()
        });
        thread::sleep(Duration::from_millis(100));
        writeln!(h.0.stdin.as_mut().unwrap(), "mtbegin bots").unwrap();
        if line("[modtest] ").contains("modtest-start") {
            break;
        }
    }
    line("modtest-ready");
    wait("first car", || a.view().objects.len() == 1);
    let b = connect(local, 2);
    let owner = a.view().id.unwrap();
    let guest = b.view().id.unwrap();
    assert_ne!(owner, guest);
    wait("late join", || {
        a.view().players.contains_key(&guest) && b.view().objects == a.view().objects
    });
    writeln!(h.0.stdin.as_mut().unwrap(), "mtpair").unwrap();
    for round in 1..=4 {
        sample(&a, owner, guest, round);
        sample(&b, owner, guest, round);
    }
    line("modtest-leave");
    b.close();
    line("modtest stopped");
    assert!(totals && counts[1] == 0);
    let mut stopped = false;
    wait("cleanup", || {
        stopped |= a
            .events()
            .iter()
            .any(|e| matches!(e, Event::Stopped(n) if n == "modtest"));
        let v = a.view();
        stopped && v.id == Some(owner) && v.objects.is_empty() && !v.players.contains_key(&guest)
    });
    let fresh = connect(local, 3);
    wait("post-stop greeting", || {
        fresh
            .events()
            .iter()
            .any(|e| matches!(e, Event::Resources(r) if r.is_empty()))
    });
    assert!(fresh.view().objects.is_empty());
    println!("modtest PASS cleanup live observer and fresh snapshot");
    fresh.close();
    a.close();
    drop(h);
    drop(temp);
}
