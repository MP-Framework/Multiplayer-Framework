use super::registry::{Scope, World};
use larp_net::{
    server::{Handle, MapViewer},
    world::{MAP, Place},
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
impl Scope {
    pub fn visible(&self, p: MapViewer) -> bool {
        match self {
            Self::All => true,
            Self::Zone(z) => *z == p.zone,
            Self::Private {
                player,
                session,
                zone,
                view,
            } => (*player, *session, *zone, *view) == (p.id, p.session, p.zone, p.view),
        }
    }
}
#[derive(Default)]
pub(super) struct Projection {
    last: Option<Instant>,
    sent: BTreeMap<(u32, u64, u64), Vec<Place>>,
}
impl Projection {
    pub fn tick(&mut self, h: &Handle, w: &World) {
        if self
            .last
            .is_some_and(|at| at.elapsed() < Duration::from_millis(500))
        {
            return;
        }
        self.last = Some(Instant::now());
        let peers = h.map_viewers();
        w.retain(|s| !matches!(s, Scope::Private { .. }) || peers.iter().any(|p| s.visible(*p)));
        self.sent
            .retain(|k, _| peers.iter().any(|p| *k == (p.id, p.session, p.view)));
        if !peers.iter().any(|p| p.bits & MAP != 0) {
            return;
        }
        // Logical areas are private to the host, not visual places. Until a
        // visible record kind exists the only eligible snapshot is a reset.
        let records = w.snapshot();

        // At most two 32 KiB pages per peer per second and 64 per pass.
        let mut budget = 64;
        for p in peers.into_iter().filter(|p| p.bits & MAP != 0) {
            let key = (p.id, p.session, p.view);
            let mut page: Vec<_> = records
                .iter()
                .filter(|(_, r)| r.projected() && r.scope.visible(p))
                .map(|(handle, r)| Place {
                    handle: handle.clone(),
                    generation: r.generation,
                    revision: r.rev,
                    pos: r.pos,
                    radius: r.radius,
                    inside: w.inside(handle, p, r.rev),
                })
                .collect();
            if page.len() > 64 {
                page.clear()
            }
            if self.sent.get(&key) == Some(&page) {
                continue;
            }
            if budget == 0 {
                break;
            }
            budget -= 1;
            if h.map_send(p, page.clone()) {
                self.sent.insert(key, page);
            }
        }
    }
}
#[test]
fn return_to_zone_does_not_restore_private_scope() {
    let s = Scope::Private {
        player: 1,
        session: 2,
        view: 3,
        zone: 4,
    };
    let p = MapViewer {
        id: 1,
        session: 2,
        view: 3,
        zone: 4,
        pos: None,
        bits: 0,
        walking: false,
        driving: false,
    };
    assert!(s.visible(p));
    assert!(!s.visible(MapViewer { view: 5, ..p }));
    assert!(!s.visible(MapViewer { session: 7, ..p }));
}
