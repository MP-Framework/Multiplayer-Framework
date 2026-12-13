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
//! Replaced files are copied to `resources/.previous/` first, with what the
//! update added and the record before it, so going back to the previous
//! program ([`restore`]) puts the old files back too. Nothing else in the
//! folder is touched: saved data (`store.json`, `kvp.json`) and resources of
//! the host's own. Hashes ignore CRLF against LF line ends: Windows and Linux
//! builds bundle the same files with different ones, and editors change them.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Every version of every bundled file in git history: `<path> <sha256>` lines
/// (`tools/shipped_resources.py` makes it).
pub const HISTORY: &str = include_str!("../shipped-resources.txt");
const RECORD: &str = ".bundled.json";
const NEW: &str = ".new";
const PREVIOUS: &str = ".previous";
const ABOUT: &str = "update.json";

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

/// Brings the bundled `files` in `dir` to `build`'s versions. With `replace`
/// off (`update_resources = false`) only missing files are written, as
/// `init` always did.
pub fn update(
    dir: &Path,
    build: u32,
    files: &[(&str, &str)],
    history: &str,
    replace: bool,
    when: When,
) -> Result<Report, String> {
    let record_path = dir.join(RECORD);
    let old_record = std::fs::read(&record_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Record>(&b).ok());
    let had_record = old_record.is_some();
    let record = old_record.unwrap_or_default();
    let mut report = Report {
        from: record.build,
        ..Report::default()
    };
    if when == When::Start && (!replace || record.build == build) {
        return Ok(report);
    }
    if when == When::Start && record.build > build {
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
        let on_disk = std::fs::read(&target).ok();
        let new = text_hash(text.as_bytes());
        let mut action = decide(
            on_disk.as_deref(),
            record.files.get(*path).map(String::as_str),
            |h| in_history(history, path, h),
            &new,
        );
        let top = top(path);
        if action == Action::Write
            && when == When::Start
            && !dir.join(&top).exists()
            && shipped_before(&top)
        {
            action = Action::Removed;
        }
        plan.push((*path, *text, target, on_disk, action));
    }
    let changes = plan
        .iter()
        .any(|(.., a)| *a == Action::Replace || *a == Action::Write);
    if upgrade && changes {
        let previous = dir.join(PREVIOUS);
        if previous.exists() {
            std::fs::remove_dir_all(&previous)
                .map_err(|e| format!("{}: {e}", previous.display()))?;
        }
        let mut about = About {
            from: record.build,
            to: build,
            had_record,
            ..About::default()
        };
        for (path, _, _, on_disk, action) in &plan {
            match (action, on_disk) {
                (Action::Replace, Some(bytes)) => {
                    write(&previous.join(path), bytes)?;
                    about.replaced.push((*path).to_owned());
                }
                (Action::Write, _) => about.added.push((*path).to_owned()),
                _ => {}
            }
        }
        if had_record {
            std::fs::copy(&record_path, previous.join(RECORD))
                .map_err(|e| format!("{}: {e}", previous.display()))?;
        }
        let about = serde_json::to_vec_pretty(&about).map_err(|e| e.to_string())?;
        write(&previous.join(ABOUT), &about)?;
    }
    let mut next = Record {
        build: if report.newer { record.build } else { build },
        files: record.files.clone(),
    };
    for (path, text, target, _, action) in plan {
        let pending = dir.join(NEW).join(path);
        match action {
            Action::Write => {
                write(&target, text.as_bytes())?;
                report.written.push(path.to_owned());
            }
            Action::Replace if replace => {
                write(&target, text.as_bytes())?;
                report.replaced.push(path.to_owned());
            }
            Action::Edited if replace => {
                if std::fs::read(&pending).ok().as_deref() != Some(text.as_bytes()) {
                    write(&pending, text.as_bytes())?;
                }
                report.edited.push(path.to_owned());
            }
            Action::Current => {
                // Merged by the host: what waited in `.new` is done with.
                let _ = std::fs::remove_file(&pending);
            }
            Action::Replace | Action::Edited | Action::Removed => continue,
        }
        if !report.newer {
            next.files
                .insert(path.to_owned(), text_hash(text.as_bytes()));
        }
    }
    if replace && next != record {
        let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        write(&record_path, &bytes)?;
    }
    Ok(report)
}

/// Undoes the update that brought `dir` to `build`, if that was the last
/// one: the replaced files come back, the added ones go, and the record is
/// as it was. For going back to the previous program. Says what it did.
pub fn restore(dir: &Path, build: u32) -> Option<String> {
    let previous = dir.join(PREVIOUS);
    let about: About = serde_json::from_slice(&std::fs::read(previous.join(ABOUT)).ok()?).ok()?;
    if about.to != build {
        return None;
    }
    let mut failed = Vec::new();
    for path in &about.replaced {
        if std::fs::copy(previous.join(path), dir.join(path)).is_err() {
            failed.push(path.clone());
        }
    }
    for path in &about.added {
        let _ = std::fs::remove_file(dir.join(path));
    }
    let record = dir.join(RECORD);
    if about.had_record {
        if std::fs::copy(previous.join(RECORD), &record).is_err() {
            failed.push(RECORD.to_owned());
        }
    } else {
        let _ = std::fs::remove_file(&record);
    }
    let _ = std::fs::remove_file(previous.join(ABOUT));
    Some(if failed.is_empty() {
        {
            let which = if about.from == 0 {
                format!("from before build {}", about.to)
            } else {
                format!("of build {}", about.from)
            };
            format!(
                "resources: the default resources {which} are back in {}",
                dir.display()
            )
        }
    } else {
        format!(
            "resources: couldn't put back {} in {}: copy them from {PREVIOUS}",
            failed.join(", "),
            dir.display()
        )
    })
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
        // Not required (the record covers later builds), but a stale list
        // can't recognise these versions on a folder without a record.
        let missing: Vec<_> = crate::config::bundled_files()
            .iter()
            .filter(|(p, t)| !in_history(HISTORY, p, &text_hash(t.as_bytes())))
            .map(|(p, _)| *p)
            .collect();
        if !missing.is_empty() {
            eprintln!(
                "shipped-resources.txt lacks this version of {missing:?}: python tools/shipped_resources.py"
            );
        }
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
