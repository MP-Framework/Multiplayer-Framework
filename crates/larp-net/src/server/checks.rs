//! Admission checks use monotonic receipt times, never a client's clock.
use super::*;
use std::collections::VecDeque;

// These are server-to-player events, never an inbound client assertion.
// Grounded waypoints resolve their final height only on the client.
#[derive(Clone, Copy)]
pub(super) struct Goal {
    pos: [f32; 3],
    ground: bool,
}

pub(super) fn script_goal(name: &str, args: &[serde_json::Value]) -> Option<Goal> {
    let (x, y, z) = match (name, args) {
        ("sixm_bridge:teleport", [x, y, z]) | ("waypoint:ok", [_, _, x, y, z]) => (x, y, z),
        ("save:restore" | "meetup:go", [at]) => (at.get("x")?, at.get("y")?, at.get("z")?),
        ("race:track", [_, _, _, at, ..]) => (at.get(0)?, at.get(1)?, at.get(2)?),
        _ => return None,
    };
    let pos = [x.as_f64()? as f32, y.as_f64()? as f32, z.as_f64()? as f32];
    pos.iter()
        .all(|x| x.is_finite() && x.abs() < 100_000.)
        .then_some(Goal {
            pos,
            ground: name == "waypoint:ok",
        })
}

#[derive(Default)]
pub(super) struct Track {
    samples: VecDeque<(Instant, [f32; 3])>,
    last_round: Option<Instant>,
    pub(super) refused: u64,
    pub(super) shots_refused: u64,
    jump: Option<(u32, Instant, Option<Goal>)>,
}

impl Track {
    pub(super) fn reset_position(&mut self) {
        self.samples.clear();
        self.jump = None;
    }
    pub(super) fn sample(&mut self, now: Instant, pos: [f32; 3]) {
        if self
            .samples
            .back()
            .is_some_and(|(_, old)| dist(*old, pos) > 35.)
        {
            self.samples.clear();
        }
        while self
            .samples
            .front()
            .is_some_and(|(t, _)| now.saturating_duration_since(*t) > Duration::from_secs(1))
            || self.samples.len() >= 256
        {
            self.samples.pop_front();
        }
        self.samples.push_back((now, pos));
    }
    fn rewind(&self, now: Instant, rtt: Duration) -> Option<[f32; 3]> {
        // Match puppets::DELAY. Never extrapolate or bridge a missing interval.
        let lag = (rtt / 2 + Duration::from_millis(100)).min(Duration::from_millis(250));
        let target = now.checked_sub(lag)?;
        let mut next = None;
        for &(t, pos) in self.samples.iter().rev() {
            if t <= target {
                if t == target {
                    return Some(pos);
                }
                let (end, b): (Instant, [f32; 3]) = next?;
                if end - t > Duration::from_millis(250) {
                    return None;
                }
                let f = (target - t).as_secs_f32() / (end - t).as_secs_f32();
                return Some(std::array::from_fn(|i| pos[i] + (b[i] - pos[i]) * f));
            }
            next = Some((t, pos));
        }
        None
    }
    pub(super) fn fire(&mut self, now: Instant) -> bool {
        if self
            .last_round
            .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(80))
        {
            self.shots_refused = self.shots_refused.saturating_add(1);
            return false;
        }
        self.last_round = Some(now);
        true
    }
    fn permits(&self, oid: u32, now: Instant, dest: [f32; 3]) -> bool {
        self.jump.is_some_and(|(id, deadline, goal)| {
            id == oid
                && now <= deadline
                && goal.is_none_or(|g| {
                    let mut p = g.pos;
                    if g.ground {
                        p[2] = dest[2];
                    }
                    dist(p, dest) <= 35.
                })
        })
    }
}

pub(super) fn announce(p: &mut Peer, goal: Option<Goal>) {
    p.track.reset_position();
    if let Some((oid, _)) = p
        .driver_hold
        .filter(|(_, t)| t.elapsed() < Duration::from_secs(2))
    {
        let ttl = if goal.is_some() { 15 } else { 2 };
        p.track.jump = Some((oid, Instant::now() + Duration::from_secs(ttl), goal));
    }
}

pub(super) fn shot_position(
    h: &Hub,
    shooter: u32,
    target: EntityRef,
    now: Instant,
) -> Option<[f32; 3]> {
    let EntityRef::Player(id) = target else {
        return None;
    };
    let rtt = h.peers.get(&shooter)?.conn.stats().path.rtt;
    h.peers.get(&id)?.track.rewind(now, rtt)
}

fn refusal(model_changed: bool, step: f32, age: Duration, announced: bool) -> Option<&'static str> {
    if model_changed {
        Some("model")
    } else if !announced && step > 35. + 450. * age.as_secs_f32() {
        Some("step")
    } else {
        None
    }
}

// Run only after the owner, connection and finite-position gates. A refusal
// must not advance the relay, publish a street car, or consume its sequence.
pub(super) fn check(
    h: &mut Hub,
    id: u32,
    oid: u32,
    state: &PlayerState,
    now: Instant,
) -> (bool, Option<String>) {
    let o = &h.objects[&oid];
    // For a ped, vehicle is its seat parent model, not its own identity.
    let changed = o.kind == ObjectKind::Vehicle && state.vehicle != o.model;
    // Local player-target /tp preserves the driver's car but does not
    // announce its destination to the server. Keep distance checks opt-in
    // until that path has a trusted grant. Never exempt a model swap.
    if !h.move_check && !changed {
        return (true, None);
    }
    let relay = h.object_relays.get(&oid);
    let handoff = relay.map_or(0, |r| r.epoch) != o.owner_epoch;
    let start = relay
        .and_then(|r| r.updated)
        .or_else(|| h.spawn_times.get(&oid).copied())
        .unwrap_or(now);
    let age = now.saturating_duration_since(start);
    let approved = h.peers[&id].track.permits(oid, now, state.pos);
    let Some(reason) = refusal(changed, dist(o.pos, state.pos), age, handoff || approved) else {
        return (true, None);
    };
    let track = &mut h.peers.get_mut(&id).unwrap().track;
    track.refused = track.refused.saturating_add(1);
    if h.refusal_log
        .get(&oid)
        .is_some_and(|t| now.saturating_duration_since(*t) < Duration::from_secs(10))
    {
        return (false, None);
    }
    h.refusal_log.insert(oid, now);
    (
        false,
        Some(format!(
            "ev=object_refused player={id} object={oid} reason={reason}"
        )),
    )
}

pub(super) fn accepted(p: &mut Peer, oid: u32, pos: [f32; 3]) {
    if p.track.permits(oid, Instant::now(), pos) {
        p.track.jump = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jump_teleport_and_identity() {
        let dt = Duration::from_millis(100);
        assert_eq!(refusal(false, 80., dt, false), None);
        assert_eq!(refusal(false, 1000., dt, false), Some("step"));
        assert_eq!(refusal(false, 1000., dt, true), None);
        assert_eq!(refusal(true, 1., dt, true), Some("model"));
    }
    #[test]
    fn destination_scoped_teleport() {
        let t = Instant::now();
        let goal = script_goal(
            "waypoint:ok",
            &[1.into(), 0.into(), 1000.into(), 30.into(), 0.into()],
        )
        .unwrap();
        let mut track = Track::default();
        track.jump = Some((1, t, Some(goal)));
        assert!(track.permits(1, t, [1000., 30., 80.]));
        assert!(!track.permits(2, t, [1000., 30., 80.]));
        assert!(!track.permits(1, t, [2000., 30., 80.]));
        assert!(!track.permits(1, t + Duration::from_millis(1), [1000., 30., 80.]));
    }
    #[test]
    fn rewind_crossing_and_history_cut() {
        let t = Instant::now();
        let mut track = Track::default();
        track.sample(t, [290., 0., 0.]);
        track.sample(t + Duration::from_millis(200), [310., 0., 0.]);
        let now = t + Duration::from_millis(200);
        let max = reach(ImpactKind::Bullet);
        assert!(dist([0.; 3], [310., 0., 0.]) > max);
        assert!(
            dist(
                [0.; 3],
                track.rewind(now, Duration::from_millis(100)).unwrap()
            ) <= max
        );
        track.reset_position();
        assert!(track.rewind(now, Duration::ZERO).is_none());
    }
    #[test]
    fn per_shooter_interval() {
        let mut a = Track::default();
        let t = Instant::now();
        assert!(a.fire(t));
        assert!(!a.fire(t + Duration::from_millis(79)));
        assert!(Track::default().fire(t));
        assert!(a.fire(t + Duration::from_millis(80)));
    }
}
