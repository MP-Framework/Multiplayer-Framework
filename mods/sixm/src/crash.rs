//! A crash of the last run, sent to the server once, scrubbed.
//!
//! larp writes `crash-<time>.txt` beside its run logs when the game goes down.
//! The next time this game joins a server, the newest one not yet sent goes to
//! the server's `crash` resource as a few short lines: the headline, the first
//! errors and the last of this mod's own log lines. Home folder, user name,
//! paths, addresses and anything with an `@` are cut out before anything is
//! sent. `mod sixm reports off` turns it off (kept in a file beside the logs).

use std::path::PathBuf;

/// Lines sent for one crash, at most; and the longest one.
const LINES: usize = 70;
const WIDTH: usize = 300;

fn logs() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("larp").join("logs"))
}

fn off_file() -> Option<PathBuf> {
    logs().map(|d| d.join(".sixm-reports-off"))
}

fn sent_file() -> Option<PathBuf> {
    logs().map(|d| d.join(".sixm-crash-sent"))
}

pub fn enabled() -> bool {
    off_file().is_some_and(|f| !f.exists())
}

pub fn set_enabled(on: bool) -> String {
    let Some(f) = off_file() else { return "no logs folder".into() };
    if on {
        let _ = std::fs::remove_file(f);
        "crash reports on: after a crash, the next join sends a scrubbed summary of it to the server".into()
    } else {
        let _ = std::fs::write(f, b"off");
        "crash reports off".into()
    }
}

/// `text` without anything that names this PC or its people.
pub fn scrub(text: &str) -> String {
    let mut homes: Vec<String> = ["USERPROFILE", "LOCALAPPDATA", "APPDATA", "USERNAME", "COMPUTERNAME"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .filter(|v| v.len() >= 3)
        .collect();
    homes.sort_by_key(|h| std::cmp::Reverse(h.len()));
    let mut out = text.to_owned();
    for h in &homes {
        for variant in [h.clone(), h.replace('\\', "/")] {
            let lower = out.to_ascii_lowercase();
            let needle = variant.to_ascii_lowercase();
            let mut next = String::with_capacity(out.len());
            let mut at = 0;
            while let Some(i) = lower[at..].find(&needle) {
                next.push_str(&out[at..at + i]);
                next.push('~');
                at += i + needle.len();
            }
            next.push_str(&out[at..]);
            out = next;
        }
    }
    let words: Vec<String> = out
        .split(' ')
        .map(|w| {
            let t = w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '\\' && c != '/' && c != '.' && c != '@' && c != ':');
            let dots = t.matches('.').count();
            let ip = dots == 3 && t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ':');
            let drive = t.len() > 2 && t.as_bytes()[1] == b':' && (t.as_bytes()[2] == b'\\' || t.as_bytes()[2] == b'/') && t.as_bytes()[0].is_ascii_alphabetic();
            if ip {
                w.replace(t, "<ip>")
            } else if drive {
                // Keep the file's own name: where it was is what matters.
                let leaf = t.rsplit(['\\', '/']).next().unwrap_or("");
                w.replace(t, &format!("<path>/{leaf}"))
            } else if t.contains('@') && !t.starts_with('@') {
                w.replace(t, "<email>")
            } else {
                w.to_owned()
            }
        })
        .collect();
    words
        .join(" ")
        .chars()
        .map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '?' })
        .collect()
}

fn clip(s: &str) -> String {
    let s = scrub(s);
    s.chars().take(WIDTH).collect()
}

/// The newest crash report not yet sent, as lines to send, and a marker to
/// record once sent. Only one from the last three days.
pub fn pending() -> Option<(Vec<String>, String)> {
    if !enabled() {
        return None;
    }
    let dir = logs()?;
    let mut crashes: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let ok = name.starts_with("crash-") && name.ends_with(".txt");
            let modified = e.metadata().ok()?.modified().ok()?;
            ok.then_some((modified, name))
        })
        .collect();
    crashes.sort();
    let (when, name) = crashes.pop()?;
    if when.elapsed().ok()? > std::time::Duration::from_secs(3 * 86400) {
        return None;
    }
    if sent_file().and_then(|f| std::fs::read_to_string(f).ok()).is_some_and(|s| s.trim() == name) {
        return None;
    }
    let body = std::fs::read(dir.join(&name)).ok()?;
    let body = String::from_utf8_lossy(&body[..body.len().min(300_000)]).into_owned();
    let mut lines = vec![format!("file {}", name.trim_start_matches("crash-").trim_end_matches(".txt"))];
    let mut run_log = None;
    for l in body.lines() {
        if let Some(p) = l.strip_prefix("log: ") {
            run_log = Some(PathBuf::from(p.trim()));
        }
    }
    for l in body.lines().filter(|l| l.starts_with("== ") || l.starts_with("crash ")).take(8) {
        lines.push(clip(l));
    }
    let errors: Vec<&str> = body.lines().filter(|l| l.contains(" ERROR ")).collect();
    lines.push(format!("errors in report: {}", errors.len()));
    for l in errors.iter().take(20) {
        lines.push(clip(l));
    }
    // This mod's last words in that run.
    if let Some(log) = run_log.filter(|p| p.starts_with(&dir)) {
        if let Ok(bytes) = std::fs::read(&log) {
            let tail = &bytes[bytes.len().saturating_sub(400_000)..];
            let text = String::from_utf8_lossy(tail);
            let ours: Vec<&str> = text.lines().filter(|l| l.contains("[sixm]") || l.contains(" WARN ")).collect();
            lines.push(format!("sixm lines at the end of that run: {}", ours.len().min(25)));
            for l in &ours[ours.len().saturating_sub(25)..] {
                lines.push(clip(l));
            }
        }
    }
    lines.truncate(LINES);
    Some((lines, name))
}

/// Records that the crash named `name` was sent.
pub fn mark_sent(name: &str) {
    if let Some(f) = sent_file() {
        let _ = std::fs::write(f, name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_cuts_paths_addresses_and_emails() {
        let s = scrub("open C:\\Users\\someone\\x\\run.log from 10.1.2.3 by a@b.c ok");
        assert!(s.contains("<path>/run.log") && s.contains("<ip>") && s.contains("<email>"), "{s}");
        assert!(!s.contains("someone") && !s.contains("10.1.2.3"));
    }
}
