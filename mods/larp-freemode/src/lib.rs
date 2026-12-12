//! larp_freemode: free roam in the world, without the story's missions.
//!
//! Drop `larp_freemode.dll` in larp's mods folder (`%LOCALAPPDATA%\larp\mods`)
//! and start larp with mods on (`run-larp.ps1 -Mods`); take it out for the
//! story.
//!
//! How: the story is one script, `story000`, which the game mode runs and
//! which must stay (ended, the title loads the story again at its next
//! scene). Everything else it does, it does as scripts of their own it
//! starts: on a new game the opening mission, which brings the world up
//! (streaming, the camera, the world's drawing); from a save, the scripts
//! that load it (four on the save tried, 2026-12-07). So every script the
//! story starts is let run until the world is up (the loading screen seen
//! up, then down for a moment); then each is asked to exit, and every start
//! after that is refused. The world runs on with only the story's thread,
//! as it did after the opening mission. The story's mode also runs on the
//! title's bare content (lighter).
//!
//! **Story mode** is opt-in: with `story.txt` in the mod's data folder
//! (`mod freemode story on`, or `story on` in sixm's console) the mod does
//! nothing but say so, and the game's story runs as it does. Read at load
//! only: scripts once ended cannot be started again.
//!
//! `LARP_FREEMODE_EXIT_AFTER` (seconds) ends them after a fixed time
//! instead; `LARP_FREEMODE_ALLOW` (name hashes in hex, comma separated)
//! lets those scripts start and run whenever; `mod freemode` tells what the
//! mod did.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use larp_mod_api::{Args, Mod, larp_mod};

mod markers;

larp_mod!("freemode", main);

/// The opening mission's name hash (a new game's).
const OPENING_MISSION: u32 = 0x72E7_3A29;
/// The story's own script (`story000`): never ended, never refused.
const STORY: u32 = 0x5B5E_EFFE;

const SCRIPT_THREAD_ITERATOR_RESET: u64 = 0x2327_97B2_C6C7_D147;
const SCRIPT_THREAD_ITERATOR_GET_NEXT_THREAD_ID: u64 = 0x817C_8283_C31C_04E9;
const GET_HASH_OF_THREAD: u64 = 0xCA4D_7C2F_8DB3_4762;
const REQUEST_THREAD_EXIT: u64 = 0xA852_9B93_821B_9BCE;
const GET_IS_LOADING_SCREEN_ACTIVE: u64 = 0x6F9A_64F3_8E2B_40A7;

/// How long after the loading screen went down the scripts are asked to
/// exit: the opening mission has set up the player and the world by then,
/// and its cutscene has only just begun.
const SETTLE: Duration = Duration::from_millis(500);
/// Ended this long after the first start whatever the loading screen
/// does. A fixed time alone was not enough: the opening mission takes the
/// loading screen down about 4.4 s in when frames run well, later when they
/// don't, and asked to exit before that, it leaves the loading screen up for
/// good (2026-12-07: asked at 5.0 s, the world never came up).
const EXIT_AT_THE_LATEST: Duration = Duration::from_secs(60);

#[derive(Default)]
struct State {
    /// When the story first started a script.
    first_at: Option<Instant>,
    /// The scripts it started while the world came up (name hashes).
    let_run: Vec<u32>,
    /// Whether the loading screen was seen up since then, and when it was
    /// seen down after that.
    loading_seen: bool,
    loading_down_at: Option<Instant>,
    /// Whether they were asked to exit (the world is ours from then on).
    ended: bool,
    /// Starts refused so far, and the last refused.
    refused: u32,
    last_refused: Option<u32>,
    /// When the mission markers were last hidden, and how many records and
    /// blips that took in all (`None`: not this build of the title).
    hidden_at: Option<Instant>,
    hidden: Option<(u32, u32)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(|| State { hidden: Some((0, 0)), ..State::default() }))
}

/// A fixed time to end the scripts after, if one was set.
fn exit_after() -> Option<Duration> {
    std::env::var("LARP_FREEMODE_EXIT_AFTER").ok().and_then(|v| v.parse::<u64>().ok()).map(Duration::from_secs)
}

/// Scripts let start and run whenever (`LARP_FREEMODE_ALLOW`).
fn allowed(hash: u32) -> bool {
    std::env::var("LARP_FREEMODE_ALLOW")
        .unwrap_or_default()
        .split(',')
        .filter_map(|v| u32::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok())
        .any(|h| h == hash)
}

/// Whether the world is up and the scripts are due to end: the loading
/// screen was seen up and has been down for [`SETTLE`], or the fixed time is
/// up.
fn due(m: &Mod, s: &mut State) -> bool {
    if s.ended {
        return false;
    }
    let Some(up) = m.call(GET_IS_LOADING_SCREEN_ACTIVE, &Args::new()).map(|r| r.bool()) else { return false };
    if up {
        s.loading_seen = true;
        s.loading_down_at = None;
    }
    let Some(at) = s.first_at else {
        // Nothing started yet: nothing to end. A world that came up
        // without any (the loading screen gone) is free roam already.
        return s.loading_seen && !up && s.loading_down_at.get_or_insert_with(Instant::now).elapsed() >= SETTLE * 4;
    };
    if let Some(after) = exit_after() {
        return at.elapsed() >= after;
    }
    if at.elapsed() >= EXIT_AT_THE_LATEST {
        return true;
    }
    if up || !s.loading_seen {
        return false;
    }
    s.loading_down_at.get_or_insert_with(Instant::now).elapsed() >= SETTLE
}

/// `mod freemode story on|off`, for the next start.
fn set_story(m: &Mod, on: bool) -> String {
    let file = m.data_dir().join("story.txt");
    let done = if on {
        std::fs::create_dir_all(m.data_dir()).and_then(|()| std::fs::write(&file, "story mode is on; delete this file for free roam
"))
    } else if file.exists() {
        std::fs::remove_file(&file)
    } else {
        Ok(())
    };
    match done {
        Ok(()) => format!("{} from the next start", if on { "story mode" } else { "free roam" }),
        Err(e) => format!("not changed: {e}"),
    }
}

fn main(m: Mod) {
    let story = m.data_dir().join("story.txt").exists();
    // What this game started as, for sixm.
    let _ = std::fs::create_dir_all(m.data_dir());
    let _ = std::fs::write(m.data_dir().join("active.txt"), format!("{} {}", std::process::id(), if story { "story" } else { "free" }));
    if story {
        let replier = m.clone();
        m.on_command("freemode", move |line| {
            let said = match line.split_whitespace().collect::<Vec<_>>()[..] {
                ["story", on @ ("on" | "off")] => set_story(&replier, on == "on"),
                _ => "story mode: the story runs (`mod freemode story off` for free roam next start)".to_owned(),
            };
            replier.reply(&said);
        });
        m.log("story mode: the story is left running (story.txt)");
        return;
    }
    m.bare_content(true);
    let logger = m.clone();
    m.on_script_start(move |hash| {
        if hash == STORY || allowed(hash) {
            return true;
        }
        let refused = with(|s| {
            if s.ended {
                s.refused += 1;
                let first = s.last_refused != Some(hash);
                s.last_refused = Some(hash);
                return Some(first);
            }
            s.first_at.get_or_insert_with(Instant::now);
            if !s.let_run.contains(&hash) {
                s.let_run.push(hash);
            }
            None
        });
        match refused {
            Some(first) => {
                if first {
                    logger.log(&format!("refused the story's start of script {hash:08x}"));
                }
                false
            }
            None => {
                logger.log(&format!("script {hash:08x} let run while the world comes up"));
                true
            }
        }
    });

    let ticker = m.clone();
    m.on_tick(move || {
        let (due, hide) = with(|s| (due(&ticker, s), s.ended && s.hidden.is_some() && s.hidden_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(1))));
        if hide {
            let now = markers::hide();
            with(|s| {
                s.hidden_at = Some(Instant::now());
                match (now, s.hidden) {
                    (Some((r, b)), Some((tr, tb))) => {
                        if (r, b) != (0, 0) && (tr, tb) == (0, 0) {
                            ticker.log(&format!("mission markers off the map ({r} records, {b} blips)"));
                        }
                        s.hidden = Some((tr + r, tb + b));
                    }
                    _ => {
                        s.hidden = None;
                        ticker.log("mission markers left on: not the build of the game this mod knows");
                    }
                }
            });
        }
        if !due {
            return;
        }
        let (names, ran) = with(|s| {
            s.ended = true;
            (s.let_run.clone(), s.first_at.map_or(0.0, |at| at.elapsed().as_secs_f32()))
        });
        let threads = end_scripts(&ticker, &names);
        let what = if names.contains(&OPENING_MISSION) { "a new game" } else { "a save" };
        let list: Vec<String> = names.iter().map(|h| format!("{h:08x}")).collect();
        ticker.log(&format!("the world is up ({what}): the story's scripts [{}] asked to exit {ran:.1} s in (threads {threads:?}); free roam", list.join(", ")));
        ticker.notify("Free mode: the story's missions are off", 4000);
    });

    let replier = m.clone();
    m.on_command("freemode", move |args| {
        if let ["story", on @ ("on" | "off")] = args.split_whitespace().collect::<Vec<_>>()[..] {
            return replier.reply(&set_story(&replier, on == "on"));
        }
        let line = with(|s| {
            let list: Vec<String> = s.let_run.iter().map(|h| format!("{h:08x}")).collect();
            let now = match (s.first_at, s.ended) {
                (_, true) => format!("free roam: the story's scripts [{}] ended", list.join(", ")),
                (None, false) => "waiting for the world to come up (no script started yet)".to_owned(),
                (Some(at), false) => format!(
                    "the world comes up ({:.0} s; scripts [{}] running); they end once the loading screen is down ({})",
                    at.elapsed().as_secs_f32(),
                    list.join(", "),
                    if s.loading_seen { "seen up" } else { "not seen up yet" }
                ),
            };
            let markers = match s.hidden {
                Some((r, b)) => format!("mission markers hidden ({r} records, {b} blips so far)"),
                None => "mission markers left on (unknown build)".to_owned(),
            };
            format!("{now}; {} starts refused; {markers}; bare content on", s.refused)
        });
        replier.reply(&line);
    });
    m.log("on: the story's missions will be off (new game or save), on the bare content");
}

/// Asks every running script whose name hash is in `names` to exit; their
/// thread ids.
fn end_scripts(m: &Mod, names: &[u32]) -> Vec<u32> {
    let mut ended = Vec::new();
    if m.call(SCRIPT_THREAD_ITERATOR_RESET, &Args::new()).is_none() {
        return ended;
    }
    for _ in 0..1024 {
        let Some(id) = m.call(SCRIPT_THREAD_ITERATOR_GET_NEXT_THREAD_ID, &Args::new()).map(|r| r.uint()) else { break };
        if id == 0 {
            break;
        }
        let hash = m.call(GET_HASH_OF_THREAD, &Args::new().uint(id)).map_or(0, |r| r.uint());
        if names.contains(&hash) && m.call(REQUEST_THREAD_EXIT, &Args::new().uint(id)).is_some() {
            ended.push(id);
        }
    }
    ended
}
