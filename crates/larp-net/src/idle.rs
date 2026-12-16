//! Players standing still. A game sends its pose and state ~20 times a second
//! whether anything moved or not (the mod's pose.rs: "the same bones each
//! time, moved or not"). Of a run that says nothing new the server passes on
//! one often enough that the gaps stay within [`MOST_APART`], and drops the
//! rest; the first that differs goes at once.
//!
//! "Nothing new" is against the last one passed on, never the last one seen:
//! a slow turn adds up and goes out once it is a step from what the others
//! have. Of a pose only the playback stamp (the top bit of the first 40
//! rotations) and the datagram's sender and count are left out; a rotation
//! may be one step of the compact codec off (the error compact receivers
//! always take, under 0.3 degrees), a placement one millimetre. The model,
//! rig print, mask, which bones are placed and the clips must be the same to
//! the byte. Of a state only its count and clock are left out: its place
//! within 2 cm, its speeds near nought and all it says the same (what the
//! outbox calls [`said`], model, aim, armour, driver inputs). What a state
//! says changing lets the next pose go too. A pose whose layout is not read
//! for certain always goes.
//!
//! Receivers need no word of this. Gaps of at most [`MOST_APART`] stay inside
//! what a game's pose playback takes (it cuts after 350 ms between arrivals
//! or 300 ms between stamps, and lets a body go after 500 ms), and a game
//! plays states back on the sender's clock, so a still one stays still.
//! What goes as a heartbeat is not thinned again by a player's feed
//! ([`crate::feed`]): it goes to all who get that thing at any rate.
//!
//! A host can turn it off (`idle_heartbeat = false` in server.toml,
//! [`crate::server::ServerOptions::idle`]): then everything goes, as before.
use std::time::{Duration, Instant};

use crate::outbox::said;
use crate::proto::PlayerState;

/// The longest gap between two of a still player's poses or states.
pub(crate) const MOST_APART: Duration = Duration::from_millis(250);
const MOST_MS: u32 = 250;
/// One step of the compact pose codec (15 bits to 10) in a rotation's 15-bit
/// components, and a placement's in millimetres.
const TURN_STEP: u64 = 32;
const PLACE_STEP: i32 = 1;
/// A still state: within this of the place passed on (m), these speeds (m/s)
/// and angles (degrees).
const PLACE_M: f32 = 0.02;
const SPEED: f32 = 0.05;
const ANGLE: f32 = 0.5;

/// What to do with one that came.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Go {
    /// It says something new: on as always.
    Changed,
    /// Nothing new, but the gap would grow too long: on to all who get it.
    Beat,
    /// Nothing new: dropped.
    Hold,
}

/// When the last came and was passed on, by when it came and by the
/// sender's clock (ms) where there is one, and the last step between two.
#[derive(Default)]
struct Clock {
    seen: Option<(Instant, Option<u32>)>,
    step: (Duration, u32),
    passed: Option<(Instant, Option<u32>)>,
}

impl Clock {
    /// Notes one that came at `now`, stamped `stamp`; whether one with
    /// nothing new must go now, as the next would come too late.
    fn due(&mut self, now: Instant, stamp: Option<u32>) -> bool {
        if let Some((at, old)) = self.seen {
            self.step = (now.saturating_duration_since(at), stamp.zip(old).map_or(0, |(a, b)| a.wrapping_sub(b)));
        }
        self.seen = Some((now, stamp));
        let Some((at, old)) = self.passed else { return true };
        let by_arrival = now.saturating_duration_since(at) + self.step.0 > MOST_APART;
        // By the stamps too: what the network bunched still came that far apart.
        // A clock that went back, or a step that big, goes as well.
        let by_stamp = stamp.zip(old).is_some_and(|(a, b)| {
            let since = a.wrapping_sub(b);
            since >= 1 << 31 || since.saturating_add(self.step.1.min(1 << 30)) > MOST_MS
        });
        by_arrival || by_stamp
    }

    fn passed(&mut self, now: Instant, stamp: Option<u32>) {
        self.passed = Some((now, stamp));
    }
}

/// One player's poses and states, on their connection.
#[derive(Default)]
pub(crate) struct Idle {
    /// Turned off by the host: everything goes.
    off: bool,
    pose: Option<Vec<u8>>,
    pose_clock: Clock,
    state: Option<PlayerState>,
    state_clock: Clock,
    /// What a state says changed: the next pose goes too.
    stirred: bool,
}

impl Idle {
    /// `on`: the host has it on ([`crate::server::ServerOptions::idle`]).
    pub(crate) fn new(on: bool) -> Self {
        Idle { off: !on, ..Default::default() }
    }

    /// A pose datagram as it came (tag, sender, count, `SXR2` pose).
    pub(crate) fn pose(&mut self, datagram: &[u8], now: Instant) -> Go {
        if self.off {
            return Go::Changed;
        }
        let layout = crate::compact_pose::layout(datagram, false);
        let stamp = layout.and_then(|l| stamp(datagram, l));
        let due = self.pose_clock.due(now, stamp);
        let stirred = std::mem::take(&mut self.stirred);
        let same = !stirred
            && layout.is_some_and(|l| self.pose.as_deref().is_some_and(|last| same_pose(last, datagram, l)));
        let go = match (same, due) {
            (false, _) => Go::Changed,
            (true, true) => Go::Beat,
            (true, false) => return Go::Hold,
        };
        self.pose = layout.map(|_| datagram.to_vec());
        self.pose_clock.passed(now, stamp);
        go
    }

    /// A player's state as it will be passed on.
    pub(crate) fn state(&mut self, s: &PlayerState, now: Instant) -> Go {
        if self.off {
            return Go::Changed;
        }
        let due = self.state_clock.due(now, Some(s.time));
        let go = match &self.state {
            Some(last) if said(last) != said(s) => {
                self.stirred = true;
                Go::Changed
            }
            Some(last) if still(last, s) => {
                if !due {
                    return Go::Hold;
                }
                Go::Beat
            }
            _ => Go::Changed,
        };
        self.state = Some(*s);
        self.state_clock.passed(now, Some(s.time));
        go
    }
}

/// The playback stamp in the top bits of the first 40 rotations, if it
/// checks out (the mod's pose/playback.rs).
fn stamp(b: &[u8], (start, _): (usize, usize)) -> Option<u32> {
    let bits = (0..40).try_fold(0u64, |v, i| Some(v | (u64::from(*b.get(start + i * 6 + 5)? >> 7) << i)))?;
    let t = bits as u32;
    let check = t.to_le_bytes().into_iter().fold(0u8, |a, b| a.rotate_left(1) ^ b);
    (bits == u64::from(t) | (u64::from(check ^ 0xd1) << 32)).then_some(t)
}

/// Whether pose datagram `b`, of layout `(start, count)`
/// ([`crate::compact_pose::layout`]), shows what `a` did.
fn same_pose(a: &[u8], b: &[u8], (start, count): (usize, usize)) -> bool {
    // The same header and mask: the same layout up to the placements.
    if a.len() != b.len() || a.get(9..start) != b.get(9..start) {
        return false;
    }
    let end = start + 6 * count;
    let turns = a[start..end].chunks_exact(6).zip(b[start..end].chunks_exact(6)).enumerate().all(|(i, (x, y))| {
        let stamped = if i < 40 { 1u64 << 47 } else { 0 };
        let word = |q: &[u8]| {
            let mut w = [0; 8];
            w[..6].copy_from_slice(q);
            u64::from_le_bytes(w) & !stamped
        };
        let (x, y) = (word(x), word(y));
        (x ^ y) & (3 | 1 << 47) == 0
            && (0..3).all(|k| ((x >> (2 + 15 * k)) & 32767).abs_diff((y >> (2 + 15 * k)) & 32767) <= TURN_STEP)
    });
    let (x, y) = (&a[end..], &b[end..]);
    if !turns || x.first() != y.first() {
        return false;
    }
    let Some(&places) = x.first() else { return false };
    let n = 1 + 8 * usize::from(places);
    let (Some(px), Some(py)) = (x.get(1..n), y.get(1..n)) else { return false };
    px.chunks_exact(8).zip(py.chunks_exact(8)).all(|(p, q)| {
        let v = |e: &[u8], k: usize| i32::from(i16::from_le_bytes([e[2 + 2 * k], e[3 + 2 * k]]));
        p[..2] == q[..2] && (0..3).all(|k| (v(p, k) - v(q, k)).abs() <= PLACE_STEP)
    }) && x[n..] == y[n..]
}

fn still(last: &PlayerState, s: &PlayerState) -> bool {
    let near = |a: [f32; 3], b: [f32; 3], most: f32| a.iter().zip(b).all(|(x, y)| (x - y).abs() <= most);
    let turn = |a: f32, b: f32| ((a - b + 180.).rem_euclid(360.) - 180.).abs() <= ANGLE;
    s.speed.abs() <= SPEED
        && near(s.velocity, [0.; 3], SPEED)
        && near(last.velocity, [0.; 3], SPEED)
        && near(last.pos, s.pos, PLACE_M)
        && turn(last.heading, s.heading)
        && turn(last.pitch, s.pitch)
        && turn(last.roll, s.roll)
        && near(last.aim, s.aim, PLACE_M)
        && last.model == s.model
        && last.armour == s.armour
        && last.driver_inputs == s.driver_inputs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::encode_pose;

    fn tag(t: u32) -> u64 {
        let check = t.to_le_bytes().into_iter().fold(0u8, |a, b| a.rotate_left(1) ^ b);
        u64::from(t) | (u64::from(check ^ 0xd1) << 32)
    }

    /// A player's pose datagram as a game sends it: 80 of 560 bones,
    /// rotation `i` with first component `turns[i]`, two placements, the
    /// playback stamp `ms`, and a clip when `clip` is some.
    fn pose(ms: u32, seq: u32, turns: &[u64; 80], place: i16, clip: Option<f32>) -> Vec<u8> {
        let mut b = b"SXR2".to_vec();
        b.extend(42u64.to_le_bytes());
        b.extend(560u16.to_le_bytes());
        b.extend(123u32.to_le_bytes());
        b.extend([255u8; 10]);
        b.resize(18 + 70, 0);
        let bits = tag(ms);
        for (i, &x) in turns.iter().enumerate() {
            let mut q = 3 | (x << 2) | (16383u64 << 17) | (16383u64 << 32);
            if i < 40 {
                q |= ((bits >> i) & 1) << 47;
            }
            b.extend_from_slice(&q.to_le_bytes()[..6]);
        }
        b.push(2);
        for i in 0..2u16 {
            b.extend((i * 7).to_le_bytes());
            b.extend(place.to_le_bytes());
            b.extend([0, 0, 20, 0]);
        }
        if let Some(t) = clip {
            b.extend(1u64.to_le_bytes());
            b.extend(t.to_le_bytes());
            b.extend(0.9f32.to_le_bytes());
            b.extend([1, 0x5c, 0x1c]);
        }
        encode_pose(0, seq, &b)
    }

    const STILL: [u64; 80] = [16383; 80];

    /// Poses of one still player every `every` ms (by stamp) for ten
    /// seconds, arriving `late(n)` ms later: the gaps between those that go,
    /// by arrival and by stamp, and how many went.
    fn still_run(every: u32, late: impl Fn(u32) -> u32) -> (u32, u32, usize) {
        let (mut idle, start) = (Idle::default(), Instant::now());
        let (mut gone, mut last): (usize, Option<(u32, u32)>) = (0, None);
        let (mut worst_arrival, mut worst_stamp) = (0, 0);
        for n in 0..10_000 / every {
            let ms = n * every;
            let at = ms + late(n);
            let go = idle.pose(&pose(ms, n, &STILL, 0, None), start + Duration::from_millis(at.into()));
            if go == Go::Hold {
                continue;
            }
            assert_eq!(go, if n == 0 { Go::Changed } else { Go::Beat });
            if let Some((a, s)) = last {
                worst_arrival = worst_arrival.max(at.saturating_sub(a));
                worst_stamp = worst_stamp.max(ms - s);
            }
            last = Some((at, ms));
            gone += 1;
        }
        (worst_arrival, worst_stamp, gone)
    }

    #[test]
    fn a_still_player_goes_four_or_five_times_a_second() {
        // 45 ms apart (a game at 60 frames or more), 66 (at 30), 50, 100:
        // gaps of 225, 198, 250 and 200 ms.
        for (every, least, most) in [(45, 43, 45), (66, 49, 51), (50, 39, 41), (100, 49, 51)] {
            let (arrival, stamp, gone) = still_run(every, |_| 0);
            assert!(arrival <= 250 && stamp <= 250, "{every}: {arrival} {stamp}");
            assert!((least..=most).contains(&gone), "{every}: {gone} in ten seconds");
        }
    }

    #[test]
    fn what_the_network_bunches_still_stays_within_the_receivers_limits() {
        // Held up and let go five at a time: by arrival 0 ms apart, then 225.
        let (arrival, stamp, _) = still_run(45, |n| 4 * 45 - (n % 5) * 45);
        // A receiver's pose playback cuts after 300 ms between stamps or
        // 350 ms between arrivals (pose/playback.rs), and lets go after 500.
        assert!(stamp <= 250, "{stamp}");
        assert!(arrival <= 350, "{arrival}");
        // Jitter of up to 40 ms either way.
        let (arrival, stamp, _) = still_run(45, |n| (n * 7919 % 41) * 2);
        assert!(stamp <= 250 && arrival <= 330, "{arrival} {stamp}");
    }

    #[test]
    fn the_first_movement_goes_at_once() {
        let (mut idle, t) = (Idle::default(), Instant::now());
        let at = |ms: u64| t + Duration::from_millis(ms);
        assert_eq!(idle.pose(&pose(0, 1, &STILL, 0, None), at(0)), Go::Changed);
        assert_eq!(idle.pose(&pose(45, 2, &STILL, 0, None), at(45)), Go::Hold);
        let mut moved = STILL;
        moved[60] += TURN_STEP + 1;
        assert_eq!(idle.pose(&pose(90, 3, &moved, 0, None), at(90)), Go::Changed);
        assert_eq!(idle.pose(&pose(135, 4, &moved, 0, None), at(135)), Go::Hold);
        // A placement two millimetres off, a clip, a clip's time.
        assert_eq!(idle.pose(&pose(180, 5, &moved, 2, None), at(180)), Go::Changed);
        assert_eq!(idle.pose(&pose(225, 6, &moved, 2, Some(0.1)), at(225)), Go::Changed);
        assert_eq!(idle.pose(&pose(270, 7, &moved, 2, Some(0.1)), at(270)), Go::Hold);
        assert_eq!(idle.pose(&pose(315, 8, &moved, 2, Some(0.2)), at(315)), Go::Changed);
        // Another model, rig print or mask.
        for (byte, value) in [(13, 43), (23, 124), (27 + 10, 1)] {
            let mut p = pose(360, 9, &moved, 2, Some(0.2));
            p[byte] = value;
            assert_eq!(idle.pose(&p, at(360)), Go::Changed, "byte {byte}");
            assert_eq!(idle.pose(&pose(405, 10, &moved, 2, Some(0.2)), at(405)), Go::Changed);
        }
    }

    #[test]
    fn a_slow_turn_adds_up_against_what_was_passed_on() {
        let (mut idle, t) = (Idle::default(), Instant::now());
        // A bone turning a fifth of a step each pose: never a step from the
        // last one seen, but it goes once it is one from the last passed on.
        let mut sent = None;
        for n in 0..200u64 {
            let mut turns = STILL;
            turns[5] = 10_000 + n * TURN_STEP / 5;
            let go = idle.pose(&pose(n as u32 * 45, n as u32, &turns, 0, None), t + Duration::from_millis(n * 45));
            if go != Go::Hold {
                sent = Some(turns[5]);
            }
            assert!(turns[5] - sent.unwrap() <= TURN_STEP);
        }
    }

    #[test]
    fn turned_off_everything_goes() {
        let (mut idle, t) = (Idle::new(false), Instant::now());
        for n in 0..20u32 {
            let at = t + Duration::from_millis(u64::from(n) * 45);
            assert_eq!(idle.pose(&pose(n * 45, n, &STILL, 0, None), at), Go::Changed);
            assert_eq!(idle.state(&state(n * 45), at), Go::Changed);
        }
        let mut idle = Idle::new(true);
        assert_eq!(idle.state(&state(0), t), Go::Changed);
        assert_eq!(idle.state(&state(45), t + Duration::from_millis(45)), Go::Hold);
    }

    #[test]
    fn a_layout_not_read_for_certain_always_goes() {
        let (mut idle, t) = (Idle::default(), Instant::now());
        // Fewer than 40 bones in play, and no SXR2 at all.
        let mut few = pose(0, 1, &STILL, 0, None);
        few[27..37].fill(0);
        let other = encode_pose(0, 1, b"SXR1 something else");
        for n in 0..10 {
            assert_eq!(idle.pose(&few, t + Duration::from_millis(n)), Go::Changed);
            assert_eq!(idle.pose(&other, t + Duration::from_millis(n)), Go::Changed);
        }
    }

    fn state(ms: u32) -> PlayerState {
        PlayerState { seq: ms, time: ms, pos: [10., 20., 30.], heading: 90., health: 200, model: 7, ..Default::default() }
    }

    #[test]
    fn a_still_state_goes_four_or_five_times_a_second_and_a_change_at_once() {
        let (mut idle, t) = (Idle::default(), Instant::now());
        let mut gone = Vec::new();
        for ms in (0..2000).step_by(50) {
            if idle.state(&state(ms), t + Duration::from_millis(ms.into())) != Go::Hold {
                gone.push(ms);
            }
        }
        assert_eq!(gone, (0..2000).step_by(250).collect::<Vec<_>>());
        // Drawing a weapon: at once, and the next pose too.
        assert_eq!(idle.pose(&pose(2000, 1, &STILL, 0, None), t + Duration::from_millis(2000)), Go::Changed);
        assert_eq!(idle.pose(&pose(2045, 2, &STILL, 0, None), t + Duration::from_millis(2045)), Go::Hold);
        let armed = PlayerState { weapon: 5, ..state(2050) };
        assert_eq!(idle.state(&armed, t + Duration::from_millis(2050)), Go::Changed);
        assert_eq!(idle.pose(&pose(2090, 3, &STILL, 0, None), t + Duration::from_millis(2090)), Go::Changed);
        // Each of these alone is a change.
        let changes = [
            PlayerState { speed: 0.5, ..armed },
            PlayerState { velocity: [0., 0.2, 0.], ..armed },
            PlayerState { heading: 91., ..armed },
            PlayerState { aim: [1., 0., 0.], ..armed },
            PlayerState { armour: Some(50.), ..armed },
            PlayerState { model: 8, ..armed },
            PlayerState { flags: crate::proto::flags::AIMING, ..armed },
        ];
        for (n, s) in changes.into_iter().enumerate() {
            let mut idle = Idle::default();
            assert_eq!(idle.state(&armed, t), Go::Changed);
            assert_eq!(idle.state(&PlayerState { time: 2060, ..armed }, t + Duration::from_millis(10)), Go::Hold);
            assert_eq!(idle.state(&PlayerState { time: 2070, ..s }, t + Duration::from_millis(20)), Go::Changed, "{n}");
        }
        // Creeping a centimetre at a time goes every other: against what was
        // passed on, not what was seen.
        let mut idle = Idle::default();
        assert_eq!(idle.state(&PlayerState { time: 3000, ..armed }, t), Go::Changed);
        let mut gone = 0;
        for n in 1..=20u32 {
            let s = PlayerState { time: 3000 + n, pos: [10. + 0.011 * n as f32, 20., 30.], ..armed };
            gone += usize::from(idle.state(&s, t + Duration::from_millis(u64::from(n))) == Go::Changed);
        }
        assert_eq!(gone, 10);
    }
}
