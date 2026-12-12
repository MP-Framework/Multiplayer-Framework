//! A crowd on lines like a player's from another continent (325 ms there and
//! back, under 1 % lost, room to spare), and what a break of two seconds does.
#[allow(dead_code)]
mod support {
    pub mod relay;
}
use larp_net::{Client, Identity, PlayerState, server};
use std::{
    thread,
    time::{Duration, Instant},
};
use support::relay::{Profile, Relay};

const CROWD: u64 = 10;
const LINE: Profile = Profile { leg_ms: 162, jitter_ms: 8, loss_per_mille: 7, reorder_per_mille: 5, bytes_per_s: 1_250_000 };
const NARROW: Profile = Profile { leg_ms: 30, jitter_ms: 3, loss_per_mille: 0, reorder_per_mille: 0, bytes_per_s: 32_000 };

fn part(mut v: Vec<u64>, q: usize) -> u64 {
    v.sort_unstable();
    v.get((v.len().max(1) - 1) * q / 100).copied().unwrap_or(u64::MAX)
}

#[test]
fn a_crowd_far_away_stays_fresh_and_recovers() {
    crowd(LINE, 900, 900, 1500);
}

/// Less than half of what there is to send fits: it must come late by the
/// line's own queue at most, and the reliable messages still get through.
#[test]
fn a_line_too_small_drops_old_places_not_messages() {
    crowd(NARROW, 1600, 1600, 3000);
}

fn crowd(line: Profile, fresh: u64, ping_most: u64, ping_worst: u64) {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let host = rt
        .block_on(server::start(server::ServerOptions { bind: ([127, 0, 0, 1], 0).into(), max_players: 40, ..Default::default() }, |_| {}))
        .unwrap();
    let joined: Vec<(Client, Relay)> = (0..CROWD)
        .map(|i| {
            let relay = Relay::new(host.addr, i + 41, line);
            let c = Client::connect(&relay.addr.to_string(), &format!("far-{i}"), Identity::generate().unwrap()).unwrap();
            (c, relay)
        })
        .collect();
    let until = Instant::now() + Duration::from_secs(20);
    while joined.iter().any(|(c, _)| c.view().players.len() as u64 != CROWD - 1) {
        assert!(Instant::now() < until, "not all in");
        thread::sleep(Duration::from_millis(20));
    }
    let origin = Instant::now();
    let (steady, cut, after, end) = (10_000, 22_000, 30_000, 40_000);
    let (mut ages, mut late, mut pings, mut worst_ping) = (Vec::new(), Vec::new(), Vec::new(), 0);
    for seq in 1u32.. {
        let ms = origin.elapsed().as_millis() as u64;
        if ms > end {
            break;
        }
        for (i, (c, relay)) in joined.iter().enumerate() {
            relay.outage((cut..cut + 2000).contains(&ms));
            c.send_state(PlayerState { seq, time: ms as u32, pos: [i as f32 * 3., ms as f32 * 0.005, 0.], speed: 5., health: 100, ..Default::default() });
            c.send_pose(seq, vec![seq as u8; 640]);
        }
        if seq % 4 == 0 {
            for (c, _) in &joined {
                let v = c.view();
                for id in v.players.keys() {
                    let age = v.states.get(id).map_or(ms, |(s, _)| ms.saturating_sub(u64::from(s.time)));
                    let ping = v.player_rtt.get(id).map_or(0, |d| d.as_millis() as u64);
                    if (steady..cut).contains(&ms) {
                        ages.push(age);
                        pings.push(ping);
                    } else if ms >= after {
                        late.push(age);
                        worst_ping = worst_ping.max(ping);
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(45));
    }
    let down = joined.iter().map(|(_, r)| r.bytes().1).sum::<u64>() / CROWD * 8 / (end / 1000) / 1000;
    let (p50, p95, l50, l95, ping) = (part(ages.clone(), 50), part(ages, 95), part(late.clone(), 50), part(late, 95), part(pings, 50));
    println!("age ms steady p50 {p50} p95 {p95} | 6 s after a 2 s break p50 {l50} p95 {l95} | ping between two p50 {ping}, worst after {worst_ping} | {down} kbit/s down each");
    assert!(p95 < fresh && l95 < fresh, "old news: {p95} {l95}");
    assert!(ping < ping_most && worst_ping < ping_worst, "reliable messages wait: {ping} {worst_ping}");
}
