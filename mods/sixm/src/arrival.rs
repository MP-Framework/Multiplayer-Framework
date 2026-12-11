//! Queue priority only: forecasts neither move replicas nor grant spawn permits.
use larp_mod_api::Vector3;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const CLOSE: f32 = 55.0;
const HORIZON: f32 = 4.0;
const MAX_SPEED: f32 = 90.0;

fn xyz(v: Vector3) -> [f32; 3] { [v.x, v.y, v.z] }
fn delta(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 { a[0]*b[0] + a[1]*b[1] + a[2]*b[2] }
fn sane(v: [f32; 3]) -> bool { dot(v, v) <= MAX_SPEED * MAX_SPEED }

// Both queues already read local coordinates. Do not query the game per candidate.
struct Observer { anchor: Option<(Instant, [f32; 3])>, velocity: Option<[f32; 3]> }
impl Observer {
    const fn new() -> Self { Self { anchor: None, velocity: None } }
    fn sample(&mut self, here: Option<Vector3>, now: Instant) -> Option<[f32; 3]> {
        let Some(pos) = here.map(xyz).filter(|p| p.iter().all(|c| c.is_finite())) else {
            *self = Self::new();
            return None;
        };
        let mut next = None;
        if let Some((at, last)) = self.anchor {
            let elapsed = now.saturating_duration_since(at);
            let dp = delta(pos, last);
            if elapsed < Duration::from_millis(150) && dot(dp, dp) < 20.0*20.0 {
                return self.velocity;
            }
            if elapsed >= Duration::from_millis(150) && elapsed <= Duration::from_millis(750) {
                let v = dp.map(|x| x / elapsed.as_secs_f32());
                if sane(v) { next = Some(v); }
            }
        }
        self.anchor = Some((now, pos));
        self.velocity = next;
        next
    }
}

pub(crate) fn observer(here: Option<Vector3>, now: Instant) -> Option<[f32; 3]> {
    static LOCAL: Mutex<Observer> = Mutex::new(Observer::new());
    LOCAL.lock().unwrap_or_else(|e| e.into_inner()).sample(here, now)
}

pub(crate) fn score(here: Vector3, local: Option<[f32; 3]>, pos: [f32; 3],
    moving: [f32; 3], distance: f32) -> f32 {
    let Some(local) = local else { return distance; };
    if distance <= CLOSE || !distance.is_finite() || !sane(moving) { return distance; }
    let p = delta(pos, xyz(here));
    let v = delta(moving, local);
    let vv = dot(v, v);
    if vv < 1.0 { return distance; }
    let t = (-dot(p, v) / vv).clamp(0.0, HORIZON);
    if t <= 0.0 { return distance; }
    let end = [p[0]+t*v[0], p[1]+t*v[1], p[2]+t*v[2]];
    let closest = dot(end, end).sqrt();
    if !closest.is_finite() { return distance; }
    // Protect close traffic. Retain some present-distance weight for cross streets.
    0.25*distance + 0.75*closest.max(CLOSE).min(distance)
}

// The caller opens one window per 250 ms: 16 entries cover two picks for 2 s.
pub(crate) struct WarmHistory { ring: [Option<(u64, Instant)>; 16], next: usize }
impl WarmHistory {
    pub(crate) const fn new() -> Self { Self { ring: [None;16], next: 0 } }
    pub(crate) fn choose(&mut self, now: Instant, candidates: impl Iterator<Item=u64>) -> [Option<u64>;2] {
        let mut selected = [None;2];
        let mut n = 0;
        for model in candidates {
            if self.ring.iter().flatten().any(|(old, at)| *old == model
                && now.saturating_duration_since(*at) < Duration::from_secs(2)) { continue; }
            self.ring[self.next] = Some((model, now));
            self.next = (self.next + 1) % self.ring.len();
            selected[n] = Some(model);
            n += 1;
            if n == selected.len() { break; }
        }
        selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rank(x: f32, y: f32, z: f32, target: [f32; 3]) -> f32 {
        score(Vector3::new(0.,0.,0.), Some([30.,0.,0.]), [x,y,z], target,
            (x*x+y*y+z*z).sqrt())
    }
    #[test]
    fn approach_orders_admission_without_displacing_close_work() {
        assert!(rank(150.,0.,0.,[0.;3]) < rank(-120.,0.,0.,[0.;3]));
        assert!(rank(50.,0.,0.,[0.;3]) < rank(150.,0.,0.,[0.;3]));
        assert!(rank(150.,0.,0.,[0.;3]) < rank(150.,0.,95.,[0.;3]));
        assert_eq!(rank(150.,0.,0.,[30.,0.,0.]), 150.);
        assert_eq!(rank(150.,0.,0.,[f32::NAN,0.,0.]), 150.);
        assert_eq!(rank(150.,0.,0.,[150.,0.,0.]), 150.);
    }
    #[test]
    fn warming_rotates_without_increasing_its_budget() {
        let mut w = WarmHistory::new();
        let now = Instant::now();
        let choices = || [1,1,2,3,4].into_iter();
        assert_eq!(w.choose(now, choices()), [Some(1),Some(2)]);
        assert_eq!(w.choose(now+Duration::from_millis(250), choices()), [Some(3),Some(4)]);
        assert_eq!(w.choose(now+Duration::from_millis(500), choices()), [None,None]);
        assert_eq!(w.choose(now+Duration::from_secs(2), choices()), [Some(1),Some(2)]);
    }
    #[test]
    fn observer_drops_stale_and_teleported_velocity() {
        let mut o = Observer::new();
        let start = Instant::now();
        let p = |x| Some(Vector3::new(x,0.,0.));
        assert_eq!(o.sample(p(0.), start), None);
        assert!(o.sample(p(6.), start+Duration::from_millis(200)).unwrap()[0] > 29.);
        assert_eq!(o.sample(p(600.), start+Duration::from_millis(201)), None);
        assert_eq!(o.sample(p(600.), start+Duration::from_secs(2)), None);
        assert_eq!(o.sample(None, start+Duration::from_secs(3)), None);
    }
}
