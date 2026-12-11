//! Candidate ambient authority registry. Deliberately not used by the live server.
//! One reliable, ordered producer stream per lease. Birth serials increase per
//! kind; a native handle or a model hash is NOT a birth serial. All times are
//! server monotonic ticks. Limits apply globally per registry (server boot).
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Ord, PartialOrd, Eq, PartialEq)]
pub struct Cell {
    pub instance: u32,
    pub x: i32,
    pub y: i32,
}
impl Cell {
    pub fn at(instance: u32, x: f32, y: f32) -> Option<Self> {
        fn index(p: f32) -> Option<i32> {
            let q = (f64::from(p) / 128.0).floor();
            (q >= i32::MIN as f64 && q <= i32::MAX as f64).then_some(q as i32)
        }
        Some(Self {
            instance,
            x: index(x)?,
            y: index(y)?,
        })
    }
}
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Lease {
    pub boot: u64,
    pub cell: Cell,
    pub session: u64,
    pub generation: u64,
}
#[derive(Debug, Clone, Copy, Ord, PartialOrd, Eq, PartialEq)]
pub enum Kind {
    Car,
    Ped,
}
#[derive(Debug, Clone, Copy, Ord, PartialOrd, Eq, PartialEq)]
pub struct Id(pub u64, pub u64);
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Error {
    Busy,
    Stale,
    Limit,
    Invalid,
}
type R<T> = Result<T, Error>;
struct Holder {
    lease: Lease,
    until: u64,
    high: [u64; 2],
    receipts: BTreeMap<(Kind, u64), Id>,
}
#[derive(Clone, Copy)]
struct Entity {
    cell: Cell,
    kind: Kind,
    model: u64,
    partner: Option<Id>,
}
pub struct Registry {
    boot: u64,
    next: u64,
    cap: usize,
    holders: BTreeMap<Cell, Holder>,
    entities: BTreeMap<Id, Entity>,
}
impl Registry {
    pub fn new(boot: u64, cap: usize) -> Self {
        Self {
            boot,
            next: 0,
            cap,
            holders: BTreeMap::new(),
            entities: BTreeMap::new(),
        }
    }
    fn serial(&mut self) -> R<u64> {
        self.next = self.next.checked_add(1).ok_or(Error::Limit)?;
        Ok(self.next)
    }
    /// Does not transfer entities to another cell or drop them on owner loss.
    pub fn claim(&mut self, cell: Cell, session: u64, now: u64, ttl: u64) -> R<Lease> {
        let until = now
            .checked_add(ttl)
            .filter(|_| ttl != 0 && session != 0)
            .ok_or(Error::Invalid)?;
        if let Some(h) = self.holders.get_mut(&cell) {
            if now < h.until {
                if h.lease.session != session {
                    return Err(Error::Busy);
                }
                h.until = h.until.max(until);
                return Ok(h.lease);
            }
        }
        self.holders.retain(|_, h| now < h.until);
        if self.holders.len() >= self.cap {
            return Err(Error::Limit);
        }
        let lease = Lease {
            boot: self.boot,
            cell,
            session,
            generation: self.serial()?,
        };
        self.holders.insert(
            cell,
            Holder {
                lease,
                until,
                high: [0; 2],
                receipts: BTreeMap::new(),
            },
        );
        Ok(lease)
    }
    fn valid(&self, l: Lease, now: u64) -> R<&Holder> {
        self.holders
            .get(&l.cell)
            .filter(|h| h.lease == l && now < h.until)
            .ok_or(Error::Stale)
    }
    pub fn release(&mut self, l: Lease, now: u64) -> R<()> {
        self.valid(l, now)?;
        self.holders.remove(&l.cell);
        Ok(())
    }
    /// Submit exactly one original, or adopt an existing server ID from this
    /// cell's baseline after transfer. The caller must establish that mapping
    /// before admitting new births; proximity is not proof of identity.
    pub fn enroll(
        &mut self,
        l: Lease,
        now: u64,
        k: Kind,
        birth: u64,
        model: u64,
        existing: Option<Id>,
    ) -> R<Id> {
        let h = self.valid(l, now)?;
        if birth == 0 || model == 0 {
            return Err(Error::Invalid);
        }
        if let Some(&id) = h.receipts.get(&(k, birth)) {
            return if self.entities.get(&id).is_some_and(|e| e.model == model)
                && existing.is_none_or(|v| v == id)
            {
                Ok(id)
            } else {
                Err(Error::Invalid)
            };
        }
        if birth <= h.high[k as usize] {
            return Err(Error::Stale);
        }
        let id = if let Some(id) = existing {
            if !self
                .entities
                .get(&id)
                .is_some_and(|e| e.cell == l.cell && e.kind == k && e.model == model)
                || h.receipts.values().any(|&v| v == id)
            {
                return Err(Error::Invalid);
            }
            id
        } else {
            if self.entities.len() >= self.cap {
                return Err(Error::Limit);
            }
            let id = Id(self.boot, self.serial()?);
            self.entities.insert(
                id,
                Entity {
                    cell: l.cell,
                    kind: k,
                    model,
                    partner: None,
                },
            );
            id
        };
        let h = self.holders.get_mut(&l.cell).unwrap();
        h.high[k as usize] = birth;
        h.receipts.insert((k, birth), id);
        Ok(id)
    }
    fn unlink(&mut self, id: Id) {
        if let Some(p) = self.entities.get_mut(&id).and_then(|e| e.partner.take()) {
            self.entities.get_mut(&p).unwrap().partner = None
        }
    }
    /// One driver edge per car; disembark keeps both IDs alive.
    pub fn driver(&mut self, l: Lease, now: u64, car: Id, ped: Option<Id>) -> R<()> {
        self.valid(l, now)?;
        let matches = |id, k| {
            self.entities
                .get(&id)
                .is_some_and(|e| e.cell == l.cell && e.kind == k)
        };
        if !matches(car, Kind::Car) || ped.is_some_and(|p| !matches(p, Kind::Ped)) {
            return Err(Error::Invalid);
        }
        self.unlink(car);
        if let Some(p) = ped {
            self.unlink(p);
            self.entities.get_mut(&car).unwrap().partner = Some(p);
            self.entities.get_mut(&p).unwrap().partner = Some(car)
        }
        Ok(())
    }
    pub fn retire(&mut self, l: Lease, now: u64, id: Id) -> R<()> {
        self.valid(l, now)?;
        if !self.entities.get(&id).is_some_and(|e| e.cell == l.cell) {
            return Err(Error::Invalid);
        }
        self.unlink(id);
        self.entities.remove(&id);
        self.holders
            .get_mut(&l.cell)
            .unwrap()
            .receipts
            .retain(|_, v| *v != id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cell() -> Cell {
        Cell::at(1, 0., 0.).unwrap()
    }
    #[test]
    fn boundaries() {
        assert_eq!(
            Cell::at(1, -0.1, 128.).unwrap(),
            Cell {
                instance: 1,
                x: -1,
                y: 1
            }
        );
        assert!(Cell::at(1, f32::NAN, 0.).is_none());
        assert!(Cell::at(1, f32::MAX, 0.).is_none())
    }
    #[test]
    fn producer_transfer() {
        let mut r = Registry::new(44, 4);
        let l = r.claim(cell(), 1, 0, 5).unwrap();
        assert_eq!(r.claim(cell(), 2, 1, 5), Err(Error::Busy));
        let a = r.enroll(l, 0, Kind::Car, 1, 7, None).unwrap();
        let l2 = r.claim(cell(), 2, 5, 5).unwrap();
        assert_eq!(r.enroll(l, 5, Kind::Car, 1, 7, None), Err(Error::Stale));
        assert_eq!(r.enroll(l2, 5, Kind::Car, 1, 7, Some(a)), Ok(a));
        let other = r
            .claim(
                Cell {
                    instance: 2,
                    ..cell()
                },
                1,
                6,
                5,
            )
            .unwrap();
        assert_eq!(
            r.enroll(other, 6, Kind::Car, 1, 7, Some(a)),
            Err(Error::Invalid)
        );
        r.release(l2, 6).unwrap();
        let l3 = r.claim(cell(), 2, 6, 1).unwrap();
        assert_ne!(l2, l3);
        assert_eq!(r.retire(l2, 6, a), Err(Error::Stale));
    }
    #[test]
    fn births_and_seats() {
        let mut r = Registry::new(44, 3);
        let l = r.claim(cell(), 1, 0, 9).unwrap();
        let a = r.enroll(l, 0, Kind::Car, 1, 44, None).unwrap();
        let b = r.enroll(l, 0, Kind::Car, 2, 44, None).unwrap();
        assert_ne!(a, b);
        assert_eq!(r.enroll(l, 0, Kind::Car, 1, 44, None), Ok(a));
        assert_eq!(r.enroll(l, 0, Kind::Car, 1, 45, None), Err(Error::Invalid));
        let p = r.enroll(l, 0, Kind::Ped, 1, 35, None).unwrap();
        r.driver(l, 0, a, Some(p)).unwrap();
        r.driver(l, 0, b, Some(p)).unwrap();
        assert_eq!(r.entities[&a].partner, None);
        assert_eq!(r.entities[&b].partner, Some(p));
        assert_eq!(r.enroll(l, 0, Kind::Ped, 2, 35, None), Err(Error::Limit));
        r.retire(l, 0, p).unwrap();
        assert_eq!(r.entities[&b].partner, None);
        assert_eq!(r.enroll(l, 0, Kind::Ped, 1, 35, None), Err(Error::Stale));
        assert!(r.enroll(l, 0, Kind::Ped, 2, 35, None).is_ok());
    }
}
