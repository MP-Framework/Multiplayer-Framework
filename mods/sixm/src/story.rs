//! Story mode: freemode can be told to leave the story running. Then sixm
//! leaves the game's world to the story: no server clock, weather or ambient,
//! no respawn of its own, and no other game's people in place of ours.
//! [`crate::modeswitch`] changes the mode while the game runs.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};

use larp_mod_api::Mod;

/// The free-roam mod as built with this one (`mods/larp-freemode`); empty in
/// a build without it.
static FREEMODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/larp_freemode.dll"));
const FREEMODE_FILE: &str = "larp_freemode.dll";

/// freemode's data folder, beside ours.
fn folder(m: &Mod) -> Option<PathBuf> {
    Some(m.data_dir().parent()?.join("larp_freemode"))
}

const UNREAD: u8 = 0;
const FREE: u8 = 1;
const STORY: u8 = 2;
/// No note for this game: no free-roam mod, or one from before 2026-12-07,
/// which knows no modes and leaves a save's story running.
const UNKNOWN: u8 = 3;
static ACTIVE: AtomicU8 = AtomicU8::new(UNREAD);

/// What freemode's note says this game is in: `<process> story|free`.
fn noted(note: &str, process: u32) -> Option<bool> {
    let (id, mode) = note.trim().split_once(' ')?;
    (id == process.to_string()).then_some(mode == "story")
}

fn note(m: &Mod) -> Option<bool> {
    noted(&std::fs::read_to_string(folder(m)?.join("active.txt")).ok()?, std::process::id())
}

fn mode(m: &Mod) -> u8 {
    match ACTIVE.load(Ordering::Relaxed) {
        UNREAD => {
            let now = match note(m) {
                Some(true) => STORY,
                Some(false) => FREE,
                None => UNKNOWN,
            };
            ACTIVE.store(now, Ordering::Relaxed);
            now
        }
        now => now,
    }
}

/// Whether this game is in story mode (no, if it isn't known).
pub fn active(m: &Mod) -> bool {
    mode(m) == STORY
}

/// Whether this game has to switch to be in story mode (`wants`) or free
/// roam. A mode that isn't known is put right by a switch, where one can be.
pub fn must_switch(m: &Mod, wants: bool) -> bool {
    must(mode(m), wants, can_switch().is_ok())
}

fn must(mode: u8, wants: bool, can: bool) -> bool {
    match mode {
        STORY => !wants,
        UNKNOWN => wants || can,
        _ => wants,
    }
}

/// The mode changed: look again.
pub fn read_again() {
    ACTIVE.store(UNREAD, Ordering::Relaxed);
}

fn mods() -> Option<PathBuf> {
    std::env::var_os("LARP_MODS").map(PathBuf::from).filter(|p| p.is_dir())
}

/// Why the mode can't be changed in this game, if it can't.
pub fn can_switch() -> Result<(), String> {
    if FREEMODE.is_empty() {
        return Err("this build of sixm has no free-roam mod in it".into());
    }
    mods().map(|_| ()).ok_or_else(|| "the mods folder is not known".into())
}

/// Writes the mode down and the free-roam mod into the mods folder, where
/// larp loads it (again). An older one is kept once beside our own files.
pub fn choose(m: &Mod, story: bool) -> Result<(), String> {
    can_switch()?;
    let folder = folder(m).ok_or("no data folder")?;
    let said = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(&folder).map_err(said)?;
    let (wanted, active) = (folder.join("story.txt"), folder.join("active.txt"));
    if story {
        std::fs::write(&wanted, "story mode is on; delete this file for free roam\n").map_err(said)?;
    } else if wanted.exists() {
        std::fs::remove_file(&wanted).map_err(said)?;
    }
    if active.exists() {
        std::fs::remove_file(&active).map_err(said)?;
    }
    let file = mods().ok_or("the mods folder is not known")?.join(FREEMODE_FILE);
    if let Ok(had) = std::fs::read(&file)
        && had != FREEMODE
    {
        let kept = m.data_dir().join("larp_freemode.dll.before-sixm");
        if !kept.exists() {
            let _ = std::fs::write(kept, had);
        }
    }
    // Beside it first, so a half-written file is never loaded.
    let new = file.with_extension("dll.new");
    std::fs::write(&new, FREEMODE).map_err(said)?;
    std::fs::rename(&new, &file).map_err(said)
}

/// Whether the free-roam mod has loaded again in the mode chosen.
pub fn chosen(m: &Mod, story: bool) -> bool {
    note(m) == Some(story)
}

/// `story [on|off]`.
pub fn command(m: &Mod, arg: Option<&str>) -> Result<String, String> {
    match arg {
        Some(to @ ("on" | "off")) if must_switch(m, to == "on") => crate::modeswitch::begin(m, to == "on", None),
        Some("on" | "off") | None => Ok(format!("this game is in {} (story on|off switches; your last save loads)", match mode(m) { STORY => "story mode", UNKNOWN => "a mode that isn't known", _ => "free roam" })),
        Some(_) => Err("story [on|off]".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_mode_is_put_right_by_either_choice() {
        assert!(must(UNKNOWN, true, true) && must(UNKNOWN, false, true));
        // Where nothing can be switched, free roam is taken at its word.
        assert!(!must(UNKNOWN, false, false));
        assert!(must(STORY, false, true) && !must(STORY, true, true));
        assert!(must(FREE, true, true) && !must(FREE, false, true));
    }

    #[test]
    fn the_note_counts_only_for_this_game() {
        assert_eq!(noted("42 story", 42), Some(true));
        assert_eq!(noted("42 free\n", 42), Some(false));
        assert_eq!(noted("41 story", 42), None);
        assert_eq!(noted("", 42), None);
    }
}
