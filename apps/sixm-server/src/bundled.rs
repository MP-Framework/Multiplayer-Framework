//! The default resources a build ships, kept up to date in a server's
//! resources folder without losing what its host changed.
//!
//! `resources/.bundled.json` records the build and the hash of every bundled
//! file as it was written. When a newer build starts (or runs `init`), each
//! bundled file is:
//!
//! - written if it is missing, as `init` always did;
//! - replaced if it is a version some build shipped: the recorded hash, or
//!   one in `shipped-resources.txt` (every version in git history, for
//!   folders set up before the record existed);
//! - otherwise left alone, as the host changed it: the new version goes to
//!   `resources/.new/<path>` for them to compare and merge.
//!
//! An update stages before activation: every new file is written beside its target
//! first, and only once all are written are they renamed into place. The
//! files it replaces, what it added and the record before it go to
//! `resources/.previous/`, which takes the place of the last update's backup
//! only once everything has worked. Going back to the previous program
//! ([`restore`]) puts the old files back, except those the host changed
//! since. A file that can't be read stops the update: only a missing one
//! counts as missing. Nothing else in the
//! folder is touched: saved data (`store.json`, `kvp.json`) and resources of
//! the host's own. Hashes ignore CRLF against LF line ends: Windows and Linux
//! builds bundle the same files with different ones, and editors change them.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Every version of every bundled file in git history: `<path> <sha256>` lines
/// (`tools/shipped_resources.py` makes it).
pub const HISTORY: &str = include_str!("../shipped-resources.txt");
pub const OPTIONAL_HISTORY: &str = include_str!("../optional-resources.txt");
const RECORD: &str = ".bundled.json";
const NEW: &str = ".new";
const PREVIOUS: &str = ".previous";
const ABOUT: &str = "update.json";
/// The next backup, while an update is under way.
const PREVIOUS_NEXT: &str = ".previous.next";
/// The end of a new file's name while it waits beside its target.
const WAITING: &str = ".sixm-new";

/// What was written, by which build.
#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
struct Record {
    build: u32,
    files: BTreeMap<String, String>,
}

/// What an update changed, kept in `.previous` to undo it.
#[derive(Debug, Default, Serialize, Deserialize)]
struct About {
    from: u32,
    to: u32,
    replaced: Vec<String>,
    added: Vec<String>,
    /// Whether there was a record before (else going back removes it).
    had_record: bool,
    /// The hash of what the update wrote at each path: going back leaves a
    /// file the host changed since.
    #[serde(default)]
    wrote: BTreeMap<String, String>,
}

/// The hash a bundled file is known by: of its text with CRLF made LF.
pub fn text_hash(bytes: &[u8]) -> String {
    let mut lf = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
            i += 1;
            continue;
        }
        lf.push(bytes[i]);
        i += 1;
    }
    larp_net::update::sha256_hex(&lf)
}

/// What to do with one bundled file.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// It is this build's version already.
    Current,
    /// Missing: write it.
    Write,
    /// A version a build shipped: replace it.
    Replace,
    /// Changed by the host: leave it, and put the new version in `.new`.
    Edited,
    /// Its resource folder was removed by the host: leave it out.
    Removed,
    /// Not the current version, and updates are off: left as it is.
    Kept,
}

/// What to do with a bundled file whose new text hashes to `new`, given what
/// is on disk, the hash recorded for it, and whether a hash is one some build shipped.
pub fn decide(
    on_disk: Option<&[u8]>,
    recorded: Option<&str>,
    shipped: impl Fn(&str) -> bool,
    new: &str,
) -> Action {
    let Some(bytes) = on_disk else {
        return Action::Write;
    };
    let have = text_hash(bytes);
    if have == new {
        Action::Current
    } else if recorded == Some(have.as_str()) || shipped(&have) {
        Action::Replace
    } else {
        Action::Edited
    }
}

/// When the update runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// `sixm-server init`: writes every missing file, as it always did.
    Init,
    /// The server starting: only for a newer build, and a resource folder
    /// a build shipped before that is gone now was removed by the host, so
    /// it stays gone.
    Start,
    /// Explicitly selected at startup, independently of the default build.
    Optional,
}

/// Whether `history` lists `hash` for `path`.
fn in_history(history: &str, path: &str, hash: &str) -> bool {
    history.lines().any(|l| {
        l.split_once(' ')
            .is_some_and(|(p, h)| p == path && h.trim() == hash)
    })
}

/// What [`update`] did.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    /// The build the folder was at (0: unknown).
    pub from: u32,
    pub written: Vec<String>,
    pub replaced: Vec<String>,
    /// Left as the host changed them; the new version is in `.new`.
    pub edited: Vec<String>,
    /// The folder is from a newer build: nothing was changed but missing files.
    pub newer: bool,
}

impl Report {
    /// One line for the console, or none when nothing changed.
    pub fn summary(&self, dir: &Path, build: u32) -> Option<String> {
        if self.newer {
            return Some(format!(
                "resources: {} was set up by build {}, newer than this build {build}: bundled files left as they are",
                dir.display(),
                self.from
            ));
        }
        if self.replaced.is_empty() && self.edited.is_empty() && self.written.is_empty() {
            return None;
        }
        let mut s = format!(
            "resources: build {build}'s default resources in {}:",
            dir.display()
        );
        if !self.replaced.is_empty() {
            s += &format!(
                " {} files updated (the old ones are in {PREVIOUS});",
                self.replaced.len()
            );
        }
        if !self.written.is_empty() {
            s += &format!(" {} added;", self.written.len());
        }
        if !self.edited.is_empty() {
            s += &format!(
                " {} you changed were kept, with the new versions in {NEW}: {}",
                self.edited.len(),
                self.edited.join(", ")
            );
        }
        Some(s.trim_end_matches(';').to_owned())
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// What is at `path`: `None` only when nothing is there.
fn read_existing(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("can't read {}: {e}", path.display())),
    }
}

/// `chat/server.luau` → `chat/server.luau.sixm-new`.
fn waiting(target: &Path) -> std::path::PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(WAITING);
    target.with_file_name(name)
}

/// Writes `bytes` beside `path` and renames it into place.
fn put(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let next = waiting(path);
    write(&next, bytes)?;
    std::fs::rename(&next, path).map_err(|e| {
        let _ = std::fs::remove_file(&next);
        format!("{}: {e}", path.display())
    })
}

/// A backup an update made and then couldn't put in place of the last one
/// is published only after the corresponding record commits. An interrupted
/// transaction may hold the only originals; require manual recovery.
fn settle_backup(dir: &Path, build: u32) -> Result<(), String> {
    let next = dir.join(PREVIOUS_NEXT);
    if !next.try_exists().map_err(|e| e.to_string())? {
        return Ok(());
    }
    let finished = std::fs::read(next.join(ABOUT))
        .ok()
        .and_then(|b| serde_json::from_slice::<About>(&b).ok())
        .is_some_and(|a| a.to == build);
    if !finished {
        return Err(format!(
            "interrupted resource update: recover {} manually before updating",
            next.display()
        ));
    }
    let previous = dir.join(PREVIOUS);
    if previous.try_exists().map_err(|e| e.to_string())? {
        std::fs::remove_dir_all(&previous).map_err(|e| format!("{}: {e}", previous.display()))?;
    }
    std::fs::rename(&next, &previous).map_err(|e| format!("{}: {e}", next.display()))
}

/// Brings the bundled `files` in `dir` to `build`'s versions. With `replace`
/// off (`update_resources = false`) only missing files are written, as
/// `init` always did. An activation error can require manual recovery.
pub fn update(
    dir: &Path,
    build: u32,
    files: &[(&str, &str)],
    history: &str,
    replace: bool,
    when: When,
) -> Result<Report, String> {
    // A host can enable online long after init, even on the same build.
    // Keep its upgrade/undo journal independent. Offers still go to .new/online.
    let journal = if when == When::Optional { dir.join(".optional") } else { dir.to_owned() };
    let record_path = journal.join(RECORD);
    let old_record = read_existing(&record_path)?
        .map(|b| serde_json::from_slice::<Record>(&b))
        .transpose()
        .map_err(|e| format!("{}: {e}", record_path.display()))?;
    let had_record = old_record.is_some();
    let record = old_record.unwrap_or_default();
    settle_backup(&journal, record.build)?;
    let mut report = Report {
        from: record.build,
        ..Report::default()
    };
    if when == When::Start && (!replace || record.build == build) {
        return Ok(report);
    }
    if when != When::Init && record.build > build {
        report.newer = true;
        return Ok(report);
    }
    // The first part of a path: its resource folder (or a file at the top).
    let top = |path: &str| path.split('/').next().unwrap_or(path).to_owned();
    let shipped_before = |top: &str| {
        let under = |p: &str| p == top || p.starts_with(&format!("{top}/"));
        record.files.keys().any(|p| under(p))
            || history
                .lines()
                .any(|l| l.split_once(' ').is_some_and(|(p, _)| under(p)))
    };
    let replace = replace && record.build <= build;
    report.newer = record.build > build;
    // A new build's first update keeps what it replaces; the same build's
    // later starts only add missing files.
    let upgrade = replace && record.build < build;
    let mut plan = Vec::new();
    for (path, text) in files {
        let target = dir.join(path);
        let on_disk = read_existing(&target).map_err(|e| format!("{e}: nothing was updated"))?;
        let new = text_hash(text.as_bytes());
        let mut action = decide(
            on_disk.as_deref(),
            record.files.get(*path).map(String::as_str),
            |h| in_history(history, path, h),
            &new,
        );
        if action == Action::Write
            && when == When::Start
            && !dir.join(top(path)).exists()
            && shipped_before(&top(path))
        {
            action = Action::Removed;
        }
        if matches!(action, Action::Replace | Action::Edited) && !replace {
            action = Action::Kept;
        }
        plan.push((*path, *text, target, on_disk, action));
    }
    let changing: Vec<_> = plan
        .iter()
        .filter(|(.., a)| matches!(a, Action::Replace | Action::Write))
        .collect();

    // Preserve unrecognised merge work. Prepare offers before committing
    // the build record, otherwise a failed offer cannot retry on Start.
    for (path, text, _, _, action) in &plan {
        if !matches!(action, Action::Edited | Action::Current) {
            continue;
        }
        let pending = dir.join(NEW).join(path);
        let existing = read_existing(&pending)?;
        let same = existing.as_deref() == Some(text.as_bytes());
        if *action == Action::Current {
            if same {
                let _ = std::fs::remove_file(&pending);
            }
        } else if !same {
            if let Some(bytes) = existing {
                if !in_history(history, path, &text_hash(&bytes)) {
                    return Err(format!("move {} aside before updating", pending.display()));
                }
            }
            put(&pending, text.as_bytes())?;
        }
    }

    // 1. The backup, beside the last one.
    let backup = journal.join(PREVIOUS_NEXT);
    let backing_up = upgrade && !changing.is_empty();
    if backing_up {
        let mut about = About {
            from: record.build,
            to: build,
            had_record,
            ..About::default()
        };
        let made = (|| {
            for (path, text, _, on_disk, action) in &changing {
                if let (Action::Replace, Some(bytes)) = (action, on_disk) {
                    write(&backup.join(path), bytes)?;
                    about.replaced.push((*path).to_owned());
                } else {
                    about.added.push((*path).to_owned());
                }
                about
                    .wrote
                    .insert((*path).to_owned(), text_hash(text.as_bytes()));
            }
            if had_record {
                let bytes = std::fs::read(&record_path)
                    .map_err(|e| format!("{}: {e}", record_path.display()))?;
                write(&backup.join(RECORD), &bytes)?;
            }
            write(
                &backup.join(ABOUT),
                &serde_json::to_vec_pretty(&about).map_err(|e| e.to_string())?,
            )
        })();
        if let Err(e) = made {
            let _ = std::fs::remove_dir_all(&backup);
            return Err(format!(
                "couldn't back up the default resources: {e}; nothing was updated"
            ));
        }
    }
    let give_up = |e: String| {
        if backing_up {
            let _ = std::fs::remove_dir_all(&backup);
        }
        format!("{e}; nothing was updated")
    };

    // 2. Every new file beside its target.
    for (i, (_, text, target, ..)) in changing.iter().enumerate() {
        if let Err(e) = write(&waiting(target), text.as_bytes()) {
            for (.., t, _, _) in &changing[..=i] {
                let _ = std::fs::remove_file(waiting(t));
            }
            return Err(give_up(e));
        }
    }

    // 3. Activate. Keep the originals if undo fails.
    for (i, (_, _, target, ..)) in changing.iter().enumerate() {
        if let Err(e) = std::fs::rename(waiting(target), target) {
            let mut undone = true;
            for (_, _, t, on_disk, _) in &changing[..i] {
                undone &= match on_disk {
                    Some(bytes) => put(t, bytes).is_ok(),
                    None => std::fs::remove_file(t).is_ok(),
                };
            }
            for (_, _, t, ..) in &changing[i..] {
                let _ = std::fs::remove_file(waiting(t));
            }
            if !undone {
                return Err(format!("{}: {e}; incomplete undo, recover manually", target.display()));
            }
            return Err(give_up(format!("{}: {e}", target.display())));
        }
    }

    // 4. The record, then the backup in place of the last one.
    let mut next = Record {
        build: if report.newer { record.build } else { build },
        files: record.files.clone(),
    };
    for (path, text, _, _, action) in &plan {
        match action {
            Action::Write => report.written.push((*path).to_owned()),
            Action::Replace => report.replaced.push((*path).to_owned()),
            Action::Edited => report.edited.push((*path).to_owned()),
            _ => {}
        }
        if matches!(action, Action::Write | Action::Replace | Action::Current) && !report.newer {
            next.files
                .insert((*path).to_owned(), text_hash(text.as_bytes()));
        }
    }
    if replace && next != record {
        let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        put(&record_path, &bytes)?;
    }
    if backing_up {
        settle_backup(&journal, next.build)?;
    }

    Ok(report)
}

/// Undoes the update that brought `dir` to `build`, if that was the last
/// one: the replaced files come back and the added ones go, except those
/// the host changed since, and the record is as it was. For going back to
/// the previous program. Says what it did. What fails is said, and can be
/// tried again (the next failed start does).
pub fn restore(dir: &Path, build: u32) -> Option<String> {
    restore_at(dir, dir, build)
}

pub fn restore_optional(dir: &Path, build: u32) -> Option<String> {
    restore_at(dir, &dir.join(".optional"), build)
}

fn restore_at(dir: &Path, journal: &Path, build: u32) -> Option<String> {
    let previous = journal.join(PREVIOUS);
    let about: About = serde_json::from_slice(&std::fs::read(previous.join(ABOUT)).ok()?).ok()?;
    if about.to != build {
        return None;
    }
    let mut failed = Vec::new();
    let mut kept = Vec::new();
    // What is at `path` now: as the update wrote it,
    // as it was before (already put back), or changed since.
    let state = |path: &str, before: Option<&[u8]>| -> Result<Option<bool>, String> {
        let now = read_existing(&dir.join(path))?;
        let now_hash = now.as_deref().map(text_hash);
        if now_hash.as_deref() == before.map(text_hash).as_deref() {
            return Ok(None);
        }
        Ok(Some(match (about.wrote.get(path), &now_hash) {
            (None, _) => false,
            (Some(w), Some(h)) => w == h,
            (Some(_), None) => false,
        }))
    };
    for path in &about.replaced {
        let Ok(old) = std::fs::read(previous.join(path)) else {
            failed.push(path.clone());
            continue;
        };
        match state(path, Some(&old)) {
            Ok(None) => {}
            Ok(Some(true)) => {
                if put(&dir.join(path), &old).is_err() {
                    failed.push(path.clone());
                }
            }
            Ok(Some(false)) => kept.push(path.clone()),
            Err(_) => failed.push(path.clone()),
        }
    }
    for path in &about.added {
        match state(path, None) {
            Ok(None) => {}
            Ok(Some(true)) => {
                if std::fs::remove_file(dir.join(path)).is_err() {
                    failed.push(path.clone());
                }
            }
            Ok(Some(false)) => kept.push(path.clone()),
            Err(_) => failed.push(path.clone()),
        }
    }
    let record = journal.join(RECORD);
    let record_back = if about.had_record {
        std::fs::read(previous.join(RECORD))
            .map_err(|_| ())
            .and_then(|b| put(&record, &b).map_err(|_| ()))
    } else {
        match std::fs::remove_file(&record) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(()),
            _ => Ok(()),
        }
    };
    if record_back.is_err() {
        failed.push(RECORD.to_owned());
    }
    let which = if about.from == 0 {
        format!("from before build {}", about.to)
    } else {
        format!("of build {}", about.from)
    };
    let mut said = if failed.is_empty() {
        // Done: not again.
        let _ = std::fs::remove_file(previous.join(ABOUT));
        format!(
            "resources: the default resources {which} are back in {}",
            dir.display()
        )
    } else {
        format!(
            "resources: couldn't put back {} in {}: the next failed start tries again, or copy them from {PREVIOUS}",
            failed.join(", "),
            dir.display()
        )
    };
    if !kept.is_empty() {
        said += &format!(
            "; kept {}, changed since the update (the versions before it are in {PREVIOUS})",
            kept.join(", ")
        );
    }
    Some(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("sixm-bundled-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn read(dir: &Path, path: &str) -> String {
        std::fs::read_to_string(dir.join(path)).unwrap()
    }

    #[test]
    fn line_ends_do_not_count() {
        assert_eq!(text_hash(b"a\r\nb\n"), text_hash(b"a\nb\n"));
        assert_ne!(text_hash(b"a\rb"), text_hash(b"ab"), "only CRLF pairs");
    }

    #[test]
    fn each_file_is_written_replaced_or_kept() {
        let new = text_hash(b"v2");
        let shipped = |h: &str| h == text_hash(b"v1");
        assert_eq!(decide(None, None, shipped, &new), Action::Write);
        assert_eq!(decide(Some(b"v2"), None, shipped, &new), Action::Current);
        assert_eq!(
            decide(Some(b"v1"), None, shipped, &new),
            Action::Replace,
            "an old shipped version"
        );
        let recorded = text_hash(b"v1.5");
        assert_eq!(
            decide(Some(b"v1.5"), Some(&recorded), |_| false, &new),
            Action::Replace,
            "the version recorded"
        );
        assert_eq!(
            decide(Some(b"mine"), Some(&recorded), shipped, &new),
            Action::Edited
        );
        assert_eq!(
            decide(Some(b"v1\r\n"), None, |h| h == text_hash(b"v1\n"), &new),
            Action::Replace
        );
    }

    #[test]
    fn an_old_folder_is_updated_keeping_the_hosts_changes_and_data() {
        let d = temp("upgrade");
        // Set up by a build from before the record: one file as shipped, one changed.
        std::fs::create_dir_all(d.join("chat")).unwrap();
        std::fs::write(d.join("chat/server.luau"), "old chat\r\n").unwrap();
        std::fs::write(
            d.join("peds/server.luau").tap_dir(),
            "local visibility = mine",
        )
        .unwrap();
        std::fs::write(d.join("chat/store.json"), "{\"saved\":1}").unwrap();
        let history = format!(
            "chat/server.luau {}\npeds/server.luau {}\n",
            text_hash(b"old chat\n"),
            text_hash(b"old peds")
        );
        let v2: &[(&str, &str)] = &[
            ("chat/server.luau", "new chat"),
            ("peds/server.luau", "new peds"),
            ("race/server.luau", "race"),
        ];
        let r = update(&d, 189, v2, &history, true, When::Init).unwrap();
        assert_eq!(r.replaced, ["chat/server.luau"]);
        assert_eq!(r.written, ["race/server.luau"]);
        assert_eq!(r.edited, ["peds/server.luau"]);
        assert_eq!(read(&d, "chat/server.luau"), "new chat");
        assert_eq!(
            read(&d, "peds/server.luau"),
            "local visibility = mine",
            "the host's change stays"
        );
        assert_eq!(read(&d, ".new/peds/server.luau"), "new peds");
        assert_eq!(
            read(&d, "chat/store.json"),
            "{\"saved\":1}",
            "saved data is never touched"
        );
        assert_eq!(read(&d, ".previous/chat/server.luau"), "old chat\r\n");
        assert!(r.summary(&d, 189).unwrap().contains("peds/server.luau"));
        // The same build again: nothing to do.
        let again = update(&d, 189, v2, &history, true, When::Init).unwrap();
        assert_eq!(
            (
                again.replaced.len(),
                again.written.len(),
                again.edited.len()
            ),
            (0, 0, 1)
        );
        assert!(
            again.summary(&d, 189).is_some(),
            "still says what waits in .new"
        );
        // The host merges by taking the new version: .new empties.
        std::fs::write(d.join("peds/server.luau"), "new peds").unwrap();
        update(&d, 189, v2, &history, true, When::Init).unwrap();
        assert!(!d.join(".new/peds/server.luau").exists());
        // The next build knows 189's files from its record, not from history.
        let v3: &[(&str, &str)] = &[
            ("chat/server.luau", "chat 3"),
            ("peds/server.luau", "peds 3"),
            ("race/server.luau", "race"),
        ];
        let r = update(&d, 190, v3, "", true, When::Init).unwrap();
        assert_eq!(r.from, 189);
        assert_eq!(r.replaced, ["chat/server.luau", "peds/server.luau"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn going_back_puts_the_old_files_and_record_back() {
        let d = temp("restore");
        let v1: &[(&str, &str)] = &[("chat/server.luau", "chat 1")];
        update(&d, 188, v1, "", true, When::Init).unwrap();
        let v2: &[(&str, &str)] = &[("chat/server.luau", "chat 2"), ("race/server.luau", "race")];
        update(&d, 189, v2, "", true, When::Init).unwrap();
        assert_eq!(restore(&d, 190), None, "not the update to this build");
        assert!(restore(&d, 189).unwrap().contains("of build 188"));
        assert_eq!(read(&d, "chat/server.luau"), "chat 1");
        assert!(!d.join("race/server.luau").exists(), "what 189 added goes");
        assert_eq!(restore(&d, 189), None, "once");
        // Build 188 starts again: as it was, nothing to do.
        let r = update(&d, 188, v1, "", true, When::Init).unwrap();
        assert_eq!(
            r,
            Report {
                from: 188,
                ..Report::default()
            }
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_older_build_or_the_opt_out_only_adds_missing_files() {
        let d = temp("older");
        update(
            &d,
            190,
            &[("chat/server.luau", "chat 190")],
            "",
            true,
            When::Init,
        )
        .unwrap();
        let older: &[(&str, &str)] =
            &[("chat/server.luau", "chat 189"), ("bug/server.luau", "bug")];
        let r = update(&d, 189, older, "", true, When::Init).unwrap();
        assert!(r.newer && r.replaced.is_empty() && r.written == ["bug/server.luau"]);
        assert_eq!(read(&d, "chat/server.luau"), "chat 190");
        let r = update(
            &d,
            191,
            &[("chat/server.luau", "chat 191")],
            "",
            false,
            When::Init,
        )
        .unwrap();
        assert!(r.replaced.is_empty() && r.edited.is_empty());
        assert_eq!(
            read(&d, "chat/server.luau"),
            "chat 190",
            "update_resources = false"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_start_updates_only_for_a_newer_build_and_leaves_removed_resources_out() {
        let d = temp("start");
        let v1: &[(&str, &str)] = &[
            ("chat/server.luau", "chat 1"),
            ("weapons/server.luau", "weapons 1"),
        ];
        update(&d, 188, v1, "", true, When::Init).unwrap();
        std::fs::remove_dir_all(d.join("weapons")).unwrap();
        // The same build: a start changes nothing, missing files included.
        assert_eq!(
            update(&d, 188, v1, "", true, When::Start).unwrap(),
            Report {
                from: 188,
                ..Report::default()
            }
        );
        assert!(!d.join("weapons").exists());
        let v2: &[(&str, &str)] = &[
            ("chat/server.luau", "chat 2"),
            ("weapons/server.luau", "weapons 2"),
            ("race/server.luau", "race"),
        ];
        let r = update(&d, 189, v2, "", true, When::Start).unwrap();
        assert_eq!(r.replaced, ["chat/server.luau"]);
        assert_eq!(
            r.written,
            ["race/server.luau"],
            "a new resource comes, a removed one doesn't"
        );
        assert!(!d.join("weapons").exists());
        // Turned off, a start leaves everything.
        let v3: &[(&str, &str)] = &[("chat/server.luau", "chat 3")];
        assert!(
            update(&d, 190, v3, "", false, When::Start)
                .unwrap()
                .replaced
                .is_empty()
        );
        assert_eq!(read(&d, "chat/server.luau"), "chat 2");
        // An older build starting says so and changes nothing.
        assert!(update(&d, 187, v1, "", true, When::Start).unwrap().newer);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn history_has_this_builds_files() {
        for (path, text) in crate::config::ONLINE {
            assert!(in_history(OPTIONAL_HISTORY, path, &text_hash(text.as_bytes())), "stale optional hash for {path}");
        }
        // A stale list can't recognise this build's versions on a folder
        // set up by it before it had a record: release it complete.
        let missing: Vec<_> = crate::config::bundled_files()
            .iter()
            .filter(|(p, t)| !in_history(HISTORY, p, &text_hash(t.as_bytes())))
            .map(|(p, _)| *p)
            .collect();
        assert!(
            missing.is_empty(),
            "shipped-resources.txt lacks this version of {missing:?}: run python tools/shipped_resources.py"
        );
    }

    #[test]
    fn an_update_that_only_adds_files_works_and_goes_back() {
        let d = temp("adds");
        let v1: &[(&str, &str)] = &[("chat/server.luau", "chat")];
        update(&d, 188, v1, "", true, When::Init).unwrap();
        let v2: &[(&str, &str)] = &[("chat/server.luau", "chat"), ("race/server.luau", "race")];
        let r = update(&d, 189, v2, "", true, When::Start).unwrap();
        assert_eq!(r.written, ["race/server.luau"]);
        assert!(r.replaced.is_empty());
        assert!(d.join(".previous/update.json").exists());
        assert!(restore(&d, 189).unwrap().contains("are back"));
        assert!(!d.join("race/server.luau").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_update_that_fails_half_way_changes_nothing_and_keeps_the_backup() {
        let d = temp("halfway");
        let v1: &[(&str, &str)] = &[("chat/server.luau", "chat 1"), ("bug/server.luau", "bug 1")];
        update(&d, 188, v1, "", true, When::Init).unwrap();
        let v2: &[(&str, &str)] = &[("chat/server.luau", "chat 2"), ("bug/server.luau", "bug 2")];
        update(&d, 189, v2, "", true, When::Start).unwrap();
        // 190 can't write its new resource: a file is where its folder goes.
        std::fs::write(d.join("race"), "in the way").unwrap();
        let v3: &[(&str, &str)] = &[
            ("chat/server.luau", "chat 3"),
            ("bug/server.luau", "bug 3"),
            ("race/server.luau", "race"),
        ];
        assert!(
            update(&d, 190, v3, "", true, When::Init)
                .unwrap_err()
                .contains("nothing was updated")
        );
        assert_eq!(read(&d, "chat/server.luau"), "chat 2", "nothing changed");
        assert_eq!(read(&d, "bug/server.luau"), "bug 2");
        assert_eq!(
            read(&d, ".previous/chat/server.luau"),
            "chat 1",
            "the last backup stays"
        );
        assert!(!d.join(".previous.next").exists());
        assert!(!d.join("chat/server.luau.sixm-new").exists());
        // The next start, with the way clear, backs up what was there.
        std::fs::remove_file(d.join("race")).unwrap();
        let r = update(&d, 190, v3, "", true, When::Start).unwrap();
        assert_eq!(r.replaced.len(), 2);
        assert_eq!(read(&d, ".previous/chat/server.luau"), "chat 2");
        assert!(restore(&d, 190).is_some());
        assert_eq!(read(&d, "chat/server.luau"), "chat 2");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_backup_left_by_an_update_that_stopped_at_the_very_end_is_kept() {
        let d = temp("settle");
        let v1: &[(&str, &str)] = &[("chat/server.luau", "chat 1")];
        update(&d, 188, v1, "", true, When::Init).unwrap();
        update(
            &d,
            189,
            &[("chat/server.luau", "chat 2")],
            "",
            true,
            When::Init,
        )
        .unwrap();
        // As if 189 stopped after its record, before its backup took the old one's place.
        std::fs::rename(d.join(".previous"), d.join(".previous.next")).unwrap();
        update(
            &d,
            189,
            &[("chat/server.luau", "chat 2")],
            "",
            true,
            When::Start,
        )
        .unwrap();
        assert_eq!(read(&d, ".previous/chat/server.luau"), "chat 1");
        assert!(!d.join(".previous.next").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn interrupted_activation_keeps_the_only_original() {
        let d = temp("interrupted-activation");
        let files = &[("chat/server.luau", "new")];
        update(&d, 188, &[("chat/server.luau", "old")], "", true, When::Init).unwrap();
        update(&d, 189, files, "", true, When::Start).unwrap();
        // Simulate stopping after the live rename but before record commit.
        std::fs::rename(d.join(PREVIOUS), d.join(PREVIOUS_NEXT)).unwrap();
        std::fs::copy(d.join(PREVIOUS_NEXT).join(RECORD), d.join(RECORD)).unwrap();
        assert!(update(&d, 189, files, "", true, When::Start).is_err());
        assert_eq!(read(&d, ".previous.next/chat/server.luau"), "old");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn pending_host_edits_are_neither_replaced_nor_removed() {
        let d = temp("pending-host");
        let files = &[("chat/server.luau", "new")];
        write(&d.join("chat/server.luau"), b"mine").unwrap();
        write(&d.join(".new/chat/server.luau"), b"draft").unwrap();
        assert!(update(&d, 189, files, "", true, When::Start).is_err());
        assert_eq!(read(&d, ".new/chat/server.luau"), "draft");
        assert!(!d.join(RECORD).exists());
        write(&d.join("chat/server.luau"), b"new").unwrap();
        update(&d, 189, files, "", true, When::Start).unwrap();
        assert_eq!(read(&d, ".new/chat/server.luau"), "draft");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_that_cant_be_read_stops_the_update() {
        let d = temp("unreadable");
        update(
            &d,
            188,
            &[("chat/server.luau", "chat 1"), ("bug/server.luau", "bug 1")],
            "",
            true,
            When::Init,
        )
        .unwrap();
        // A folder where the file is: there, but not readable as one.
        std::fs::remove_file(d.join("chat/server.luau")).unwrap();
        std::fs::create_dir_all(d.join("chat/server.luau/x")).unwrap();
        let e = update(
            &d,
            189,
            &[("chat/server.luau", "chat 2"), ("bug/server.luau", "bug 2")],
            "",
            true,
            When::Start,
        )
        .unwrap_err();
        assert!(e.contains("can't read"), "{e}");
        assert_eq!(
            read(&d, "bug/server.luau"),
            "bug 1",
            "nothing else changed either"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn going_back_keeps_what_the_host_changed_since_and_retries_what_failed() {
        let d = temp("back");
        let v1: &[(&str, &str)] = &[("chat/server.luau", "chat 1"), ("bug/server.luau", "bug 1")];
        update(&d, 188, v1, "", true, When::Init).unwrap();
        let v2: &[(&str, &str)] = &[
            ("chat/server.luau", "chat 2"),
            ("bug/server.luau", "bug 2"),
            ("race/server.luau", "race"),
            ("roster/server.luau", "roster"),
        ];
        update(&d, 189, v2, "", true, When::Start).unwrap();
        // The host changes one replaced and one added file after the update.
        std::fs::write(d.join("chat/server.luau"), "chat 2, mine").unwrap();
        std::fs::write(d.join("race/server.luau"), "race, mine").unwrap();
        // And an added file can't be removed: a folder is there now.
        std::fs::remove_file(d.join("roster/server.luau")).unwrap();
        std::fs::create_dir_all(d.join("roster/server.luau/x")).unwrap();
        let said = restore(&d, 189).unwrap();
        assert!(
            said.contains("couldn't put back roster/server.luau"),
            "{said}"
        );
        assert!(
            said.contains("kept chat/server.luau, race/server.luau"),
            "{said}"
        );
        assert_eq!(read(&d, "bug/server.luau"), "bug 1");
        assert_eq!(read(&d, "chat/server.luau"), "chat 2, mine");
        assert_eq!(read(&d, "race/server.luau"), "race, mine");
        assert!(
            d.join(".previous/update.json").exists(),
            "can be tried again"
        );
        // Once the way is clear, trying again finishes it.
        std::fs::remove_dir_all(d.join("roster/server.luau")).unwrap();
        std::fs::write(d.join("roster/server.luau"), "roster").unwrap();
        let said = restore(&d, 189).unwrap();
        assert!(said.contains("are back"), "{said}");
        assert!(!d.join("roster/server.luau").exists());
        assert!(!d.join(".previous/update.json").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    trait TapDir {
        fn tap_dir(self) -> Self;
    }
    impl TapDir for std::path::PathBuf {
        fn tap_dir(self) -> Self {
            std::fs::create_dir_all(self.parent().unwrap()).unwrap();
            self
        }
    }
}
