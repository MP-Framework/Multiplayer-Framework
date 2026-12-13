//! One writer: the server's resource command queue. Never store raw command text.
use super::{Handle, close_kicked, hub};
use serde::{Deserialize, Serialize};
use std::{collections::{HashSet, VecDeque}, path::{Path, PathBuf}, time::{Instant, SystemTime, UNIX_EPOCH}};

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Kind { Mute, Ban }

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Term { number: u32, key: String, kind: Kind, until: u64 }

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Book { last: u32, rows: Vec<Term> }

impl Book {
    fn active(&self, key: &str, kind: Kind, at: u64) -> bool {
        self.rows.iter().any(|r| r.kind == kind && r.key == key && at < r.until)
    }

    fn issue(&mut self, key: String, kind: Kind, minutes: u32, at: u64) -> Option<u32> {
        if !(1..=43200).contains(&minutes) || self.active(&key, kind, at) { return None }
        self.rows.retain(|r| r.until > at);
        if self.rows.len() >= 1024 { return None }
        let number = self.last.checked_add(1)?;
        let until = at.checked_add(u64::from(minutes) * 60)?;
        self.rows.push(Term { number, key, kind, until });
        self.last = number;
        Some(number)
    }
}

#[derive(Default)]
pub(super) struct Staff {
    book: Book,
    path: Option<PathBuf>,
    original: Option<Vec<u8>>,
    enabled: bool,
    audit: VecDeque<String>,
}

impl Staff {
    pub(super) fn open(path: &Path) -> Result<Self, ()> {
        let path = path.with_file_name("timed-restrictions.json");
        let original = super::bans::read(&path)?;
        let book: Book = match &original {
            None => Book::default(),
            Some(b) => serde_json::from_slice(b).map_err(|_| ())?,
        };
        let mut last = 0;
        if book.rows.len() > 1024 { return Err(()) }
        for r in &book.rows {
            if r.number <= last || r.number > book.last || r.key.len() != 64 ||
                !r.key.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) { return Err(()) }
            last = r.number;
        }
        Ok(Self { path: Some(path), original, book, ..Self::default() })
    }

    pub(super) fn banned(&self, key: &str) -> bool {
        !self.book.rows.is_empty() && self.book.active(key, Kind::Ban, now())
    }

    pub(super) fn muted(&self, key: &str) -> bool {
        !self.book.rows.is_empty() && self.book.active(key, Kind::Mute, now())
    }

    fn record(&mut self, src: u32, result: String) -> String {
        if self.audit.len() == 16 { self.audit.pop_front(); }
        self.audit.push_front(format!("{} #{src}: {result}", now()));
        result
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rank { Helper, Moderator }

fn can_apply(rank: Option<(Rank, Instant)>, queued: Instant, kind: Kind, minutes: u32) -> bool {
    rank.is_some_and(|(r, granted)| granted <= queued && match r {
        Rank::Helper => kind == Kind::Mute && minutes <= 10,
        Rank::Moderator => minutes <= 60,
    })
}

pub(super) fn chat_command(name: &str) -> bool {
    matches!(name, "me" | "near" | "l" | "w" | "whisper" | "msg" | "r" | "say")
}

impl Handle {
    pub fn staff_enabled(&self) -> bool {
        hub(&self.hub).staff.enabled
    }

    pub fn chat_muted(&self, id: u32) -> bool {
        let h = hub(&self.hub);
        h.peers.get(&id).is_none_or(|p| h.staff.muted(&p.claimed_key))
    }

    pub fn command_muted(&self, id: u32, name: &str) -> bool {
        chat_command(name) && self.chat_muted(id)
    }

    /// Only called directly on the single resource thread, never by a script.
    pub fn staff_command(&self, src: u32, (session, queued): (Option<u64>, Instant),
        admins: &std::sync::RwLock<HashSet<String>>, words: &[&str]) -> String {
        let roles = admins.read().unwrap_or_else(|e| e.into_inner());
        let mut h = hub(&self.hub);
        let console = src == 0 && session.is_none();
        let live = |p: &&super::Peer| p.announced && !p.info.is_guest() &&
            p.admitted_at <= queued && p.conn.close_reason().is_none();
        let rank = h.peers.get(&src).filter(live).filter(|p| Some(p.session) == session).and_then(|p| p.rank);
        let s = &mut h.staff;
        if console && words == ["on"] {
            if s.path.is_none() { return "Restriction storage unavailable.".into() }
            s.enabled = true;
            return "Staff commands enabled.".into()
        }
        if !s.enabled || (!console && rank.is_none()) { return "Staff access unavailable.".into() }
        if console && words == ["history"] {
            return if s.audit.is_empty() { "No changes.".into() } else { s.audit.iter().cloned().collect::<Vec<_>>().join("\n") }
        }
        if console && words == ["list"] {
            let at = now();
            let rows: Vec<_> = s.book.rows.iter().filter(|r| r.until > at)
                .map(|r| format!("{} {:?} {}s left", r.number, r.kind, r.until - at)).collect();
            return if rows.is_empty() { "No active restrictions.".into() } else { rows.join("\n") }
        }
        let Some(path) = s.path.clone() else { return "Restriction storage unavailable.".into() };
        let id = words.get(1).and_then(|w| w.strip_prefix('#')).and_then(|v| v.parse::<u32>().ok());
        let change = match words {
            ["lift", n] if console => {
                let Some(i) = s.book.rows.iter().position(|r| Some(r.number) == n.parse().ok()) else { return "Unknown restriction.".into() };
                let row = s.book.rows.remove(i);
                format!("Lifted {}.", row.number)
            }
            [action, _] if console && id.is_some() => {
                let id = id.unwrap();
                let Some(p) = h.peers.get_mut(&id).filter(|p| live(&&**p)) else { return "Player unavailable.".into() };
                p.rank = match *action {
                    "helper" => Some((Rank::Helper, Instant::now())),
                    "moderator" => Some((Rank::Moderator, Instant::now())),
                    "revoke" => None,
                    _ => return "Use helper, moderator or revoke.".into(),
                };
                return h.staff.record(src, format!("{action} #{id}."))
            }
            [action @ ("mute" | "ban"), _, m] if id.is_some() => {
                let id = id.unwrap();
                let kind = if *action == "ban" { Kind::Ban } else { Kind::Mute };
                let Ok(minutes) = m.parse::<u32>() else { return "Expected minutes.".into() };
                if !console && !can_apply(rank, queued, kind, minutes) { return "Outside staff permissions.".into() }
                let Some(target) = h.peers.get(&id).filter(live) else { return "Player unavailable.".into() };
                if !console && (target.rank.is_some() || roles.contains(&target.info.key)) { return "Protected player.".into() }
                let key = target.info.key.clone();
                let conn = target.conn.clone();
                let Some(n) = h.staff.book.issue(key, kind, minutes, now()) else { return "Not applied: check duration, duplicates and limit.".into() };
                if kind == Kind::Ban { close_kicked(&conn, "temporary ban"); }
                format!("{kind:?} #{id} for {minutes} min (record {n}).")
            }
            _ => return "staff mute|ban #id minutes".into(),
        };
        let mut original = h.staff.original.take();
        let data = serde_json::to_vec(&h.staff.book);
        drop(h);
        drop(roles);
        let saved = data.is_ok_and(|b| super::bans::replace(&path, &mut original, b).is_ok());
        let mut h = hub(&self.hub);
        h.staff.original = original;
        h.staff.record(src, if saved { change } else { format!("{change} Not saved; memory only.") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn write_reopen_and_reject_changed_file() {
        let dir = std::env::temp_dir().join(format!("timed-{}-{}", std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&dir).unwrap();
        let base = dir.join("bans.json");
        let mut s = Staff::open(&base).unwrap();
        let key = "a".repeat(64);
        assert_eq!(s.book.issue(key.clone(), Kind::Mute, 1, now()), Some(1));
        let path = s.path.unwrap();
        super::super::bans::replace(&path, &mut s.original, serde_json::to_vec(&s.book).unwrap()).unwrap();
        let mut reopened = Staff::open(&base).unwrap();
        assert!(reopened.muted(&key));
        assert!(!reopened.banned(&key));
        assert!(!base.exists());
        std::fs::write(&path, b"broken").unwrap();
        assert!(Staff::open(&base).is_err());
        assert!(super::super::bans::replace(&path, &mut reopened.original, vec![]).is_err());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn restrictions_survive_reopen_and_expire_at_boundary() {
        let key = "a".repeat(64);
        let mut b = Book::default();
        for kind in [Kind::Mute, Kind::Ban] {
            assert!(b.issue(key.clone(), kind, 0, 100).is_none());
            assert!(b.issue(key.clone(), kind, 1, 100).is_some());
            assert!(b.issue(key.clone(), kind, 2, 105).is_none());
        }
        let b: Book = serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap();
        for kind in [Kind::Mute, Kind::Ban] {
            assert!(b.active(&key, kind, 159));
            assert!(!b.active(&key, kind, 160));
            assert!(!b.active(&"b".repeat(64), kind, 159));
        }
    }

    #[test]
    fn revoke_and_regrant_do_not_authorize_queued_work() {
        let t = Instant::now();
        let grant = Some((Rank::Helper, t));
        assert!(can_apply(grant, t, Kind::Mute, 10));
        assert!(!can_apply(grant, t, Kind::Ban, 1));
        assert!(!can_apply(grant, t, Kind::Mute, 11));
        assert!(!can_apply(None, t, Kind::Mute, 1));
        assert!(!can_apply(Some((Rank::Moderator, t + std::time::Duration::from_secs(1))), t, Kind::Ban, 1));
        assert!(can_apply(Some((Rank::Moderator, t)), t, Kind::Ban, 60));
        assert!(!can_apply(Some((Rank::Moderator, t)), t, Kind::Ban, 61));
        for alias in ["me","l","near","w","whisper","msg","r","say"] { assert!(chat_command(alias)); }
        assert!(!chat_command("players"));
    }
}
