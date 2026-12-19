//! The game's own crash log, as numbers, on the next join.
//!
//! Some crashes are caught by the title's own handler (Breakpad), which writes
//! `game_scarlett_master-<date>-<time>-<pid>.crash.log` to its temp folder (T:)
//! and ends the process: larp writes no crash file then, so the crash receipt
//! has nothing to send. A friend crashed four times in 16 minutes (2026-12-11)
//! with no report at all. This sends what that log says about the game's pools
//! and memory: counts only, never positions, names or text. Off with
//! `mod sixm reports off`, like the crash receipt.
use std::path::{Path, PathBuf};

const WINDOW: u64 = 3 * 86400;
const SENT: &str = ".sixm-title-crash-sent";

fn temp_dir() -> Option<PathBuf> {
    let logs = crate::crash::logs()?;
    let data = std::env::var_os("LARP_DATA_DIR")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| logs.parent().unwrap_or(&logs).join("data"));
    Some(data.join("7952987A").join("temp"))
}

/// The newest title crash log not sent yet: its name and the report line.
pub fn pending() -> Option<(String, String)> {
    if !crate::crash::enabled() {
        return None;
    }
    pending_in(&temp_dir()?, &crate::crash::logs()?)
}

fn pending_in(temp: &Path, logs: &Path) -> Option<(String, String)> {
    let mut found: Vec<(String, std::time::SystemTime)> = std::fs::read_dir(temp)
        .ok()?
        .take(512)
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_str()?.to_owned();
            stamp(&n)?;
            Some((n, e.metadata().ok()?.modified().ok()?))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    let (name, when) = found.pop()?;
    if when.elapsed().ok()?.as_secs() > WINDOW {
        return None;
    }
    if std::fs::read_to_string(logs.join(SENT)).ok().is_some_and(|s| s.trim() == name) {
        return None;
    }
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(temp.join(&name)).ok()?.take(64 * 1024).read_to_string(&mut text).ok()?;
    Some((name.clone(), line(stamp(&name)?, &text)))
}

/// Records that the log `name` was sent.
pub fn mark_sent(name: &str) {
    if let Some(logs) = crate::crash::logs() {
        let _ = std::fs::write(logs.join(SENT), name);
    }
}

/// `20261211201817` from `game_scarlett_master-20261211-201817-22952.crash.log`.
fn stamp(name: &str) -> Option<String> {
    let rest = name.strip_prefix("game_scarlett_master-")?.strip_suffix(".crash.log")?;
    let mut parts = rest.split('-');
    let (date, clock, pid) = (parts.next()?, parts.next()?, parts.next()?);
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    (digits(date, 8) && digits(clock, 6) && !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) && parts.next().is_none())
        .then(|| format!("{date}{clock}"))
}

/// The report: `ev=title_crash stamp=... key=number ...` for each number found.
fn line(stamp: String, text: &str) -> String {
    let mut out = vec![format!("ev=title_crash stamp={stamp}")];
    let mut section = "";
    let num = |s: &str| s.trim().parse::<u64>().ok();
    let pair = |s: &str| s.split_once('/').and_then(|(a, b)| Some((num(a)?, num(b.split_whitespace().next()?)?)));
    for raw in text.lines() {
        let l = raw.trim();
        if let Some(s) = l.strip_prefix("=========") {
            section = s.trim_matches(|c| c == '=' || c == ' ');
            continue;
        }
        let Some((key, value)) = l.split_once(':') else { continue };
        let key = key.trim_start_matches("- ").trim();
        let value = value.trim();
        match (section, key) {
            ("SYSTEM INFO", "Game Running Time") => {
                // 1h:5m:58s
                let secs = raw.split_once(':').map(|(_, v)| v).unwrap_or("").split(':').filter_map(|p| {
                    let p = p.trim();
                    let (n, unit) = p.split_at(p.len().saturating_sub(1));
                    Some(num(n)? * match unit { "h" => 3600, "m" => 60, "s" => 1, _ => return None })
                }).sum::<u64>();
                out.push(format!("run_s={secs}"));
            }
            ("SYSTEM INFO", "Frame") => if let Some(n) = num(value) { out.push(format!("frame={n}")) },
            ("SYSTEM INFO", "Streaming Requests") => if let Some(n) = num(value) { out.push(format!("streaming={n}")) },
            ("MEMORYINFO", "Game Physical") => if let Some((a, b)) = pair(value) { out.push(format!("phys_mb={} phys_max_mb={}", a >> 20, b >> 20)) },
            ("POOLS", "VEHICLE" | "PED" | "OBJECT" | "INSTANCE_LIST" | "PARTICLESYSTEM") => if let Some((a, b)) = pair(value) {
                let k = key.to_ascii_lowercase();
                out.push(format!("{k}={a} {k}_max={b}"));
            },
            ("VEHICLES", "ambient" | "mission" | "parked") => if let Some(n) = num(value) { out.push(format!("cars_{key}={n}")) },
            ("VEHICLES", "Cars") => if let Some(sd) = value.split("superdummy:").nth(1).and_then(|s| num(s.split(')').next()?)) { out.push(format!("cars_superdummy={sd}")) },
            ("PEDS", "mission" | "scenario" | "wander") => if let Some(n) = num(value) { out.push(format!("peds_{key}={n}")) },
            ("PEDS", "Peds") => if let Some(d) = value.split("dummy:").nth(1).and_then(|s| num(s.split(')').next()?)) { out.push(format!("peds_dummy={d}")) },
            _ => {}
        }
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "\n###### DEBUG INFO ######\n\n========= SYSTEM INFO =========\nGame Running Time: 1h:5m:58s\nFrame: 90984\nStreaming Requests: 139\n\n========= MEMORYINFO =========\nGame Physical: 1169636192/4026531840\n\n========= MISC INFO =========\nCamera Position: <-1230.508179, 1052.919800, 7.619923>\nVersion: 930.048.020-vb_sub_story\n\n========= PLAYER =========\nPosition: <-1230.360352, 1059.009766, 5.209047> [T:198157385]\n\n========= POOLS =========\n - VEHICLE: 573/700\n - PED: 292/600\n - OBJECT: 5142/27500\n\n========= PEDS =========\nPeds: 292/600 (real: 232, dummy: 60)\n - mission: 11\n - scenario: 55\n - wander: 69\n\n========= VEHICLES =========\nCars: 573/700 (real: 3(1 traffic), dummy: 1, superdummy: 196) - clones: 0\n - ambient: 153\n - mission: 6\n - parked: 414\n";

    #[test]
    fn a_title_crash_log_becomes_numbers_only() {
        let l = line("20261211201817".into(), LOG);
        assert_eq!(l, "ev=title_crash stamp=20261211201817 run_s=3958 frame=90984 streaming=139 phys_mb=1115 phys_max_mb=3840 vehicle=573 vehicle_max=700 ped=292 ped_max=600 object=5142 object_max=27500 peds_dummy=60 peds_mission=11 peds_scenario=55 peds_wander=69 cars_superdummy=196 cars_ambient=153 cars_mission=6 cars_parked=414");
        // Nothing but what the server's stats filter takes, and no position.
        assert!(l.chars().all(|c| c.is_ascii_alphanumeric() || "_=. -".contains(c)));
        assert!(!l.contains("1230") && !l.contains("1059") && l.len() < 400);
    }

    #[test]
    fn only_title_crash_logs_are_read_and_each_once() -> std::io::Result<()> {
        assert_eq!(stamp("game_scarlett_master-20261211-201817-22952.crash.log").as_deref(), Some("20261211201817"));
        assert!(stamp("00000000-0000-0000-0000-000000000000.dmp").is_none());
        assert!(stamp("game_scarlett_master-2026121-201817-1.crash.log").is_none());
        let dir = std::env::temp_dir().join(format!("sixm-titlecrash-{}", std::process::id()));
        let (temp, logs) = (dir.join("temp"), dir.join("logs"));
        std::fs::create_dir_all(&temp)?;
        std::fs::create_dir_all(&logs)?;
        std::fs::write(temp.join("game_scarlett_master-20261210-101010-1.crash.log"), LOG)?;
        std::fs::write(temp.join("game_scarlett_master-20261211-201817-22952.crash.log"), LOG)?;
        let (name, l) = pending_in(&temp, &logs).expect("the newest");
        assert_eq!(name, "game_scarlett_master-20261211-201817-22952.crash.log");
        assert!(l.starts_with("ev=title_crash stamp=20261211201817 "));
        std::fs::write(logs.join(SENT), &name)?;
        assert!(pending_in(&temp, &logs).is_none());
        std::fs::remove_dir_all(&dir)
    }
}

/// A reason in the characters the server's `stats` resource takes: it drops
/// a line with any other.
fn sendable(why: &str) -> String {
    why.chars().map(|c| if c.is_ascii_alphanumeric() || "_=%. -".contains(c) { c } else { ' ' }).take(300).collect()
}

#[test]
fn a_reason_reaches_the_server_whatever_it_holds() {
    assert_eq!(sendable("title+f20cb4 is [48, 8b], not ours: it's new"), "title f20cb4 is  48  8b   not ours  it s new");
    assert_eq!(sendable(&"x".repeat(900)).len(), 300);
}

/// Starts a thread that reads this run's larp log as it grows and reports
/// each native larp blocked after it faulted: its name and where in the
/// title (`ev=native_fault name=GET_CLOSEST_VEHICLE at=0x... blocked=1`),
/// nothing else from the log. A blocked native answers nothing for the rest
/// of the run, and a friend's game made no car copies for that reason.
///
/// The thread is stopped and waited for when the mod unloads ([`stop`]): one
/// left running woke in a reloaded copy's code and crashed the game
/// (build 146, 2026-12-11).
pub fn watch_native_faults() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("sixm-faults".into()).spawn(|| {
            let started = std::time::SystemTime::now();
            let Some(logs) = crate::crash::logs() else { return };
            // This run's log: the newest one already there when the mod loaded.
            let Some(log) = newest_run(&logs, started) else { return };
            let mut last_health = None;
            let mut last_why = None;
            let mut last_movement_why = None;
            let mut at = 0u64;
            let mut rest = String::new();
            loop {
                if STOP.load(std::sync::atomic::Ordering::Acquire) {
                    return;
                }
                if crate::crash::enabled() {
                    // Catch-up reads can loop immediately; sample independently of log volume.
                    if last_health.is_none_or(|t: std::time::Instant| t.elapsed().as_secs() >= 15) {
                        last_health = Some(std::time::Instant::now());
                        match crate::crashfix::movement_sample() {
                            Ok(line) => crate::stats::event(line),
                            Err(why) if last_movement_why.as_ref() != Some(&why) => {
                                crate::stats::event(format!("ev=movement_unknown {}", sendable(&why)));
                                last_movement_why = Some(why);
                            }
                            Err(_) => {}
                        }
                        match crate::crashfix::drawable_sample() {
                            Ok(line) => crate::stats::event(line),
                            // Once a reason: it is the same every 15 s.
                            Err(why) if last_why.as_ref() != Some(&why) => {
                                crate::stats::event(format!("ev=drawable_unknown {}", sendable(&why)));
                                last_why = Some(why);
                            }
                            Err(_) => {}
                        }
                    }
                    use std::io::{Read, Seek, SeekFrom};
                    if let Ok(mut f) = std::fs::File::open(&log)
                        && f.seek(SeekFrom::Start(at)).is_ok()
                    {
                        let mut bytes = Vec::new();
                        if let Ok(n) = f.take(8 << 20).read_to_end(&mut bytes) {
                            at += n as u64;
                            rest.push_str(&String::from_utf8_lossy(&bytes));
                            let keep = rest.rfind('\n').map_or(0, |i| i + 1);
                            for l in rest[..keep].lines() {
                                if let Some(line) = fault_line(l) {
                                    crate::stats::event(line);
                                }
                            }
                            rest.drain(..keep);
                            if n == 8 << 20 { continue; }
                        }
                    }
                }
                for _ in 0..60 {
                    if STOP.load(std::sync::atomic::Ordering::Acquire) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            }
        });
        if let Ok(t) = spawned {
            *WATCHER.lock().unwrap_or_else(|e| e.into_inner()) = Some(t);
        }
    });
}

static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static WATCHER: std::sync::Mutex<Option<std::thread::JoinHandle<()>>> = std::sync::Mutex::new(None);

#[repr(C)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    thread: u32,
    process: u32,
    base_pri: i32,
    delta_pri: i32,
    flags: u32,
}

#[cfg_attr(windows, link(name = "kernel32"))]
unsafe extern "win64" {
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> isize;
    fn Thread32First(snap: isize, entry: *mut ThreadEntry) -> i32;
    fn Thread32Next(snap: isize, entry: *mut ThreadEntry) -> i32;
    fn OpenThread(access: u32, inherit: i32, id: u32) -> isize;
    fn GetThreadDescription(thread: isize, name: *mut *mut u16) -> i32;
    fn TerminateThread(thread: isize, code: u32) -> i32;
    fn CloseHandle(h: isize) -> i32;
    fn LocalFree(p: *mut u16) -> *mut u16;
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
}

/// When the mod loads: ends a log watcher an older copy left running.
/// Build 146 never stopped its watcher, which sleeps 15 s at a time inside
/// that copy's (now unloaded) code; woken, it crashed the game. It holds
/// nothing while it sleeps, and this runs before it can wake.
pub fn end_old_watchers() -> usize {
    let mut ended = 0;
    // SAFETY: Win32 calls on this process's own threads, handles closed.
    unsafe {
        let snap = CreateToolhelp32Snapshot(4, 0);
        if snap == -1 {
            return 0;
        }
        let (me, this) = (GetCurrentProcessId(), GetCurrentThreadId());
        let mut e = ThreadEntry { size: std::mem::size_of::<ThreadEntry>() as u32, usage: 0, thread: 0, process: 0, base_pri: 0, delta_pri: 0, flags: 0 };
        let mut ok = Thread32First(snap, &mut e);
        while ok != 0 {
            if e.process == me && e.thread != this {
                let h = OpenThread(0x0001 | 0x0800, 0, e.thread);
                if h != 0 {
                    let mut name: *mut u16 = std::ptr::null_mut();
                    if GetThreadDescription(h, &mut name) >= 0 && !name.is_null() {
                        let len = (0..256).take_while(|&i| *name.add(i) != 0).count();
                        if String::from_utf16_lossy(std::slice::from_raw_parts(name, len)) == "sixm-faults"
                            && TerminateThread(h, 0) != 0
                        {
                            ended += 1;
                        }
                        LocalFree(name);
                    }
                    CloseHandle(h);
                }
            }
            ok = Thread32Next(snap, &mut e);
        }
        CloseHandle(snap);
    }
    ended
}

/// Before the mod unloads: the log watcher out of our code.
pub fn stop() {
    STOP.store(true, std::sync::atomic::Ordering::Release);
    if let Some(t) = WATCHER.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = t.join();
    }
}

fn newest_run(logs: &Path, before: std::time::SystemTime) -> Option<PathBuf> {
    std::fs::read_dir(logs).ok()?.flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with("run-") && n.ends_with(".log")))
        .filter(|e| e.metadata().ok().and_then(|m| m.created().ok()).is_some_and(|c| c <= before))
        .max_by_key(|e| e.file_name())
        .map(|e| e.path())
}

/// `ev=native_fault ...` for a larp line about a mod's native that faulted.
fn fault_line(l: &str) -> Option<String> {
    let (before, after) = l.split_once(" faulted: ")?;
    if !before.contains("mods: ") { return None; }
    // The word just before " faulted": `... larp::mods: mods: NAME faulted: ...`.
    let name = before.rsplit(' ').next()?.trim();
    // Native names are upper case, or a hash (0x...).
    if name.is_empty() || !(name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        || (name.starts_with("0x") && name[2..].bytes().all(|b| b.is_ascii_hexdigit()))) {
        return None;
    }
    let at = after.split_once("title+0x").map(|(_, h)| h.chars().take_while(|c| c.is_ascii_hexdigit()).collect::<String>()).filter(|h| !h.is_empty());
    Some(format!("ev=native_fault name={name} at=0x{} blocked={}", at.as_deref().unwrap_or("0"), u8::from(after.contains("blocked for the rest"))))
}

#[cfg(test)]
mod fault_tests {
    #[test]
    fn a_native_fault_line_becomes_name_and_place_only() {
        let l = "2026-12-11T10:18:17.1Z  WARN larp::mods: mods: SET_PED_INTO_VEHICLE faulted: access violation (0xc0000005) at title+0x12fc83d reading 0x0; blocked for the rest of this run (mod 3)";
        assert_eq!(super::fault_line(l).as_deref(), Some("ev=native_fault name=SET_PED_INTO_VEHICLE at=0x12fc83d blocked=1"));
        assert!(super::fault_line("INFO mod: [sixm] mods: something else").is_none());
        assert!(super::fault_line("mods: the fader faulted: x").is_none());
    }
}
