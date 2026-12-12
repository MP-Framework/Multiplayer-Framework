//! Optional identity-bound display names shared across all zones on a server.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) struct Claims {
    path: PathBuf,
    by_key: BTreeMap<String, String>,
}

const REQUIRED: &str =
    "Character name required: choose 3-16 characters; use letters, numbers, spaces, _ or -.";
const TAKEN: &str = "Character name taken: choose a different name.";
const UNAVAILABLE: &str = "Character name registry unavailable. Try again later.";

fn validated(raw: &str) -> Option<&str> {
    // Trim surrounding ASCII whitespace only; reject embedded line breaks,
    // control characters, and glyphs the nameplate font cannot display.
    let name = raw.trim_ascii();
    let bytes = name.as_bytes();
    if !(3..=16).contains(&bytes.len())
        || !bytes.first()?.is_ascii_alphanumeric()
        || !bytes.last()?.is_ascii_alphanumeric()
        || !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'_' | b'-'))
        || name.contains("  ")
        || name.eq_ignore_ascii_case("player")
        || name.eq_ignore_ascii_case("unnamed")
    {
        return None;
    }
    Some(name)
}

impl Claims {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let open = || -> io::Result<BTreeMap<String, String>> {
            let by_key: BTreeMap<String, String> = match fs::read(path) {
                Ok(bytes) => serde_json::from_slice(&bytes)?,
                Err(err) if err.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
                Err(err) => return Err(err),
            };
            let mut names = BTreeSet::new();
            if by_key.iter().any(|(key, name)| {
                key.len() != 64
                    || !key
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    || validated(name) != Some(name.as_str())
                    || !names.insert(name.to_ascii_lowercase())
            }) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid character name entry",
                ));
            }
            Ok(by_key)
        };
        let by_key = open().map_err(|err| {
            io::Error::new(
                err.kind(),
                format!("read character names: {}: {err}", path.display()),
            )
        })?;
        let claims = Self {
            path: path.into(),
            by_key,
        };
        // Confirm the server can durably write the registry before advertising it.
        claims.save(&claims.by_key).map_err(|err| {
            io::Error::new(
                err.kind(),
                format!("write character names: {}: {err}", path.display()),
            )
        })?;
        Ok(claims)
    }

    /// Runs under the server admission lock after proof. A failed write or
    /// conflicting name leaves the previous claim (and session) untouched.
    pub(super) fn claim(&mut self, key: &str, supplied: &str) -> Result<String, String> {
        let name = validated(supplied).ok_or(REQUIRED)?.to_owned();
        if crate::names::offensive(&name) {
            return Err(crate::names::REFUSED.into());
        }
        if self.by_key.get(key) == Some(&name) {
            return Ok(name);
        }
        if self
            .by_key
            .iter()
            .any(|(other, theirs)| other != key && theirs.eq_ignore_ascii_case(&name))
        {
            return Err(TAKEN.into());
        }
        let mut updated = self.by_key.clone();
        updated.insert(key.to_owned(), name.clone());
        self.save(&updated).map_err(|_| UNAVAILABLE.to_owned())?;
        self.by_key = updated;
        Ok(name)
    }

    fn save(&self, by_key: &BTreeMap<String, String>) -> io::Result<()> {
        static TEMP: AtomicU64 = AtomicU64::new(0);
        let seq = TEMP.fetch_add(1, Ordering::Relaxed);
        let tmp = self
            .path
            .with_extension(format!("tmp-{}-{seq}", std::process::id()));
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let result = (|| {
            serde_json::to_writer(&mut file, by_key)?;
            file.write_all(b"\n")?;
            file.sync_all()
        })();
        drop(file);
        let result = result.and_then(|_| fs::rename(&tmp, &self.path));
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_readable_selected_names_and_rejects_reserved_or_unsupported_forms() {
        for name in [
            "troid",
            "Alex Stone",
            "Jill-J",
            "T_7",
            "  Zed  ",
            "1234567890123456",
        ] {
            assert!(validated(name).is_some(), "{name}");
        }
        for name in [
            "",
            "PLayer",
            "unnamed",
            "A",
            "12345678901234567",
            "Alice  A",
            "Eóin",
            "Bo\nb",
            "_Bob",
            "Bob-",
            "Bob.txt",
        ] {
            assert_eq!(validated(name), None, "{name}");
        }
    }

    #[test]
    fn failed_registry_write_does_not_change_reservations() {
        let tmp = std::env::temp_dir().join(format!(
            "sixm-name-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut claims = Claims {
            path: tmp.join("not-created").join("names.json"),
            by_key: BTreeMap::from([("old_key".into(), "troid".into())]),
        };
        assert_eq!(claims.claim("old_key", "other"), Err(UNAVAILABLE.into()));
        assert_eq!(claims.claim("new_key", "Troid"), Err(TAKEN.into()));
        assert_eq!(claims.by_key["old_key"], "troid");
    }
}
