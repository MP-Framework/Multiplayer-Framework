//! Updates itself: at load and every ten minutes, a thread asks the latest
//! release for a newer `sixm.dll` signed with the release key. It is put over
//! the one in the mods' folder (which is loaded from a copy), and larp loads
//! it as it does any changed mod. In a server, one found after the load waits
//! for `update now` (or leaving), so a reload never cuts into play.
//! `no-update.txt` in the mod's data folder turns it off.

use std::path::PathBuf;
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use larp_mod_api::Mod;
use larp_net::update::{FROM, fetch};

/// This build. Raised for every release: only a higher one replaces it.
pub const BUILD: u32 = 32;
// Preview builds must not follow a stable DLL from a different protocol.
const FOLLOW_STABLE: bool = false;
/// The release key's public half.
const KEY: &str = "4ff860b1fac61cad8bddc5d74929ec740df2a81506e20d71ad8309efe26e0377";

type Found = Result<Option<(u32, Vec<u8>)>, String>;

const EVERY: Duration = Duration::from_secs(600);

struct State {
    check: Option<JoinHandle<Found>>,
    /// When the last check began, and whether it was the load's.
    at: Option<Instant>,
    at_load: bool,
    /// A newer build waiting for the player.
    waiting: Option<(u32, Vec<u8>)>,
    said: String,
}

static STATE: Mutex<State> = Mutex::new(State { check: None, at: None, at_load: true, waiting: None, said: String::new() });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn say(m: &Mod, text: String) {
    m.log(&format!("update: {text}"));
    state().said = text;
}

/// Where updates come from: the release, or what `LARP_SIXM_UPDATE` names
/// (for tests; the signature is checked all the same).
fn from() -> String {
    std::env::var("LARP_SIXM_UPDATE").unwrap_or_else(|_| FROM.to_owned())
}

/// This mod's file in the mods' folder.
fn file() -> Option<PathBuf> {
    let file = PathBuf::from(std::env::var_os("LARP_MODS")?).join("sixm.dll");
    file.is_file().then_some(file)
}

fn off(m: &Mod) -> bool {
    m.data_dir().join("no-update.txt").exists()
}

fn every() -> Duration {
    // Shorter for tests.
    std::env::var("LARP_SIXM_UPDATE_EVERY").ok().and_then(|s| s.parse().ok()).map_or(EVERY, Duration::from_secs)
}

fn ask(s: &mut State) {
    let from = from();
    s.at = Some(Instant::now());
    s.check = Some(std::thread::spawn(move || fetch(&from, KEY, BUILD)));
}

/// Asks for a newer build.
pub fn start(m: &Mod) {
    std::sync::LazyLock::force(&LOADED);
    if !FOLLOW_STABLE { return say(m, "preview build; install matching client and server updates manually".into()); }
    if off(m) {
        return say(m, "updates are off (no-update.txt)".into());
    }
    ask(&mut state());
}

/// Every tick: takes a finished check's answer, installs what may be, and
/// asks again when it is time. `playing`: in a server now.
pub fn tick(m: &Mod, playing: bool) {
    let (done, at_load) = {
        let mut s = state();
        if s.check.as_ref().is_some_and(JoinHandle::is_finished) {
            // The thread has ended before anything gets this DLL unloaded.
            let at_load = std::mem::replace(&mut s.at_load, false);
            (s.check.take().map(|t| t.join().unwrap_or_else(|_| Err("the check stopped".into()))), at_load)
        } else {
            if s.check.is_none() && s.at.is_some_and(|at| at.elapsed() >= every()) && !off(m) {
                ask(&mut s);
            }
            (None, false)
        }
    };
    match done {
        Some(Ok(Some((build, dll)))) => {
            if (at_load || !playing) && quiet(m) {
                return apply(m, build, &dll);
            }
            if at_load || !playing {
                // Loading or starting up: the swap waits (see `quiet`).
                state().waiting = Some((build, dll));
                return;
            }
            let new = state().waiting.as_ref().is_none_or(|(had, _)| *had != build);
            state().waiting = Some((build, dll));
            if new {
                say(m, format!("build {build} is ready: `update now` in the F8 console loads it"));
                m.notify("sixm update ready: press F8 and type  update now", 10000);
            }
        }
        Some(Ok(None)) => say(m, format!("build {BUILD} is the newest")),
        Some(Err(e)) => say(m, format!("not checked: {e}")),
        // Left the server with one waiting.
        None if !playing && state().waiting.is_some() && quiet(m) => now(m),
        None => {}
    }
}

/// When this mod loaded (set by [`start`]).
static LOADED: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);

/// Whether the game is settled enough to swap this DLL: the world is up, and a
/// while since this mod loaded. A swap unloads the old DLL and puts back what it
/// patched in the title; during start-up and loading the title's threads are
/// busy in that code (a game that crashed at launch with the mod in, and ran
/// without it, was the report; the cause is not proved).
fn quiet(m: &Mod) -> bool {
    crate::world::screen_faded_in(m) && LOADED.elapsed() > Duration::from_secs(60)
}

fn apply(m: &Mod, build: u32, dll: &[u8]) {
    match install(dll) {
        Ok(()) => {
            say(m, format!("build {build} installed over {BUILD}; loading it"));
            m.notify(&format!("sixm updated to build {build}"), 6000);
        }
        Err(e) => say(m, format!("build {build} not installed: {e}")),
    }
}

/// Installs the build waiting, if one is and no check is running.
pub fn now(m: &Mod) {
    let waiting = {
        let mut s = state();
        if s.check.is_some() { None } else { s.waiting.take() }
    };
    if let Some((build, dll)) = waiting {
        apply(m, build, &dll);
    }
}

/// Waits for a check still running, before the DLL goes.
pub fn stop() {
    let check = state().check.take();
    if let Some(t) = check {
        let _ = t.join();
    }
}

/// Written beside it first, so a half-written file is never loaded.
fn install(dll: &[u8]) -> Result<(), String> {
    let file = file().ok_or("sixm.dll is not in the mods' folder")?;
    let new = file.with_extension("dll.new");
    std::fs::write(&new, dll).map_err(|e| e.to_string())?;
    let _ = std::fs::copy(&file, file.with_extension("dll.previous"));
    std::fs::rename(&new, &file).map_err(|e| e.to_string())
}

/// `update` and `update now`.
pub fn command(m: &Mod, arg: Option<&str>) -> String {
    if arg == Some("now") {
        now(m);
    }
    format!("sixm build {BUILD}: {}", state().said)
}
