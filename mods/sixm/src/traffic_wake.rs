//! Wakes a sleeping NPC traffic copy so it drives on with its owner.
//!
//! A road copy standing some way from the camera sleeps: velocity writes and
//! `ACTIVATE_PHYSICS` leave it reading 0 m/s, and only
//! `SET_VEHICLE_FORWARD_SPEED` sets it going (#28, two-player test: a parked
//! copy 64 m off never set off before, 0.3 s late after). Player copies get
//! that push (`road_woken` in `steer_vehicle`); NPC and shared-traffic copies
//! were left to `traffic_push`, whose gates never let it through: `kick=0` on
//! all 15 `ev=traffic_stall` lines of the 2026-12-12 20:34 and 22:18 sessions.
//! A copy put back on its owner's road got one forward-speed write, in the
//! frame it was moved, and none after: it stood where it was put, was put
//! back again 3 s later (`stalled_ms` 2944-2977 every time, the cooldown),
//! and fell further behind each time (car 195057: 15.3, 23.2, 35.6, 48.1 m).
//!
//! Here such a copy is pushed along its nose at its owner's road speed: on
//! the ticks after a put-back, every [`FOLLOW_EVERY`] for [`FOLLOW`] while it
//! reads under [`FOLLOW_MPS`]; else, asleep under [`ASLEEP_MPS`], every
//! [`WAKE_EVERY`] as player copies are. Never into someone on foot, nor into
//! another car in its lane (the copy itself does not count).

use super::*;
use std::collections::HashMap;

/// After a put-back the copy is pushed for this long ...
const FOLLOW: Duration = Duration::from_millis(1500);
/// ... at most this often ...
const FOLLOW_EVERY: Duration = Duration::from_millis(100);
/// ... while it reads under this (m/s): what counts as stalled
/// (`npcs::traffic_stalled_for`).
const FOLLOW_MPS: f32 = 1.0;
/// Otherwise a copy reading under this (m/s) sleeps ...
const ASLEEP_MPS: f32 = 0.3;
/// ... and is pushed at most this often, as player copies are ...
const WAKE_EVERY: Duration = Duration::from_millis(500);
/// ... once this old: waking a copy made a frame before crashed the game.
const BORN: Duration = Duration::from_secs(1);
/// Only behind an owner driving at least this fast (m/s), as for a put-back.
const OWNER_MPS: f32 = 5.0;
/// The lane is looked along from this far ahead of the copy's middle (m):
/// past its own bonnet, so the copy is not taken for a car in its way ...
const LANE_FROM: f32 = 5.0;
/// ... a point every this far (m) ...
const LANE_STEP: f32 = 2.5;
/// ... each this wide (m, radius).
const LANE_RADIUS: f32 = 2.0;

/// One copy's pushes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Wake {
    /// When it was last put on its owner's road.
    put_back: Option<Instant>,
    /// When it was last pushed (or found it could not be).
    last: Option<Instant>,
    /// Pushes since it was put back.
    pushes: u8,
}

/// Why a copy is pushed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    /// Just put back on its owner's road.
    Follow,
    /// Asleep behind its moving owner.
    Asleep,
}

impl Why {
    fn name(self) -> &'static str {
        match self {
            Why::Follow => "follow",
            Why::Asleep => "asleep",
        }
    }
}

/// Whether a copy whose pushes are `w`, reading `read_mps` (`None`
/// unreadable), `born_for` old, is pushed now, behind an owner at
/// `owner_mps`, `braking` as its state says.
pub(super) fn wake_due(now: Instant, w: &Wake, read_mps: Option<f32>, owner_mps: f32, braking: Option<bool>, born_for: Duration) -> Option<Why> {
    let read = read_mps.filter(|v| v.is_finite() && *v >= 0.0)?;
    if !owner_mps.is_finite() || owner_mps < OWNER_MPS || braking == Some(true) {
        return None;
    }
    let since = |t: Option<Instant>, every: Duration| t.is_none_or(|t| now.saturating_duration_since(t) >= every);
    if w.put_back.is_some_and(|t| now.saturating_duration_since(t) < FOLLOW) {
        return (read < FOLLOW_MPS && since(w.last, FOLLOW_EVERY)).then_some(Why::Follow);
    }
    (read < ASLEEP_MPS && born_for >= BORN && since(w.last, WAKE_EVERY)).then_some(Why::Asleep)
}

/// Where a car `speed` m/s along `dir` from `at` is looked for: from past
/// its bonnet to where it gets in about 0.8 s.
pub(super) fn lane_points(at: Vector3, dir: (f32, f32), speed: f32) -> Vec<Vector3> {
    let reach = (speed.abs() * 0.8).clamp(LANE_STEP, 12.0);
    let steps = (reach / LANE_STEP).ceil() as i32;
    (0..=steps)
        .map(|i| {
            let d = LANE_FROM + reach * i as f32 / steps as f32;
            Vector3::new(at.x + dir.0 * d, at.y + dir.1 * d, at.z)
        })
        .collect()
}

/// Whether the answer to "the car nearest a lane point" leaves the lane
/// clear for `veh`: nothing, or `veh` itself. Unanswered is not clear.
pub(super) fn lane_answer_clear(answer: Option<Option<Guid>>, veh: Guid) -> bool {
    matches!(answer, Some(None)) || answer == Some(Some(veh))
}

static WAKES: Mutex<Option<HashMap<Guid, Wake>>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut HashMap<Guid, Wake>) -> R) -> R {
    let mut wakes = WAKES.lock().unwrap_or_else(|e| e.into_inner());
    f(wakes.get_or_insert_with(HashMap::new))
}

/// `veh` was put on its owner's road at `now`: it is followed through.
pub(super) fn put_back(veh: Guid, now: Instant) {
    with(|w| {
        if w.len() > 64 {
            w.retain(|_, k| k.last.or(k.put_back).is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(30)));
        }
        w.insert(veh, Wake { put_back: Some(now), last: None, pushes: 0 });
    });
}

/// One tick of NPC traffic copy `veh` (driven by `driver`, at `at`, reading
/// `read`, `born_for` old) behind its owner's state `s`: pushed along its
/// nose when [`wake_due`] and its way is clear. Whether it was pushed.
#[allow(clippy::too_many_arguments)]
pub(super) fn step(m: &Mod, veh: Guid, driver: Option<Guid>, at: Vector3, s: &PlayerState, read: Option<Vector3>,
    born_for: Duration, now: Instant, source: &str, car_id: u32) -> bool {
    use larp_mod_api::{Args, natives as n};
    let w = with(|w| w.get(&veh).copied().unwrap_or_default());
    let read_mps = read.map(|r| r.x.hypot(r.y));
    let Some(why) = wake_due(now, &w, read_mps, s.speed, crate::drive::braking(s), born_for) else { return false };
    let refused = match world::heading(m, veh) {
        None => Some("heading"),
        Some(h) => match road_push(h, s.velocity) {
            // The owner goes across the copy's nose: a push would not follow.
            None => Some("across"),
            Some(push) => {
                let (sin, cos) = h.to_radians().sin_cos();
                let dir = if push >= 0.0 { (-sin, cos) } else { (sin, -cos) };
                if someone_ahead(m, Vector3::new(dir.0 * push.abs(), dir.1 * push.abs(), 0.0), at, driver) {
                    Some("people")
                } else if !lane_points(at, dir, push).into_iter()
                    .all(|p| lane_answer_clear(world::closest_vehicle_read(m, p, LANE_RADIUS, 0), veh)) {
                    Some("car")
                } else if m.call(n::SET_VEHICLE_FORWARD_SPEED, &Args::new().guid(veh).float(push)).is_none() {
                    Some("native")
                } else {
                    None
                }
            }
        },
    };
    let pushes = with(|all| {
        let k = all.entry(veh).or_default();
        k.last = Some(now);
        if refused.is_none() { k.pushes = k.pushes.saturating_add(1); }
        k.pushes
    });
    crate::stats::event(format!("ev=traffic_wake src={source} car={car_id} why={} read_mps={:.1} owner_mps={:.1} pushed={} refused={} pushes={pushes}",
        why.name(), read_mps.unwrap_or(-1.0), s.speed, u8::from(refused.is_none()), refused.unwrap_or("-")));
    refused.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(base: Instant, ms: u64) -> Instant { base + Duration::from_millis(ms) }

    #[test]
    fn a_put_back_copy_is_pushed_until_it_moves_then_left_to_its_velocity() {
        let t0 = Instant::now();
        let w = Wake { put_back: Some(t0), last: None, pushes: 0 };
        let born = Duration::from_secs(30);
        // The tick after the put-back: still, owner at 8.7 m/s (car 195057).
        assert_eq!(wake_due(at(t0, 33), &w, Some(0.0), 8.7, Some(false), born), Some(Why::Follow));
        // Pushed 33 ms after: not again within FOLLOW_EVERY ...
        let pushed = Wake { last: Some(at(t0, 33)), pushes: 1, ..w };
        assert_eq!(wake_due(at(t0, 100), &pushed, Some(0.0), 8.7, Some(false), born), None);
        // ... then again while it still reads still ...
        assert_eq!(wake_due(at(t0, 140), &pushed, Some(0.4), 8.7, Some(false), born), Some(Why::Follow));
        // ... and never once it moves: its velocity writes take from there.
        assert_eq!(wake_due(at(t0, 140), &pushed, Some(6.0), 8.7, Some(false), born), None);
        // Past the follow-through the sleep rule (under 0.3 m/s) is back.
        assert_eq!(wake_due(at(t0, 1600), &pushed, Some(0.5), 12.0, Some(false), born), None);
        assert_eq!(wake_due(at(t0, 1600), &pushed, Some(0.0), 12.0, Some(false), born), Some(Why::Asleep));
    }

    #[test]
    fn a_sleeping_copy_is_woken_every_half_second_behind_a_moving_owner_only() {
        let t0 = Instant::now();
        let w = Wake::default();
        let born = Duration::from_secs(5);
        assert_eq!(wake_due(t0, &w, Some(0.0), 12.3, None, born), Some(Why::Asleep));
        let woke = Wake { last: Some(t0), ..w };
        assert_eq!(wake_due(at(t0, 499), &woke, Some(0.0), 12.3, None, born), None);
        assert_eq!(wake_due(at(t0, 500), &woke, Some(0.0), 12.3, None, born), Some(Why::Asleep));
        // Not behind a slow, stopped or braking owner, nor unread, nor new.
        assert_eq!(wake_due(t0, &w, Some(0.0), 4.9, None, born), None);
        assert_eq!(wake_due(t0, &w, Some(0.0), f32::NAN, None, born), None);
        assert_eq!(wake_due(t0, &w, Some(0.0), 12.3, Some(true), born), None);
        assert_eq!(wake_due(t0, &w, None, 12.3, None, born), None);
        assert_eq!(wake_due(t0, &w, Some(0.0), 12.3, None, Duration::from_millis(900)), None);
        // A copy that moves, slowly, is steered by velocity as before.
        assert_eq!(wake_due(t0, &w, Some(0.6), 12.3, None, born), None);
    }

    #[test]
    fn the_lane_is_looked_along_past_the_copys_own_bonnet() {
        let points = lane_points(Vector3::new(10.0, 20.0, 1.0), (0.0, 1.0), 12.0);
        // 12 m/s: reach 9.6 m in 4 steps, from 5 m to 14.6 m ahead.
        assert_eq!(points.len(), 5);
        assert!((points[0].y - 25.0).abs() < 1e-4 && points[0].x == 10.0 && points[0].z == 1.0);
        assert!((points[4].y - 34.6).abs() < 1e-4);
        // The copy's own front (2.5 m ahead of its middle) is out of reach.
        assert!(points.iter().all(|p| (p.y - 22.5).abs() > LANE_RADIUS));
        // Backwards along the nose, slow: at least one step.
        let back = lane_points(Vector3::new(0.0, 0.0, 0.0), (0.0, -1.0), -1.0);
        assert_eq!(back.len(), 2);
        assert!((back[1].y + 7.5).abs() < 1e-4);
        let veh = Guid { low: 7, high: 9 };
        assert!(lane_answer_clear(Some(None), veh));
        assert!(lane_answer_clear(Some(Some(veh)), veh));
        assert!(!lane_answer_clear(Some(Some(Guid { low: 8, high: 9 })), veh));
        assert!(!lane_answer_clear(None, veh));
    }
}
