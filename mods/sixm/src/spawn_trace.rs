//! Pairs the existing rate-limited vehicle request with its native return.
//! No entity, location, model, or player identifiers enter these records.
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Begin,
    Returned { call_ok: bool, ms: u128 },
}

pub(super) fn observe(call: impl FnOnce() -> bool, mut emit: impl FnMut(u64, Phase)) -> bool {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    emit(id, Phase::Begin);
    let start = Instant::now();
    let call_ok = call();
    emit(id, Phase::Returned { call_ok, ms: start.elapsed().as_millis() });
    call_ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn paired_events_bracket_the_call_and_preserve_its_result() {
        for result in [false, true] {
            let marks = RefCell::new(Vec::new());
            let mut ids = Vec::new();
            let returned = observe(|| {marks.borrow_mut().push("call"); result}, |id, phase| {
                ids.push(id);
                match phase {
                    Phase::Begin => marks.borrow_mut().push("begin"),
                    Phase::Returned { call_ok, .. } => { assert_eq!(call_ok, result); marks.borrow_mut().push("return"); }
                }
            });
            assert_eq!(returned, result);
            assert_eq!(*marks.borrow(), ["begin","call","return"]);
            assert_eq!(ids[0], ids[1]);
        }
    }

    #[test]
    fn separate_requests_have_separate_ids() {
        let mut ids = vec![];
        for _ in 0..2 { observe(|| true, |id, phase| if phase == Phase::Begin { ids.push(id); }); }
        assert_ne!(ids[0],ids[1]);
    }
}
