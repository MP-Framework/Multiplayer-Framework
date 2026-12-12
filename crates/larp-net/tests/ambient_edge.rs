//! Parked cars a game shares around its player, against the real server's
//! keep rule (a person or parked car more than `server::PED_FAR` from its
//! owner is taken away, looked at every 2 s). Real QUIC on loopback.
//!
//! sixm shared parked cars (and drivers) out to `server::RELEVANT`, 400 m:
//! those past 280 m were taken away at the server's next look and shared anew
//! half a second later under a new id, every copy of them made again in every
//! other game (2026-12-12: 7,157 of 11,652 removals in 10 minutes came on the
//! server's 2 s look). Shared within `server::AMBIENT_ADMIT`, what sixm's
//! `parked::scan` and `npcs::tick` share within now, they stay while their
//! player walks back and forth.
use larp_net::{Client, Event, Identity, ObjectKind, PARKED_TAG, PlayerState, server};
use std::collections::HashMap;
use std::thread;
use std::time::{Duration, Instant};

fn eventually(label: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(7);
    while !f() {
        assert!(Instant::now() < deadline, "timed out: {label}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// One game's parked cars in a row from its player's home out to 400 m, and
/// what it has shared of them, as `parked::scan` keeps it: shared within
/// `radius`, one share at a time each, a car whose object went shared again.
struct Owner {
    client: Client,
    home: [f32; 3],
    radius: f32,
    cars: Vec<[f32; 3]>,
    /// Car index -> object id (`None`: asked, not answered yet).
    shared: HashMap<usize, Option<u32>>,
    tags: HashMap<u32, usize>,
    next_tag: u32,
    shares: usize,
    removed: usize,
    seq: u32,
}

impl Owner {
    fn new(server: &server::Server, name: &str, home: [f32; 3], radius: f32) -> Owner {
        let client = Client::connect(&server.addr.to_string(), name, Identity::generate().unwrap()).unwrap();
        let cars = (1..=40).map(|i| [home[0] + 10.0 * i as f32, home[1], home[2]]).collect();
        Owner { client, home, radius, cars, shared: HashMap::new(), tags: HashMap::new(), next_tag: 0, shares: 0, removed: 0, seq: 0 }
    }

    /// Where its player is `t` s in: walking a 40 m line back and forth.
    fn at(&self, t: f32) -> [f32; 3] {
        let phase = (t * 4.0) % 80.0;
        let x = if phase < 40.0 { phase } else { 80.0 - phase } - 20.0;
        [self.home[0] + x, self.home[1], self.home[2]]
    }

    fn tick(&mut self, t: f32, scan: bool) {
        let here = self.at(t);
        self.seq += 1;
        self.client.send_state(PlayerState { seq: self.seq, time: (t * 1000.0) as u32, pos: here, speed: 4.0, ..Default::default() });
        let me = self.client.view().id;
        for e in self.client.events() {
            match e {
                Event::Object(o) if Some(o.owner) == me && o.kind == ObjectKind::Vehicle => {
                    if let Some(&car) = self.tags.get(&o.tag) {
                        self.shared.insert(car, Some(o.id));
                    }
                }
                Event::Removed(id) => {
                    if let Some(car) = self.shared.iter().find(|(_, o)| **o == Some(id)).map(|(car, _)| *car) {
                        self.shared.remove(&car);
                        self.removed += 1;
                    }
                }
                _ => {}
            }
        }
        if !scan {
            return;
        }
        for (car, at) in self.cars.iter().enumerate() {
            let far = ((at[0] - here[0]).powi(2) + (at[1] - here[1]).powi(2) + (at[2] - here[2]).powi(2)).sqrt();
            if far > self.radius || self.shared.contains_key(&car) {
                continue;
            }
            self.next_tag += 1;
            let tag = self.next_tag | PARKED_TAG;
            self.tags.insert(tag, car);
            self.shared.insert(car, None);
            self.client.share(ObjectKind::Vehicle, 7, *at, 0.0, tag);
            self.shares += 1;
        }
    }
}

#[test]
fn parked_cars_shared_inside_the_keep_radius_stay_while_their_player_walks_at_the_edge() {
    assert!(server::AMBIENT_ADMIT + 40.0 < server::PED_FAR, "a 40 m walk must stay inside the keep radius");
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let srv = rt
        .block_on(server::start(
            server::ServerOptions { bind: ([127, 0, 0, 1], 0).into(), max_players: 4, event_limit: None, ..Default::default() },
            |_| {},
        ))
        .unwrap();
    // Far apart: two populations, neither following the other.
    let mut before = Owner::new(&srv, "shares-out-to-relevant", [0.0, 0.0, 10.0], server::RELEVANT);
    let mut now = Owner::new(&srv, "shares-within-admit", [5000.0, 5000.0, 10.0], server::AMBIENT_ADMIT);
    eventually("both in", || before.client.view().id.is_some() && now.client.view().id.is_some());
    // Over four of the server's looks, sharing every 500 ms (sixm's scan).
    let start = Instant::now();
    let mut scanned = None::<Instant>;
    while start.elapsed() < Duration::from_millis(9_000) {
        let t = start.elapsed().as_secs_f32();
        let scan = scanned.is_none_or(|s: Instant| s.elapsed() >= Duration::from_millis(500));
        if scan {
            scanned = Some(Instant::now());
        }
        before.tick(t, scan);
        now.tick(t, scan);
        thread::sleep(Duration::from_millis(50));
    }
    let kept = |o: &Owner| o.shared.values().filter(|v| v.is_some()).count();
    println!(
        "out to {:.0} m: {} shares, {} taken away by the server; within {:.0} m: {} shares, {} taken away, {} kept",
        before.radius, before.shares, before.removed, now.radius, now.shares, now.removed, kept(&now)
    );
    // The old radius churns: cars past PED_FAR taken away and shared anew.
    assert!(before.removed >= 10, "expected churn past {} m, got {} removals", server::PED_FAR, before.removed);
    assert!(before.shares >= before.cars.len().min(40) - 12 + before.removed);
    // The new one never does: each car shared once, and kept.
    assert_eq!(now.removed, 0, "a car shared within AMBIENT_ADMIT was taken away");
    assert_eq!(now.shares, kept(&now), "a car was shared more than once");
    assert!(kept(&now) >= 20, "only {} cars kept", kept(&now));
    srv.task.abort();
}
