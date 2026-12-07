//! Live control of a running title from outside (`larp-mcp`, or anything
//! that appends lines to a file): with `LARP_CONTROL=<file>`, a thread of
//! its own tails the file and carries out each new line. Nothing is read
//! from the file as it was when the run began.
//!
//! A line is `<id> <command> [arguments]`; the answer goes to the log, at
//! info under the target `larp::control`, as `control <id> ok: <text>` or
//! `control <id> error: <text>`, after any lines of a longer answer, each
//! `control <id> | <line>`. Commands:
//!
//! - `ping`: answers `pong` with the frame presented last.
//! - `screenshot [overlay]`: the frame three presents ahead is saved as
//!   `frame-<n>.png` in the capture folder (`LARP_CAPTURE`); with a build of
//!   diagnostics, its render targets beside it. With `overlay`, the layer's
//!   panels (its menu, the performance panel, mods' panels) are in it.
//! - `skip <hash>` / `restore <hash>`: the draws and dispatches of the
//!   shader with that 16-digit hash are skipped, or no longer, from the next
//!   one recorded. `skips` lists them.
//! - `set <key> <value>`, or `set <key>=<value> <key>=<value> ...`: options
//!   of the F10 menu, as the menu changes them (written to the settings
//!   file too), all checked first and given to the title together. The
//!   first change of a run saves the snapshot `before-control`.
//! - `settings [filter]` lists the options in full; `settings save <name>`,
//!   `settings restore <name>`, `settings reset` (every option to its
//!   default) and `settings snapshots` keep and put back sets of values.
//! - `memory`: the account of the layer's memory on the card, at the next
//!   once-a-second look, as a `memory report:` line.
//! - `stacks`: every thread's stack, to the log.
//! - `press <key> [ms]`: holds a key down (`F5`, `Enter`, `Up`, `0x74`; 120
//!   ms unless said) as if typed on the host's keyboard
//!   (`crate::modinput::press`): the title, the menu and mods see it.
//! - `mod <...>`: handed to the mods' host (`larp`'s `mods.rs`), which
//!   answers on the game thread at its next tick: `mod help` lists its
//!   commands.
//!
//! The thread never touches the title or the device: a command sets what the
//! render and submitting threads read at their own points (the capture at a
//! present, a skip at a record, a setting at the settings manager's update),
//! so it cannot stall a frame, and it still answers while the title stalls.

use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

/// What carries out `mod` lines: given the line's id and its arguments, it
/// answers in the log itself (as `control <id> ok: ...`), when it can.
pub type ModHandler = fn(id: &str, args: &str);

static MOD_HANDLER: OnceLock<ModHandler> = OnceLock::new();

/// Sets what carries out `mod` lines (once; the mods' host, when mods are
/// on).
pub fn set_mod_handler(handler: ModHandler) {
    let _ = MOD_HANDLER.set(handler);
}

/// How often the file is looked at.
const EVERY: Duration = Duration::from_millis(100);

/// Starts the control thread if `LARP_CONTROL` names a file.
pub fn start() {
    let Some(path) = std::env::var_os("LARP_CONTROL").map(PathBuf::from) else {
        return;
    };
    // The file as it is now is history: only lines added later are commands.
    if std::fs::OpenOptions::new().create(true).append(true).open(&path).is_err() {
        tracing::warn!(path = %path.display(), "control: the file cannot be opened; no live control");
        return;
    }
    let from = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let spawned = std::thread::Builder::new().name("larp control".into()).spawn(move || run(path, from));
    match spawned {
        Ok(_) => tracing::info!(target: "larp::control", "control: listening to {}", std::env::var("LARP_CONTROL").unwrap_or_default()),
        Err(e) => tracing::warn!(error = %e, "control: no thread; no live control"),
    }
}

fn run(path: PathBuf, mut at: u64) {
    let mut partial = String::new();
    loop {
        std::thread::sleep(EVERY);
        let Ok(mut file) = std::fs::File::open(&path) else { continue };
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        if len < at {
            // Emptied or replaced: read it again from its start.
            at = 0;
            partial.clear();
        }
        if len == at || file.seek(SeekFrom::Start(at)).is_err() {
            continue;
        }
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            continue;
        }
        at += bytes.len() as u64;
        partial.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(end) = partial.find('\n') {
            let line: String = partial.drain(..=end).collect();
            let line = line.trim();
            if !line.is_empty() {
                command(line);
            }
        }
    }
}

/// `pad <button|axis=value>... [ms]`: buttons by name (`a b x y menu view
/// up down left right lb rb ls rs`), axes `lx ly rx ry` (-1 to 1, up
/// positive) and `lt rt` (0 to 1); a trailing number is how long (default
/// 150 ms, at most 30 s).
fn pad_line(args: &str) -> Result<(crate::modinput::PadHold, u64), String> {
    let mut hold = crate::modinput::PadHold::default();
    let mut ms = 150u64;
    if args.trim().is_empty() {
        return Err("pad <a|b|x|y|menu|view|up|down|left|right|lb|rb|ls|rs|lx=..|ly=..|rx=..|ry=..|lt=..|rt=..>... [ms]".into());
    }
    for w in args.split_whitespace() {
        if let Ok(n) = w.parse::<u64>() {
            ms = n.clamp(10, 30_000);
        } else if let Some((axis, v)) = w.split_once('=') {
            let v: f32 = v.parse().map_err(|_| format!("pad: `{w}`: not a number"))?;
            let v = Some(v.clamp(-1.0, 1.0));
            match axis.to_ascii_lowercase().as_str() {
                "lx" => hold.left_x = v,
                "ly" => hold.left_y = v,
                "rx" => hold.right_x = v,
                "ry" => hold.right_y = v,
                "lt" => hold.left_trigger = v,
                "rt" => hold.right_trigger = v,
                _ => return Err(format!("pad: `{axis}` is no axis (lx ly rx ry lt rt)")),
            }
        } else {
            hold.buttons |= crate::modinput::pad_button(w).ok_or_else(|| format!("pad: `{w}` is no button"))?;
        }
    }
    Ok((hold, ms))
}

fn command(line: &str) {
    let (id, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let rest = rest.trim();
    let (verb, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let args = args.trim();
    let ok = |text: String| tracing::info!(target: "larp::control", "control {id} ok: {text}");
    let error = |text: String| tracing::info!(target: "larp::control", "control {id} error: {text}");
    let lines = |all: &[String]| {
        for l in all {
            tracing::info!(target: "larp::control", "control {id} | {l}");
        }
    };
    match verb.to_ascii_lowercase().as_str() {
        "ping" => ok(format!("pong; frame {} presented", larp_gpu::queue::presented())),
        "screenshot" => match if args.eq_ignore_ascii_case("overlay") { larp_gpu::capture::request_with_overlay() } else { larp_gpu::capture::request() } {
            Ok((frame, folder)) => ok(format!("frame {frame} -> {}", folder.join(format!("frame-{frame}.png")).display())),
            Err(e) => error(e),
        },
        "skip" | "restore" => match larp_gpu::pipeline::skip_shader(args, verb.eq_ignore_ascii_case("skip")) {
            Ok(now) => ok(format!("{verb} {args}; skipped now: {}", if now.is_empty() { "none".to_owned() } else { now.join(", ") })),
            Err(e) => error(e),
        },
        "skips" => {
            let now = larp_gpu::pipeline::skipped_shaders();
            ok(if now.is_empty() { "none skipped".to_owned() } else { now.join(", ") })
        }
        "set" => match crate::settings::control_set(args) {
            Ok(said) if said.len() == 1 => ok(said[0].clone()),
            Ok(said) => {
                lines(&said);
                ok(format!("{} options set", said.len()));
            }
            Err(e) => error(e),
        },
        "settings" => match crate::settings::control_snapshot(args) {
            Some(Ok(said)) => {
                let (first, rest) = said.split_first().map_or(("done".to_owned(), &[][..]), |(f, r)| (f.clone(), r));
                lines(rest);
                ok(first);
            }
            Some(Err(e)) => error(e),
            None => {
                let all = crate::settings::control_list(args);
                lines(&all);
                ok(format!("{} settings", all.len()));
            }
        },
        "memory" => {
            larp_gpu::memory_report_now();
            ok("the next `memory report:` line, within a second".to_owned());
        }
        "stacks" => {
            ok("every thread's stack follows in the log".to_owned());
            larp_loader::dump_stacks();
        }
        "press" => {
            let (key, ms) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
            match crate::modinput::virtual_key(key) {
                None => error(format!("press: `{key}` is not a key (F1-F24, A-Z, 0-9, Enter, Esc, Tab, Up, Down, Left, Right, Space, Backspace, 0x..)")),
                Some(vk) => {
                    let ms = ms.trim().parse::<u64>().unwrap_or(120).clamp(10, 10_000);
                    crate::modinput::press(vk, Duration::from_millis(ms));
                    ok(format!("{key} (vk {vk:#04x}) held for {ms} ms"));
                }
            }
        }
        "pad" => match pad_line(args) {
            Ok((hold, ms)) => {
                crate::modinput::pad(hold, Duration::from_millis(ms));
                ok(format!("pad {args}: held for {ms} ms"));
            }
            Err(e) => error(e),
        },
        "mod" | "mods" => match MOD_HANDLER.get() {
            Some(handler) => handler(id, args),
            None => error("mods are off in this run (start with LARP_MODS, or run-larp.ps1 -Mods)".to_owned()),
        },
        "" => error("no command".to_owned()),
        other => error(format!(
            "unknown command `{other}` (ping, screenshot, skip, restore, skips, set, settings, memory, stacks, press, pad, mod)"
        )),
    }
}
