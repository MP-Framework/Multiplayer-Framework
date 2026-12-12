//! A copy's controls from packet to wheel: the driver's inputs sent at 30 Hz
//! over a link with jitter (and a relay that bunches packets in pairs, as the
//! play test's ~59 ms arrival gaps show), played back by the real
//! `puppets::sample`, eased by [`track`] and handed to the real
//! [`dispatch_controls_with`], one 60 fps frame at a time.

use super::*;
use std::collections::VecDeque;

const VEH: Guid = Guid { low: 0xC0FFEE, high: 1 };
const FRAME: f32 = 1.0 / 60.0;
const SEND: f32 = 1.0 / 30.0;

fn inputs(steer: f32, throttle: f32, brake: f32) -> DriverInputs {
    DriverInputs { steer, throttle, brake, handbrake: false, burnout: false }
}

fn car_state(time_ms: u32, d: DriverInputs, speed: f32) -> PlayerState {
    PlayerState {
        time: time_ms,
        vehicle: 0x1234,
        model: 0x99,
        flags: flags::IN_VEHICLE | flags::DRIVER | flags::ENGINE,
        seat: -1,
        speed,
        velocity: [0.0, speed, 0.0],
        driver_inputs: Some(DriverInputs::from_bytes(d.to_bytes())),
        ..PlayerState::default()
    }
}

/// How the driver's packets reach us.
#[derive(Clone, Copy)]
struct Link {
    one_way_ms: f32,
    jitter_ms: f32,
    /// Every other packet held back and delivered with the next one.
    bunched: bool,
}

/// What one frame showed: the time (s since start), the steering written to
/// the copy's control component, and the newest steering received.
struct Shown {
    t: f32,
    written: f32,
    newest: f32,
    calls: u32,
}

/// Plays `secs` of a driver whose steering is `steer(t)` (sender time, s) at
/// `speed` over `link`, with the playback lead `lead`.
fn drive(steer: impl Fn(f32) -> f32, speed: f32, link: Link, lead: Duration, secs: f32) -> Vec<Shown> {
    let start = Instant::now();
    let at = |t: f32| start + Duration::from_secs_f32(t.max(0.0));
    // Arrivals, in order.
    let mut seed = 0x2545_F491u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed as f32 / u32::MAX as f32) * 2.0 - 1.0
    };
    let mut packets: Vec<(f32, PlayerState)> = (0..)
        .map(|i| i as f32 * SEND)
        .take_while(|&t| t < secs)
        .enumerate()
        .map(|(i, t)| {
            let sent_late = if link.bunched && i % 2 == 0 { SEND } else { 0.0 };
            let arrive = t + sent_late + (link.one_way_ms + link.jitter_ms * noise()) / 1000.0;
            (arrive, car_state((t * 1000.0).round() as u32, inputs(steer(t), 0.3, 0.0), speed))
        })
        .collect();
    packets.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut history: VecDeque<(PlayerState, Instant)> = VecDeque::new();
    let mut tracks = HashMap::new();
    let mut out = Vec::new();
    let mut next = 0;
    let mut t = 0.0;
    while t < secs {
        while next < packets.len() && packets[next].0 <= t {
            let (arrive, s) = packets[next];
            next += 1;
            // Older than what we have: dropped, as the client does.
            if history.back().is_some_and(|(b, _)| b.time >= s.time) {
                continue;
            }
            history.push_back((s, at(arrive)));
            if history.len() > 30 {
                history.pop_front();
            }
        }
        if let Some(s) = crate::puppets::sample(&history, at(t), lead) {
            let newest = history.back().and_then(|(n, _)| n.driver_inputs).map_or(0.0, |d| d.steer);
            let mut shown = s;
            shown.driver_inputs = track(&mut tracks, VEH, Frame::Forced, s.driver_inputs, s.speed, at(t));
            let (mut written, mut calls) = (f32::NAN, 0);
            let angle = dispatch_controls_with(
                true,
                true,
                true,
                &shown,
                0.0,
                |d| {
                    written = d.steer;
                    calls += 1;
                    true
                },
                |_| panic!("a fresh copy with inputs is never let go"),
                |req| assert_eq!(req, None),
            );
            assert_eq!(angle, None, "the control component drives it");
            out.push(Shown { t, written, newest, calls });
        }
        t += FRAME;
    }
    out
}

/// The delay (ms) at which the written steering best matches the driver's,
/// and the mean error there, over the run after its first second.
fn lag(shown: &[Shown], steer: impl Fn(f32) -> f32) -> (f32, f32) {
    (0..=60)
        .map(|i| i as f32 * 5.0)
        .map(|ms| {
            let steady: Vec<&Shown> = shown.iter().filter(|s| s.t >= 1.0).collect();
            let err = steady.iter().map(|s| (s.written - steer(s.t - ms / 1000.0)).abs()).sum::<f32>() / steady.len() as f32;
            (ms, err)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .expect("delays")
}

fn jump_max(values: impl Iterator<Item = f32>) -> f32 {
    let v: Vec<f32> = values.collect();
    v.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// A slalom: full lock each way about once a second.
fn slalom(t: f32) -> f32 {
    (std::f32::consts::TAU * 0.9 * t).sin()
}

#[test]
fn steering_follows_its_driver_one_packet_behind_without_steps() {
    // The driver's own steering changes at most this much in one frame.
    let own = std::f32::consts::TAU * 0.9 * FRAME;
    for link in [
        Link { one_way_ms: 40.0, jitter_ms: 12.0, bunched: false },
        Link { one_way_ms: 100.0, jitter_ms: 20.0, bunched: true },
    ] {
        for lead in [Duration::ZERO, Duration::from_millis(100)] {
            let shown = drive(slalom, 12.0, link, lead, 6.0);
            assert!(shown.iter().all(|s| s.calls == 1), "written every frame");
            let (ms, err) = lag(&shown, slalom);
            // Behind the driver by the link and about one packet's spacing, at
            // any playback lead (the body's delay is not the wheels').
            let packet_ms = if link.bunched { 2.0 * SEND } else { SEND } * 1000.0;
            assert!(ms <= link.one_way_ms + link.jitter_ms + packet_ms + 10.0, "lag {ms} ms over {link_ms} ms", link_ms = link.one_way_ms);
            assert!(err < 0.05, "mean error {err} at {ms} ms");
            // Once the packets' spacing is learned (the first second): applied as
            // they came, the wheels jumped a packet's change in one frame...
            let steady = || shown.iter().filter(|s| s.t >= 1.0);
            let raw = jump_max(steady().map(|s| s.newest));
            // ...eased, they turn about as fast as the driver turned them.
            let eased = jump_max(steady().map(|s| s.written));
            assert!(eased <= 2.0 * own, "eased step {eased} against the driver's {own}");
            assert!(eased < raw * 0.6, "eased step {eased} against the raw {raw}");
        }
    }
}

#[test]
fn inputs_are_newest_whatever_the_bodys_playback_delay() {
    let link = Link { one_way_ms: 40.0, jitter_ms: 8.0, bunched: false };
    let (behind, _) = lag(&drive(slalom, 10.0, link, Duration::ZERO, 5.0), slalom);
    let (ahead, _) = lag(&drive(slalom, 10.0, link, Duration::from_millis(120), 5.0), slalom);
    // The body is played DELAY (100 ms) behind at lead 0: the wheels are not.
    assert!((behind - ahead).abs() <= 15.0, "{behind} ms against {ahead} ms");
    assert!(behind < DELAY_MS, "{behind} ms is the body's delay");
}

const DELAY_MS: f32 = 100.0;

#[test]
fn a_stopped_driver_turning_the_wheel_is_shown_every_frame() {
    // Standing still, engine on, turning the wheel from lock to lock.
    let turn = |t: f32| (t * 2.0).clamp(0.0, 2.0) - 1.0;
    let link = Link { one_way_ms: 60.0, jitter_ms: 15.0, bunched: true };
    let shown = drive(turn, 0.0, link, Duration::from_millis(60), 2.0);
    assert!(shown.iter().all(|s| s.calls == 1), "written every frame while stopped");
    let last = shown.last().expect("frames");
    assert!((last.written - 1.0).abs() < 0.02, "the wheels reach the lock: {}", last.written);
    let mid = shown.iter().find(|s| s.t >= 0.6).expect("mid-turn");
    assert!(mid.written > -0.9 && mid.written < 0.6, "and turn on the way: {}", mid.written);
}

#[test]
fn ease_learns_the_packet_spacing_and_restarts_from_where_it_is() {
    let t0 = Instant::now();
    let ms = |n: u64| t0 + Duration::from_millis(n);
    let mut e = Ease::new(inputs(0.0, 0.0, 0.0), t0);
    // New values every 60 ms: the span follows the spacing.
    for i in 1..=12u64 {
        e.step(inputs(if i % 2 == 0 { 0.5 } else { -0.5 }, 0.0, 0.0), ms(i * 60));
    }
    assert!((e.span_ms() - 60.0).abs() < 6.0, "span {}", e.span_ms());
    // Half way through an ease a new value starts from where it is, not from the old target.
    e = Ease::new(inputs(0.0, 0.0, 0.0), t0);
    e.gap = 0.06;
    e.start = ms(940);
    let half = e.step(inputs(1.0, 0.0, 0.0), ms(1000));
    assert_eq!(half.steer, 0.0);
    let mid = e.step(inputs(1.0, 0.0, 0.0), ms(1030));
    assert!((mid.steer - 0.5).abs() < 0.02, "{}", mid.steer);
    let turned = e.step(inputs(-1.0, 0.0, 0.0), ms(1030));
    assert!((turned.steer - mid.steer).abs() < 1e-6, "no jump when a new value comes");
    // After the wheel was held still a while, a new movement starts at the
    // packets' pace, not stretched over the pause.
    e.step(inputs(1.0, 0.0, 0.0), ms(5000));
    assert!((e.span_ms() - e.gap * 1000.0).abs() < 1e-3 && e.span_ms() <= SPAN_MOST * 1000.0, "span {}", e.span_ms());
    // Switches are taken at once.
    let hb = e.step(DriverInputs { handbrake: true, ..inputs(1.0, 0.0, 0.0) }, ms(5001));
    assert!(hb.handbrake);
}

#[test]
fn a_burnout_is_written_on_a_still_copy_and_inferred_for_older_senders() {
    let now = Instant::now();
    let mut tracks = HashMap::new();
    let write = |tracks: &mut HashMap<Guid, Track>, d: DriverInputs, speed: f32, frame: Frame| {
        let s = PlayerState { driver_inputs: Some(d), ..car_state(0, d, speed) };
        let mut shown = s;
        shown.driver_inputs = track(tracks, VEH, frame, s.driver_inputs, s.speed, now);
        let mut got = None;
        let out = dispatch_controls_with(true, true, true, &shown, 0.0, |d| { got = Some(d); true }, |_| panic!("not let go"), |_| {});
        assert_eq!(out, None);
        got.expect("written")
    };
    // Throttle and brake held hard on the spot (no bit from an older sender): a burnout,
    // written with its throttle and brake; the copy is not parked or released.
    let pedals = inputs(0.0, 1.0, 1.0);
    let w = write(&mut tracks, pedals, 0.0, Frame::Forced);
    assert!(w.burnout && w.throttle > 0.99 && w.brake > 0.99);
    // The same pedals at speed are braking, not a burnout...
    tracks.clear();
    assert!(!write(&mut tracks, pedals, 15.0, Frame::Forced).burnout);
    // ...unless the driver's car said it was doing one (a rolling burnout).
    tracks.clear();
    assert!(write(&mut tracks, DriverInputs { burnout: true, ..inputs(0.2, 1.0, 0.0) }, 6.0, Frame::Forced).burnout);
    // Throttle alone is driving off.
    tracks.clear();
    assert!(!write(&mut tracks, inputs(0.0, 1.0, 0.0), 0.0, Frame::Forced).burnout);
    // Held for someone in the way: the wheels still steer, but no throttle and no burnout.
    tracks.clear();
    let held = write(&mut tracks, DriverInputs { burnout: true, ..inputs(-0.7, 1.0, 1.0) }, 0.0, Frame::Held);
    assert!(!held.burnout && held.throttle == 0.0 && (held.steer + 0.7).abs() < 0.01 && held.brake > 0.99);
}

#[test]
fn a_copy_let_go_forgets_its_ease_and_the_flight_log_says_what_the_wheels_did() {
    let t0 = Instant::now();
    let mut tracks = HashMap::new();
    let d = inputs(0.4, 0.0, 0.0);
    assert!(track(&mut tracks, VEH, Frame::Forced, Some(d), 0.0, t0).is_some());
    assert!(tracks[&VEH].ease.is_some());
    assert_eq!(track(&mut tracks, VEH, Frame::LetGo, Some(d), 0.0, t0), None);
    assert!(tracks[&VEH].ease.is_none(), "let go, it starts afresh");
    // Back: the first frame shows the newest at once (nothing to ease from).
    let back = track(&mut tracks, VEH, Frame::Forced, Some(inputs(-0.9, 0.0, 0.0)), 0.0, t0).expect("forced");
    assert!((back.steer + 0.9).abs() < 0.01);
    let t = tracks.get_mut(&VEH).expect("tracked");
    assert_eq!(report(VEH, t, t0 + Duration::from_secs(1)), None, "not due yet");
    let line = report(VEH, t, t0 + REPORT_EVERY).expect("due");
    assert!(line.starts_with("ev=car_inputs "), "{line}");
    for field in ["forced=2", "let_go=1", "stopped_forced=2", "span_ms=", "steer_jump_max=", "steer_behind_max="] {
        assert!(line.contains(field), "{field} in {line}");
    }
}

