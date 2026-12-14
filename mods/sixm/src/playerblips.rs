//! Engine-owned map markers for the playerblips resource. Lua gets no handles,
//! position input or ability to draw arbitrary map marks.
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use larp_mod_api::{Args, Mod, Vector3, natives as n};
use larp_net::View;

pub(crate) const RESOURCE: &str = "playerblips";
// Distant peers send positions about once a second; tolerate a few lost updates.
const STALE: Duration = Duration::from_secs(5);
const UPDATE_INTERVAL: Duration = Duration::from_millis(250);
const MAX_MARKERS: usize = 64;
const ADD_PER_UPDATE: usize = 3;
/// `blip_style_companion`: one of the styles the pause map's Personal list
/// takes (its filter looks for a listed style among all those a marker has,
/// title+0x2A72CC0), so a player has a row there to pick and cycle to. Alone
/// it is teal and sticks to the edge of the minimap.
const STYLE: u32 = 0x1936_5607;
/// `blip_style_friendly` on top: a blue dot, only on the maps themselves.
const LOOK: u32 = 0xfaab_68a9;
/// `(handle, text)`: the label shown when the marker is pointed at.
const SET_LABEL: u64 = 0x6D50_6409_F43F_5177;

/// The text object [`SET_LABEL`] reads (title+0x2055010): at +18h a provider
/// whose fourth method gives the C string, which the title copies.
#[repr(C)]
struct Provider {
    methods: *const [usize; 4],
    text: *const std::ffi::c_char,
}
extern "system" fn provided(this: *const Provider, _: u64) -> *const std::ffi::c_char {
    // SAFETY: the title calls it with the provider `label` gave it.
    unsafe { (*this).text }
}

/// A name as a label: the title reads `~` and `<` as markup.
pub(crate) fn label_text(name: &str) -> String {
    let t: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '~' | '<' | '>')).take(32).collect();
    let t = t.trim();
    if t.is_empty() { "Player".to_owned() } else { t.to_owned() }
}

pub(crate) fn label(m: &Mod, handle: i32, name: &str) -> bool {
    let Ok(text) = std::ffi::CString::new(label_text(name)) else { return false };
    let methods = [0, 0, 0, provided as *const () as usize];
    let provider = Provider { methods: &methods, text: text.as_ptr() };
    let mut object = [0u64, 0, 0, &raw const provider as u64];
    m.call(SET_LABEL, &Args::new().int(handle).ptr(object.as_mut_ptr())).is_some()
}

type Pos = [f32; 3];

fn valid(pos: Pos) -> bool {
    pos.into_iter()
        .all(|c| c.is_finite() && c.abs() < 100_000.0)
}
fn d2(a: Pos, b: Pos) -> f32 {
    a.into_iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum()
}
fn map_targets(view: &View, now: Instant) -> Vec<(u32, Pos)> {
    let Some(me) = view.id.filter(|&id| id != 0) else {
        return Vec::new();
    };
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
            Some((id, state.pos))
        })
        .collect();
    // Stable admission, independent of distance or local ped availability.
    out.sort_unstable_by_key(|&(id, _)| id);
    out.truncate(MAX_MARKERS);
    out
}

trait Backend {
    fn add(&mut self, pos: Pos) -> Option<i32>;
    fn exists(&self, handle: i32) -> bool;
    fn name(&mut self, _handle: i32, _player: u32) -> bool {
        true
    }
    fn move_to(&mut self, handle: i32, pos: Pos) -> bool;
    fn remove(&mut self, handle: i32);
}

struct Native<'a>(&'a Mod, Option<&'a View>);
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
        if h == 0 || !self.exists(h) {
            return None;
        }
        let _ = self.0.call(n::BLIP_ADD_MODIFIER, &Args::new().int(h).int(LOOK as i32));
        Some(h)
    }
    fn name(&mut self, handle: i32, player: u32) -> bool {
        self.1.and_then(|v| v.players.get(&player)).is_some_and(|p| label(self.0, handle, &p.name))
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
        SET_LABEL,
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
    names_failed: u32,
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
            "Player blips: {} | natives {} | targets {} | live {} | create failed {} | names failed {} | {}",
            if enabled { "on" } else { "off" },
            if supported(m) { "ready" } else { "missing" },
            self.targets,
            self.live.len(),
            self.add_failed,
            self.names_failed,
            crate::map_visibility::report()
        )
    }
    /// Removes them all, the map up or not: for when no later tick would.
    pub(crate) fn clear(&mut self, m: &Mod) {
        self.drop_all(&mut Native(m, None));
    }
    /// Removes them all, once the map is down ([`Self::tick`] comes back here).
    pub(crate) fn retire(&mut self, m: &Mod) {
        if !self.live.is_empty() && !crate::map_visibility::open() {
            self.clear(m);
        }
    }

    /// With `map_open` markers only move: a player who went keeps theirs and
    /// one who came gets theirs once it is closed. The map's list loses its
    /// highlight and its place when a row is added or removed, and keeps
    /// showing the name of a picked marker that is gone.
    fn reconcile(&mut self, target: &[(u32, Pos)], map_open: bool, engine: &mut impl Backend) {
        self.targets = target.len().min(MAX_MARKERS);
        self.live.retain(|id, marker| {
            if target.iter().any(|(other, _)| other == id) {
                engine.exists(marker.handle)
            } else if map_open {
                true
            } else {
                engine.remove(marker.handle);
                false
            }
        });
        let mut budget = if map_open { 0 } else { ADD_PER_UPDATE };
        for &(id, pos) in target.iter().take(MAX_MARKERS) {
            if let Some(marker) = self.live.get_mut(&id) {
                if d2(marker.pos, pos) >= 0.1225 && engine.move_to(marker.handle, pos) {
                    marker.pos = pos;
                }
            } else if budget > 0 {
                budget -= 1;
                if let Some(handle) = engine.add(pos) {
                    if !engine.name(handle, id) {
                        self.names_failed = self.names_failed.saturating_add(1);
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
            self.retire(m);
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
        let targets = map_targets(view, now);
        self.reconcile(&targets, crate::map_visibility::open(), &mut Native(m, Some(view)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_net::{PlayerInfo, PlayerState};
    #[test]
    fn a_label_is_plain_text() {
        assert_eq!(label_text(" a~r~b<i>c\n "), "arbic");
        assert_eq!(label_text("~~"), "Player");
        assert_eq!(label_text(&"x".repeat(99)).len(), 32);
    }
    #[derive(Default)]
    struct Mock {
        next: i32,
        handles: BTreeMap<i32, Pos>,
        moved: usize,
        removed: usize,
        named: Vec<(i32, u32)>,
    }
    impl Backend for Mock {
        fn add(&mut self, pos: Pos) -> Option<i32> {
            self.next += 1;
            self.handles.insert(self.next, pos);
            Some(self.next)
        }
        fn name(&mut self, id: i32, player: u32) -> bool {
            self.named.push((id, player));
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
    fn map_keeps_distant_players_for_five_seconds_and_caps_the_live_roster() {
        let now = Instant::now();
        let mut v = View {
            id: Some(1),
            ..View::default()
        };
        for id in 1..=70 {
            if id != 5 {
                v.players.insert(
                    id,
                    PlayerInfo {
                        id,
                        name: String::new(),
                        key: String::new(),
                        fluxer: None,
                    },
                );
            }
            let pos = match id {
                2 => [8_000.0, 0.0, 0.0],
                3 => [f32::NAN, 0.0, 0.0],
                _ => [id as f32, 0.0, 0.0],
            };
            let t = match id {
                2 => now - Duration::from_secs(5),
                4 => now - Duration::from_millis(5_001),
                _ => now,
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
        let targets = map_targets(&v, now);
        assert_eq!(targets.len(), MAX_MARKERS);
        assert_eq!(targets[0], (2, [8_000.0, 0.0, 0.0]));
        assert_eq!(targets.last().unwrap().0, 68);
        assert!(targets.iter().all(|(id, _)| ![1, 3, 4, 5].contains(id)));
        v.players.remove(&2);
        assert!(!map_targets(&v, now).iter().any(|&(id, _)| id == 2));
        v.id = None;
        assert!(map_targets(&v, now).is_empty());
    }

    #[test]
    fn markers_update_in_place_and_disappear_on_leave_or_clear() {
        let mut engine = Mock::default();
        let mut tracker = PlayerBlips::default();
        let target = [(2, [1.0; 3]), (3, [2.0; 3])];
        tracker.reconcile(&target, false, &mut engine);
        tracker.reconcile(&target, false, &mut engine);
        assert_eq!((engine.next, engine.moved), (2, 0));
        assert_eq!(engine.named, [(1, 2), (2, 3)]);
        tracker.reconcile(&[(2, [2.0; 3])], false, &mut engine);
        assert_eq!((engine.next, engine.moved, engine.removed), (2, 1, 1));
        tracker.drop_all(&mut engine);
        assert!(engine.handles.is_empty());
        assert_eq!(engine.removed, 2);
    }

    #[test]
    fn the_list_stays_as_it_is_while_the_map_is_open() {
        let mut engine = Mock::default();
        let mut tracker = PlayerBlips::default();
        tracker.reconcile(&[(2, [1.0; 3]), (3, [2.0; 3])], false, &mut engine);
        tracker.reconcile(&[(3, [5.0; 3]), (4, [6.0; 3])], true, &mut engine);
        assert_eq!((engine.removed, engine.moved, engine.handles.len()), (0, 1, 2));
        // Back before the map closes: the same marker, not a second one.
        tracker.reconcile(&[(2, [4.0; 3]), (3, [5.0; 3])], true, &mut engine);
        assert_eq!((engine.next, engine.moved), (2, 2));
        tracker.reconcile(&[(3, [5.0; 3]), (4, [6.0; 3])], false, &mut engine);
        assert_eq!((engine.next, engine.removed, engine.handles.len()), (3, 1, 2));
    }

    #[test]
    fn creation_budget_and_expired_game_handles() {
        let mut engine = Mock::default();
        let mut tracker = PlayerBlips::default();
        let targets: Vec<_> = (1..=MAX_MARKERS as u32)
            .map(|i| (i, [i as f32; 3]))
            .collect();
        tracker.reconcile(&targets, false, &mut engine);
        assert_eq!(engine.next as usize, ADD_PER_UPDATE);
        engine.handles.remove(&1);
        tracker.reconcile(&targets, false, &mut engine);
        assert!(tracker.live[&1].handle > ADD_PER_UPDATE as i32);
        assert!(tracker.live.len() < MAX_MARKERS);
    }
}
