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
