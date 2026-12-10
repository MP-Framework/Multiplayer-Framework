//! Engine-owned map markers for the playerblips resource. Lua gets no handles,
//! position input or ability to draw arbitrary map marks.
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use larp_mod_api::{Args, Mod, Vector3, game, natives as n};
use larp_net::View;

pub(crate) const RESOURCE: &str = "playerblips";
const RADIUS: f32 = 180.0;
const STALE: Duration = Duration::from_secs(2);
const UPDATE_INTERVAL: Duration = Duration::from_millis(250);
const MAX_MARKERS: usize = 16;
const ADD_PER_UPDATE: usize = 3;
// The title's own positional marker (RVA 0x3b44bd7) adds both
// modifiers immediately after creation (RVAs 0x3b44bec and 0x3b44bfc).
const STYLE: u32 = 0x9a7f_b0bf;
const MODIFIERS: [u32; 2] = [0x6097_d231, 0x89d6_9af9];

fn apply_title_modifiers(mut apply: impl FnMut(u32) -> bool) -> bool {
    let mut ok = true;
    for h in MODIFIERS {
        ok &= apply(h);
    }
    ok
}
type Pos = [f32; 3];

fn valid(pos: Pos) -> bool {
    pos.into_iter()
        .all(|c| c.is_finite() && c.abs() < 100_000.0)
}
fn d2(a: Pos, b: Pos) -> f32 {
    a.into_iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum()
}
fn nearby(view: &View, here: Pos, now: Instant) -> Vec<(u32, Pos)> {
    let Some(me) = view.id.filter(|&id| id != 0) else {
        return Vec::new();
    };
    if !valid(here) {
        return Vec::new();
    }
    let mut out: Vec<_> = view
        .states
        .iter()
        .filter_map(|(&id, &(state, received))| {
            // Membership and position must both still be in the local server view.
            if id == 0
                || id == me
                || !view.players.contains_key(&id)
                || now.saturating_duration_since(received) > STALE
                || !valid(state.pos)
            {
                return None;
            }
            let distance = d2(here, state.pos);
            (distance <= RADIUS * RADIUS).then_some((distance, id, state.pos))
        })
        .collect();
    out.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    out.into_iter()
        .take(MAX_MARKERS)
        .map(|(_, id, pos)| (id, pos))
        .collect()
}

trait Backend {
    fn add(&mut self, pos: Pos) -> Option<i32>;
    fn exists(&self, handle: i32) -> bool;
    fn configure(&mut self, _handle: i32) -> bool {
        true
    }
    fn move_to(&mut self, handle: i32, pos: Pos) -> bool;
    fn remove(&mut self, handle: i32);
}

struct Native<'a>(&'a Mod);
fn vec(pos: Pos) -> Vector3 {
    Vector3::new(pos[0], pos[1], pos[2])
}
impl Backend for Native<'_> {
    fn add(&mut self, pos: Pos) -> Option<i32> {
        let h = self
            .0
            .call(
                n::BLIP_ADD_FOR_COORDS,
                &Args::new().int(STYLE as i32).vector(vec(pos)),
            )?
            .int();
        (h != 0 && self.exists(h)).then_some(h)
    }
    fn configure(&mut self, handle: i32) -> bool {
        apply_title_modifiers(|hash| {
            self.0
                .call(n::BLIP_ADD_MODIFIER, &Args::new().int(handle).hash(hash))
                .is_some_and(|r| r.bool())
        })
    }
    fn exists(&self, handle: i32) -> bool {
        self.0
            .call(n::DOES_BLIP_EXIST, &Args::new().int(handle))
            .is_some_and(|r| r.bool())
    }
    fn move_to(&mut self, handle: i32, pos: Pos) -> bool {
        self.0
            .call(
                n::SET_BLIP_COORDS,
                &Args::new().int(handle).vector(vec(pos)),
            )
            .is_some_and(|r| r.bool())
    }
    fn remove(&mut self, mut handle: i32) {
        if self.exists(handle) {
            // The title dereferences and clears a writable 32-bit handle.
            let _ = self.0.call(n::REMOVE_BLIP, &Args::new().ptr(&mut handle));
        }
    }
}

pub(crate) fn supported(m: &Mod) -> bool {
    [
        n::BLIP_ADD_FOR_COORDS,
        n::BLIP_ADD_MODIFIER,
        n::SET_BLIP_COORDS,
        n::DOES_BLIP_EXIST,
        n::REMOVE_BLIP,
    ]
    .into_iter()
    .all(|hash| m.native_exists(hash))
}

struct Marker {
    handle: i32,
    pos: Pos,
}
#[derive(Default)]
pub(crate) struct PlayerBlips {
    live: BTreeMap<u32, Marker>,
    last: Option<Instant>,
    targets: usize,
    add_failed: u32,
    modifiers_failed: u32,
}
impl PlayerBlips {
    fn drop_all(&mut self, engine: &mut impl Backend) {
        for (_, marker) in std::mem::take(&mut self.live) {
            engine.remove(marker.handle);
        }
        self.last = None;
        self.targets = 0;
    }
    pub(crate) fn report(&self, m: &Mod, enabled: bool) -> String {
        format!(
            "Player blips: {} | natives {} | nearby {} | live {} | create failed {} | modifiers failed {}",
            if enabled { "on" } else { "off" },
            if supported(m) { "ready" } else { "missing" },
            self.targets,
            self.live.len(),
            self.add_failed,
            self.modifiers_failed
        )
    }
    pub(crate) fn clear(&mut self, m: &Mod) {
        self.drop_all(&mut Native(m));
    }

    fn reconcile(&mut self, target: &[(u32, Pos)], engine: &mut impl Backend) {
        self.targets = target.len().min(MAX_MARKERS);
        self.live.retain(|id, marker| {
            if target.iter().any(|(other, _)| other == id) {
                engine.exists(marker.handle)
            } else {
                engine.remove(marker.handle);
                false
            }
        });
        let mut budget = ADD_PER_UPDATE;
        for &(id, pos) in target.iter().take(MAX_MARKERS) {
            if let Some(marker) = self.live.get_mut(&id) {
                if d2(marker.pos, pos) >= 0.1225 && engine.move_to(marker.handle, pos) {
                    marker.pos = pos;
                }
            } else if budget > 0 {
                budget -= 1;
                if let Some(handle) = engine.add(pos) {
                    if !engine.configure(handle) {
                        self.modifiers_failed = self.modifiers_failed.saturating_add(1);
                    }
                    self.live.insert(id, Marker { handle, pos });
                } else {
                    self.add_failed = self.add_failed.saturating_add(1);
                }
            }
        }
    }

    pub(crate) fn tick(&mut self, m: &Mod, enabled: bool, view: Option<&View>) {
        let Some(view) = view.filter(|v| enabled && v.id.is_some() && !crate::tp::busy()) else {
            self.clear(m);
            return;
        };
        let now = Instant::now();
        if self
            .last
            .is_some_and(|prev| now.saturating_duration_since(prev) < UPDATE_INTERVAL)
        {
            return;
        }
        self.last = Some(now);
        let Some(here) = game::player_ped(m).and_then(|me| game::coords(m, me)) else {
            self.clear(m);
            return;
        };
        let targets = nearby(view, [here.x, here.y, here.z], now);
        self.reconcile(&targets, &mut Native(m));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_net::{PlayerInfo, PlayerState};
    #[test]
    fn applies_both_title_modifiers_even_if_the_first_fails() {
        let mut applied = Vec::new();
        assert!(!apply_title_modifiers(|h| {
            applied.push(h);
            h != 0x6097_d231
        }));
        assert_eq!(applied, [0x6097_d231, 0x89d6_9af9]);
    }
    #[derive(Default)]
    struct Mock {
        next: i32,
        handles: BTreeMap<i32, Pos>,
        moved: usize,
        removed: usize,
        configured: Vec<i32>,
    }
    impl Backend for Mock {
        fn add(&mut self, pos: Pos) -> Option<i32> {
            self.next += 1;
            self.handles.insert(self.next, pos);
            Some(self.next)
        }
        fn configure(&mut self, id: i32) -> bool {
            self.configured.push(id);
            true
        }
        fn exists(&self, id: i32) -> bool {
            self.handles.contains_key(&id)
        }
        fn move_to(&mut self, id: i32, pos: Pos) -> bool {
            let Some(old) = self.handles.get_mut(&id) else {
                return false;
            };
            *old = pos;
            self.moved += 1;
            true
        }
        fn remove(&mut self, id: i32) {
            if self.handles.remove(&id).is_some() {
                self.removed += 1;
            }
        }
    }

    #[test]
    fn radar_targets_only_fresh_nearby_remote_players_and_caps_the_list() {
        let now = Instant::now();
        let mut v = View {
            id: Some(1),
            ..View::default()
        };
        for id in 1..=25 {
            if id != 5 {
                v.players.insert(
                    id,
                    PlayerInfo {
                        id,
                        name: String::new(),
                        key: String::new(),
                    },
                );
            }
            let pos = match id {
                2 => [RADIUS + 1.0, 0.0, 0.0],
                3 => [f32::NAN, 0.0, 0.0],
                _ => [id as f32, 0.0, 0.0],
            };
            let t = if id == 4 {
                now - STALE - Duration::from_millis(1)
            } else {
                now
            };
            v.states.insert(
                id,
                (
                    PlayerState {
                        pos,
                        ..PlayerState::default()
                    },
                    t,
                ),
            );
        }
        let targets = nearby(&v, [0.0; 3], now);
        assert_eq!(targets.len(), MAX_MARKERS);
        assert_eq!(targets[0].0, 6);
        assert_eq!(targets[15].0, 21);
        v.id = None;
        assert!(nearby(&v, [0.0; 3], now).is_empty());
    }

    #[test]
    fn markers_update_in_place_and_disappear_on_leave_or_clear() {
        let mut engine = Mock::default();
        let mut tracker = PlayerBlips::default();
        let target = [(2, [1.0; 3]), (3, [2.0; 3])];
        tracker.reconcile(&target, &mut engine);
        tracker.reconcile(&target, &mut engine);
        assert_eq!((engine.next, engine.moved), (2, 0));
        assert_eq!(engine.configured, [1, 2]);
        tracker.reconcile(&[(2, [2.0; 3])], &mut engine);
        assert_eq!((engine.next, engine.moved, engine.removed), (2, 1, 1));
        tracker.drop_all(&mut engine);
        assert!(engine.handles.is_empty());
        assert_eq!(engine.removed, 2);
    }

    #[test]
    fn creation_budget_and_expired_game_handles() {
        let mut engine = Mock::default();
        let mut tracker = PlayerBlips::default();
        let targets: Vec<_> = (1..=MAX_MARKERS as u32)
            .map(|i| (i, [i as f32; 3]))
            .collect();
        tracker.reconcile(&targets, &mut engine);
        assert_eq!(engine.next as usize, ADD_PER_UPDATE);
        engine.handles.remove(&1);
        tracker.reconcile(&targets, &mut engine);
        assert!(tracker.live[&1].handle > ADD_PER_UPDATE as i32);
        assert!(tracker.live.len() < MAX_MARKERS);
    }
}
