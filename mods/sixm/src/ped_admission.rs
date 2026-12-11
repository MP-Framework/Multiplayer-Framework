//! Limits bursts of game-thread CREATE_PED calls. No extra game natives.
//! Snapshot numbers only; no per-player/model/position or network identifiers.
use std::sync::Mutex;
use std::time::{Duration, Instant};
const SPACING: Duration = Duration::from_millis(200);
const EVERY: Duration = Duration::from_secs(10);
#[derive(Default, Copy, Clone)]
struct Counts {
    begin: u32,
    ok: u32,
    no_result: u32,
    timeout: u32,
    deferred_ticks: u32,
    npc_proof: [u32; 6],
}
#[derive(Default)]
struct Meter {
    last: Option<Instant>,
    since: Option<Instant>,
    n: Counts,
}
impl Meter {
    fn admit(&mut self, now: Instant) -> bool {
        self.since.get_or_insert(now);
        if self
            .last
            .is_some_and(|t| now.saturating_duration_since(t) < SPACING)
        {
            self.n.deferred_ticks = self.n.deferred_ticks.saturating_add(1);
            return false;
        }
        self.last = Some(now);
        self.n.begin = self.n.begin.saturating_add(1);
        true
    }
    fn due(&mut self, now: Instant) -> Option<Counts> {
        let since = self.since?;
        if now.saturating_duration_since(since) < EVERY {
            return None;
        }
        self.since = None;
        let n = std::mem::take(&mut self.n);
        (n.begin != 0 || n.timeout != 0 || n.ok != 0 || n.no_result != 0 || n.deferred_ticks != 0 || n.npc_proof.iter().any(|&n| n != 0))
            .then_some(n)
    }
}
static M: Mutex<Meter> = Mutex::new(Meter {
    last: None,
    since: None,
    n: Counts {
        begin: 0,
        ok: 0,
        no_result: 0,
        timeout: 0,
        deferred_ticks: 0,
        npc_proof: [0; 6],
    },
});
pub(crate) fn admit() -> bool {
    M.try_lock().is_ok_and(|mut m| m.admit(Instant::now()))
}
pub(crate) fn returned(ok: bool) {
    if let Ok(mut m) = M.try_lock() {
        m.since.get_or_insert_with(Instant::now);
        let n = if ok { &mut m.n.ok } else { &mut m.n.no_result };
        *n = n.saturating_add(1);
    }
}
pub(crate) fn timeout() {
    if let Ok(mut m) = M.try_lock() {
        m.since.get_or_insert_with(Instant::now);
        m.n.timeout = m.n.timeout.saturating_add(1);
    }
}
pub(crate) fn npc_evidence(reason: usize) {
    if let Ok(mut m) = M.try_lock() {
        m.since.get_or_insert_with(Instant::now);
        if let Some(n) = m.n.npc_proof.get_mut(reason) { *n = n.saturating_add(1); }
    }
}
pub(crate) fn reset() {
    if let Ok(mut m) = M.lock() {
        *m = Meter::default();
    }
}
pub(crate) fn report(allowed: impl FnOnce() -> bool) -> Option<String> {
    let n = M.try_lock().ok()?.due(Instant::now())?;
    // Discard the window if reporting is off. Check immediately before send, never on each ped.
    allowed().then(|| {
        format!(
            "ev=pedspawn begin={} native_ok={} native_no={} discover_timeout={} deferred_ticks={} pool_unavailable={} no_match={} non_script={} unreadable={} matched={} ambiguous={}",
            n.begin, n.ok, n.no_result, n.timeout, n.deferred_ticks,
            n.npc_proof[0], n.npc_proof[1], n.npc_proof[2], n.npc_proof[3], n.npc_proof[4], n.npc_proof[5]
        )
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn burst_is_bounded_slots_stay_eligible() {
        let t = Instant::now();
        let mut m = Meter::default();
        assert!(m.admit(t));
        for _ in 0..50 {
            assert!(!m.admit(t));
        }
        assert!(!m.admit(t + SPACING - Duration::from_millis(1)));
        assert!(m.admit(t + SPACING));
        assert_eq!(m.n.begin, 2);
    }
    #[test]
    fn sends_one_window_not_per_entity() {
        let t = Instant::now();
        let mut m = Meter::default();
        assert!(m.admit(t));
        assert!(m.due(t).is_none());
        assert_eq!(m.due(t + EVERY).unwrap().begin, 1);
        assert!(m.due(t + EVERY + EVERY).is_none());
    }
}
