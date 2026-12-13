use super::*;
use crate::world;
use larp_mod_api::Vector3;

const STEP: Duration = Duration::from_millis(250);
const WINDOW: Duration = Duration::from_secs(1);

fn last(m: &Mod, ped: Guid) -> Option<Guid> {
    m.call(n::_GET_PED_LAST_DROPPED_HAT, &Args::new().guid(ped)).map(|r| r.guid())
}

#[derive(Default)]
pub(super) struct Watch {
    tick: Option<Instant>,
    warned: Option<Instant>,
    identity: Option<(Guid, u64)>,
    reference: Option<Guid>,
    rendered: Vec<u32>,
    pending: Option<Instant>,
    // The wire carries one fall hint. Older losses remain out of the
    // membership union; never replay them as new falls.
    earlier: Vec<u32>,
    pub(super) absent: Option<u32>,
}

impl Watch {
    pub(super) fn due(&mut self) -> bool {
        if self.tick.is_some_and(|t| t.elapsed() < STEP) { return false; }
        self.tick = Some(Instant::now());
        true
    }

    pub(super) fn reset(&mut self) {
        *self = Self { tick: self.tick, warned: self.warned, ..Default::default() };
    }

    fn edge(&mut self, identity: (Guid, u64), object: Option<Guid>, now: Instant) -> bool {
        if self.identity != Some(identity) {
            self.reset();
            self.identity = Some(identity);
        }
        if self.pending.is_some_and(|end| now > end) { self.pending = None; }
        if let Some(g) = object {
            if self.reference.replace(g).is_some_and(|old| old != g) {
                self.pending = (g.is_some() && !self.rendered.is_empty())
                    .then_some(now + WINDOW);
            }
        }
        self.pending.is_some()
    }

    pub(super) fn poll(&mut self, m: &Mod, ped: Guid, model: u64) -> (bool, bool) {
        let pending = self.edge((ped, model), last(m, ped), Instant::now());
        let back = self.absent.is_some_and(|item| wearing(m, ped, item) == Some(true));
        (pending, back)
    }

    pub(super) fn apply(&mut self, back: bool, drawn: Option<&[u32]>, sent: &[u32],
        sample: &mut Option<Vec<u32>>, mut worn: impl FnMut(u32) -> Option<bool>) -> bool {
        // A return belongs to the identity polled, not a new loss in this frame.
        let returning = self.absent.filter(|_| back);
        if self.pending.is_some() {
            let Some(ids) = drawn else { return false };
            let mut missing = Vec::new();
            let mut unknown = false;
            for &item in &self.rendered {
                if self.absent == Some(item) || self.earlier.contains(&item) { continue; }
                if item == 0 || !sent.contains(&item) || ids.contains(&item) || missing.contains(&item) { continue; }
                match worn(item) {
                    Some(false) => missing.push(item),
                    Some(true) => {}
                    None => unknown = true,
                }
            }
            match missing.as_slice() {
                [] => return false, // wait for the draw, bounded by edge()
                [_] if unknown => return false,
                [item] => {
                    // At capacity decline the new hint, never evict evidence.
                    if self.earlier.len() + usize::from(self.absent.is_some()) < WIRE_ITEMS {
                        if let Some(old) = self.absent.replace(*item) {
                            self.earlier.push(old);
                        }
                    }
                }
                _ => {
                    // Consume an ambiguous edge; a later subset is not proof.
                    if self.warned.is_none_or(|t| t.elapsed() >= Duration::from_secs(60)) {
                        self.warned = Some(Instant::now());
                        crate::stats::event(format!("ev=hat_ambiguous count={}", missing.len()));
                    }
                }
            }
            self.pending = None;
        }
        if let Some(ids) = drawn { self.rendered = ids.to_vec(); }
        if self.absent.is_some() || !self.earlier.is_empty() {
            let items = sample.get_or_insert_with(|| sent.to_vec());
            // Clear older suppressions only when their own wear is positive.
            // A retained wardrobe entry alone must never resurrect a hat.
            self.earlier.retain(|&id| {
                if Some(id) != returning && items.contains(&id) && worn(id) == Some(true) {
                    return false;
                }
                items.retain(|&i| i != id);
                true
            });
            if let Some(item) = self.absent {
                items.retain(|&i| i != item);
            }
            if let Some(item) = returning.filter(|_| items.len() < WIRE_ITEMS) {
                items.push(item);
                items.sort_unstable();
                if !self.rendered.contains(&item) { self.rendered.push(item); }
                if self.absent == Some(item) { self.absent = None; }
                self.earlier.retain(|&i| i != item);
            }
        }
        true
    }
}

#[derive(Debug)]
struct Claim {
    before: Guid,
    origin: Vector3,
    owner: (Guid, u64),
    first: Option<Guid>,
    prop: Option<u64>,
    place: Option<Vector3>,
    until: Instant,
    cleanup: Option<Instant>,
}

impl Claim {
    // Only the first new reference inside the knock window can be ours.
    fn candidate(&mut self, now: Instant, current: Guid) -> bool {
        if !current.is_some() || current == self.before || (self.place.is_none() && now > self.until) {
            return false;
        }
        *self.first.get_or_insert(current) == current
    }

    fn observe(&mut self, now: Instant, current: Guid, model: u64, at: Vector3) -> bool {
        if !self.candidate(now, current) || model == 0 || *self.prop.get_or_insert(model) != model {
            return false;
        }
        if at.distance(self.place.unwrap_or(self.origin)) <= 3.0 {
            self.place.get_or_insert(at);
            return true;
        }
        false
    }
}

#[derive(Debug, Default)]
pub(super) struct Replica {
    pub(super) bare: Option<(u64, u32)>,
    seen: Option<(u64, u32)>,
    pub(super) waiting: Option<u32>,
    next: Option<Instant>,
    claim: Option<Claim>,
    tries: u8,
}

impl Replica {
    pub(super) fn due(&self, now: Instant) -> bool {
        self.bare != self.seen || self.next.is_some_and(|at| now >= at)
    }

    fn observe(&mut self, m: &Mod, ped: Guid, now: Instant, cleanup: bool) {
        let Some(c) = self.claim.as_mut() else { return };
        if cleanup { c.cleanup.get_or_insert(now + WINDOW); }
        if c.cleanup.is_some_and(|end| now > end) || (c.place.is_none() && now > c.until) {
            self.claim = None;
            return;
        }
        if c.place.is_some() && !cleanup { return; }
        self.next = Some(now + STEP);
        if game::player_ped(m).is_none_or(|us| us == ped) || !world::exists(m, ped)
            || ped != c.owner.0 || world::model_of(m, ped) != Some(c.owner.1) { return; }
        let Some(g) = last(m, ped).filter(|g| g.is_some()) else { return };
        if !c.candidate(now, g) { return; }
        let a = Args::new().guid(g);
        if !world::exists(m, g) { return; }
        let Some(prop) = world::model_of(m, g).filter(|&v| v != 0) else { return };
        if *c.prop.get_or_insert(prop) != prop { self.claim = None; return; }
        let Some(kind) = m.call(n::GET_ENTITY_TYPE, &a) else { return };
        let Some(parent) = m.call(n::GET_ENTITY_ATTACHED_TO, &a) else { return };
        if kind.0[0] != 3 || parent.guid() != Guid::NONE { self.claim = None; return; }
        let Some(pos) = game::coords(m, g) else { return };
        if !c.observe(now, g, prop, pos) { self.claim = None; return; }
        if cleanup {
            // Retired puppet visibility call. Verify; never take ownership or delete.
            m.call(n::SET_ENTITY_VISIBLE, &a.bool(false).bool(false));
            if m.call(n::IS_ENTITY_VISIBLE, &Args::new().guid(g)).is_some_and(|r| !r.bool()) {
                self.claim = None;
            }
        }
    }

    pub(super) fn sync(&mut self, m: &Mod, ped: Guid, model: u64, old: &[u32], now: Instant) {
        let changed = self.bare != self.seen;
        let edge = changed && self.bare.is_some();
        self.waiting = None;
        self.seen = self.bare;
        self.next = None;
        if edge { self.tries = 0; }
        self.observe(m, ped, now, changed || self.bare.is_none() || self.claim.as_ref().is_some_and(|c| c.cleanup.is_some()));
        let Some((expected, item)) = self.bare else { return };
        if model != expected || self.tries >= 4 { return; }
        if self.claim.as_ref().is_some_and(|c| now < c.until && c.cleanup.is_none()) {
            self.waiting = Some(item);
            self.next = Some(now + STEP);
            return;
        }
        if world::model_of(m, ped) != Some(model)
            || wearing(m, ped, item) != Some(true)
            || !variants::ordinary_records(ped, Some(&[item])).is_some_and(|r| r.iter().any(|v| v.0 == item)) {
            return; // normal three-second checks revisit a late preset
        }
        let Some(us) = game::player_ped(m).filter(|&us| us != ped) else { return };
        if edge && old.contains(&item) && self.claim.is_none()
            && let Some(at) = game::coords(m, ped)
            && game::coords(m, us).is_some_and(|p| p.distance(at) <= 40.0)
            && m.call(n::IS_ENTITY_VISIBLE, &Args::new().guid(ped)).is_some_and(|r| r.bool())
            && world::screen_faded_in(m) && let Some(before) = last(m, ped) {
            self.claim = Some(Claim { owner: (ped, model), first: None, prop: None, before, origin: at, place: None, until: now + WINDOW, cleanup: None });
            self.waiting = Some(item);
            // Wrapper +4BD25E0 / +4BE69B0: only slot 3 selects kind zero.
            if m.call(n::KNOCK_OFF_PED_PROP, &Args::new().guid(ped).int(0).int(1).int(0).int(0)).is_none() {
                self.claim = None;
                self.waiting = None;
                return; // do not associate a future object with a failed invocation
            }
            self.observe(m, ped, now, false);
            self.next = Some(now + STEP);
        } else {
            self.waiting = Some(item);
            self.tries += 1;
            m.call(n::_REMOVE_CLOTHING_ITEM_FROM_PED, &Args::new().guid(ped).hash(item));
        }
    }
}

impl Dressed {
    pub(crate) fn clear_hat(&mut self, m: &Mod) {
        if let Some(ped) = self.ped { self.hat.observe(m, ped, Instant::now(), true); }
        // No more trusted owner after teardown. Leave unresolved objects to the game.
        self.hat = Replica::default();
    }

    pub(crate) fn mark_hat(&mut self, model: u64, item: Option<u32>) {
        self.hat.bare = item.filter(|&id| model != 0 && id != 0).map(|id| (model, id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MODEL: u64 = 0xa5624d7f943bf2d0;
    const CAP: u32 = 0x79b7ed01;
    #[test]
    fn wardrobe_menu_model_change_and_second_drop() {
        let mut w = Watch::default();
        let p = Guid { low: 7, high: 1 };
        let obj = Guid { low: 8, high: 1 };
        let now = Instant::now();
        assert!(!w.edge((p, MODEL), Some(obj), now));
        let mut look = Some(vec![4, CAP]);
        w.apply(false, Some(&[4]), &[4, CAP], &mut look, |_| panic!());
        assert_eq!(w.absent, None);
        for low in [10, 11] {
            w.apply(false, Some(&[4, CAP]), &[4], &mut look, |_| panic!());
            let g = Guid { low, high: 1 };
            assert!(w.edge((p, MODEL), Some(g), now));
            assert!(!w.apply(false, None, &[4, CAP], &mut look, |_| panic!()));
            assert!(!w.apply(false, Some(&[4, CAP]), &[4, CAP], &mut look, |_| panic!()));
            assert!(w.edge((p, MODEL), Some(g), now + STEP));
            assert!(w.apply(false, Some(&[4]), &[4, CAP], &mut look, |_| Some(false)));
            assert_eq!(look, Some(vec![4]));
            assert_eq!(w.absent, Some(CAP));
            w.apply(true, Some(&[4, CAP]), &[4], &mut look, |_| panic!());
            assert_eq!(look, Some(vec![4, CAP]));
            assert_eq!(w.absent, None);
        }
        assert!(!w.edge((p, 2), Some(obj), now));
        assert!(w.rendered.is_empty());
    }

    #[test]
    fn return_before_render_then_another_drop_with_retained_wardrobe() {
        let mut w = Watch::default();
        let p = Guid { low: 7, high: 1 };
        let now = Instant::now();
        let wardrobe = [4, CAP];
        let mut look = Some(wardrobe.to_vec());
        assert!(!w.edge((p, MODEL), Some(Guid::NONE), now));
        w.apply(false, Some(&wardrobe), &[], &mut look, |_| panic!());
        assert!(w.edge((p, MODEL), Some(Guid { low: 8, high: 1 }), now + STEP));
        assert!(w.apply(false, Some(&[4]), &wardrobe, &mut look, |_| Some(false)));
        assert_eq!(look, Some(vec![4]));
        assert!(w.apply(true, Some(&[4]), &[4], &mut look, |_| panic!()));
        assert_eq!(look, Some(wardrobe.to_vec()));
        assert!(w.edge((p, MODEL), Some(Guid { low: 9, high: 1 }), now + STEP * 3));
        assert!(w.apply(false, Some(&[4]), &wardrobe, &mut look, |_| Some(false)));
        assert_eq!(look, Some(vec![4]));
        assert_eq!(w.absent, Some(CAP));
    }

    #[test]
    fn delayed_claim_is_bound_to_one_object_and_place() {
        let now = Instant::now();
        let origin = Vector3::default();
        let g = Guid { low: 9, high: 3 };
        let other = Guid { low: 10, high: 3 };
        for (model, item, prop) in [(MODEL, CAP, 17), (23, 4, 33)] {
            let mut c = Claim { owner: (other, model), first: None, prop: None, before: Guid::NONE,
                origin, place: None, until: now + WINDOW, cleanup: None };
            assert!(!c.candidate(now, Guid::NONE));
            assert!(c.candidate(now, g)); // object data not readable yet
            assert!(!c.observe(now + STEP, other, prop, origin));
            assert!(c.observe(now + STEP, g, prop, origin));
            assert!(!c.observe(now + STEP, g, prop + 1, origin));
            assert!(!c.observe(now + STEP, g, prop, Vector3::new(8., 0., 0.)));
            assert!(c.observe(now + WINDOW, g, prop, origin));
            let mut d = Dressed::default();
            d.mark_hat(model, Some(item));
            assert_eq!(d.hat.bare, Some((model, item)));
            assert!(d.hat.due(now));
            d.hat.seen = d.hat.bare;
            assert!(!d.hat.due(now));
            d.mark_hat(model, Some(item + 1));
            assert!(d.hat.due(now));
        }
    }

    #[test]
    fn only_unique_confirmed_sent_loss_counts() {
        let mut w = Watch::default();
        let p = Guid { low: 7, high: 1 };
        let now = Instant::now();
        let sent = [4, 6];
        let mut look = Some(sent.to_vec());
        assert!(!w.edge((p, 23), Some(Guid::NONE), now));
        w.apply(false, Some(&[4, 6, 8]), &sent, &mut look, |_| panic!());
        assert!(w.edge((p, 23), Some(Guid { low: 8, high: 1 }), now));
        assert!(!w.apply(false, Some(&[]), &sent, &mut look, |i| (i == 4).then_some(false)));
        assert!(w.apply(false, Some(&[]), &sent, &mut look, |i| {
            assert_ne!(i, 8);
            Some(i == 6)
        }));
        assert_eq!(w.absent, Some(4));
        assert_eq!(look, Some(vec![6]));
        w.apply(true, Some(&sent), &[6], &mut look, |_| panic!());
        assert_eq!(look, Some(sent.to_vec()));
        assert!(w.edge((p, 23), Some(Guid { low: 9, high: 1 }), now));
        assert!(w.apply(false, Some(&[]), &sent, &mut look, |_| Some(false)));
        assert!(w.warned.is_some());
        assert!(w.pending.is_none());
        assert_eq!(w.absent, None);
        assert_eq!(look, Some(sent.to_vec()));
    }

    #[test]
    fn different_hat_drops_while_first_is_still_absent() {
        let p = Guid { low: 7, high: 1 };
        let now = Instant::now();
        for first_returns in [false, true] {
            let mut w = Watch::default();
            let mut look = Some(vec![4, 6]);
            assert!(!w.edge((p, MODEL), Some(Guid::NONE), now));
            w.apply(false, Some(&[4, 6]), &[], &mut look, |_| panic!());
            assert!(w.edge((p, MODEL), Some(Guid { low: 8, high: 1 }), now));
            assert!(w.apply(false, Some(&[6]), &[4, 6], &mut look, |_| Some(false)));
            assert_eq!(w.absent, Some(4));
            look = Some(vec![4, 6, 9]);
            w.apply(false, Some(&[6, 9]), &[6], &mut look, |_| panic!());
            assert_eq!(look, Some(vec![6, 9]));
            assert!(w.edge((p, MODEL), Some(Guid { low: 10, high: 1 }), now + STEP));
            look = Some(vec![4, 6, 9]);
            assert!(w.apply(first_returns, Some(&[6]), &[6, 9], &mut look, |_| Some(false)));
            assert_eq!(w.absent, Some(9));
            if first_returns {
                assert_eq!(look, Some(vec![4, 6]));
                assert!(w.earlier.is_empty());
                continue;
            }
            assert_eq!(look, Some(vec![6]));
            look = Some(vec![4, 6, 9]);
            w.apply(true, Some(&[6, 9]), &[6], &mut look, |_| None);
            assert_eq!(look, Some(vec![6, 9]));
            assert_eq!(w.absent, None);
            assert_eq!(w.earlier, vec![4]);
            assert!(!w.edge((p, 23), Some(Guid::NONE), now + WINDOW));
            assert!(w.earlier.is_empty());
            assert!(w.rendered.is_empty());
            assert_eq!(w.absent, None);
            look = Some(vec![4, 6, 9]);
            w.apply(false, Some(&[4, 6, 9]), &[6, 9], &mut look, |i| Some(i == 4));
            assert_eq!(look, Some(vec![4, 6, 9]));
            assert!(w.earlier.is_empty());
        }
    }
}
