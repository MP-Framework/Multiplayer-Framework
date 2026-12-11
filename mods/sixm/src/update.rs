//! Updates itself: at load and roughly every minute, a thread asks the latest
//! release for a newer `sixm.dll` signed with the release key. It is put over
//! the one in the mods' folder (which is loaded from a copy), and larp loads
//! it as it does any changed mod. Every automatic install waits while connected.
//! F8: `update check` checks without applying during play; `update now` explicitly
//! applies an already verified, staged build. `LARP_SIXM_UPDATE_EVERY` overrides
//! the normal 45?75 second interval; errors and rate limits lengthen it.
//! `no-update.txt` in the mod's data folder turns it off.

use std::path::PathBuf;
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use larp_mod_api::Mod;
use larp_net::update::{Checked, FROM, Failure, Validator, check};
#[path = "update_policy.rs"]
mod policy;

/// This build. Raised for every release: only a higher one replaces it.
pub const BUILD: u32 = 104;
/// The release key's public half.
const KEY: &str = "4ff860b1fac61cad8bddc5d74929ec740df2a81506e20d71ad8309efe26e0377";

type Found = Result<Checked, Failure>;
struct State {
    check: Option<JoinHandle<Found>>,
    finished: Option<Instant>,
    interval: Duration,
    failures: u32,
    manual: bool,
    validator: Option<Validator>,
    waiting: Option<(u32, Vec<u8>)>,
    said: String,
}
static STATE: Mutex<State> = Mutex::new(State {
    check: None,
    finished: None,
    interval: Duration::ZERO,
    failures: 0,
    manual: false,
    validator: None,
    waiting: None,
    said: String::new(),
});
fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}
fn say(m: &Mod, text: String) {
    m.log(&format!("update: {text}"));
    state().said = text;
}
fn from() -> String {
    std::env::var("LARP_SIXM_UPDATE").unwrap_or_else(|_| FROM.to_owned())
}
fn file() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("LARP_MODS")?).join("sixm.dll");
    p.is_file().then_some(p)
}
fn off(m: &Mod) -> bool {
    m.data_dir().join("no-update.txt").exists()
}
fn interval() -> Option<u64> {
    std::env::var("LARP_SIXM_UPDATE_EVERY").ok()?.parse().ok()
}
fn roll() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish()
}
fn ask(s: &mut State, manual: bool) -> String {
    if s.check.is_some() {
        s.manual |= manual;
        return "a check is already running".into();
    }
    let from = from();
    let have = s.waiting.as_ref().map_or(BUILD, |(b, _)| BUILD.max(*b));
    let prior = s.validator.clone();
    match std::thread::Builder::new()
        .name("sixm-update".into())
        .spawn(move || check(&from, KEY, have, prior.as_ref()))
    {
        Ok(t) => {
            s.check = Some(t);
            s.manual = manual;
            s.said = "checking the release manifest".into();
            s.said.clone()
        }
        Err(_) => {
            s.finished = Some(Instant::now());
            s.failures = s.failures.saturating_add(1);
            s.interval = policy::delay(interval(), roll(), s.failures, Duration::ZERO);
            s.said = "could not start update check".into();
            s.said.clone()
        }
    }
}
pub fn start(m: &Mod) {
    std::sync::LazyLock::force(&LOADED);
    if off(m) {
        return say(m, "updates are off (no-update.txt)".into());
    }
    ask(&mut state(), false);
}
pub fn tick(m: &Mod, playing: bool) {
    let done = {
        let mut s = state();
        if s.check.as_ref().is_some_and(JoinHandle::is_finished) {
            let t = s.check.take().unwrap();
            let manual = std::mem::take(&mut s.manual);
            Some((
                t.join().unwrap_or_else(|_| {
                    Err(Failure {
                        message: "check stopped".into(),
                        retry: Duration::ZERO,
                    })
                }),
                manual,
            ))
        } else {
            None
        }
    };
    if let Some((result, manual)) = done {
        let disabled = off(m);
        let mut s = state();
        s.finished = Some(Instant::now());
        if disabled {
            s.waiting = None;
            s.validator = None;
            s.failures = 0;
            s.interval = policy::delay(interval(), roll(), 0, Duration::ZERO);
            s.said = "updates are off (no-update.txt)".into();
            return;
        }
        let (mut note, notify) = match result {
            Ok(got) => {
                s.failures = 0;
                s.interval = policy::delay(interval(), roll(), 0, Duration::ZERO);
                s.validator = got.validator;
                let mut new = false;
                if let Some((b, dll)) = got.asset
                    && b > BUILD
                    && s.waiting.as_ref().is_none_or(|(had, _)| b > *had)
                {
                    s.waiting = Some((b, dll));
                    new = true
                }
                (
                    s.waiting.as_ref().map_or_else(
                        || format!("no newer build advertised (running {BUILD})"),
                        |(b, _)| format!("build {b} ready; F8: update now to load it"),
                    ),
                    new || manual,
                )
            }
            Err(e) => {
                s.failures = s.failures.saturating_add(1);
                s.interval = policy::delay(interval(), roll(), s.failures, e.retry);
                (
                    format!(
                        "not checked: {}; retry in {}s",
                        e.message,
                        s.interval.as_secs()
                    ),
                    manual,
                )
            }
        };
        if let Some((b, _)) = s.waiting.as_ref()
            && !note.contains("ready")
        {
            note.push_str(&format!("; build {b} remains ready"));
        }
        let changed = s.said != note;
        s.said = note.clone();
        drop(s);
        if changed || manual {
            m.log(&format!("update: {note}"));
        }
        if notify {
            m.notify(&note, 8000);
        }
    }
    // Never auto-swap while connected, including a check started before joining.
    let (ready, due) = {
        let s = state();
        (
            policy::auto_install(s.waiting.is_some(), s.check.is_some(), playing),
            s.check.is_none() && s.finished.is_some_and(|t| t.elapsed() >= s.interval),
        )
    };
    if ready && quiet(m) {
        now(m);
        return;
    }
    if due {
        let mut s = state();
        if off(m) {
            s.waiting = None;
            s.validator = None;
            s.finished = Some(Instant::now());
            s.interval = policy::delay(interval(), roll(), 0, Duration::ZERO);
            return;
        }
        ask(&mut s, false);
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
            say(
                m,
                format!("build {build} installed over {BUILD}; loading it"),
            );
            m.notify(&format!("sixm updated to build {build}"), 6000);
        }
        Err(e) => say(m, format!("build {build} not installed: {e}")),
    }
}

/// Installs the build waiting, if one is and no check is running.
pub fn now(m: &Mod) {
    if off(m) {
        state().waiting = None;
        return say(m, "updates are off (no-update.txt)".into());
    }
    let waiting = {
        let mut s = state();
        if s.check.is_some() {
            None
        } else {
            s.waiting.take()
        }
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

/// Query status, explicitly check now, or apply an already verified update.
pub fn command(m: &Mod, arg: Option<&str>) -> String {
    match arg {
        Some("now") => {
            now(m);
        }
        Some("check") => {
            let disabled = off(m);
            let mut s = state();
            return match policy::manual(
                disabled,
                s.check.is_some(),
                s.finished.map(|t| t.elapsed()),
                s.failures,
                s.interval,
            ) {
                policy::Manual::Disabled => "updates are off (no-update.txt)".into(),
                policy::Manual::InFlight => {
                    s.manual = true;
                    "update check already running; result will be shown".into()
                }
                policy::Manual::Wait(t) => format!(
                    "checked recently; next manual check in {}s: {}",
                    t.as_secs().saturating_add(1),
                    s.said
                ),
                policy::Manual::Start => ask(&mut s, true),
            };
        }
        _ => {}
    }
    format!("sixm build {BUILD}: {}", state().said)
}
