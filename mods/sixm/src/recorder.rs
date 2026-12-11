//! A flight recorder: the last minute and a half of what this game saw of the
//! others, kept in memory and in a file, sent to the server when it is wanted.
//!
//! Four times a second one line says where we are and how the network is, and
//! one line a player says what their puppet was doing, what it was told, and
//! how far apart the two were. Events (`ev=` lines) go in as they happen. It is
//! sent
//! - after a crash the previous flight stays local; receipt metadata is sent separately;
//! - when a player reports a bug (`/bug`, `mod sixm report`);
//! - by itself, a few seconds after something went wrong (a passenger left
//!   outside its car, a car freed, many put-backs), at most every 5 minutes.
//!
//! The lines have game-world numbers only: no names, paths or addresses.
//! `mod sixm reports off` turns the automatic sends off.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use larp_mod_api::{Mod, game};
use larp_net::View;

/// How long a line is kept, and how many at most.
const KEEP: Duration = Duration::from_secs(90);
const MOST: usize = 900;
/// The longest line, and the most lines one report has.
const WIDTH: usize = 300;
const SEND_LINES: usize = 450;
/// A sample is taken this often; the file is written this often.
const EVERY: Duration = Duration::from_millis(250);
const WRITE_EVERY: Duration = Duration::from_secs(5);
/// How long after a bad moment the automatic report goes (so it has the
/// aftermath), and the least time between two.
const AFTER: Duration = Duration::from_secs(8);
const BETWEEN: Duration = Duration::from_secs(300);

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

struct State {
    ring: VecDeque<(Instant, String)>,
    sampled: Option<Instant>,
    written: Option<Instant>,
    /// When an automatic report is due, and why; and when the last went.
    due: Option<(Instant, &'static str)>,
    last_auto: Option<Instant>,
    moved: bool,
    /// When the last call came: a long gap is a frozen game.
    called: Option<Instant>,
}

static STATE: Mutex<State> = Mutex::new(State { ring: VecDeque::new(), sampled: None, written: None, due: None, last_auto: None, moved: false, called: None });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("larp").join("logs"))
}

fn ms() -> u128 {
    START.elapsed().as_millis()
}

/// Puts a line in. Events that mean a bad moment ask for an automatic report.
pub fn note(line: String) {
    let mut s = state();
    let bad = ["ev=seat_stuck", "ev=no_host_car", "ev=freed", "ev=outfit_nobuild"].iter().find(|k| line.contains(**k));
    if let Some(k) = bad
        && s.due.is_none()
        && s.last_auto.is_none_or(|at| at.elapsed() > BETWEEN)
    {
        s.due = Some((Instant::now() + AFTER, k.trim_start_matches("ev=").split(' ').next().unwrap_or("event")));
    }
    push(&mut s, line);
}

fn push(s: &mut State, line: String) {
    let now = Instant::now();
    s.ring.push_back((now, format!("{} {line}", ms())));
    while s.ring.len() > MOST || s.ring.front().is_some_and(|(at, _)| now.duration_since(*at) > KEEP) {
        s.ring.pop_front();
    }
}

/// Takes a sample if it is time, and writes the file now and then.
pub fn sample(m: &Mod, view: &View) {
    // The run before is kept, once, before this run writes its own.
    {
        let mut s = state();
        if !s.moved {
            s.moved = true;
            if let Some(d) = dir() {
                let _ = std::fs::rename(d.join("sixm-flight.txt"), d.join("sixm-flight-prev.txt"));
            }
        }
        if let Some(at) = s.called.replace(Instant::now())
            && at.elapsed() > Duration::from_millis(1500)
        {
            let gap = at.elapsed().as_millis();
            push(&mut s, format!("E ev=stall gap_ms={gap}"));
        }
        if s.sampled.is_some_and(|at| at.elapsed() < EVERY) {
            return;
        }
        s.sampled = Some(Instant::now());
    }
    let mut lines = Vec::new();
    let me = game::player_ped(m);
    let at = me.and_then(|p| game::coords(m, p));
    let veh = me.and_then(|p| crate::world::vehicle_of(m, p));
    lines.push(format!(
        "me pos={} in_car={} id={} srv_rtt={} players={}",
        at.map_or("none".into(), |c| format!("{:.1},{:.1},{:.1}", c.x, c.y, c.z)),
        u8::from(veh.is_some()),
        view.id.map_or(0, |i| i),
        view.server_rtt.map_or(-1, |r| r.as_millis() as i64),
        view.players.len()
    ));

    if let Some((player, vehicle)) = me.zip(veh) {
        if let Some(id) = crate::objects::object_id_for_vehicle(vehicle) {
            let seat = crate::world::seat_of(m, player, vehicle);
            let owner = view.objects.get(&id).map(|object| object.owner).unwrap_or(0);
            let latest = view.object_states.get(&id).map(|(state, received)| {
                (state.seq, received.elapsed().as_millis(), state.pos)
            });
            let local = game::coords(m, vehicle).map(|c| [c.x, c.y, c.z]);
            if view.id == Some(owner) {
                let seat = seat.map_or("unknown".into(), |n| n.to_string());
                lines.push(format!("car id={id} owner={owner} seat={seat} frame=local"));
            } else {
                let mut line = vehicle_line(id, owner, seat, latest, local);
                if seat.is_some_and(|n| n >= 0)
                    && let Some((metres, precise)) = crate::objects::cabin_track(id, vehicle) {
                    line.push_str(&format!(" track_err_m={metres:.3} tight={}", u8::from(precise)));
                }
                lines.push(line);
            }
        }
    }
    lines.extend(crate::puppets::flight(m, view, at));
    let mut s = state();
    for l in lines {
        push(&mut s, l);
    }
    if s.written.is_none_or(|at| at.elapsed() >= WRITE_EVERY) {
        s.written = Some(Instant::now());
        let text: String = s.ring.iter().map(|(_, l)| format!("{l}\n")).collect();
        drop(s);
        if let Some(d) = dir() {
            let _ = std::fs::write(d.join("sixm-flight.txt"), text);
        }
    }
}

/// An automatic report, when one is due: why.
pub fn due() -> Option<&'static str> {
    let mut s = state();
    let (at, why) = s.due?;
    if Instant::now() < at {
        return None;
    }
    s.due = None;
    s.last_auto = Some(Instant::now());
    drop(s);
    crate::crash::enabled().then_some(why)
}

/// The recorder's lines to send now, clean and short.
pub fn current() -> Vec<String> {
    let s = state();
    let skip = s.ring.len().saturating_sub(SEND_LINES);
    s.ring.iter().skip(skip).map(|(_, l)| clip(l)).collect()
}

/// One line, with only what the server's `flight` resource accepts.
fn clip(line: &str) -> String {
    crate::crash::scrub(line)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || " _=.-,:|".contains(c) { c } else { '_' })
        .take(WIDTH)
        .collect()
}


fn vehicle_line(
    id: u32,
    owner: u32,
    seat: Option<i8>,
    latest: Option<(u32, u128, [f32; 3])>,
    local: Option<[f32; 3]>,
) -> String {
    let seat = seat.map_or("unknown".into(), |n| n.to_string());
    let mut line = format!("car id={id} owner={owner} seat={seat}");
    let Some((seq, age, pos)) = latest else {
        line.push_str(" frame=missing");
        return line;
    };
    line.push_str(&format!(" seq={seq} age_ms={age}"));
    match local.filter(|at| at.iter().chain(pos.iter()).all(|v| v.is_finite())) {
        Some(at) => {
            let metres = (at[0] - pos[0]).hypot(at[1] - pos[1]).hypot(at[2] - pos[2]);
            line.push_str(&format!(" raw_err_m={metres:.2}"));
        }
        None => line.push_str(" raw_err_m=unknown"),
    }
    line
}

#[cfg(test)]
mod vehicle_tests {
    use super::vehicle_line;

    #[test]
    fn vehicle_trace_distinguishes_missing_frames_from_replica_error() {
        assert_eq!(vehicle_line(4, 9, Some(0), None, None),
            "car id=4 owner=9 seat=0 frame=missing");
        assert_eq!(vehicle_line(4, 9, Some(0), Some((21, 54, [0.0; 3])), Some([3.0, 4.0, 12.0])),
            "car id=4 owner=9 seat=0 seq=21 age_ms=54 raw_err_m=13.00");
        assert_eq!(vehicle_line(4, 9, None, Some((21, 54, [0.0; 3])), Some([f32::NAN; 3])),
            "car id=4 owner=9 seat=unknown seq=21 age_ms=54 raw_err_m=unknown");
    }
}
