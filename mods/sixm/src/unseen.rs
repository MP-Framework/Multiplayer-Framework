//! A missing binding is observable. Rendering, identity and surplus actors aren't.
use super::{BTreeMap, Duration, Instant, Puppet, SHOWN, STALE, Slot, Vector3, View, v3};

const LIMIT: Duration = Duration::from_secs(10);
const GAP: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq)]
struct Sample {
    at: Instant,
    seq: u32,
    pos: [f32; 3],
}

impl Sample {
    fn newest(view: &View, id: u32) -> Option<Self> {
        let (s, at) = view.history.get(&id)?.back()?;
        Some(Self {
            at: *at,
            seq: s.seq,
            pos: s.pos,
        })
    }
}

struct Wait {
    since: Instant,
    last: Instant,
    sample: Sample,
    pending: bool,
}

impl Wait {
    fn due(&self, now: Instant) -> bool {
        now.checked_duration_since(self.last)
            .is_some_and(|d| d <= GAP)
            && now.saturating_duration_since(self.sample.at) <= STALE
            && self.last.saturating_duration_since(self.since) >= LIMIT
    }
}

pub(super) struct Watch {
    waits: BTreeMap<u32, Wait>,
    // Start of reporting and last positive observation, not time to recovery.
    open: Option<(Instant, Instant)>,
    next: Option<Instant>,
    lines: Vec<String>,
}

impl Watch {
    pub(super) const fn new() -> Self {
        Self {
            waits: BTreeMap::new(),
            open: None,
            next: None,
            lines: Vec::new(),
        }
    }

    fn reset(&mut self) {
        *self = Self::new();
    }

    fn end(&mut self) {
        if let Some((start, last)) = self.open.take() {
            self.lines.push(format!(
                "ev=unseen_end why=no_longer_observed secs={}",
                last.saturating_duration_since(start).as_secs()
            ));
        }
    }

    pub(super) fn stop(&mut self) {
        self.waits.clear();
        self.end();
    }

    pub(super) fn forget(&mut self, id: u32) {
        if self.waits.remove(&id).is_some() && !self.waits.values().any(|w| w.due(w.last)) {
            self.end();
        }
    }

    fn waiting(&self, view: &View, id: u32, now: Instant) -> bool {
        view.id.is_some()
            && view.players.contains_key(&id)
            && self
                .waits
                .get(&id)
                .is_some_and(|w| w.due(now) && Sample::newest(view, id) == Some(w.sample))
    }

    fn frame(
        &mut self,
        view: &View,
        here: Option<Vector3>,
        now: Instant,
        players: &BTreeMap<u32, Puppet>,
    ) {
        let (Some(me), Some(here)) = (view.id, here) else {
            return self.stop();
        };
        let mut pending_count = 0;
        let mut empty = 0;
        // Mark by membership, not timestamp: two ticks may have the same Instant.
        self.waits.retain(|id, _| view.players.contains_key(id));
        for &id in view.players.keys() {
            let sample = Sample::newest(view, id).filter(|s| {
                id != me
                    && id != 99
                    && now
                        .checked_duration_since(s.at)
                        .is_some_and(|age| eligible(v3(s.pos).distance(here), age))
            });
            let slot = players.get(&id).map_or(Slot::None, |p| p.ped);
            let (Some(sample), Some(asked)) = (sample, pending(slot)) else {
                self.waits.remove(&id);
                continue;
            };
            let w = self.waits.entry(id).or_insert(Wait {
                since: now,
                last: now,
                sample,
                pending: asked,
            });
            // Joined clears history before its event reaches net::tick. Require
            // overlap even if the new view beats that event to this frame.
            if now.checked_duration_since(w.last).is_none_or(|d| d > GAP)
                || sample
                    .at
                    .checked_duration_since(w.sample.at)
                    .is_none_or(|d| d > STALE)
                || !view.history[&id]
                    .iter()
                    .rev()
                    .any(|(s, t)| *t == w.sample.at && s.seq == w.sample.seq)
            {
                w.since = now;
            }
            w.last = now;
            w.sample = sample;
            w.pending = asked;
            if w.due(now) {
                if w.pending {
                    pending_count += 1;
                } else {
                    empty += 1;
                }
            }
        }
        if pending_count + empty == 0 {
            return self.end();
        }
        if let Some((_, last)) = &mut self.open {
            *last = now;
        } else if self.next.is_none_or(|t| now >= t) {
            self.next = Some(now + GAP);
            self.open = Some((now, now));
            self.lines.push(format!(
                "ev=unseen why=unbound secs=10 pending={pending_count} empty={empty}"
            ));
        }
    }
}

// None means out of scope, NOT visible. Treat vehicle-only states as unknown.
fn pending(slot: Slot) -> Option<bool> {
    match slot {
        Slot::Asked { .. } => Some(true),
        Slot::None | Slot::Failed { .. } | Slot::NotQueued { .. } => Some(false),
        _ => None,
    }
}

fn eligible(distance: f32, age: Duration) -> bool {
    distance.is_finite() && distance <= SHOWN && age <= STALE
}

pub(super) fn sample(view: &View, here: Option<Vector3>, now: Instant) {
    let mut all = super::puppets();
    let super::Puppets {
        watch,
        by_player,
        on,
        ..
    } = &mut *all;
    watch.frame(view, here.filter(|_| *on), now, by_player);
}

// NET is held from snapshot through flush, and every client installation,
// removal and drop resets the watch under NET. Never use process-wide stats::OUT.
pub(crate) fn reset() {
    super::puppets().watch.reset()
}

pub(crate) fn suspend(client: &larp_net::Client) {
    super::puppets().watch.stop();
    flush(client);
}

pub(crate) fn flush(client: &larp_net::Client) {
    let lines = std::mem::take(&mut super::puppets().watch.lines);
    for line in lines {
        client.emit("sixm:stats", vec![line.into()]);
    }
}

pub(crate) fn waiting(view: &View, id: u32) -> bool {
    if crate::tp::busy() {
        return false;
    }
    let all = super::puppets();
    all.on && all.watch.waiting(view, id, Instant::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_mod_api::Guid;

    #[test]
    fn only_known_unbound_and_fresh_nearby() {
        let since = Instant::now();
        let at = Vector3::default();
        assert_eq!(
            pending(Slot::Asked {
                model: 1,
                at,
                before: None,
                since
            }),
            Some(true)
        );
        for slot in [
            Slot::None,
            Slot::Failed { since },
            Slot::NotQueued { since },
        ] {
            assert_eq!(pending(slot), Some(false));
        }
        assert_eq!(
            pending(Slot::Have {
                guid: Guid::NONE,
                model: 1
            }),
            None
        );
        assert!(eligible(SHOWN, STALE));
        assert!(!eligible(f32::NAN, STALE));
        assert!(!eligible(SHOWN + 1.0, STALE));
        assert!(!eligible(0.0, STALE + GAP));
    }

    fn episode() -> (Watch, View, Instant) {
        let start = Instant::now();
        let mut w = Watch::new();
        let mut v = View::default();
        v.id = Some(1);
        for id in [1, 2, 99] {
            v.players.insert(
                id,
                larp_net::PlayerInfo {
                    id,
                    name: String::new(),
                    key: String::new(),
                    fluxer: None,
                },
            );
        }
        for seq in 0..=10 {
            let now = start + Duration::from_secs(seq as u64);
            for id in [1, 2, 99] {
                v.history.entry(id).or_default().push_back((
                    larp_net::PlayerState {
                        seq,
                        ..Default::default()
                    },
                    now,
                ));
            }
            w.frame(&v, Some(Vector3::default()), now, &BTreeMap::new());
            assert_eq!(w.lines.len(), usize::from(seq == 10));
        }
        assert_eq!(
            w.lines[0],
            "ev=unseen why=unbound secs=10 pending=0 empty=1"
        );
        (w, v, start + LIMIT)
    }

    #[test]
    fn sample_not_slot() {
        let (mut w, mut v, t) = episode();
        assert!(w.waiting(&v, 2, t));
        let mut state = v.history[&2].back().unwrap().0;
        state.pos[0] = SHOWN + 1.;
        v.history.get_mut(&2).unwrap().push_back((state, t));
        assert!(!w.waiting(&v, 2, t));
        w.frame(&v, Some(Vector3::default()), t, &BTreeMap::new());
        assert_eq!(w.lines.len(), 2);
        assert!(w.waits.is_empty());
    }

    #[test]
    fn suspension_purge_rejoin_gap_and_client_replacement() {
        for path in 0..6 {
            let (mut w, mut v, t) = episode();
            let now = t + if path == 3 { GAP + GAP } else { Duration::ZERO };
            match path {
                0 => w.stop(),
                1 => w.forget(2),
                2 => w.frame(&v, None, now, &BTreeMap::new()),
                4 => {
                    v.history.clear();
                    v.history
                        .entry(2)
                        .or_default()
                        .push_back((Default::default(), now));
                }
                5 => v.players.clear(),
                _ => {}
            }
            w.frame(&v, Some(Vector3::default()), now, &BTreeMap::new());
            assert!(!w.waiting(&v, 2, now));
            assert_eq!(w.lines.len(), 2);
            assert_eq!(w.lines[1], "ev=unseen_end why=no_longer_observed secs=0");
            w.reset();
            assert!(w.lines.is_empty() && w.waits.is_empty() && w.next.is_none());
        }
        let (mut w, v, t) = episode();
        w.reset();
        assert!(w.lines.is_empty() && !w.waiting(&v, 2, t));
    }
}
