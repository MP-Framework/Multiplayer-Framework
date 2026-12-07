//! `larp-mcp`: an MCP server (JSON-RPC 2.0 over stdio) for larp.
//!
//! It runs apart from the game, so it answers while the game stalls, after
//! it crashes and between runs. It reaches a running larp only through
//! files: a command is a line appended to the control file the game tails
//! (`LARP_CONTROL`, `larp_hle::control`), and its answer is the matching
//! `control <id> ...` line of the run's log. Logs are read from
//! `%LOCALAPPDATA%\larp\logs` (`run-larp.ps1 -Log`), the newest run first.
//!
//! Environment: `LARP_CONTROL` (default `%LOCALAPPDATA%\larp\control.txt`),
//! `LARP_LOGS` (default `%LOCALAPPDATA%\larp\logs`), `LARP_SHADER_REPLACE`
//! (the replacement shaders' folder, for their hashes).

mod json;

use std::io::{BufRead, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use json::Json;

fn main() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim_start_matches('\u{feff}');
        if line.trim().is_empty() {
            continue;
        }
        let reply = match json::parse(line) {
            Ok(msg) => handle(&msg),
            Err(e) => Some(error(Json::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(reply) = reply {
            let _ = writeln!(stdout, "{}", reply.write());
            let _ = stdout.flush();
        }
    }
}

fn error(id: Json, code: i64, message: &str) -> Json {
    Json::obj(vec![
        ("jsonrpc", Json::str("2.0")),
        ("id", id),
        ("error", Json::obj(vec![("code", Json::Num(code as f64)), ("message", Json::str(message))])),
    ])
}

fn result(id: Json, value: Json) -> Json {
    Json::obj(vec![("jsonrpc", Json::str("2.0")), ("id", id), ("result", value)])
}

fn handle(msg: &Json) -> Option<Json> {
    let method = msg.get("method").and_then(Json::as_str).unwrap_or("");
    // A notification (no id) is not answered.
    let id = msg.get("id")?.clone();
    let params = msg.get("params").cloned().unwrap_or(Json::Obj(Vec::new()));
    Some(match method {
        "initialize" => {
            let version = params.get("protocolVersion").and_then(Json::as_str).unwrap_or("2025-06-18").to_owned();
            result(
                id,
                Json::obj(vec![
                    ("protocolVersion", Json::Str(version)),
                    ("capabilities", Json::obj(vec![("tools", Json::Obj(Vec::new()))])),
                    ("serverInfo", Json::obj(vec![("name", Json::str("larp")), ("version", Json::str(env!("CARGO_PKG_VERSION")))])),
                    (
                        "instructions",
                        Json::str(
                            "Live control and inspection of larp (the Xbox title's compatibility layer). Commands reach the \
                             running game through its control file and answer through its run log; run-larp.ps1 starts \
                             larp with both. Start with larp_status.",
                        ),
                    ),
                ]),
            )
        }
        "ping" => result(id, Json::Obj(Vec::new())),
        "tools/list" => result(id, Json::obj(vec![("tools", Json::Arr(tools()))])),
        "tools/call" => {
            let name = params.get("name").and_then(Json::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(Json::Obj(Vec::new()));
            let (text, is_error) = match call(name, &args) {
                Ok(t) => (t, false),
                Err(e) => (e, true),
            };
            result(
                id,
                Json::obj(vec![
                    ("content", Json::Arr(vec![Json::obj(vec![("type", Json::str("text")), ("text", Json::Str(text))])])),
                    ("isError", Json::Bool(is_error)),
                ]),
            )
        }
        _ => error(id, -32601, &format!("method not found: {method}")),
    })
}

// ---------------------------------------------------------------- tools

fn tool(name: &str, description: &str, props: Vec<(&str, &str, &str)>, required: &[&str]) -> Json {
    let properties = Json::Obj(
        props
            .into_iter()
            .map(|(k, ty, d)| (k.to_owned(), Json::obj(vec![("type", Json::str(ty)), ("description", Json::str(d))])))
            .collect(),
    );
    Json::obj(vec![
        ("name", Json::str(name)),
        ("description", Json::str(description)),
        (
            "inputSchema",
            Json::obj(vec![
                ("type", Json::str("object")),
                ("properties", properties),
                ("required", Json::Arr(required.iter().map(|r| Json::str(*r)).collect())),
            ]),
        ),
    ])
}

fn tools() -> Vec<Json> {
    vec![
        tool(
            "larp_status",
            "Whether larp is running, the newest run log, its last frame-rate windows, device-removal or crash lines, and \
             F10 menu changes. Works between runs too.",
            vec![],
            &[],
        ),
        tool(
            "larp_frames",
            "The newest run's frame-rate windows (one per ~5 s): fps, ms/frame, larp's CPU ms, GPU wait ms, draws, \
             pipelines being made, and the longest frame of each window.",
            vec![("last", "number", "How many windows, newest last (default 24).")],
            &[],
        ),
        tool(
            "larp_log",
            "Lines of the newest run log (escape codes removed, long lines cut), optionally only those containing \
             `pattern` (plain text, any case).",
            vec![
                ("pattern", "string", "Plain text to match, any case. Empty: every line."),
                ("last", "number", "How many lines, newest last (default 40, at most 400)."),
                ("log", "string", "A run log's path instead of the newest."),
            ],
            &[],
        ),
        tool(
            "larp_wait_for",
            "Waits until a line containing `pattern` (plain text, any case) is added to the newest run log, then returns \
             it. Only lines added after the call count.",
            vec![
                ("pattern", "string", "Plain text to wait for."),
                ("timeout_s", "number", "Seconds to wait (default 60, at most 900)."),
            ],
            &["pattern"],
        ),
        tool(
            "larp_screenshot",
            "Saves the frame three presents ahead as a PNG (half size) and returns its path; open it with the file \
             reader. Needs larp started with LARP_CAPTURE (run-larp.ps1 sets it).",
            vec![],
            &[],
        ),
        tool(
            "larp_skip_shader",
            "Skips (or with restore=true, restores) every draw and dispatch of the shader with this 16-digit hash, \
             from the next one recorded: bisects a crash, hang or wrong picture to one shader.",
            vec![
                ("hash", "string", "The shader's 16-digit hex hash (larp_replacement_shaders lists the replaced ones)."),
                ("restore", "boolean", "true: stop skipping it."),
            ],
            &["hash"],
        ),
        tool("larp_skips", "The shader hashes being skipped now.", vec![], &[]),
        tool(
            "larp_settings",
            "The F10 menu's options (about 100: the `picture` page, read in the game's code, and the `untested` page): \
             for each, the value in effect, the settings file's value, the default, the choices, when a change takes \
             effect (now, reset = the game's frame reset, start = next start), its page and label; with 12 or fewer \
             matching, what it does too. Options run-larp.ps1 starts from a variable say `from LARP_..., changeable`.",
            vec![("filter", "string", "Plain text in the key or label, any case (e.g. `rt_` or `shadow`).")],
            &[],
        ),
        tool(
            "larp_set",
            "Changes F10 menu options, as the menu does: given to the game at once, at its frame reset or at the next \
             start (the answer says which), and saved to the settings file. Give `key` and `value` for one, or \
             `changes` for several at once (all checked first, nothing changed if one is bad; changes of the game's \
             settings go in one update, so one frame reset for all). The first change of a run saves the snapshot \
             `before-control`. Note: a frame reset rebuilds the renderer's resources, a brief rise in video memory.",
            vec![
                ("key", "string", "The option's key, as larp_settings lists it."),
                ("value", "string", "One of its choices, or `default` for the game's own."),
                ("changes", "string", "Several at once: `key=value key=value ...`."),
            ],
            &[],
        ),
        tool(
            "larp_settings_snapshot",
            "Keeps and puts back sets of F10 values, for tests: `save` the values now under `name`, `restore` a \
             snapshot (as one larp_set), `reset` every option to its default, `list` the snapshots. Each run's first \
             change saves `before-control`, so `restore before-control` undoes a test. Snapshots are files beside the \
             settings file (snapshots\\<name>.ini).",
            vec![
                ("action", "string", "save, restore, reset or list."),
                ("name", "string", "The snapshot's name (letters, digits, - and _), for save and restore."),
            ],
            &["action"],
        ),
        tool(
            "larp_crash_report",
            "After a crash or device removal: everything about it from one run log, in one place. The removal \
             lines; larp's own breadcrumbs (which lists and pipelines were on the card) and each thread's D3D12 calls \
             in progress (builds with crumbs.rs and calls.rs, LARP_CRUMBS=1); the frame windows before it; settings \
             changes and control commands this run; warnings and errors of the last minute; memory reports; the card \
             memory samples (watch script's .vram.csv) and nvidia-smi samples around it; the last lines; and GPU \
             traces saved after it. Written whole to logs\\crash-<run>.txt; returns the key parts and that path.",
            vec![("log", "string", "A run log's path instead of the newest.")],
            &[],
        ),
        tool(
            "larp_memory",
            "larp's own account of its memory on the card and in PC memory, by pool, with the system's budget and use.",
            vec![],
            &[],
        ),
        tool(
            "larp_stacks",
            "Every thread's stack (the game's and larp's frames), for a stall or freeze. Answers while frames stall.",
            vec![("max_lines", "number", "Lines to return at most (default 250).")],
            &[],
        ),
        tool(
            "larp_command",
            "Sends a raw control line (ping, screenshot, skip <hash>, restore <hash>, skips, set <key> <value>, \
             set <k>=<v> ..., settings [filter], settings save|restore <name>, settings reset, settings snapshots, \
             memory, stacks) and returns its answer.",
            vec![("command", "string", "The command and its arguments.")],
            &["command"],
        ),
        tool(
            "larp_replacement_shaders",
            "larp's replacement shaders (its own HLSL for some of the game's shaders, e.g. the ray-traced ones): file \
             names hold the hashes larp_skip_shader takes.",
            vec![("filter", "string", "Plain text in the file name.")],
            &[],
        ),
    ]
}

fn arg_str<'a>(args: &'a Json, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Json::as_str)
}

fn arg_num(args: &Json, key: &str) -> Option<f64> {
    args.get(key).and_then(Json::as_f64)
}

fn call(name: &str, args: &Json) -> Result<String, String> {
    match name {
        "larp_status" => status(),
        "larp_crash_report" => {
            let path = match arg_str(args, "log") {
                Some(p) if !p.is_empty() => PathBuf::from(p),
                _ => newest_log().ok_or("no run log found")?,
            };
            crash_report(&path)
        }
        "larp_frames" => frames(arg_num(args, "last").unwrap_or(24.0) as usize),
        "larp_log" => {
            let last = (arg_num(args, "last").unwrap_or(40.0) as usize).clamp(1, 400);
            let path = match arg_str(args, "log") {
                Some(p) if !p.is_empty() => PathBuf::from(p),
                _ => newest_log().ok_or("no run log found")?,
            };
            let pat = arg_str(args, "pattern").unwrap_or("").to_ascii_lowercase();
            let lines = read_lines(&path, 0)?.0;
            let hits: Vec<String> =
                lines.iter().filter(|l| pat.is_empty() || l.to_ascii_lowercase().contains(&pat)).cloned().collect();
            let from = hits.len().saturating_sub(last);
            Ok(format!("{} ({} matching lines, last {})\n{}", path.display(), hits.len(), hits.len() - from, cut_all(&hits[from..])))
        }
        "larp_wait_for" => {
            let pat = arg_str(args, "pattern").ok_or("pattern is required")?.to_ascii_lowercase();
            let timeout = arg_num(args, "timeout_s").unwrap_or(60.0).clamp(1.0, 900.0);
            let log = newest_log().ok_or("no run log found")?;
            let start = file_len(&log);
            match wait_lines(&log, start, Duration::from_secs_f64(timeout), |l| l.to_ascii_lowercase().contains(&pat)) {
                Some((line, _)) => Ok(cut(&line)),
                None => Err(format!("no line with `{pat}` in {timeout} s ({}); frames stalled or larp not running?", log.display())),
            }
        }
        "larp_screenshot" => {
            let answer = command("screenshot", Duration::from_secs(10))?;
            let path = answer.split(" -> ").nth(1).map(str::trim).ok_or_else(|| format!("unexpected answer: {answer}"))?;
            let path = PathBuf::from(path);
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut last = None;
            while Instant::now() < deadline {
                let len = std::fs::metadata(&path).map(|m| m.len()).ok();
                if len.is_some() && len == last {
                    return Ok(format!("{} ({} KB)", path.display(), len.unwrap_or(0) / 1024));
                }
                last = len;
                std::thread::sleep(Duration::from_millis(300));
            }
            Err(format!("{} was not written in 20 s; frames stalled?", path.display()))
        }
        "larp_skip_shader" => {
            let hash = arg_str(args, "hash").ok_or("hash is required")?;
            let restore = matches!(args.get("restore"), Some(Json::Bool(true)));
            command(&format!("{} {hash}", if restore { "restore" } else { "skip" }), Duration::from_secs(10))
        }
        "larp_skips" => command("skips", Duration::from_secs(10)),
        "larp_settings" => command_lines(&format!("settings {}", arg_str(args, "filter").unwrap_or("")), Duration::from_secs(10)),
        "larp_set" => {
            let line = match (arg_str(args, "changes").map(str::trim).filter(|c| !c.is_empty()), arg_str(args, "key"), arg_str(args, "value")) {
                (Some(changes), _, _) => {
                    if changes.split_whitespace().any(|p| !p.contains('=')) {
                        return Err("changes: `key=value key=value ...`".into());
                    }
                    format!("set {changes}")
                }
                (None, Some(k), Some(v)) => format!("set {k} {v}"),
                _ => return Err("give key and value, or changes".into()),
            };
            command_lines(&line, Duration::from_secs(10))
        }
        "larp_settings_snapshot" => {
            let action = arg_str(args, "action").ok_or("action is required")?.trim().to_ascii_lowercase();
            let name = arg_str(args, "name").unwrap_or("").trim();
            let line = match action.as_str() {
                "save" | "restore" if name.is_empty() => return Err(format!("{action} needs a name")),
                "save" | "restore" => format!("settings {action} {name}"),
                "reset" => "settings reset".to_owned(),
                "list" => "settings snapshots".to_owned(),
                _ => return Err("action: save, restore, reset or list".into()),
            };
            command_lines(&line, Duration::from_secs(10))
        }
        "larp_memory" => {
            let log = newest_log().ok_or("no run log found")?;
            let start = file_len(&log);
            command("memory", Duration::from_secs(10))?;
            match wait_lines(&log, start, Duration::from_secs(10), |l| l.contains("memory report:")) {
                Some((line, _)) => Ok(line.split("memory report:").nth(1).unwrap_or(&line).trim().to_owned()),
                None => Err("no memory report in 10 s (it is written at the once-a-second frame line; frames stalled?)".into()),
            }
        }
        "larp_stacks" => {
            let max = (arg_num(args, "max_lines").unwrap_or(250.0) as usize).clamp(20, 2000);
            let log = newest_log().ok_or("no run log found")?;
            let start = file_len(&log);
            command("stacks", Duration::from_secs(10))?;
            // The stacks follow the answer; gather until the log is quiet.
            std::thread::sleep(Duration::from_millis(1500));
            let (lines, _) = read_lines(&log, start)?;
            let at = lines.iter().position(|l| l.contains("every thread's stack follows")).map_or(0, |i| i + 1);
            let body: Vec<String> = lines[at..].iter().filter(|l| !l.contains(" INFO ") || l.contains("stack")).take(max).cloned().collect();
            Ok(cut_all(&body))
        }
        "larp_command" => {
            let c = arg_str(args, "command").ok_or("command is required")?;
            command_lines(c, Duration::from_secs(15))
        }
        "larp_replacement_shaders" => {
            let dir = std::env::var_os("LARP_SHADER_REPLACE").map(PathBuf::from).ok_or("LARP_SHADER_REPLACE is not set")?;
            let f = arg_str(args, "filter").unwrap_or("").to_ascii_lowercase();
            // `<hash>.<stage>.<part>`: one line per hash, with its stages and parts.
            let mut by_hash: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
            for e in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?.filter_map(|e| e.ok()) {
                let name = e.file_name().to_string_lossy().into_owned();
                if !f.is_empty() && !name.to_ascii_lowercase().contains(&f) {
                    continue;
                }
                let (hash, rest) = name.split_once('.').unwrap_or((&name, ""));
                by_hash.entry(hash.to_owned()).or_default().push(rest.to_owned());
            }
            let lines: Vec<String> = by_hash.iter().map(|(h, parts)| format!("{h}  {}", parts.join(", "))).collect();
            Ok(format!("{} ({} shaders)\n{}", dir.display(), lines.len(), lines.join("\n")))
        }
        _ => Err(format!("unknown tool `{name}`")),
    }
}

// ---------------------------------------------------------------- files

fn larp_home() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default().join("larp")
}

fn control_file() -> PathBuf {
    std::env::var_os("LARP_CONTROL").map(PathBuf::from).unwrap_or_else(|| larp_home().join("control.txt"))
}

fn logs_dir() -> PathBuf {
    std::env::var_os("LARP_LOGS").map(PathBuf::from).unwrap_or_else(|| larp_home().join("logs"))
}

fn newest_log() -> Option<PathBuf> {
    std::fs::read_dir(logs_dir())
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.starts_with("run-") && n.ends_with(".log")
        })
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

fn file_len(p: &Path) -> u64 {
    std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

/// Escape codes out of a log line.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for d in chars.by_ref() {
                    if d.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out
}

fn cut(line: &str) -> String {
    const MOST: usize = 400;
    if line.chars().count() > MOST {
        let s: String = line.chars().take(MOST).collect();
        format!("{s} …")
    } else {
        line.to_owned()
    }
}

fn cut_all(lines: &[String]) -> String {
    lines.iter().map(|l| cut(l)).collect::<Vec<_>>().join("\n")
}

/// The whole lines of `path` from byte `from` on (escape codes removed), and
/// where the last whole line ends.
fn read_lines(path: &Path, from: u64) -> Result<(Vec<String>, u64), String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.seek(SeekFrom::Start(from)).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let end = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let text = String::from_utf8_lossy(&bytes[..end]);
    Ok((text.lines().map(plain).collect(), from + end as u64))
}

/// Waits for a line from byte `from` of `path` on that `matches`.
fn wait_lines(path: &Path, mut from: u64, timeout: Duration, matches: impl Fn(&str) -> bool) -> Option<(String, Vec<String>)> {
    let deadline = Instant::now() + timeout;
    let mut seen = Vec::new();
    loop {
        if let Ok((lines, end)) = read_lines(path, from) {
            from = end;
            for l in lines {
                if matches(&l) {
                    return Some((l, seen));
                }
                seen.push(l);
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Sends `cmd` to the running game and returns its `ok` answer (an `error`
/// answer is an `Err`). With `lines`, the answer's `|` lines come first.
fn send(cmd: &str, timeout: Duration) -> Result<(String, Vec<String>), String> {
    let log = newest_log().ok_or("no run log found: is larp running with run-larp.ps1 -Log?")?;
    let start = file_len(&log);
    let id = format!(
        "m{}",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0) % 100_000_000
    );
    let path = control_file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    writeln!(f, "{id} {cmd}").map_err(|e| e.to_string())?;
    drop(f);
    let ok = format!("control {id} ok: ");
    let err = format!("control {id} error: ");
    let bar = format!("control {id} | ");
    match wait_lines(&log, start, timeout, |l| l.contains(&ok) || l.contains(&err)) {
        Some((line, seen)) => {
            let body: Vec<String> =
                seen.iter().filter_map(|l| l.split_once(&bar).map(|(_, rest)| rest.to_owned())).collect();
            if let Some((_, rest)) = line.split_once(&ok) {
                Ok((rest.to_owned(), body))
            } else {
                Err(line.split_once(&err).map_or(line.clone(), |(_, r)| r.to_owned()))
            }
        }
        None => Err(format!(
            "no answer in {} s in {}: is larp running (started with LARP_CONTROL={}), or are its frames stalled?",
            timeout.as_secs(),
            log.display(),
            path.display()
        )),
    }
}

fn command(cmd: &str, timeout: Duration) -> Result<String, String> {
    send(cmd, timeout).map(|(a, _)| a)
}

fn command_lines(cmd: &str, timeout: Duration) -> Result<String, String> {
    let (answer, body) = send(cmd, timeout)?;
    if body.is_empty() { Ok(answer) } else { Ok(format!("{answer}\n{}", body.join("\n"))) }
}

// ---------------------------------------------------------------- status

fn larp_running() -> Option<String> {
    let out = std::process::Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq larp.exe", "/FO", "CSV", "/NH"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let pids: Vec<String> = text
        .lines()
        .filter(|l| l.to_ascii_lowercase().starts_with("\"larp.exe\""))
        .filter_map(|l| l.split(',').nth(1).map(|p| p.trim_matches('"').to_owned()))
        .collect();
    (!pids.is_empty()).then(|| pids.join(", "))
}

struct Window {
    time: String,
    fps: String,
    ms: String,
    prep: String,
    gpu: String,
    draws: String,
    making: String,
    longest: String,
}

/// The value after `key` in `line`, up to the next space or comma.
fn after<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let i = line.find(key)? + key.len();
    let rest = line[i..].trim_start();
    Some(rest.split([' ', ',', ')', ';']).next().unwrap_or(""))
}

/// The number just before `key` in `line`.
fn before<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let i = line.find(key)?;
    line[..i].trim_end().rsplit([' ', '(', ',']).next()
}

fn windows(lines: &[String]) -> Vec<Window> {
    let mut out: Vec<Window> = Vec::new();
    for l in lines {
        if l.contains(" fps, ") && l.contains(" ms/frame ") {
            out.push(Window {
                time: l.get(11..19).unwrap_or("").to_owned(),
                fps: before(l, " fps, ").unwrap_or("?").to_owned(),
                ms: before(l, " ms/frame").unwrap_or("?").to_owned(),
                prep: before(l, " ms preparing").unwrap_or("?").to_owned(),
                gpu: before(l, " ms on the GPU").unwrap_or("?").to_owned(),
                draws: before(l, " draws/frame").unwrap_or("?").to_owned(),
                making: before(l, " being made)").unwrap_or("?").to_owned(),
                longest: String::new(),
            });
        } else if l.contains("times between presents")
            && let (Some(w), Some(longest)) = (out.last_mut(), after(l, "longest"))
            && w.longest.is_empty()
        {
            w.longest = longest.to_owned();
        }
    }
    out
}

fn table(ws: &[Window]) -> String {
    let mut s = String::from("UTC time   fps    ms/frame  larp CPU  GPU wait  draws  making  longest frame ms\n");
    for w in ws {
        s.push_str(&format!(
            "{:<10} {:>5}  {:>8}  {:>8}  {:>8}  {:>5}  {:>6}  {:>8}\n",
            w.time, w.fps, w.ms, w.prep, w.gpu, w.draws, w.making, w.longest
        ));
    }
    s
}

fn frames(last: usize) -> Result<String, String> {
    let log = newest_log().ok_or("no run log found")?;
    let (lines, _) = read_lines(&log, 0)?;
    let ws = windows(&lines);
    let from = ws.len().saturating_sub(last.max(1));
    Ok(format!("{}\n{}", log.display(), table(&ws[from..])))
}

fn status() -> Result<String, String> {
    let mut s = String::new();
    match larp_running() {
        Some(pids) => s.push_str(&format!("larp is running (pid {pids})\n")),
        None => s.push_str("larp is not running\n"),
    }
    let Some(log) = newest_log() else {
        s.push_str("no run log found\n");
        return Ok(s);
    };
    let meta = std::fs::metadata(&log).ok();
    let age = meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).map_or(0, |d| d.as_secs());
    s.push_str(&format!(
        "newest log: {} ({} KB, written {} s ago)\ncontrol file: {}\n",
        log.display(),
        meta.map_or(0, |m| m.len() / 1024),
        age,
        control_file().display()
    ));
    let (lines, _) = read_lines(&log, 0)?;
    if let Some(l) = lines.iter().find(|l| l.contains("control: listening")) {
        s.push_str(&format!("live control: on ({})\n", cut(l.split_once("listening to ").map_or(l.as_str(), |(_, p)| p))));
    } else {
        s.push_str("live control: not in this run's log (started without LARP_CONTROL, or an older build)\n");
    }
    let ws = windows(&lines);
    let from = ws.len().saturating_sub(6);
    s.push_str(&table(&ws[from..]));
    let menu: Vec<&String> = lines.iter().filter(|l| l.contains("settings       menu:")).collect();
    if !menu.is_empty() {
        s.push_str("F10 menu changes this run:\n");
        for l in menu.iter().rev().take(8).rev() {
            s.push_str(&format!("  {}\n", cut(l.trim_start_matches("settings       menu: "))));
        }
    }
    let bad: Vec<&String> = lines
        .iter()
        .filter(|l| {
            l.contains("device removed") && l.contains("ERROR")
                || l.starts_with("larp: host GPU failure")
                || l.contains("panicked")
                || l.contains("Aftermath: no dump")
        })
        .collect();
    if bad.is_empty() {
        s.push_str("no device removal or crash in this log\n");
    } else {
        s.push_str("device removal / crash lines:\n");
        for l in bad.iter().take(4) {
            s.push_str(&format!("  {}\n", cut(l)));
        }
    }
    Ok(s)
}

// ---------------------------------------------------------------- crash report

/// Days from 1970-01-01 to a civil date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Seconds since 1970 of `Y?M?D?h?m?s[.frac]` (any separators), the time
/// taken as given (UTC or local).
fn stamp_secs(text: &str) -> Option<f64> {
    let digits: Vec<&str> = text.split(|c: char| !c.is_ascii_digit() && c != '.').filter(|s| !s.is_empty()).collect();
    if digits.len() < 6 {
        return None;
    }
    let n = |i: usize| digits[i].parse::<i64>().ok();
    let secs: f64 = digits[5].parse().ok()?;
    let days = days_from_civil(n(0)?, n(1)?, n(2)?);
    Some(days as f64 * 86_400.0 + (n(3)? * 3600 + n(4)? * 60) as f64 + secs)
}

/// The UTC time a log line begins with.
fn line_secs(line: &str) -> Option<f64> {
    let head = line.get(..27)?;
    (head.as_bytes().get(4) == Some(&b'-') && head.contains('T')).then(|| stamp_secs(head)).flatten()
}

/// The local offset from UTC in seconds, from a pair of the same moment,
/// rounded to a quarter hour.
fn offset(local: f64, utc: f64) -> f64 {
    ((local - utc) / 900.0).round() * 900.0
}

fn file_created_utc(p: &Path) -> Option<f64> {
    let t = std::fs::metadata(p).ok()?.created().ok()?;
    Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64())
}

fn crash_report(log: &Path) -> Result<String, String> {
    let (lines, _) = read_lines(log, 0)?;
    let is_crash = |l: &str| {
        l.contains("device removal:")
            || l.contains("host GPU device removed")
            || l.starts_with("larp: host GPU failure")
            || l.contains("panicked")
            || l.contains("larp: crash")
            || l.contains("EXCEPTION_")
    };
    let Some(at) = lines.iter().position(|l| is_crash(l)) else {
        return Ok(format!(
            "{}: no crash or device removal in this log ({} lines; last: {})",
            log.display(),
            lines.len(),
            lines.last().map_or("", |l| l.as_str())
        ));
    };
    // The first call that failed for the removal (DXGI_ERROR_DEVICE_REMOVED,
    // "suspended"): before the removal's own report, often by 100 ms of
    // other threads' failed calls.
    let removed = |l: &str| {
        l.contains("0x887A0005") || l.contains("0x887a0005") || l.contains("GPU device instance has been suspended")
    };
    let first_failed = lines[..=at].iter().position(|l| removed(l) && line_secs(l).is_some());
    // The crash's time: the first failed call's, else its line's, or the
    // nearest line before with one.
    let crash_utc = first_failed
        .and_then(|i| line_secs(&lines[i]))
        .or_else(|| lines[..=at].iter().rev().find_map(|l| line_secs(l)));
    let first_utc = lines.iter().find_map(|l| line_secs(l));
    let stem = log.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let local_offset = stem.strip_prefix("run-").and_then(stamp_secs_compact).zip(first_utc).map(|(l, u)| offset(l, u));
    let within = |l: &str, before: f64, after: f64| match (line_secs(l), crash_utc) {
        (Some(t), Some(c)) => t >= c - before && t <= c + after,
        _ => false,
    };
    let mut r = String::new();
    let mut key = String::new();
    let section = |title: &str, body: Vec<String>, keep: bool, r: &mut String, key: &mut String| {
        let text = format!("== {title} ({})\n{}\n", body.len(), body.iter().map(|l| cut(l)).collect::<Vec<_>>().join("\n"));
        r.push_str(&text);
        r.push('\n');
        if keep {
            key.push_str(&text);
        }
    };
    let mut head = vec![
        format!("log: {}", log.display()),
        format!("crash line {} of {}: {}", at + 1, lines.len(), lines[at]),
    ];
    if let Some(i) = first_failed {
        head.push(format!("first failed call (the time below): line {}: {}", i + 1, lines[i]));
    }
    head.extend([
        format!(
            "crash time: {} UTC{}",
            crash_utc.map_or("?".to_owned(), clock),
            match (crash_utc, local_offset) {
                (Some(c), Some(o)) => format!(" = {} local (UTC{:+}h)", clock(c + o), o / 3600.0),
                _ => String::new(),
            }
        ),
    ]);
    section("crash", head, true, &mut r, &mut key);
    let ours: Vec<String> =
        lines.iter().filter(|l| l.contains("removal crumbs:") || l.contains("removal calls:")).cloned().collect();
    let ours = if ours.is_empty() {
        vec!["none: a build without crumbs.rs and calls.rs, or LARP_CRUMBS not set (run-larp.ps1 sets it)".to_owned()]
    } else {
        ours
    };
    section("larp's breadcrumbs (where the card was) and D3D12 calls in progress", ours, true, &mut r, &mut key);
    let removal: Vec<String> = lines
        .iter()
        .filter(|l| {
            l.contains("device removal:")
                || l.contains("the submission at the removal")
                || l.contains("host GPU device removed")
                || l.contains("landing at the removal")
                || l.contains("in the line at the removal")
                || l.starts_with("larp: host GPU failure")
        })
        .cloned()
        .collect();
    key.push_str(&format!(
        "== the submissions and lists at the removal: {} lines, in the full report\n\n",
        removal.len()
    ));
    section("the submissions and lists at the removal", removal, false, &mut r, &mut key);
    let ws = windows(&lines[..=at]);
    let from = ws.len().saturating_sub(8);
    let table_text = table(&ws[from..]);
    section("frame windows before it", table_text.lines().map(str::to_owned).collect(), true, &mut r, &mut key);
    let menu: Vec<String> = lines[..=at]
        .iter()
        .rev()
        .filter(|l| l.contains("settings       menu:") || l.contains("given at once to the title's settings manager") || l.contains(" control m"))
        .take(30)
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    section("settings changes and control commands this run", menu, true, &mut r, &mut key);
    let slow: Vec<String> = lines[..=at]
        .iter()
        .rev()
        .filter(|l| within(l, 60.0, 0.0) && (l.contains("slow, over 250 ms") || l.contains("pipeline") && l.contains(" WARN ")))
        .take(20)
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    section("slow submissions and pipeline warnings, last minute", slow, true, &mut r, &mut key);
    let warns: Vec<String> = lines[..at]
        .iter()
        .rev()
        .filter(|l| within(l, 60.0, 0.0) && (l.contains(" WARN ") || l.contains(" ERROR ")))
        .take(60)
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    section("warnings and errors, last minute", warns, false, &mut r, &mut key);
    let mem: Vec<String> = lines[..=at]
        .iter()
        .rev()
        .filter(|l| l.contains("memory report:") || l.contains("card memory") || l.contains("over the budget") || l.contains("budget"))
        .take(6)
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    section("memory lines", mem, true, &mut r, &mut key);
    // The watch script's card-memory samples: local HH:MM:SS.
    let vram = log.with_file_name(format!("{stem}.vram.csv"));
    let mut vram_rows = Vec::new();
    if let (Ok(text), Some(c), Some(o)) = (std::fs::read_to_string(&vram), crash_utc, local_offset) {
        let crash_local = (c + o).rem_euclid(86_400.0);
        for row in text.lines() {
            let t = row.split(',').next().unwrap_or("");
            let parts: Vec<f64> = t.split(':').filter_map(|p| p.parse().ok()).collect();
            if parts.len() == 3 {
                let s = parts[0] * 3600.0 + parts[1] * 60.0 + parts[2];
                if s >= crash_local - 60.0 && s <= crash_local + 5.0 {
                    vram_rows.push(row.to_owned());
                }
            } else if row.starts_with("time") {
                vram_rows.push(row.to_owned());
            }
        }
    }
    section(&format!("card memory samples, last minute ({})", vram.display()), vram_rows, true, &mut r, &mut key);
    // nvidia-smi's samples: the newest file covering the crash.
    let mut smi_rows = Vec::new();
    if let Some(c) = crash_utc {
        let mut files: Vec<PathBuf> = std::fs::read_dir(logs_dir())
            .map(|d| {
                d.filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("gpu-") && n.to_string_lossy().ends_with(".csv")))
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        for f in files.iter().rev() {
            let Ok(text) = std::fs::read_to_string(f) else { continue };
            let mut rows = text.lines();
            let header = rows.next().unwrap_or("").to_owned();
            let all: Vec<&str> = rows.collect();
            let Some(first) = all.first().and_then(|r| stamp_secs(r.split(',').next().unwrap_or(""))) else { continue };
            let o = file_created_utc(f).map_or(local_offset.unwrap_or(0.0), |u| offset(first, u));
            let hits: Vec<String> = all
                .iter()
                .filter(|row| {
                    stamp_secs(row.split(',').next().unwrap_or("")).is_some_and(|t| t - o >= c - 60.0 && t - o <= c + 5.0)
                })
                .map(|r| (*r).to_owned())
                .collect();
            if !hits.is_empty() {
                smi_rows.push(format!("{} ({header})", f.display()));
                smi_rows.extend(hits);
                break;
            }
        }
    }
    section("nvidia-smi samples, last minute (busy %, MiB used, W, MHz)", smi_rows, true, &mut r, &mut key);
    let last: Vec<String> = lines[at.saturating_sub(80)..lines.len().min(at + 40)].to_vec();
    section("the lines around the crash", last, false, &mut r, &mut key);
    // GPU traces saved after it.
    let traces: Vec<String> = std::fs::read_dir(logs_dir())
        .map(|d| {
            d.filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().ends_with(".etl"))
                .filter(|e| {
                    let t = e.metadata().and_then(|m| m.modified()).ok();
                    let log_t = std::fs::metadata(log).and_then(|m| m.modified()).ok();
                    matches!((t, log_t), (Some(t), Some(l)) if t >= l)
                })
                .map(|e| format!("{} ({} MB)", e.path().display(), e.metadata().map_or(0, |m| m.len() >> 20)))
                .collect()
        })
        .unwrap_or_default();
    section("GPU traces saved after it (gpu-trace.ps1 -Stop)", traces, true, &mut r, &mut key);
    let out = logs_dir().join(format!("crash-{}.txt", stem.trim_start_matches("run-")));
    std::fs::write(&out, &r).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(format!("full report: {}\n\n{key}", out.display()))
}

/// Seconds of a `YYYYMMDD-HHMMSS` stamp (a run log's name: local time).
fn stamp_secs_compact(s: &str) -> Option<f64> {
    let (d, t) = s.split_once('-')?;
    if d.len() != 8 || t.len() != 6 {
        return None;
    }
    stamp_secs(&format!("{}-{}-{} {}:{}:{}", &d[..4], &d[4..6], &d[6..], &t[..2], &t[2..4], &t[4..]))
}

/// `HH:MM:SS.mmm` of seconds since 1970.
fn clock(secs: f64) -> String {
    let day = secs.rem_euclid(86_400.0);
    format!("{:02}:{:02}:{:06.3}", (day / 3600.0) as u32, (day / 60.0 % 60.0) as u32, day % 60.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        let a = stamp_secs("2026-12-06T03:27:42.369746Z").unwrap();
        let b = stamp_secs("2026/12/06 13:27:42.369746").unwrap();
        assert_eq!(offset(b, a), 36_000.0);
        assert_eq!(clock(a), "03:27:42.370");
        assert_eq!(stamp_secs_compact("20261206-132317"), stamp_secs("2026-12-06 13:23:17"));
        assert!(line_secs("\u{1b}[2m2026").is_none());
        assert!(line_secs("2026-12-06T03:27:42.369746Z ERROR x").is_some());
    }
}