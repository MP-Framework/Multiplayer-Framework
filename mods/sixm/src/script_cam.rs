//! A camera a client script holds still: `camera.set(at, look, fov?, ms?)`
//! and `camera.clear(ms?)`, for a character screen, a shop's mirror or a
//! scene. One at a time, owned by the resource that set it, gone when it
//! stops.
//!
//! It is a script camera of the same kind as the sky camera's
//! ([`crate::sky_cam`]), made and shown the same way, with the title's ready
//! byte set around each camera call ([`with_ready`]). While a script holds
//! it, it wins: a teleport goes without the sky camera, and the killer
//! camera stays off. One of those already up is let finish first: the
//! script's camera shows once it is gone.
//!
//! The game loads the world around the player, not around a camera: a
//! script keeps its camera near them.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use larp_mod_api::{Mod, script::camera};

use crate::script_markers::joaat;
use crate::sky_cam::{Shot, apply, mix, smooth, turn, view, with_ready};

/// The longest ease a script may ask for.
pub const LONGEST_EASE_MS: u32 = 10_000;
/// The field of view without one asked for, and the range one may be in.
pub const FOV: f32 = 50.0;
pub const FOV_RANGE: (f32, f32) = (5.0, 130.0);
/// How far the camera may be from where it looks.
const FARTHEST_LOOK: f32 = 500.0;

#[derive(Clone, Copy, Debug)]
struct Held {
    /// The game's handle, once made.
    cam: Option<i32>,
    /// Whether it is the one shown.
    shown: bool,
    /// Where it eases from (the shot it had), where to, and over how long.
    from: Option<Shot>,
    to: Shot,
    fov: f32,
    ease: Duration,
    since: Instant,
}

#[derive(Debug)]
struct State {
    owner: String,
    held: Option<Held>,
    /// Cameras let go of: handed back to the game's at the next tick, and
    /// gone once the ease is over.
    leaving: Vec<Leave>,
}

#[derive(Clone, Copy, Debug)]
struct Leave {
    cam: Option<i32>,
    shown: bool,
    ease: Duration,
    /// When it was handed back; none yet.
    handed: Option<Instant>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shot at `at` looking at `look`: heading 0 looks north (+y), turning
/// counter-clockwise, as the game's are; pitch is up from level.
pub(crate) fn aim(at: [f32; 3], look: [f32; 3]) -> Option<Shot> {
    let (dx, dy, dz) = (look[0] - at[0], look[1] - at[1], look[2] - at[2]);
    let level = dx.hypot(dy);
    let far = level.hypot(dz);
    if !(0.05..=FARTHEST_LOOK).contains(&far) || ![at[0], at[1], at[2]].iter().all(|c| c.is_finite() && c.abs() < 100_000.0) {
        return None;
    }
    Some(Shot { pos: at, pitch: dz.atan2(level), heading: (-dx).atan2(dy) })
}

/// `t` of the way from `a` to `b`, eased.
fn between(a: Shot, b: Shot, t: f32) -> Shot {
    let k = smooth(t.clamp(0.0, 1.0));
    Shot {
        pos: [mix(a.pos[0], b.pos[0], k), mix(a.pos[1], b.pos[1], k), mix(a.pos[2], b.pos[2], k)],
        pitch: mix(a.pitch, b.pitch, k),
        heading: turn(a.heading, b.heading, k),
    }
}

/// Whether a script holds the camera now (shown or waiting for its turn).
pub fn held() -> bool {
    state().as_ref().is_some_and(|s| s.held.is_some())
}

/// The resource that holds it.
pub fn owner() -> Option<String> {
    state().as_ref().filter(|s| s.held.is_some()).map(|s| s.owner.clone())
}

/// `owner` asks for the camera at `at` looking at `look`. Another resource's
/// camera is taken over. With `ease`, it moves there from where it is (or
/// from the game's view) over that long.
pub fn set(m: &Mod, owner: &str, at: [f32; 3], look: [f32; 3], fov: Option<f32>, ease: Duration) -> Result<(), String> {
    if !crate::sky_cam::ready_known() {
        return Err("not this game build's camera set-up".into());
    }
    let to = aim(at, look).ok_or("not a place to look from (at most 500 m from what it looks at)")?;
    let fov = fov.unwrap_or(FOV);
    if !(FOV_RANGE.0..=FOV_RANGE.1).contains(&fov) {
        return Err("fov is 5 to 130".into());
    }
    crate::killer_cam::stop(m);
    let now = Instant::now();
    let mut s = state();
    let s = s.get_or_insert_with(|| State { owner: owner.to_owned(), held: None, leaving: Vec::new() });
    s.owner = owner.to_owned();
    let (cam, shown, from) = match s.held {
        Some(h) => (h.cam, h.shown, h.shown.then(|| current(&h, now))),
        None => (None, false, None),
    };
    s.held = Some(Held { cam, shown, from, to, fov, ease, since: now });
    Ok(())
}

/// Where `h` is `now`.
fn current(h: &Held, now: Instant) -> Shot {
    match h.from {
        Some(from) if !h.ease.is_zero() => between(from, h.to, now.duration_since(h.since).as_secs_f32() / h.ease.as_secs_f32()),
        _ => h.to,
    }
}

/// Back to the game's camera, over `ease`. False: `owner` held none.
pub fn clear(owner: &str, ease: Duration) -> bool {
    let mut s = state();
    let Some(st) = s.as_mut().filter(|s| s.owner == owner && s.held.is_some()) else { return false };
    let h = st.held.take().expect("held");
    st.leaving.push(Leave { cam: h.cam, shown: h.shown, ease, handed: None });
    true
}

/// Its resource stops: back to the game's camera at once.
pub fn release(owner: &str) {
    clear(owner, Duration::ZERO);
}

/// Back to the game's camera at once and the camera gone; for sixm
/// unloading too.
pub fn stop(m: &Mod) {
    let Some(s) = state().take() else { return };
    with_ready(|| {
        if let Some(h) = s.held {
            if h.shown {
                let _ = camera::render_script_cams(m, false, false, 0, true, false, 0);
            }
            if let Some(cam) = h.cam {
                let _ = camera::destroy_cam(m, cam, false);
            }
        }
        for l in s.leaving {
            if l.shown && l.handed.is_none() {
                let _ = camera::render_script_cams(m, false, false, 0, true, false, 0);
            }
            if let Some(cam) = l.cam {
                let _ = camera::destroy_cam(m, cam, false);
            }
        }
    });
}

pub fn tick(m: &Mod) {
    let now = Instant::now();
    let mut s = state();
    let Some(st) = s.as_mut() else { return };
    let showing = st.held.is_some_and(|h| h.shown);
    st.leaving.retain_mut(|l| {
        let Some(at) = l.handed else {
            // A new camera already shown took the view over: nothing to hand back.
            if l.shown && !showing {
                let ms = l.ease.as_millis() as i32;
                with_ready(|| camera::render_script_cams(m, false, ms > 0, ms, true, false, 0));
            }
            l.handed = Some(now);
            return true;
        };
        if now.duration_since(at) < l.ease + Duration::from_millis(100) {
            return true;
        }
        if let Some(cam) = l.cam {
            with_ready(|| camera::destroy_cam(m, cam, false));
        }
        false
    });
    let Some(h) = st.held.as_mut() else { return };
    // The sky camera of a teleport or a switch that was already up goes
    // first; then this one.
    if crate::sky_cam::busy() {
        h.shown = false;
        return;
    }
    if h.cam.is_none_or(|cam| with_ready(|| camera::does_cam_exist(m, cam)).flatten() != Some(true)) {
        let cam = with_ready(|| camera::create_camera(m, joaat("DEFAULT_SCRIPTED_CAMERA") as i32, true))
            .flatten()
            .unwrap_or(-1);
        if cam == -1 || cam == 0 {
            return; // again next tick
        }
        h.cam = Some(cam);
        h.shown = false;
    }
    let cam = h.cam.expect("made");
    if !h.shown {
        // First shown: from the game's own view, eased if asked.
        let ms = h.ease.as_millis() as i32;
        h.from = if ms > 0 { view(m) } else { None };
        h.since = now;
        apply(m, cam, h.from.unwrap_or(h.to));
        with_ready(|| {
            let _ = camera::set_cam_fov(m, cam, h.fov);
            let _ = camera::set_cam_active(m, cam, true);
            let _ = camera::render_script_cams(m, true, false, 0, true, false, 0);
        });
        h.shown = true;
        return;
    }
    let shot = current(h, now);
    apply(m, cam, shot);
    with_ready(|| camera::set_cam_fov(m, cam, h.fov));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn it_looks_the_way_the_games_headings_go() {
        // North (+y) is heading 0, west (-x) a quarter turn counter-clockwise.
        let north = aim([0.0, 0.0, 0.0], [0.0, 10.0, 0.0]).unwrap();
        assert!(close(north.heading, 0.0) && close(north.pitch, 0.0));
        assert!(close(aim([0.0; 3], [-10.0, 0.0, 0.0]).unwrap().heading, FRAC_PI_2));
        assert!(close(aim([0.0; 3], [10.0, 0.0, 0.0]).unwrap().heading, -FRAC_PI_2));
        assert!(close(aim([0.0; 3], [0.0, -10.0, 0.0]).unwrap().heading.abs(), PI));
        // The killer camera's side: looking back at `at` from `eye`.
        let (at, eye) = ([3.0, 4.0, 0.0], [7.0, 1.0, 0.0]);
        let back = crate::killer_cam::side(at, eye, 0.0) + PI;
        let mine = aim(eye, at).unwrap().heading;
        assert!(close((mine - back).sin(), 0.0) && (mine - back).cos() > 0.0);
    }

    #[test]
    fn it_looks_up_and_down() {
        let down = aim([0.0, 0.0, 10.0], [0.0, 10.0, 0.0]).unwrap();
        assert!(close(down.pitch, -PI / 4.0));
        assert!(aim([0.0, 0.0, 0.0], [0.0, 0.0, 5.0]).unwrap().pitch > 1.5);
    }

    #[test]
    fn it_refuses_what_it_cannot_aim() {
        assert!(aim([1.0, 1.0, 1.0], [1.0, 1.0, 1.0]).is_none(), "nowhere to look");
        assert!(aim([0.0; 3], [600.0, 0.0, 0.0]).is_none(), "too far");
        assert!(aim([f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0]).is_none());
        assert!(aim([200_000.0, 0.0, 0.0], [200_001.0, 0.0, 0.0]).is_none());
    }

    #[test]
    fn an_ease_goes_from_where_it_was_to_where_it_is_asked() {
        let a = Shot { pos: [0.0, 0.0, 0.0], pitch: 0.0, heading: 3.0 };
        let b = Shot { pos: [10.0, 0.0, 2.0], pitch: -0.5, heading: -3.0 };
        let start = between(a, b, 0.0);
        let end = between(a, b, 1.0);
        let past = between(a, b, 3.0);
        assert!(close(start.pos[0], 0.0) && close(end.pos[0], 10.0) && close(past.pos[2], 2.0));
        assert!(close(end.pitch, -0.5));
        // The short way round, across the back.
        let half = between(a, b, 0.5).heading;
        assert!(half.abs() > 3.0, "{half}");
    }
}
