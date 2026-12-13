//! Cutscenes are watched alone. In story mode, while the game shows one (its
//! own camera is off the screen, or the screen is faded out), the server keeps
//! us in a zone of our own: no one else's character or car is in it, and ours
//! is in no one else's. Two players froze together at a mission's failure
//! cutscene (2026-12-08), which this is meant to keep apart.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use larp_mod_api::{Args, Mod, natives as n};
use larp_net::Client;

use crate::{story, world};

/// How long the game has to be back to normal before we are.
const BACK: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Scene {
    alone: bool,
    last_seen: Option<Instant>,
}

static SCENE: Mutex<Scene> = Mutex::new(Scene { alone: false, last_seen: None });

/// A new connection starts with the others.
pub fn reset() {
    *SCENE.lock().unwrap_or_else(PoisonError::into_inner) = Scene::default();
}

fn is(m: &Mod, native: u64) -> Option<bool> {
    m.call(native, &Args::new()).map(|r| r.bool())
}

pub(crate) fn alone() -> bool {
    SCENE.lock().unwrap_or_else(PoisonError::into_inner).alone
}

pub fn tick(m: &Mod, client: &Client) {
    if !story::active(m) {
        return;
    }
    let watching = !world::screen_faded_in(m)
        || (is(m, n::IS_GAMEPLAY_CAM_RENDERING) == Some(false) && is(m, n::IS_CINEMATIC_CAM_RENDERING) == Some(false));
    let mut s = SCENE.lock().unwrap_or_else(PoisonError::into_inner);
    if watching {
        s.last_seen = Some(Instant::now());
    }
    let alone = s.last_seen.is_some_and(|at| at.elapsed() < BACK);
    if alone != s.alone {
        s.alone = alone;
        crate::far_cars::clear(m);
        client.emit("sixm:scene", vec![alone.into()]);
        m.log(if alone { "scene: a cutscene; on our own" } else { "scene: over; back with the others" });
    }
}
