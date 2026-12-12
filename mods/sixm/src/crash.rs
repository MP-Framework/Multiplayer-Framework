//! A next-join receipt for the newest locally generated crash summary (three days).
//! Sends only the numeric run stamp and terminal exception code, or "unknown".
//! Raw run logs, flight files and free text are not part of a receipt.
use std::path::{Path, PathBuf};

pub(crate) fn logs() -> Option<PathBuf> {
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
    // Re-enabling ordinary reports never silently re-enables prior fatal consent.
    if on && f.exists() && super::fatal::revoke().is_err() {
        return "could not clear prior terminal consent; crash reports remain off".into();
    }
    if !on { let _ = super::fatal::revoke(); }
    let changed = if on {
        match std::fs::remove_file(f) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    } else {
        std::fs::write(f, b"off")
    };
    super::ending::set_reports(enabled());
    super::crash_place::set_reports(enabled());
    match changed {
        Err(_) => "could not save crash reporting preference".into(),
        Ok(()) if on => "crash reports on: the next join can send the newest crash summary's numeric run stamp and exception code".into(),
        Ok(()) => "crash reports off".into(),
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

/// Prepare metadata only; do not read any run log referenced by this summary.
pub fn pending() -> Option<crate::crash_receipt::Report> {
    if !enabled() {
        return None;
    }
    pending_in(&logs()?)
}

fn pending_in(dir: &Path) -> Option<crate::crash_receipt::Report> {
    let mut crashes: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(dir)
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
    if std::fs::read_to_string(dir.join(".sixm-crash-sent")).ok().is_some_and(|s| s.trim() == name) {
        return None;
    }
    use std::io::Read;
    let file = std::fs::File::open(dir.join(&name)).ok()?;
    let mut bytes = Vec::new();
    file.take(300_000).read_to_end(&mut bytes).ok()?;
    crate::crash_receipt::Report::from_summary(name, &String::from_utf8_lossy(&bytes))
}

/// Records that the crash named `name` was sent.
pub fn mark_sent(name: &str) -> bool {
    sent_file().is_some_and(|f| std::fs::write(f, name).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_tracks_only_summary_and_ack_marker() -> std::io::Result<()> {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("sixm-test-{}-{unique}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let run = dir.join("run-20261208-120000.log");
        let name = "crash-20261208-120000.txt";
        std::fs::write(&run,"larp: unhandled exception 0xc0000005 at private text")?;
        assert!(pending_in(&dir).is_none());
        std::fs::write(dir.join(name),"larp: unhandled exception 0xc0000005 at hidden")?;
        assert_eq!(pending_in(&dir).unwrap().code, "c0000005");
        assert!(!dir.join(".sixm-crash-sent").exists());
        std::fs::write(dir.join(".sixm-crash-sent"),name)?;
        assert!(pending_in(&dir).is_none());
        for file in [run,dir.join(name),dir.join(".sixm-crash-sent")] { std::fs::remove_file(file)?; }
        std::fs::remove_dir(dir)
    }

    #[test]
    fn scrub_cuts_paths_addresses_and_emails() {
        let s = scrub("open C:\\Users\\someone\\x\\run.log from 10.1.2.3 by a@b.c ok");
        assert!(s.contains("<path>/run.log") && s.contains("<ip>") && s.contains("<email>"), "{s}");
        assert!(!s.contains("someone") && !s.contains("10.1.2.3"));
    }
}
