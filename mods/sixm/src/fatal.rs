//! Opt-in terminal-fault envelopes. Neither file contents nor local addresses leave the client.
use std::{
    fs,
    hash::{BuildHasher, Hash, Hasher},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const WINDOW: u64 = 3 * 86400;
const TAIL: u64 = 64 * 1024;
const ENABLE: &str = ".sixm-fatal-consent";
const ACK: &str = ".sixm-fatal-ack";
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fatal {
    pub utc: u64,
    pub basis: &'static str,
    pub module: &'static str,
    pub offset: Option<u32>,
}
impl Fatal {
    pub fn wire(&self, id: &str, code: &str, reporter_build: u32) -> [String; 8] {
        [
            id.into(),
            self.utc.to_string(),
            self.basis.into(),
            code.into(),
            self.module.into(),
            self.offset_text(),
            reporter_build.to_string(),
            "unknown".into(),
        ]
    }
    pub fn offset_text(&self) -> String {
        self.offset
            .map_or_else(|| "none".into(), |n| format!("{n:x}"))
    }
}
fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325, |a, b| {
        (a ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}
pub fn scope(addr: &str, pin: Option<&str>) -> String {
    format!("{:016x}", hash(&format!("v1:{addr}|{}", pin.unwrap_or(""))))
}
fn now() -> Option<u64> {
    Some(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())
}
fn small(p: &Path) -> Option<String> {
    let f = fs::File::open(p).ok()?;
    let mut s = String::new();
    f.take(129).read_to_string(&mut s).ok()?;
    (s.len() <= 128).then_some(s)
}
fn consent(dir: &Path, scope: &str) -> Option<(u64, u64)> {
    let s = small(&dir.join(ENABLE))?;
    let (allowed, since) = s.trim().split_once(' ')?;
    let (since, salt) = since.split_once(' ')?;
    if allowed != scope || salt.len() != 16 {
        return None;
    }
    Some((since.parse().ok()?, u64::from_str_radix(salt, 16).ok()?))
}
pub fn allowed(scope: &str) -> bool {
    super::crash::enabled() && super::crash::logs().is_some_and(|d| consent(&d, scope).is_some())
}
pub fn revoke() -> std::io::Result<()> {
    let Some(dir) = super::crash::logs() else {
        return Ok(());
    };
    match fs::remove_file(dir.join(ENABLE)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
pub fn preference(scope: Option<&str>, on: bool) -> String {
    let Some(dir) = super::crash::logs() else {
        return "no local reporting directory".into();
    };
    let p = dir.join(ENABLE);
    let result = if on {
        let Some((scope, since)) = scope.zip(now()) else {
            return "connect to the intended server first".into();
        };
        if !super::crash::enabled() {
            return "crash reports are off; fatal reporting was not enabled".into();
        }
        // A fresh per-consent nonce makes simultaneous faults on two PCs distinct
        // without a machine fingerprint. The nonce never leaves this file.
        let nonce = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish();
        fs::create_dir_all(&dir).and_then(|_| fs::write(p, format!("{scope} {since} {nonce:016x}")))
    } else {
        revoke()
    };
    match (on,result){(_,Err(_))=>"could not save terminal reporting preference".into(),(true,_)=>"future terminal reports enabled for this server: UTC time, exception code, recognized module offset and reporting build only; no old reports or log text".into(),(false,_)=>"terminal reports off".into()}
}
fn ordinary(p: &Path) -> Option<fs::Metadata> {
    let m = fs::symlink_metadata(p).ok()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    (!m.file_type().is_symlink()).then_some(m)
}
fn read_tail(p: &Path) -> Option<(u64, String)> {
    let m = ordinary(p)?;
    if !m.is_file() {
        return None;
    }
    let mut f = fs::File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(TAIL);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut b = Vec::new();
    f.take(TAIL).read_to_end(&mut b).ok()?;
    let b = if start > 0 {
        &b[b.iter().position(|x| *x == b'\n')? + 1..]
    } else {
        &b[..]
    };
    Some((
        m.modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_secs(),
        String::from_utf8_lossy(b).into_owned(),
    ))
}
fn stamp(line: &str) -> Option<u64> {
    let (ts, pid) = line.strip_prefix("unix time ")?.split_once(", process ")?;
    if ts.len() > 11 || pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    ts.parse().ok()
}
fn terminal(line: &str) -> Option<(String, &'static str, Option<u32>)> {
    let (code, rest) = line
        .strip_prefix("larp: unhandled exception 0x")?
        .split_once(" at ")?;
    if code.len() != 8 || !code.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let location = rest.split_ascii_whitespace().next()?;
    let known = location.split_once("+0x").and_then(|(m, h)| {
        // Use only exact basenames: PreparedImage::file_name also names non-title
        // modules. This single main EXE is identified by the loader's documented
        // BUILD_1_0_2_1 key and the matching main-title startup build fingerprint.
        if m.len() > 31 { return None; }
        let m = match m.to_ascii_lowercase().as_str() {
            "sixm.dll" => "sixm",
            "larp.exe" => "larp",
            "game_scarlett_master.exe" | "title" | "larp-image-b99f876b74d4a77f.dll" => "title",
            _ => return None,
        };
        if h.is_empty() || h.len() > 8 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some((m, u32::from_str_radix(h, 16).ok()?))
    });
    Some((
        code.to_ascii_lowercase(),
        known.map_or("unknown", |x| x.0),
        known.map(|x| x.1),
    ))
}
fn parse(
    text: &str,
    mtime: u64,
    root: bool,
    since: u64,
    now: u64,
    origin: &str,
) -> Option<super::crash_receipt::Report> {
    let mut previous = None;
    let mut latest = None;
    let mut lines = text.lines().peekable();
    while let Some(l) = lines.next() {
        let parent = previous.take();
        if let Some((code, module, offset)) = terminal(l) {
            let (utc, basis) = if root {
                let Some(event) = parent else { continue };
                (event, "event")
            } else {
                // Run output can contain other processes' text. The host emits a
                // matching register row immediately after the terminal header.
                let Some(regs) = lines.peek() else { continue };
                if !regs.starts_with("  rax 0x")
                    || !regs.contains(" rbx 0x")
                    || !regs.contains(" rcx 0x")
                    || !regs.contains(" rdx 0x")
                {
                    continue;
                }
                (mtime, "file")
            };
            if utc > since && utc <= now && now - utc <= WINDOW {
                let f = Fatal {
                    utc,
                    basis,
                    module,
                    offset,
                };
                let id = format!(
                    "{:016x}",
                    hash(&format!(
                        "{origin}:{utc}:{code}:{module}:{}",
                        f.offset_text()
                    ))
                );
                latest = Some(super::crash_receipt::Report {
                    name: id.clone(),
                    id,
                    code,
                    fatal: Some(f),
                });
            }
        }
        previous = stamp(l);
    }
    latest
}
fn run_name(name: &str) -> bool {
    let Some(n) = name
        .strip_prefix("run-")
        .and_then(|n| n.strip_suffix(".log"))
    else {
        return false;
    };
    n.len() == 15
        && n.as_bytes()[8] == b'-'
        && n.bytes()
            .enumerate()
            .all(|(i, b)| i == 8 || b.is_ascii_digit())
}
/// No recursive searches. The direct-launch title writer carries the authoritative event timestamp.
pub fn pending(scope: &str) -> Option<super::crash_receipt::Report> {
    if !super::crash::enabled() {
        return None;
    }
    let dir = super::crash::logs()?;
    let data = std::env::var_os("LARP_DATA_DIR")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| dir.parent().unwrap_or(&dir).join("data"));
    pending_in(&dir, &data, scope, now()?)
}
fn pending_in(
    dir: &Path,
    data: &Path,
    scope: &str,
    now: u64,
) -> Option<super::crash_receipt::Report> {
    if dir.join(".sixm-reports-off").exists() {
        return None;
    }
    let (since, nonce) = consent(dir, scope)?;
    let title = data.join("7952987A");
    let mut report = None;
    if ordinary(&data).is_some_and(|m| m.is_dir())
        && ordinary(&title).is_some_and(|m| m.is_dir())
        && let Some((t, body)) = read_tail(&title.join("crashes.log"))
    {
        report = parse(&body, t, true, since, now, "root");
    }
    // A new active run can be newer than the failed one. Consider at most two files
    // and only if they began after any authoritative fault we already found.
    if ordinary(dir).is_some_and(|m| m.is_dir()) {
        let mut runs: Vec<_> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .take(512)
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_str()?.to_owned();
                run_name(&n).then_some(n)
            })
            .collect();
        runs.sort_unstable_by(|a, b| b.cmp(a));
        for n in runs.into_iter().take(2) {
            let p = dir.join(&n);
            let Some(created) = ordinary(&p)
                .and_then(|m| m.created().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
            else {
                continue;
            };
            // A pre-consent run's last-write time alone cannot establish when it faulted.
            if created <= since
                || created > now
                || report
                    .as_ref()
                    .and_then(|r| r.fatal.as_ref())
                    .is_some_and(|r| created <= r.utc)
            {
                continue;
            }
            if let Some((t, body)) = read_tail(&p)
                && let Some(r) = parse(&body, t, false, since, now, &n)
            {
                report = Some(r);
                break;
            }
        }
    }
    let mut r = report?;
    let mut state = std::collections::hash_map::DefaultHasher::new();
    (nonce, &r.id).hash(&mut state);
    r.id = format!("{:016x}", state.finish());
    r.name = r.id.clone();
    (!small(&dir.join(ACK)).is_some_and(|s| s.trim() == r.id)).then_some(r)
}
pub fn mark_sent(id: &str) -> bool {
    super::crash::logs().is_some_and(|d| fs::write(d.join(ACK), id).is_ok())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_luau_receiver_accepts_only_the_sanitized_envelope() -> mlua::Result<()> {
        use super::super::crash_receipt::Delivery;
        let lua = mlua::Lua::new();
        lua.load(include_str!(
            "../../../apps/sixm-server/resources/crash/tests/mock_host.luau"
        ))
        .exec()?;
        lua.load(include_str!(
            "../../../apps/sixm-server/resources/crash/server.luau"
        ))
        .exec()?;
        let r=parse("unix time 1800000000, process 3\nlarp: unhandled exception 0xC0000005 at sixm.dll+0x123 (read fixture-private@example.invalid)",1800000060,true,1799999999,1800000061,"fixture").unwrap();
        let mut d = Delivery::default();
        d.start(Some(r.clone()));
        let start = std::time::Instant::now();
        let report = d.due(start).unwrap();
        let payload = report
            .fatal
            .as_ref()
            .unwrap()
            .wire(&report.id, &report.code, 31);
        assert_eq!(
            &payload[1..],
            &[
                "1800000000",
                "event",
                "c0000005",
                "sixm",
                "123",
                "31",
                "unknown"
            ]
        );
        lua.globals()
            .set("payload", lua.create_sequence_from(payload)?)?;
        lua.load(
            r#"rx["sixm:fatal1"](42,table.unpack(payload))
        rx["sixm:fatal1"](42,table.unpack(payload))
        assert(#calls==2 and #lines==1)
        assert(calls[1][1]==42 and calls[1][2]=="sixm:fatalack1")
        assert(not string.find(lines[1],"fixture",1,true))
        assert(not string.find(lines[1],"@",1,true))
        ackId=calls[1][3];ackCode=calls[1][4]"#,
        )
        .exec()?;
        assert!(
            d.accept(
                &lua.globals().get::<String>("ackId")?,
                &lua.globals().get::<String>("ackCode")?,
                true
            )
            .is_some()
        );
        // An older server has no matching receiver: nothing is marked and retries stop.
        d.start(Some(r));
        for s in 0..50 {
            assert_eq!(
                d.due(start + std::time::Duration::from_secs(s)).is_some(),
                matches!(s, 0 | 15 | 30)
            )
        }
        assert!(d.accept("unrelated", "c0000005", true).is_none());
        Ok(())
    }
    #[test]
    fn file_fixture_consent_tail_and_ack() -> std::io::Result<()> {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("sixm-fatal-{}-{unique}", std::process::id()));
        let logs = base.join("logs");
        let data = base.join("data");
        let title = data.join("7952987A");
        fs::create_dir_all(&logs)?;
        fs::create_dir_all(&title)?;
        let log = title.join("crashes.log");
        let mut s = String::from(
            "unix time 190, process 3\nlarp: unhandled exception 0xdeadbeef at unknown.dll+0x12\n",
        );
        s.push_str(&"z".repeat(TAIL as usize + 5));
        s.push_str("\nunix time 200, process 3\nlarp: unhandled exception 0xc0000005 at sixm.dll+0x1234 (read private)\n");
        fs::write(&log, s)?;
        assert!(pending_in(&logs, &data, "aaa", 201).is_none());
        fs::write(logs.join(ENABLE), "aaa 180 0000000000000001")?;
        assert!(pending_in(&logs, &data, "bbb", 201).is_none());
        let r = pending_in(&logs, &data, "aaa", 201).unwrap();
        assert_eq!(r.code, "c0000005");
        assert_eq!(r.fatal.as_ref().unwrap().offset, Some(0x1234));
        assert_eq!(read_tail(&log).unwrap().1.lines().count(), 2);
        let mut d = super::super::crash_receipt::Delivery::default();
        d.start(Some(r.clone()));
        let _ = d.due(std::time::Instant::now());
        assert!(d.accept(&r.id, &r.code, false).is_none());
        assert!(d.accept(&r.id, &r.code, true).is_some());
        fs::write(logs.join(ACK), &r.id)?;
        assert!(pending_in(&logs, &data, "aaa", 201).is_none());
        for f in [log, logs.join(ACK), logs.join(ENABLE)] {
            fs::remove_file(f)?
        }
        for d in [title, data, logs, base] {
            fs::remove_dir(d)?
        }
        Ok(())
    }
    #[test]
    fn only_real_terminal_and_relative_offset() {
        for l in [
            "larp: first-chance exception 0xc0000005 at sixm.dll+0x22",
            "chat: larp: unhandled exception 0xc0000005 at sixm.dll+0x22",
            "larp: unhandled exception 0xBAD at sixm.dll+0x22",
        ] {
            assert!(terminal(l).is_none());
        }
        for target in [
            "123abc",
            "D:\\private\\sixm.dll+0x99",
            "unknown.dll+0xff",
            "sixm.dll+0x100000000",
        ] {
            assert_eq!(
                terminal(&format!(
                    "larp: unhandled exception 0xc0000005 at {target} private@example.invalid"
                ))
                .unwrap(),
                ("c0000005".into(), "unknown", None)
            );
        }
        assert_eq!(
            terminal("larp: unhandled exception 0xC0000005 at SIXM.DLL+0x001F (read private)")
                .unwrap(),
            ("c0000005".into(), "sixm", Some(31))
        );
    }
    #[test]
    fn terminal_exact_main_image_only() {
        let title = "larp-image-b99f876b74d4a77f.dll";
        let hdr = "larp: unhandled exception 0xc0000005 at ";
        let known = format!("{hdr}{title}+0xffffffff");
        assert_eq!(terminal(&known).unwrap(), ("c0000005".into(), "title", Some(u32::MAX)));
        for location in [format!("{title}+0x100000000"), "larp-image-b99f876b74d4a77e.dll+0x10".into(),
            format!("dir/{title}+0x1"), format!("{}+0x1", "a".repeat(65536))] {
            assert_eq!(terminal(&format!("{hdr}{location}")).unwrap().1, "unknown");
        }
        let rows = format!("unix time 150, process 3\n{known}\nunix time 190, process 3\n{hdr}other.dll+0x1\n  #0 {title}+0x2");
        let report = parse(&rows, 200, true, 160, 200, "root").unwrap().fatal.unwrap();
        assert_eq!((report.utc, report.module, report.offset), (190, "unknown", None));
    }
    #[test]
    fn bounds_and_provenance() {
        let t = "unix time 150, process 3\nlarp: unhandled exception 0xc0000005 at larp.exe+0x01\n  rax 0x1 rbx 0x2 rcx 0x3 rdx 0x4";
        let a = parse(t, 180, true, 100, 200, "root").unwrap();
        assert!(parse(t.lines().nth(1).unwrap(), 180, false, 100, 200, "run").is_none());
        assert_eq!(a.fatal.as_ref().unwrap().utc, 150);
        assert_eq!(a.fatal.unwrap().basis, "event");
        assert_eq!(
            parse(t, 180, false, 100, 200, "run")
                .unwrap()
                .fatal
                .unwrap()
                .basis,
            "file"
        );
        assert!(parse(t, 180, true, 150, 200, "root").is_none());
        assert!(parse(t, 180, true, 100, 149, "root").is_none());
        assert!(parse(t, 180, true, 100, 150 + WINDOW + 1, "root").is_none());
        assert!(
            parse(
                &t.replace("process 3", "process ?"),
                180,
                true,
                100,
                200,
                "root"
            )
            .is_none()
        );
    }
    #[test]
    fn run_only_fixture_is_new_opted_in_and_timestamp_is_labeled() -> std::io::Result<()> {
        let now = super::now().unwrap();
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("sixm-run-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir)?;
        let run = dir.join("run-20261209-121212.log");
        let fixture = "some private fixture text\nlarp: unhandled exception 0xc0000005 at 0x10000 (read contact@email.invalid)\n  rax 0x1 rbx 0x2 rcx 0x3 rdx 0x4\n";
        fs::write(&run, fixture)?;
        let when = ordinary(&run)
            .unwrap()
            .modified()?
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let clock = now.max(when);
        let cfg = dir.join(ENABLE);
        let off = dir.join(".sixm-reports-off");
        let data = dir.join("absent-data");
        fs::write(&cfg, format!("mine {} 0000000000000001", now - 60))?;
        let r = pending_in(&dir, &data, "mine", clock).unwrap();
        let f = r.fatal.unwrap();
        assert_eq!(f.basis, "file");
        assert_eq!(f.utc, when);
        assert_eq!(f.module, "unknown");
        assert_eq!(f.offset, None);
        assert!(pending_in(&dir, &data, "other", clock).is_none());
        fs::write(&off, "off")?;
        assert!(pending_in(&dir, &data, "mine", clock).is_none());
        fs::remove_file(off)?;
        fs::write(&cfg, format!("mine {} 0000000000000002", now - 60))?;
        assert_ne!(r.id, pending_in(&dir, &data, "mine", clock).unwrap().id);
        fs::write(&cfg, format!("mine {} 0000000000000002", clock + 60))?;
        assert!(pending_in(&dir, &data, "mine", clock).is_none());
        fs::remove_file(cfg)?;
        fs::remove_file(run)?;
        fs::remove_dir(dir)
    }
    #[test]
    fn exact_run_name_and_scope() {
        assert!(run_name("run-20261209-120022.log"));
        assert!(!run_name("run-anybody.log"));
        assert_ne!(scope("a", None), scope("b", None));
        assert_ne!(scope("a", None), scope("a", Some("pin")));
    }
}
