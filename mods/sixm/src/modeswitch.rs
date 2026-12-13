//! Free roam to story mode and back while the game runs. A switch leaves the
//! server, has the mode taken up ([`story::choose`]: by the free-roam mod or
//! by sixm itself), and has the title load the last save again, as its pause
//! menu does. The title applies the mode's content anew at each load.
//!
//! Between the request and the new world there is nothing to ask about: the
//! title faulted on `DOES_BLIP_EXIST` there (2026-12-12), and larp then keeps
//! that native off for the rest of the run. So the mod does nothing at all
//! until the loading screen has come and gone.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use larp_mod_api::{Args, Mod, game, natives as n};

use larp_net::list::Listed;
use crate::{menu, net, story, world};

/// The name hash of `STORY000_RESUME`: the story's mode again, from the
/// last save.
const RESUME: i32 = 0x1DE0_5EB0;

/// How long the server's things are given to leave the world.
const LEAVE: Duration = Duration::from_secs(1);
/// How long larp has to load the free-roam mod again (it looks every second
/// or so).
const CHOOSE_MOST: Duration = Duration::from_secs(15);
/// How long the title has to put its loading screen up, and to be done.
const START_MOST: Duration = Duration::from_secs(45);
const LOAD_MOST: Duration = Duration::from_secs(240);
/// How long the new world has to be there before we touch it.
const SETTLE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Leaving,
    Choosing,
    Loading { seen: bool, warned: bool, back: Option<Instant> },
}

#[derive(Debug, PartialEq)]
enum Next {
    Wait,
    Done,
    /// The title never began: the old world is still there.
    NotStarted,
    /// It began and did not end in time: cancel the join but keep waiting for a safe world.
    TooLong,
}

struct Switch {
    story: bool,
    step: Step,
    since: Instant,
    /// The server to join in the new world.
    then: Option<Listed>,
}

static SWITCH: Mutex<Option<Switch>> = Mutex::new(None);

fn switch() -> std::sync::MutexGuard<'static, Option<Switch>> {
    SWITCH.lock().unwrap_or_else(PoisonError::into_inner)
}

fn called(story: bool) -> &'static str {
    if story { "story mode" } else { "free roam" }
}

/// The mode as players are told it: free roam is "online" to them.
fn shown(story: bool) -> &'static str {
    if story { "story mode" } else { "online" }
}

/// What a player is told when a switch begins.
fn going(story: bool) -> &'static str {
    if story {
        "switching to story mode"
    } else {
        "going online"
    }
}

/// What a player is told once a switch is done.
fn arrived(story: bool) -> &'static str {
    if story {
        "you are in story mode"
    } else {
        "you are online"
    }
}

/// Whether a switch is on.
pub fn busy() -> bool {
    switch().is_some()
}

/// Starts a switch; `then` is joined once the new world is up.
pub fn begin(m: &Mod, story: bool, then: Option<Listed>) -> Result<String, String> {
    if busy() {
        return Err("already switching".into());
    }
    net::leave_for_good(m);
    // A join still being let in is over: its "Joining..." never answers.
    crate::menu::forget_join();
    crate::free_save::coming(Some(story));
    *switch() = Some(Switch { story, step: Step::Leaving, since: Instant::now(), then });
    m.log(&format!("mode: switching to {}", called(story)));
    crate::ui::notify(&m, &format!("sixm: {}; the game loads your last save", going(story)), 8000);
    Ok(format!("{}: the game loads your last save", going(story)))
}

/// What the loading screen says about a reload asked for `waited` ago.
fn loading(step: &mut Step, waited: Duration, now: Instant, screen_up: bool, world_up: bool) -> Next {
    let Step::Loading { seen, warned, back } = step else { return Next::Wait };
    *seen |= screen_up;
    if !*seen {
        return if waited >= START_MOST { Next::NotStarted } else { Next::Wait };
    }
    if screen_up || !world_up {
        *back = None;
        if waited >= LOAD_MOST && !*warned {
            *warned = true;
            return Next::TooLong;
        }
        return Next::Wait;
    }
    if now.duration_since(*back.get_or_insert(now)) >= SETTLE { Next::Done } else { Next::Wait }
}

/// Takes the switch on. True: there is no world to speak of, so the rest of
/// the mod's tick is left out.
pub fn tick(m: &Mod) -> bool {
    let mut guard = switch();
    let Some(s) = guard.as_mut() else { return false };
    let waited = s.since.elapsed();
    let story = s.story;
    let failed = match s.step {
        Step::Leaving if waited < LEAVE => return false,
        Step::Leaving => match story::choose(m, story) {
            Ok(()) => {
                s.step = Step::Choosing;
                s.since = Instant::now();
                return false;
            }
            Err(e) => e,
        },
        Step::Choosing if story::chosen(m, story) => {
            story::read_again();
            if m.call(n::_REQUEST_STORY_RESUME, &Args::new().int(RESUME)).is_some() {
                m.log(&format!("mode: {} chosen; the title asked to load the last save", called(story)));
                s.step = Step::Loading { seen: false, warned: false, back: None };
                s.since = Instant::now();
                return true;
            }
            "the game did not take the request".into()
        }
        Step::Choosing if waited < CHOOSE_MOST => return false,
        Step::Choosing => match story::take_over(m, story) {
            Ok(()) => return false,
            Err(e) => e,
        },
        Step::Loading { .. } => {
            let up = m.call(n::GET_IS_LOADING_SCREEN_ACTIVE, &Args::new()).is_some_and(|r| r.bool());
            let world_up = !up && world::screen_faded_in(m) && game::player_ped(m).is_some();
            match loading(&mut s.step, waited, Instant::now(), up, world_up) {
                Next::Wait => return true,
                Next::NotStarted => "the game did not load the save".into(),
                Next::TooLong => {
                    s.then = None;
                    drop(guard);
                    m.log("mode: world still not ready; cancelled any pending join, waiting for the world");
                    return true;
                }
                Next::Done => {
                    let then = guard.take().and_then(|s| s.then);
                    crate::free_save::coming(None);
                    drop(guard);
                    m.log(&format!("mode: in {} after {} s", called(story), waited.as_secs()));
                    crate::ui::notify(&m, &format!("sixm: {}", arrived(story)), 5000);
                    if let Some(server) = then {
                        menu::resume(m, &server);
                    }
                    return false;
                }
            }
        }
    };
    *guard = None;
    drop(guard);
    story::read_again();
    m.log(&format!("mode: not switched to {}: {failed}", called(story)));
    // The choice is written down by now, so a restart has it. The old world
    // goes on in the other mode's name: `free_save` keeps nothing of it.
    crate::ui::notify(&m, &format!("sixm: couldn't switch here. Restart the game to play {}.", shown(story)), 10_000);
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: f32) -> Duration {
        Duration::from_secs_f32(s)
    }

    #[test]
    fn the_new_world_counts_only_after_the_loading_screen_came_and_went() {
        let t = Instant::now();
        let mut step = Step::Loading { seen: false, warned: false, back: None };
        // The old world is still there: nothing to go on with.
        assert_eq!(loading(&mut step, at(1.0), t, false, true), Next::Wait);
        assert_eq!(loading(&mut step, at(3.0), t, true, false), Next::Wait);
        // Down, but faded out; then up for a moment; then back under it.
        assert_eq!(loading(&mut step, at(12.0), t, false, false), Next::Wait);
        assert_eq!(loading(&mut step, at(13.0), t, false, true), Next::Wait);
        assert_eq!(loading(&mut step, at(14.0), t + at(1.0), true, false), Next::Wait);
        assert_eq!(loading(&mut step, at(15.0), t + at(5.0), false, true), Next::Wait);
        assert_eq!(loading(&mut step, at(17.0), t + at(7.0), false, true), Next::Done);
    }

    #[test]
    fn a_late_reload_warns_once_and_still_needs_a_settled_world() {
        let t = Instant::now();
        let mut step = Step::Loading { seen: false, warned: false, back: None };
        assert_eq!(loading(&mut step, START_MOST, t, false, true), Next::NotStarted);
        assert_eq!(loading(&mut step, at(46.0), t, true, false), Next::Wait);
        assert_eq!(loading(&mut step, LOAD_MOST, t, true, false), Next::TooLong);
        assert_eq!(loading(&mut step, LOAD_MOST, t, true, false), Next::Wait);
        assert_eq!(loading(&mut step, LOAD_MOST, t, false, false), Next::Wait);
        assert_eq!(loading(&mut step, LOAD_MOST, t, false, true), Next::Wait);
        assert_eq!(loading(&mut step, LOAD_MOST + SETTLE, t + SETTLE, false, true), Next::Done);
    }
}
