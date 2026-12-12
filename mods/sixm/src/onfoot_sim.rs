//! Remote players on foot, end to end, without the game: a sender walks,
//! sprints, turns and is thrown into a ragdoll; its states go out on the real
//! send cadence ([`crate::net::SEND_EVERY`] through [`SenderThrottle`]), arrive
//! late by an RTT and jitter, are taken in as the client takes them (in
//! order, the last [`larp_net::HISTORY`]) and are played back by
//! [`sample_at`] with [`motion_lead`] / [`steady_lead`]. The copy is steered
//! by the real planner ([`Walker::plan`]), snap limit ([`foot_snap_m`]), stuck
//! check ([`LocoPlan::stuck`]), snap velocity ([`snap_velocity`]) and ragdoll
//! follow ([`ragdoll_follow_velocity`]), in the order `steer_on_foot` runs
//! them. Only the game's own locomotion and physics are stand-ins ([`Body`]):
//! a ped that turns and speeds up at bounded rates toward its go-to, and a
//! ragdoll that slides to a stop unless its velocity is set.
//!
//! `err` is what the flight recorder's `err=` is: the copy against the state
//! it is steered to. `behind` is the copy against where the sender really is
//! at that moment (network and playback delay included).

use super::*;
use crate::takeoff::{SenderThrottle, ragdoll_follow_velocity};
use crate::walk::{
    LocoInput, LocoPlan, LocoSettings, PedOrderBudget, PedOrderTier, SLIDE_M, Walker, dist_xy,
    snap_velocity,
};

const FPS: f64 = 60.0;
const SPRINT: f32 = 7.0;

/// What a sender does at time `t` (s): flat velocity and flags.
type Script = fn(f64) -> ([f32; 2], u16);

/// Stand 0.5 s, speed up to a sprint along +y, sprint, a 90° turn to +x at
/// full sprint, sprint, slow down, stand.
fn sprint_and_turn(t: f64) -> ([f32; 2], u16) {
    let speed = match t {
        t if t < 0.5 => 0.0,
        t if t < 1.5 => SPRINT * (t - 0.5) as f32,
        t if t < 7.0 => SPRINT,
        t if t < 8.0 => SPRINT * (8.0 - t) as f32,
        _ => 0.0,
    };
    // Along +y, turning to +x between 3.5 s and 5 s.
    let turned = ((t - 3.5) / 1.5).clamp(0.0, 1.0) as f32 * std::f32::consts::FRAC_PI_2;
    let along = std::f32::consts::FRAC_PI_2 - turned;
    ([speed * along.cos(), speed * along.sin()], gait(speed))
}

/// Run along +x at 6 m/s, then from 1 s thrown at 10 m/s, sliding to a stop
/// over 2 s, lying a moment, and up again (the 2026-12-12 knockdown: the
/// owner's ragdoll went 8.5 m in 1.5 s at up to 10.8 m/s).
fn thrown(t: f64) -> ([f32; 2], u16) {
    match t {
        t if t < 1.0 => ([6.0, 0.0], gait(6.0)),
        t if t < 3.0 => ([(10.0 - 5.0 * (t - 1.0)) as f32, 0.0], flags::RAGDOLL),
        t if t < 3.6 => ([0.0, 0.0], flags::RAGDOLL),
        _ => ([0.0, 0.0], 0),
    }
}

fn gait(speed: f32) -> u16 {
    match speed {
        s if s < 0.3 => 0,
        s if s < 2.0 => flags::WALKING,
        s if s < 5.0 => flags::RUNNING,
        _ => flags::SPRINTING,
    }
}

/// The sender's true path at 1 ms steps: (pos, vel, flags).
fn path(script: Script, secs: f64) -> Vec<([f32; 3], [f32; 3], u16)> {
    let mut pos = [100.0f32, -200.0, 30.0];
    let mut out = Vec::new();
    for k in 0..=(secs * 1000.0) as usize {
        let (v, f) = script(k as f64 / 1000.0);
        out.push((pos, [v[0], v[1], 0.0], f));
        pos[0] += v[0] * 0.001;
        pos[1] += v[1] * 0.001;
    }
    out
}

/// A small fixed-seed generator: the same jitter every run.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Which of this branch's rules run: `NEW` all, `OLD` as on build 184
/// (6 m + speed, no stuck check, no snap velocity, a ragdoll left alone).
#[derive(Clone, Copy)]
struct Rules {
    player_snap: bool,
    stuck: bool,
    snap_velocity: bool,
    follow: bool,
}
const NEW: Rules = Rules { player_snap: true, stuck: true, snap_velocity: true, follow: true };
const OLD: Rules = Rules { player_snap: false, stuck: false, snap_velocity: false, follow: false };

/// The game's part, a stand-in: a ped that goes to its go-to at the pace it is
/// given, turning and speeding up at bounded rates; ragdolled, a body that
/// slides to a stop unless its velocity is set.
struct Body {
    pos: [f32; 3],
    vel: [f32; 2],
    go: Option<[f32; 3]>,
    pace: f32,
    ended: bool,
    ragdoll: bool,
    /// Its go-to "runs" but it does not move (as seen after a knockdown).
    frozen: bool,
}

impl Body {
    const ACCEL: f32 = 6.0;
    const BRAKE: f32 = 9.0;
    const TURN: f32 = 5.0;
    const FRICTION: f32 = 8.0;

    fn step(&mut self, dt: f32) {
        if self.ragdoll {
            let v = self.vel[0].hypot(self.vel[1]);
            let k = if v > 1e-3 { (v - Self::FRICTION * dt).max(0.0) / v } else { 0.0 };
            self.vel = [self.vel[0] * k, self.vel[1] * k];
        } else if self.frozen {
            self.vel = [0.0; 2];
        } else {
            let want = match self.go {
                Some(to) if dist_xy(to, self.pos) <= SLIDE_M => {
                    self.go = None;
                    self.ended = true;
                    [0.0; 2]
                }
                Some(to) => {
                    let (dx, dy) = (to[0] - self.pos[0], to[1] - self.pos[1]);
                    let d = dx.hypot(dy);
                    // A go-to slows into its end.
                    let pace = self.pace.min(d * 3.0);
                    [dx / d * pace, dy / d * pace]
                }
                None => [0.0; 2],
            };
            let (v, w) = (self.vel[0].hypot(self.vel[1]), want[0].hypot(want[1]));
            let mut heading = if v > 0.2 { self.vel[1].atan2(self.vel[0]) } else { want[1].atan2(want[0]) };
            if w > 1e-3 {
                let to = want[1].atan2(want[0]);
                let off = (to - heading + 3.0 * std::f32::consts::PI) % std::f32::consts::TAU - std::f32::consts::PI;
                heading += off.clamp(-Self::TURN * dt, Self::TURN * dt);
            }
            let speed = if w > v { (v + Self::ACCEL * dt).min(w) } else { (v - Self::BRAKE * dt).max(w) };
            self.vel = [speed * heading.cos(), speed * heading.sin()];
        }
        self.pos[0] += self.vel[0] * dt;
        self.pos[1] += self.vel[1] * dt;
    }

    /// The engine's side of `walk::steer`: the go-to, its pace (MoveBlendRatio
    /// to speed, with the move-rate boost) and the light position trim.
    fn take(&mut self, plan: &LocoPlan) {
        if let Some(go) = plan.go {
            self.go = Some(go.target);
            self.ended = false;
        }
        if plan.go.is_none() && plan.speed == Some(0.0) {
            self.go = None;
        }
        if let Some(v) = plan.speed {
            self.pace = v.min(SPRINT + 0.3) * plan.move_rate.unwrap_or(1.0);
        }
        if let Some(c) = plan.converge {
            self.pos = c.pos;
        }
    }
}

#[derive(Default)]
struct Run {
    /// err (m) at every frame whose played-back state was sprinting or running fast.
    fast: Vec<f32>,
    /// err (m) at every frame whose played-back state was ragdolled.
    ragdoll: Vec<f32>,
    /// The copy against the sender's true place, while fast.
    behind: Vec<f32>,
    snaps: u32,
    max_err: f32,
}

fn pct(v: &[f32], q: f64) -> f32 {
    let mut v = v.to_vec();
    v.sort_by(f32::total_cmp);
    v.get(((v.len() as f64 - 1.0) * q).round() as usize).copied().unwrap_or(0.0)
}

/// Runs `script` for `secs` with `rtt_ms`, one-way jitter up to `jitter_ms`
/// (and a spike of 60 ms more on one state in 20), with the copy `frozen`
/// over that window of sender time.
fn run(script: Script, secs: f64, rtt_ms: f64, jitter_ms: f64, rules: Rules, frozen: Option<(f64, f64)>) -> Run {
    let truth = path(script, secs + 1.0);
    let at = |t: f64| truth[((t.max(0.0) * 1000.0) as usize).min(truth.len() - 1)];
    let base = Instant::now();
    let instant = |t: f64| base + Duration::from_secs_f64(t);
    let clock0: u32 = 4_000_000; // the sender's clock is not ours
    let rtt = Duration::from_secs_f64(rtt_ms / 1000.0);
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);

    // The sender: one state per due tick of its own 60 fps.
    let mut gate = SenderThrottle::new(crate::net::SEND_EVERY);
    let mut sent: Vec<(f64, PlayerState)> = Vec::new();
    let mut seq = 0u32;
    for k in 0..(secs * FPS) as usize {
        let t = k as f64 / FPS;
        if !gate.interval_due(instant(t)) {
            continue;
        }
        let (pos, velocity, f) = at(t);
        seq += 1;
        let speed = velocity[0].hypot(velocity[1]);
        let heading = if speed > 0.1 { (velocity[1].atan2(velocity[0]).to_degrees() - 90.0).rem_euclid(360.0) } else { 0.0 };
        let state = PlayerState { seq, time: clock0 + (t * 1000.0) as u32, pos, velocity, speed, heading, flags: f, health: 200, ..Default::default() };
        gate.mark_sent(instant(t), state, false);
        let spike = if rng.next() < 0.05 { 60.0 } else { 0.0 };
        let late = rtt_ms / 2.0 + rng.next() * jitter_ms + spike;
        sent.push((t + late / 1000.0, state));
    }
    sent.sort_by(|a, b| a.0.total_cmp(&b.0));

    // The receiver at 60 fps.
    let settings = LocoSettings::DEFAULT;
    let mut walker = Walker::default();
    let mut budget = PedOrderBudget::default();
    let mut history: VecDeque<(PlayerState, Instant)> = VecDeque::new();
    let mut kept_lead = None;
    let mut next = 0;
    let mut body: Option<Body> = None;
    let mut stuck_flag = false;
    let mut out = Run::default();
    let dt = (1.0 / FPS) as f32;
    for frame in 0..((secs + 0.3) * FPS) as u64 {
        let t = frame as f64 / FPS;
        let now = instant(t);
        while next < sent.len() && sent[next].0 <= t {
            let state = sent[next].1;
            if history.back().is_none_or(|(last, _)| state.seq > last.seq) {
                history.push_back((state, now));
                while history.len() > larp_net::HISTORY {
                    history.pop_front();
                }
            }
            next += 1;
        }
        if history.is_empty() {
            continue;
        }
        let lead = steady_lead(&mut kept_lead, motion_lead(Some(rtt), false, &history), now);
        let Some(s) = sample_at(&history, now, lead, 0.0) else { continue };
        let b = body.get_or_insert_with(|| Body { pos: s.pos, vel: [0.0; 2], go: None, pace: 0.0, ended: false, ragdoll: false, frozen: false });
        b.frozen = frozen.is_some_and(|(from, to)| (from..to).contains(&t));

        // `steer_on_foot`, in its order.
        let error = dist_3d(b.pos, s.pos);
        let sunk = s.pos[2] - b.pos[2];
        let snap = if rules.player_snap { foot_snap_m(true, s.speed, sunk) } else { SNAP_ON_FOOT + s.speed };
        let unstick = std::mem::take(&mut stuck_flag) && rules.stuck;
        out.max_err = out.max_err.max(error);
        let down = s.flags & flags::RAGDOLL != 0;
        if down {
            out.ragdoll.push(error);
        } else if s.speed >= 5.0 {
            out.fast.push(error);
            out.behind.push(dist_3d(b.pos, at(t).0));
        }
        if down {
            // NM relax on the rising edge; the copy keeps what speed it had.
            b.ragdoll = true;
            b.go = None;
            if rules.follow
                && error <= snap * 2.0
                && let Some(v) = ragdoll_follow_velocity(b.pos, Some([b.vel[0], b.vel[1], 0.0]), s.pos, s.velocity)
            {
                b.vel = [v[0], v[1]];
            }
            if error <= snap * 2.0 {
                b.step(dt);
                continue;
            }
        } else if b.ragdoll {
            // The owner is up: so is the copy, its walk order started afresh.
            b.ragdoll = false;
            walker.reset_handback();
        }
        if error > snap || unstick {
            out.snaps += 1;
            b.pos = s.pos;
            b.vel = match (rules.snap_velocity, snap_velocity(s.velocity)) {
                (true, Some(v)) => [v[0], v[1]],
                _ => [0.0; 2],
            };
            b.go = None;
            walker.reset_handback();
            b.step(dt);
            continue;
        }
        let off_xy = dist_xy(s.pos, b.pos);
        let input = LocoInput {
            frame,
            dt_s: dt,
            pos: s.pos,
            vel: s.velocity,
            heading_deg: s.heading,
            here: b.pos,
            here_heading_deg: s.heading,
            task_ended: walker.needs_liveness_check(frame, off_xy) && b.ended,
            actual_speed_mps: Some(b.vel[0].hypot(b.vel[1])),
            ..Default::default()
        };
        let plan = walker.plan(&settings, &input, &mut budget, PedOrderTier::Friend);
        stuck_flag = plan.stuck;
        b.take(&plan);
        b.step(dt);
    }
    out
}

fn dist_3d(a: [f32; 3], b: [f32; 3]) -> f32 {
    crate::walk::dist_3d(a, b)
}

#[test]
fn a_sprinting_player_is_followed_within_a_metre_at_every_rtt() {
    for rtt in [30.0, 120.0, 250.0] {
        let new = run(sprint_and_turn, 9.0, rtt, 40.0, NEW, None);
        let (p50, p95) = (pct(&new.fast, 0.5), pct(&new.fast, 0.95));
        eprintln!(
            "sprint rtt={rtt} err p50={p50:.2} p95={p95:.2} max={:.2} snaps={} behind p50={:.2} p95={:.2}",
            new.max_err, new.snaps, pct(&new.behind, 0.5), pct(&new.behind, 0.95)
        );
        assert!(new.fast.len() > 300, "the run sprints: {}", new.fast.len());
        assert!(p50 <= 1.0 && p95 <= 2.0, "rtt {rtt}: err p50 {p50:.2} p95 {p95:.2}");
        assert!(new.snaps <= 1, "rtt {rtt}: {} snaps", new.snaps);
    }
}

#[test]
fn a_copy_that_stands_still_mid_sprint_is_put_back_within_half_a_second() {
    // The copy's go-to "runs" but it does not move for 1.5 s mid-sprint
    // (2026-12-12: 5 s still, err to 12.4 m before the 6 m + speed snap).
    let window = Some((2.0, 3.5));
    let new = run(sprint_and_turn, 9.0, 120.0, 40.0, NEW, window);
    let old = run(sprint_and_turn, 9.0, 120.0, 40.0, OLD, window);
    eprintln!(
        "frozen: new max={:.2} p95={:.2} snaps={}; old max={:.2} p95={:.2} snaps={}",
        new.max_err, pct(&new.fast, 0.95), new.snaps, old.max_err, pct(&old.fast, 0.95), old.snaps
    );
    assert!(old.max_err > 9.0, "the old rules let it fall {:.1} m behind", old.max_err);
    assert!(new.max_err < 5.0, "put back sooner: {:.1} m", new.max_err);
    assert!(new.snaps >= 2, "stuck snaps: {}", new.snaps);
}

#[test]
fn a_ragdolled_copy_follows_its_owners_fall() {
    for rtt in [30.0, 250.0] {
        let new = run(thrown, 5.0, rtt, 40.0, NEW, None);
        let old = run(thrown, 5.0, rtt, 40.0, OLD, None);
        let (p50, p95) = (pct(&new.ragdoll, 0.5), pct(&new.ragdoll, 0.95));
        eprintln!(
            "ragdoll rtt={rtt}: new p50={p50:.2} p95={p95:.2} max={:.2} snaps={}; old p50={:.2} p95={:.2}",
            new.max_err, new.snaps, pct(&old.ragdoll, 0.5), pct(&old.ragdoll, 0.95)
        );
        assert!(new.ragdoll.len() > 100, "the run is thrown: {}", new.ragdoll.len());
        assert!(pct(&old.ragdoll, 0.95) > 5.0, "left where it fell, as before");
        assert!(p50 <= 1.0 && p95 <= 1.5, "rtt {rtt}: ragdoll err p50 {p50:.2} p95 {p95:.2}");
        assert_eq!(new.snaps, 0, "followed, not put in place");
    }
}

#[test]
fn a_snapped_runner_keeps_its_pace() {
    // Put in place mid-sprint, the copy keeps its owner's velocity: it does
    // not start from a stand and fall behind again.
    let v = snap_velocity([6.0, -2.0, -3.0]).expect("moving");
    assert_eq!(v, [6.0, -2.0, 0.0]);
    assert_eq!(snap_velocity([0.1, 0.0, 0.0]), None);
    assert_eq!(snap_velocity([f32::NAN, 0.0, 0.0]), None);
}

#[test]
fn player_snap_limit_is_gottwoapples_on_its_own_level_only() {
    assert_eq!(foot_snap_m(true, 0.0, 0.0), 4.5);
    assert_eq!(foot_snap_m(true, 7.0, 0.3), 4.5);
    assert!((foot_snap_m(true, 20.0, 0.0) - 6.0).abs() < 1e-5);
    // A floor away, or an NPC's copy: 6 m plus the speed, as before.
    assert_eq!(foot_snap_m(true, 7.0, 1.2), SNAP_ON_FOOT + 7.0);
    assert_eq!(foot_snap_m(true, 7.0, -1.2), SNAP_ON_FOOT + 7.0);
    assert_eq!(foot_snap_m(false, 7.0, 0.0), SNAP_ON_FOOT + 7.0);
}
