//! The title's game mode and script starts, for mods (a free-mode mod such
//! as `larp_freemode` uses them; they are on whenever mods are).
//!
//! Two layers decide what the title runs:
//! - the mode manager runs a game mode. This build has one it can run,
//!   `Story000`; starting anything else leaves the manager with no mode, and
//!   its fallback (`DefaultGameMode`) is an assert in this build;
//! - the content table says what a mode brings: a bare entry, and the
//!   story's (the bare entry's three items and sixteen more). It is rebuilt
//!   each time the content is applied.
//!
//! Every reader finds a mode's entry through one lookup
//! (`Script::content_find`). It is replaced here: while a mod asks for the
//! bare content, the story's hash finds the bare entry.
//!
//! The story itself is a script: the mode runs `story000`, which starts
//! each mission as a script of its own (`START_NEW_SCRIPT_WITH_NAME_HASH`,
//! the only way scripts start). Ending `story000` makes the title load the
//! story again at its next scene, so it must stay. The start handler is
//! detoured here: every start is logged and the mods' filters are asked
//! first (`Api::on_script_start`); a refused start gets no thread.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use larp_game::hooks::game_mode;

/// How many times the story's entry was asked for and the bare one given.
static SWAPPED: AtomicU64 = AtomicU64::new(0);

/// Installs the hooks if mods are on (`LARP_MODS`). Call before the title
/// runs.
pub fn install(blake3_hex: &str, base: usize) {
    if std::env::var_os("LARP_MODS").is_none_or(|f| f.is_empty()) {
        return;
    }
    let Some(script) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.script) else {
        tracing::warn!("world: no game-mode or script-start hooks: this build's script runtime is not known");
        return;
    };
    let f = script.content_find;
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`; `replace` compares the entry's bytes before it writes; no
    // title code runs yet. The hook does all the lookup did.
    if let Err(e) = unsafe { larp_loader::replace(base + f.rva, f.entry, content_find as *const () as usize) } {
        tracing::warn!("world: the content lookup at title+{:#x} not replaced (no bare content for mods): {e}", f.rva);
    }
    let f = script.start_script;
    // SAFETY: as above; the hook has the handler's signature and calls the
    // handler as it was for every start it lets through.
    match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, start_script as *const () as usize, &START_SCRIPT) } {
        Ok(()) => tracing::info!("world: script starts and the game mode's content open to mods"),
        Err(e) => tracing::warn!("world: script starts not open to mods: the handler at title+{:#x}: {e}", f.rva),
    }
}

/// The start-script handler as it was.
static START_SCRIPT: AtomicUsize = AtomicUsize::new(0);

/// In place of the `START_NEW_SCRIPT_WITH_NAME_HASH` handler: asks the
/// mods; a refused script is not started and its id is 0 (no thread).
extern "system" fn start_script(context: *mut usize) {
    // SAFETY: the title's call context: its first word points to the
    // arguments, its second to the result.
    let hash = unsafe { (*context as *const u32).read() };
    if !crate::mods::script_may_start(hash) {
        tracing::info!("world: script {hash:08x} not started: a mod refused it");
        // SAFETY: the result slot of the same context.
        unsafe { (*context.add(1) as *mut u64).write(0) };
        return;
    }
    // SAFETY: the handler as it was, with its own context.
    let original: extern "system" fn(*mut usize) = unsafe { std::mem::transmute(START_SCRIPT.load(Ordering::Acquire)) };
    original(context);
    // SAFETY: the result slot the handler just wrote: the thread's id.
    let id = unsafe { (*context.add(1) as *const u64).read() } as u32;
    tracing::info!("world: script {hash:08x} started (thread {id})");
    crate::scripttrace::started(hash, id);
}

/// In place of `mode_content_find(count, entries, hash)`: the entry whose
/// hash is `hash`, or null; while a mod asks for the bare content, the bare
/// entry for the story's hash.
extern "system" fn content_find(count: u32, entries: usize, hash: u32) -> usize {
    let find = |want: u32| -> usize {
        if entries == 0 {
            return 0;
        }
        (0..count as usize)
            .map(|i| entries + i * 0x48)
            // SAFETY: the title's table of `count` 0x48-byte entries, as the
            // title passes it.
            .find(|&e| unsafe { (e as *const u32).read() } == want)
            .unwrap_or(0)
    };
    if hash == game_mode::STORY000 && crate::mods::bare_wanted() {
        let bare = find(game_mode::BARE);
        if bare != 0 {
            if SWAPPED.fetch_add(1, Ordering::Relaxed) == 0 {
                tracing::info!("world: the story's content asked for; the bare content given (a mod asked for it)");
            }
            return bare;
        }
    }
    find(hash)
}
