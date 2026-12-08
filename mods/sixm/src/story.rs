//! Story mode: freemode can be told to leave the story running (`story on`,
//! from the next start). Then sixm leaves the game's world to the story:
//! no server clock, weather or ambient, no respawn of its own, and no other
//! game's people in place of ours.

use std::path::PathBuf;
use std::sync::OnceLock;

use larp_mod_api::Mod;

/// freemode's data folder, beside ours.
fn folder(m: &Mod) -> Option<PathBuf> {
    Some(m.data_dir().parent()?.join("larp_freemode"))
}

/// Whether freemode started this game in story mode.
pub fn active(m: &Mod) -> bool {
    static ACTIVE: OnceLock<bool> = OnceLock::new();
    *ACTIVE.get_or_init(|| {
        let note = folder(m).and_then(|f| std::fs::read_to_string(f.join("active.txt")).ok()).unwrap_or_default();
        note.trim() == format!("{} story", std::process::id())
    })
}

/// `story [on|off]`.
pub fn command(m: &Mod, arg: Option<&str>) -> Result<String, String> {
    let folder = folder(m).ok_or("no data folder")?;
    let file = folder.join("story.txt");
    match arg {
        Some("on") => {
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            std::fs::write(&file, "story mode is on; delete this file for free roam\n").map_err(|e| e.to_string())?;
        }
        Some("off") if file.exists() => std::fs::remove_file(&file).map_err(|e| e.to_string())?,
        Some("off") | None => {}
        Some(_) => return Err("story [on|off]".into()),
    }
    let now = if active(m) { "story mode" } else { "free roam" };
    let next = if file.exists() { "story mode" } else { "free roam" };
    Ok(format!("this game: {now}; the next start: {next}"))
}
