//! Position remote player IDs without changing the LARP host or protocol.
//! All game queries stay on the mod tick; the Windows overlay owns only pixels.

use larp_mod_api::{Mod, Vector3, game, natives as n, Args};
use larp_net::View;
use std::time::{Duration, Instant};

const MAX: usize = 8;
const RANGE: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Tag { id: u32, x: f32, y: f32 }

fn remote(local: Option<u32>, id: u32, loopback: bool) -> bool {
    local.is_some_and(|me| me != id) && id != 0 && !loopback
}
fn projected(x: f32, y: f32) -> bool {
    (0.04..=0.96).contains(&x) && (0.08..=0.96).contains(&y)
}

#[cfg(windows)]
pub(crate) fn clear() { windows_overlay::publish(Vec::new()); }
#[cfg(not(windows))]
pub(crate) fn clear() {}

#[cfg(windows)]
pub(crate) fn stop() { windows_overlay::stop(); }
#[cfg(not(windows))]
pub(crate) fn stop() {}

#[cfg(windows)]
pub(crate) fn draw(m: &Mod, view: &View) {
    let Some(me) = game::player_ped(m) else { return clear() };
    let Some(here) = game::coords(m, me) else { return clear() };
    if view.id.is_none() || !crate::world::screen_faded_in(m) { return clear() }
    let now = Instant::now();
    let mut nearby: Vec<_> = crate::puppets::plate_guids().into_iter().filter_map(|(id,guid)| {
        let peer = view.players.get(&id)?;
        if guid == me || !remote(view.id, id, id == 99 && peer.key == "00000000") { return None; }
        let (state, at) = view.states.get(&id)?;
        let [x,y,z] = state.pos;
        let distance = here.distance(Vector3::new(x,y,z));
        (distance <= RANGE && now.saturating_duration_since(*at) <= Duration::from_secs(2)).then_some((distance,id,guid))
    }).collect();
    nearby.sort_unstable_by(|a,b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut tags = Vec::with_capacity(MAX);
    // Bound the native budget, including when all nearby players are off screen.
    for (_,id,guid) in nearby.into_iter().take(MAX) {
        if !m.call(n::IS_ENTITY_ON_SCREEN, &Args::new().guid(guid)).is_some_and(|r| r.bool())
            || !m.call(n::IS_ENTITY_OCCLUDED, &Args::new().guid(guid)).is_some_and(|r| !r.bool()) { continue; }
        let Some(at) = game::coords(m, guid) else { continue };
        let head = Vector3::new(at.x, at.y, at.z + 1.12);
        let (mut x,mut y) = (f32::NAN,f32::NAN);
        let visible = m.call(n::GET_SCREEN_COORD_FROM_WORLD_COORD, &Args::new().vector(head).ptr(&mut x).ptr(&mut y))
            .is_some_and(|r| r.bool());
        if visible && projected(x,y) { tags.push(Tag{id,x,y}); }
    }
    windows_overlay::publish(tags);
}

#[cfg(not(windows))]
pub(crate) fn draw(_: &Mod, _: &View) {}

#[cfg(windows)]
#[path = "nameplate_window.rs"]
mod windows_overlay;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_connected_remote_players() {
        assert!(remote(Some(2), 3, false));
        assert!(!remote(Some(2), 2, false));
        assert!(!remote(Some(2), 99, true));
        assert!(!remote(None, 3, false));
        assert!(!remote(Some(2), 0, false));
    }
    #[test]
    fn projection_rejects_edges_and_invalid_returns() {
        assert!(projected(0.5, 0.5));
        assert!(!projected(f32::NAN, 0.5));
        assert!(!projected(0.5, f32::INFINITY));
        assert!(!projected(1.1, 0.5));
        assert!(!projected(0.5, 0.02));
    }
}
