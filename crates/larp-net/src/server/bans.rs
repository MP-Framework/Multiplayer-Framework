//! In-memory admission decisions; only the single resource thread saves snapshots.
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use serde::{Deserialize, Serialize};

const LIMIT: usize = 4 * 1024 * 1024;
pub(super) const WARNING: &str = "WARNING: Cannot read the ban list. Saved bans are not enforced. Changes last only until restart.";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    number: u32,
    key: String,
    name: String,
    by: String,
    unix: u64,
    reason: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Records {
    last: u32,
    rows: Vec<Row>,
}

#[derive(Clone, Default)]
pub(super) struct Bans {
    records: Records,
    path: Option<PathBuf>,
    original: Arc<Mutex<Option<Vec<u8>>>>,
    pub broken: bool,
    pub dirty: bool,
}

fn clean(text: &str, max: usize) -> String {
    text.chars().filter(|c| !c.is_control() && !matches!(*c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(max).collect()
}

/// The UTC day of a Unix time, as 2026-12-31.
fn date(unix: u64) -> String {
    let z = unix / 86_400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{month:02}-{:02}", yoe + era * 400 + u64::from(month <= 2), doy - (153 * mp + 2) / 5 + 1)
}

// Only a missing directory entry means "no bans". Never follow a link or
// treat a failed open, failed read, invalid schema or partial record as empty.
pub(super) fn read(path: &Path) -> Result<Option<Vec<u8>>, ()> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(m) if m.is_file() && m.len() <= LIMIT as u64 => {}
        _ => return Err(()),
    }
    let mut data = Vec::new();
    fs::File::open(path).map_err(|_| ())?.take(LIMIT as u64 + 1).read_to_end(&mut data).map_err(|_| ())?;
    if data.len() > LIMIT { return Err(()) }
    Ok(Some(data))
}

impl Bans {
    pub fn open(path: PathBuf) -> Self {
        let load = || -> Result<_, ()> {
            let original = read(&path)?;
            let records: Records = match &original {
                Some(data) => serde_json::from_slice(data).map_err(|_| ())?,
                None => Records::default(),
            };
            let mut previous = 0;
            let mut keys = std::collections::HashSet::new();
            for r in &records.rows {
                if r.number <= previous || r.number > records.last || r.key.len() != 64
                    || !r.key.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                    || !keys.insert(&r.key) || r.name != clean(&r.name, 32) || r.by != clean(&r.by, 48)
                    || r.reason.trim().is_empty() || r.reason != clean(&r.reason, 160) { return Err(()) }
                previous = r.number;
            }
            Ok(Self { records, path: Some(path.clone()), original: Arc::new(Mutex::new(original)), ..Self::default() })
        };
        load().unwrap_or_else(|_| Self { broken: true, ..Self::default() })
    }

    pub fn check(&self, key: &str) -> Result<(), String> {
        if let Some(r) = self.records.rows.iter().find(|r| r.key == key) {
            return Err(format!("Banned: {}", r.reason));
        }
        Ok(())
    }

    pub fn add(&mut self, key: String, name: &str, by: &str, reason: &str) -> Option<u32> {
        if self.check(&key).is_err() || reason.trim().is_empty() || reason != clean(reason, 160) { return None }
        let number = self.records.last.checked_add(1)?;
        self.records.last = number;
        let unix = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        self.records.rows.push(Row { number, key, name: clean(name, 32), by: clean(by, 48), unix, reason: reason.into() });
        self.dirty = true;
        Some(number)
    }

    pub fn remove(&mut self, number: u32) -> bool {
        let Some(i) = self.records.rows.iter().position(|r| r.number == number) else { return false };
        self.records.rows.remove(i);
        self.dirty = true;
        true
    }

    pub fn list(&self, after: u32) -> Vec<String> {
        let mut lines = Vec::new();
        if self.broken { lines.push(WARNING.into()) }
        else if self.dirty { lines.push("WARNING: Unsaved changes last only until restart.".into()) }
        let mut page = self.records.rows.iter().filter(|r| r.number > after);
        let mut last = after;
        for r in page.by_ref().take(5) {
            lines.push(format!("Ban {}: {}, on {} by {}: {}", r.number, r.name, date(r.unix), r.by, r.reason));
            last = r.number;
        }
        if last == after { lines.push(if after == 0 { "Nobody is banned." } else { "No more bans." }.into()) }
        if page.next().is_some() { lines.push(format!("There are more: bans {last}")) }
        lines
    }

    pub fn save(&self) -> Result<(), ()> {
        let path = self.path.as_ref().ok_or(())?;
        let mut original = self.original.lock().map_err(|_| ())?;
        let data = serde_json::to_vec(&self.records).map_err(|_| ())?;
        replace(path, &mut *original, data)
    }
}

pub(super) fn replace(path: &Path, original: &mut Option<Vec<u8>>, data: Vec<u8>) -> Result<(), ()> {
        if data.len() > LIMIT || read(path)? != *original { return Err(()) }
        let temp = path.with_extension("json.new");
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temp).map_err(|_| ())?;
        let written = file.write_all(&data).and_then(|_| file.sync_all());
        drop(file);
        if written.is_err() || !matches!(read(path), Ok(bytes) if bytes == *original) || fs::rename(&temp, path).is_err() {
            let _ = fs::remove_file(&temp);
            return Err(())
        }
        *original = Some(data);
        Ok(())
}

mod whitelist;
pub(super) use whitelist::Whitelist;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        for (unix, day) in [(0, "1970-01-01"), (951_782_400, "2000-02-29"), (1_798_675_199, "2026-12-30"), (1_798_761_600, "2027-01-01")] {
            assert_eq!(date(unix), day);
        }
    }

    #[test]
    fn admission_restart_unban_and_failures() {
        let dir = std::env::temp_dir().join(format!("moderation-{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("bans.json");
        let key = "a".repeat(64);
        let mut b = Bans::open(path.clone());
        assert_eq!(b.add(key.clone(), "test", "console", "test reason"), Some(1));
        assert!(b.check(&key).is_err());
        assert!(!b.list(0).join("").contains(&key));
        b.save().unwrap();
        let mut b = Bans::open(path.clone());
        assert_eq!(b.check(&key), Err("Banned: test reason".into()));
        assert!(b.check(&"b".repeat(64)).is_ok());
        assert!(!b.remove(2));
        assert!(b.remove(1));
        b.save().unwrap();
        let mut b = Bans::open(path.clone());
        assert!(b.check(&key).is_ok());
        assert_eq!(b.add(key.clone(), "test", "console", "test"), Some(2));
        fs::write(&path, b"broken").unwrap();
        assert!(b.save().is_err());
        assert!(b.check(&key).is_err());
        for bad in [b"broken".as_slice(), b"{}", b"{\"last\":0,\"rows\":[{}]}"] {
            fs::write(&path, bad).unwrap();
            let mut broken = Bans::open(path.clone());
            assert!(broken.broken && broken.list(0)[0].starts_with("WARNING"));
            assert!(broken.add(key.clone(), "test", "console", "test").is_some());
            assert!(broken.save().is_err());
            assert_eq!(fs::read(&path).unwrap(), bad);
        }
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(Bans::open(path.clone()).broken);
        fs::remove_dir(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
