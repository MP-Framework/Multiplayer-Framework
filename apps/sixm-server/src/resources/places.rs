//! Sample committed poses, not client place events. No game calls.
use super::{
    Host,
    registry::{Record, World},
};
use larp_net::server::MapViewer;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

#[derive(Clone, Ord, PartialOrd, Eq, PartialEq)]
pub(super) struct Key {
    handle: String,
    id: u32,
    session: u64,
    view: u64,
    rev: u64,
}
impl Key {
    pub fn new(h: &str, p: MapViewer, rev: u64) -> Self {
        Self {
            handle: h.into(),
            id: p.id,
            session: p.session,
            view: p.view,
            rev,
        }
    }
    fn current(&self, p: MapViewer) -> bool {
        (self.id, self.session, self.view) == (p.id, p.session, p.view)
    }
}
pub(super) type Members = BTreeMap<Key, u64>;
#[derive(Default)]
pub(super) struct Sampler {
    last: Option<Instant>,
}
fn contains(r: &Record, p: MapViewer, known: bool) -> bool {
    let Some(pos) = p.pos else { return false };
    if !r.scope.visible(p)
        || !(match r.mode.as_str() {
            "walk" => p.walking,
            "drive" => p.driving,
            "any" => true,
            _ => false,
        })
    {
        return false;
    }
    let d = pos
        .into_iter()
        .zip(r.pos)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f32>();
    d <= (r.radius + if known { 0.5 } else { 0. }).powi(2)
}
fn cell(x: f32) -> i32 {
    (x / 128.).floor() as i32
}
fn gather(w: &World, peers: &[MapViewer]) -> (Members, BTreeSet<u64>) {
    let mut grid: BTreeMap<(i32, i32), Vec<MapViewer>> = BTreeMap::new();
    for p in peers {
        if let Some([x, y, _]) = p.pos {
            grid.entry((cell(x), cell(y))).or_default().push(*p)
        }
    }
    let mut next = Members::new();
    let mut counts = BTreeMap::new();
    let mut failed = BTreeSet::new();
    for (h, r) in w.snapshot() {
        let [x, y, _] = r.pos;
        let count = counts.entry(r.generation).or_insert(0);
        for i in cell(x) - 1..=cell(x) + 1 {
            for j in cell(y) - 1..=cell(y) + 1 {
                for &p in grid.get(&(i, j)).into_iter().flatten() {
                    if contains(&r, p, w.inside(&h, p, r.rev)) {
                        if *count >= 512 || next.len() >= 8192 {
                            failed.insert(r.generation);
                            continue;
                        }
                        next.insert(Key::new(&h, p, r.rev), r.generation);
                        *count += 1;
                    }
                }
            }
        }
    }
    next.retain(|_, g| !failed.contains(g));
    (next, failed)
}
impl Host {
    pub(super) fn sample_places(&mut self) {
        if self
            .places
            .last
            .is_some_and(|t| t.elapsed() < Duration::from_millis(200))
        {
            return;
        }
        self.places.last = Some(Instant::now());
        let peers = self.handle.map_viewers();
        let (next, mut failed) = gather(&self.world, &peers);
        let old = self.world.swap(next.clone());
        // Dispatch after commit, in exit-before-enter order. No registry or
        // Hub guard crosses a VM boundary. Never deliver an old enter after move.
        let mut pending = Vec::new();
        let mut counts = BTreeMap::new();
        for (from, to, kind) in [(&old, &next, "exit"), (&next, &old, "enter")] {
            for (k, &g) in from {
                if to.contains_key(k) {
                    continue;
                }
                let n = counts.entry(g).or_insert(0);
                if *n >= 128 || pending.len() >= 2048 {
                    failed.insert(g);
                    continue;
                }
                *n += 1;
                pending.push((g, k, kind))
            }
        }
        for (g, k, kind) in pending {
            if failed.contains(&g) {
                continue;
            }
            let Some(r) = self.running.values().find(|r| r.lease.0.generation == g) else {
                continue;
            };
            let same = self.handle.map_viewer(k.id).is_some_and(|p| k.current(p));
            let mut args = vec![serde_json::json!(k.handle), serde_json::json!(k.id)];
            if kind == "enter" {
                if !same || !r.lease.0.get(&k.handle).is_ok_and(|v| v.rev == k.rev) {
                    continue;
                }
            } else {
                args.push(serde_json::json!(if same {
                    "outside_or_changed"
                } else {
                    "view_invalidated"
                }));
            }
            if r.vm.dispatch_place(kind, &args).is_err() {
                failed.insert(g);
            }
        }
        let stop: Vec<_> = self
            .running
            .iter()
            .filter(|(_, r)| failed.contains(&r.lease.0.generation))
            .map(|(k, _)| k.clone())
            .collect();
        for name in stop {
            self.stop(&name);
            self.say(format!(
                "[{name}] stopped: area callback or capacity failure"
            ));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::registry::Scope;
    use super::*;
    fn viewer() -> MapViewer {
        MapViewer {
            id: 2,
            session: 3,
            zone: 4,
            view: 1,
            bits: 0,
            pos: Some([-0.5, 0., 0.]),
            driving: false,
            walking: true,
        }
    }
    #[test]
    fn boundary_stale_modes_and_z() {
        let w = World::default();
        let l = w.load("x").unwrap();
        let h =
            l.0.create(Scope::Zone(4), [0.5, 0., 0.], 1., "walk")
                .unwrap();
        let mut p = viewer();
        let (m, _) = gather(&w, &[p]);
        assert_eq!(m.len(), 1);
        w.swap(m);
        p.pos = Some([-1., 0., 0.]);
        assert_eq!(gather(&w, &[p]).0.len(), 1);
        p.view += 1;
        assert!(gather(&w, &[p]).0.is_empty());
        let r = l.0.get(&h).unwrap();
        assert!(!contains(&r, MapViewer { pos: None, ..p }, true));
        assert!(!contains(
            &r,
            MapViewer {
                pos: Some([0., 0., 3.]),
                ..p
            },
            true
        ));
        assert!(!contains(
            &r,
            MapViewer {
                walking: false,
                ..viewer()
            },
            true
        ));
        assert!(!contains(
            &r,
            MapViewer {
                zone: 5,
                ..viewer()
            },
            true
        ));
        assert!(!contains(
            &Record {
                mode: "drive".into(),
                ..r
            },
            viewer(),
            false
        ));
    }
    #[test]
    fn dying_leaves_and_coming_back_enters() {
        for mode in ["walk", "drive", "any"] {
            let w = World::default();
            let l = w.load("x").unwrap();
            l.0.create(Scope::Zone(4), [0.; 3], 5., mode).unwrap();
            let up = MapViewer { driving: mode == "drive", walking: mode != "drive", ..viewer() };
            let dead = MapViewer { pos: None, driving: false, walking: false, ..up };
            for (p, inside) in [(up, 1), (dead, 0), (up, 1)] {
                let (m, _) = gather(&w, &[p]);
                assert_eq!(m.len(), inside, "{mode}");
                w.swap(m);
            }
        }
    }
    #[test]
    fn overflow_not_partial() {
        let w = World::default();
        let l = w.load("x").unwrap();
        for _ in 0..32 {
            l.0.create(Scope::All, [0.; 3], 1., "any").unwrap();
        }
        let v: Vec<_> = (1..=17).map(|id| MapViewer { id, ..viewer() }).collect();
        let (m, f) = gather(&w, &v);
        assert!(m.is_empty());
        assert!(f.contains(&l.0.generation));
    }
}
