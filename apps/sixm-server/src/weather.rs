//! The server's weather cycle: one weather for everyone, changing now and
//! then, as FiveM servers' weather scripts do. Without it each game ran its
//! own weather and players stood in sun and rain side by side.
//!
//! The game takes a weather only at once (a transition time made it ignore
//! the call, 2026-12-12), so the cycle steps only to a neighbour (clear to
//! clouds to overcast to drizzle to rain), minutes apart.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The weathers this game takes (each set live and read back as changed,
/// 2026-12-12) and the ones each may turn to. `hurricane` works too but is
/// left to admins (`weather hurricane`).
const STEPS: &[(&str, &[&str])] = &[
    ("sunny", &["sunny", "clear", "clear"]),
    ("clear", &["clear", "sunny", "clouds"]),
    ("clouds", &["clouds", "clear", "overcast", "sunny"]),
    ("overcast", &["overcast", "clouds", "drizzle", "fog"]),
    ("fog", &["fog", "overcast", "clouds"]),
    ("drizzle", &["drizzle", "overcast", "rain", "clouds"]),
    ("rain", &["rain", "drizzle", "thunder", "overcast"]),
    ("thunder", &["thunder", "rain", "rain"]),
];
/// Where a cycle starts: fair weather.
const START: &[&str] = &["sunny", "clear", "clear", "clouds"];
/// How long one weather holds, real minutes.
const HOLD_MIN: u64 = 8;
const HOLD_MAX: u64 = 20;

/// Whether the cycle runs (`weather cycle`); a weather named by hand stops it.
static ON: AtomicBool = AtomicBool::new(false);
/// The weather now and when it changes next.
static NOW: Mutex<Option<(&'static str, Instant)>> = Mutex::new(None);

fn random() -> u64 {
    // Enough for picking weathers: the clock's nanoseconds, mixed.
    let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    x
}

fn pick<'a>(from: &[&'a str], r: u64) -> &'a str {
    from[(r % from.len() as u64) as usize]
}

fn hold(r: u64) -> Duration {
    Duration::from_secs(60 * (HOLD_MIN + r % (HOLD_MAX - HOLD_MIN + 1)))
}

/// The next weather after `now`.
fn next(now: &str, r: u64) -> &'static str {
    let to = STEPS.iter().find(|(w, _)| *w == now).map_or(START, |(_, to)| *to);
    let name = pick(to, r);
    STEPS.iter().map(|(w, _)| *w).find(|w| *w == name).unwrap_or("clear")
}

/// Starts the cycle: the weather to set now (its name).
pub fn start() -> &'static str {
    ON.store(true, Ordering::Relaxed);
    let r = random();
    let first = pick(START, r);
    *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some((first, Instant::now() + hold(r >> 8)));
    first
}

pub fn stop() {
    ON.store(false, Ordering::Relaxed);
}

/// Called often: the weather to change to, when it is time.
pub fn due() -> Option<&'static str> {
    if !ON.load(Ordering::Relaxed) {
        return None;
    }
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    let (current, until) = (*now)?;
    if Instant::now() < until {
        return None;
    }
    let r = random();
    let to = next(current, r);
    *now = Some((to, Instant::now() + hold(r >> 8)));
    (to != current).then_some(to)
}

/// `weather` with nothing after it: what the cycle is doing.
pub fn report() -> String {
    match *NOW.lock().unwrap_or_else(|e| e.into_inner()) {
        Some((w, until)) if ON.load(Ordering::Relaxed) => {
            format!("weather cycle: {w} for {} more min", until.saturating_duration_since(Instant::now()).as_secs() / 60)
        }
        _ => "weather cycle off".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_stay_among_known_weathers() {
        for (w, to) in STEPS {
            for t in *to {
                assert!(STEPS.iter().any(|(x, _)| x == t), "{w} -> {t}");
            }
            for r in 0..20 {
                assert!(STEPS.iter().any(|(x, _)| *x == next(w, r)));
            }
        }
        assert!(START.iter().all(|s| STEPS.iter().any(|(x, _)| x == s)));
        // No jump from sun straight to a storm.
        for r in 0..50 {
            assert_ne!(next("sunny", r), "thunder");
            assert_ne!(next("clear", r), "rain");
        }
    }

    #[test]
    fn a_weather_holds_minutes() {
        for r in 0..100 {
            let h = hold(r).as_secs();
            assert!((HOLD_MIN * 60..=HOLD_MAX * 60).contains(&h));
        }
    }
}
