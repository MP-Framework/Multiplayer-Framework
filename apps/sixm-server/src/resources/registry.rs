//! Lease guard is never held by Lua. Drop revokes even a failed load.
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};
#[derive(Clone)]
pub(super) struct World(Rc<RefCell<Book>>);
pub(super) struct Lease(pub(super) Owner);
#[derive(Clone)]
pub(super) struct Owner {
    pub world: World,
    pub generation: u64,
}
#[derive(Default)]
struct Budget {
    name: String,
    serial: u64,
    rejected: u64,
    meter: Meter,
    watches: u32,
}
struct Book {
    epoch: u128,
    meter: Meter,
    generation: u64,
    loads: BTreeMap<u64, Budget>,
    records: BTreeMap<String, Record>,
    members: super::places::Members,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Scope {
    All,
    Zone(u32),
    Private {
        player: u32,
        session: u64,
        zone: u32,
        view: u64,
    },
}
#[derive(Clone, Debug)]
pub(super) struct Record {
    pub generation: u64,
    pub scope: Scope,
    pub pos: [f32; 3],
    pub radius: f32,
    pub mode: String,
    pub rev: u64,
}
impl Record {
    pub fn projected(&self) -> bool {
        false
    } // area only, never rendered
}
impl Default for World {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Book {
            epoch: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
            generation: 0,
            meter: Default::default(),
            loads: BTreeMap::new(),
            records: BTreeMap::new(),
            members: Default::default(),
        })))
    }
}
impl World {
    pub fn load(&self, name: &str) -> Result<Lease, String> {
        let mut b = self.0.borrow_mut();
        let id = b.generation.checked_add(1).ok_or("generation exhausted")?;
        b.generation = id;
        b.loads.insert(
            id,
            Budget {
                name: name.into(),
                ..Budget::default()
            },
        );
        Ok(Lease(Owner {
            world: self.clone(),
            generation: id,
        }))
    }
    pub fn inside(&self, h: &str, p: larp_net::server::MapViewer, rev: u64) -> bool {
        self.0
            .borrow()
            .members
            .contains_key(&super::places::Key::new(h, p, rev))
    }
    pub fn swap(&self, next: super::places::Members) -> super::places::Members {
        std::mem::replace(&mut self.0.borrow_mut().members, next)
    }
    pub fn snapshot(&self) -> BTreeMap<String, Record> {
        self.0.borrow().records.clone()
    }
    pub fn retain(&self, keep: impl Fn(&Scope) -> bool) {
        self.0.borrow_mut().records.retain(|_, r| keep(&r.scope))
    }
}
impl Lease {
    pub fn seal(&self) {
        let mut b = self.0.world.0.borrow_mut();
        b.loads.remove(&self.0.generation);
        b.members.retain(|_, g| *g != self.0.generation);
        b.records.retain(|_, r| r.generation != self.0.generation);
    }
    pub fn report(&self) -> String {
        let b = self.0.world.0.borrow();
        let Some(l) = b.loads.get(&self.0.generation) else {
            return "sealed".into();
        };
        let n = b
            .records
            .values()
            .filter(|r| r.generation == self.0.generation)
            .count();
        format!(
            "generation {} places {n}/32 (host {}/256) pending 0 retiring 0 rejected {}",
            self.0.generation,
            b.records.len(),
            l.rejected
        )
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.seal()
    }
}
#[derive(Default)]
struct Meter {
    start: Option<std::time::Instant>,
    calls: u32,
    edits: u32,
}
impl Meter {
    fn allow(&mut self, edit: bool, scale: u32) -> bool {
        if self
            .start
            .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(1))
        {
            *self = Self {
                start: Some(std::time::Instant::now()),
                ..Self::default()
            };
        }
        if self.calls >= 128 * scale || (edit && self.edits >= 32 * scale) {
            return false;
        }
        self.calls += 1;
        if edit {
            self.edits += 1;
        }
        true
    }
}
impl Owner {
    pub fn charge(&self, edit: bool) -> Result<(), &'static str> {
        let mut b = self.world.0.borrow_mut();
        let l = b.loads.get_mut(&self.generation).ok_or("not_running")?;
        if !l.meter.allow(edit, 1) {
            l.rejected = l.rejected.saturating_add(1);
            return Err("busy");
        }
        if !b.meter.allow(edit, 16) {
            return Err("busy");
        }
        Ok(())
    }
    pub fn watch(&self, add: bool) -> Result<(), &'static str> {
        let mut b = self.world.0.borrow_mut();
        if add && b.loads.values().map(|x| x.watches).sum::<u32>() >= 1024 {
            return Err("limit");
        }
        let l = b.loads.get_mut(&self.generation).ok_or("not_running")?;
        if add {
            l.watches += 1;
        } else {
            l.watches = l.watches.saturating_sub(1);
        }
        Ok(())
    }

    pub fn create(
        &self,
        scope: Scope,
        pos: [f32; 3],
        radius: f32,
        mode: &str,
    ) -> Result<String, &'static str> {
        if !valid(pos)
            || !(0.5..=100.).contains(&radius)
            || !matches!(mode, "walk" | "drive" | "any")
        {
            return Err("invalid");
        }
        let mut b = self.world.0.borrow_mut();
        let full = b.records.len() >= 256
            || b.records
                .values()
                .filter(|r| r.generation == self.generation)
                .count()
                >= 32;
        let epoch = b.epoch;
        let l = b.loads.get_mut(&self.generation).ok_or("not_running")?;
        if full {
            l.rejected = l.rejected.saturating_add(1);
            return Err("limit");
        }
        l.serial = l.serial.checked_add(1).ok_or("limit")?;
        let h = format!("{epoch}:{}:{}:place:{}", l.name, self.generation, l.serial);
        b.records.insert(
            h.clone(),
            Record {
                generation: self.generation,
                scope,
                pos,
                radius,
                mode: mode.into(),
                rev: 1,
            },
        );
        Ok(h)
    }
    pub fn get(&self, h: &str) -> Result<Record, &'static str> {
        let b = self.world.0.borrow();
        if !b.loads.contains_key(&self.generation) {
            return Err("not_running");
        }
        let r = b.records.get(h).ok_or("stale")?;
        if r.generation != self.generation {
            return Err("forbidden");
        }
        Ok(r.clone())
    }
    pub fn change(&self, h: &str, pos: Option<[f32; 3]>) -> Result<(), &'static str> {
        let mut r = self.get(h)?;
        let mut b = self.world.0.borrow_mut();
        if let Some(pos) = pos {
            if !valid(pos) {
                return Err("invalid");
            }
            r.rev = r.rev.checked_add(1).ok_or("limit")?;
            r.pos = pos;
            b.records.insert(h.into(), r);
        } else {
            b.records.remove(h);
        }
        Ok(())
    }
}
fn valid(pos: [f32; 3]) -> bool {
    pos.into_iter().all(|x| x.abs() <= 100000.)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_load_and_reload_are_isolated() {
        let w = World::default();
        let old = w.load("a").unwrap();
        let id = old.0.create(Scope::All, [0.; 3], 1., "walk").unwrap();
        let next = w.load("a").unwrap();
        assert_eq!(next.0.change(&id, None), Err("forbidden"));
        let callback = next.0.clone();
        callback
            .create(Scope::Zone(1), [0.; 3], 1., "drive")
            .unwrap();
        drop(next);
        assert_eq!(
            callback.create(Scope::All, [0.; 3], 1., "any"),
            Err("not_running")
        );
        assert_eq!(w.snapshot().len(), 1);
        old.seal();
        assert!(w.snapshot().is_empty());
    }
    #[test]
    fn limits_and_invalid_changes_do_not_leak() {
        let w = World::default();
        let loads: Vec<_> = (0..9).map(|_| w.load("x").unwrap()).collect();
        for l in &loads[..8] {
            for _ in 0..32 {
                l.0.create(Scope::All, [0.; 3], 1., "any").unwrap();
            }
            assert_eq!(l.0.create(Scope::All, [0.; 3], 1., "any"), Err("limit"));
        }
        assert_eq!(
            loads[8].0.create(Scope::All, [0.; 3], 1., "any"),
            Err("limit")
        );
        loads[0].seal();
        let h = loads[8].0.create(Scope::All, [0.; 3], 1., "any").unwrap();
        assert_eq!(loads[8].0.change(&h, Some([f32::NAN; 3])), Err("invalid"));
        assert_eq!(loads[8].0.get(&h).unwrap().rev, 1);
    }
}

#[test]
fn quota_does_not_charge_siblings_and_stopping_seals() {
    let w = World::default();
    let a = w.load("a").unwrap();
    let b = w.load("b").unwrap();
    for _ in 0..32 {
        a.0.charge(true).unwrap();
    }
    assert_eq!(a.0.charge(true), Err("busy"));
    assert_eq!(b.0.charge(true), Ok(()));
    a.seal();
    assert_eq!(a.0.charge(false), Err("not_running"));
}
