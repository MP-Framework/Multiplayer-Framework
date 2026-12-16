//! A whole-session log of how running, fighting and shooting look between
//! players: measure before changing anything.
//!
//! The flight recorder keeps 20 s at four samples a second: enough to say a
//! car was left behind, too coarse for a punch (300 ms) or an automatic
//! weapon (a shot every 60 to 100 ms). This writes every line to a file for
//! as long as it is on, nothing is thrown away:
//!
//! - `tx`: each state of ours as it is sent (20 a second);
//! - `me`: our own body each frame while another player is near;
//! - `shot`: each frame our weapon fires;
//! - `rx`: each state of another player as it arrives, with the gap since the
//!   one before;
//! - `pup`: each frame of a nearby player's copy: where it is, where it was
//!   told to be, what it is doing;
//! - `shot_play`, `swing_tx`, `swing_rx`, `swing_play`, `swing_drop`,
//!   `fight_clear`, `hit_tx`, `hit_rx`, `snap`: the events, as they happen;
//! - `net`: once a second, the round trips and the frame rate.
//!
//! Every line starts with our own clock (ms), the one our states carry as
//! `time`. So `t=` in another game's `rx` line of us is the first number of
//! our `tx` line, and two games' logs of one fight can be laid side by side.
//!
//! Off unless asked for: `pvplog on` in the console (kept for the next start
//! by a `sixm-pvp-log.txt` beside the logs), `pvplog off`. The lines have
//! game-world numbers and player ids only: no names, paths or addresses.
//! Nothing here writes to the game.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// A copy is logged each frame within this of us (m), and no oftener than
/// [`FRAME`]: at most 125 lines a second a player. (Not a frame's length at
/// 60 a second: two ticks a hair under it apart left out every other one.)
pub const NEAR: f32 = 80.0;
const FRAME: Duration = Duration::from_millis(8);
/// The file is flushed this often, and closed for good at this size.
const FLUSH: Duration = Duration::from_secs(1);
const MOST_BYTES: u64 = 96 * 1024 * 1024;

/// 0: not read yet, 1: off, 2: on.
static ON: AtomicU8 = AtomicU8::new(0);
/// A copy was near within the last second: our own frames are worth a line.
static COMPANY: AtomicBool = AtomicBool::new(false);

/// A player's states that have had their line: the counts of the last few,
/// and the newest with when it came.
struct Seen {
    id: u32,
    seqs: VecDeque<(u32, Instant)>,
    last: Option<(u32, Instant)>,
}

struct Log {
    file: Option<BufWriter<File>>,
    stopped: Option<String>,
    bytes: u64,
    flushed: Option<Instant>,
    /// When a player's copy last had its line, and the newest state of theirs
    /// that has had one.
    frames: Vec<(u32, Instant)>,
    seen: Vec<Seen>,
    me: Option<Instant>,
    company: Option<Instant>,
    /// Frames since the last `net` line, and when that was.
    ticks: u32,
    said: Option<Instant>,
}

impl Log {
    const fn new() -> Self {
        Self {
            file: None, stopped: None, bytes: 0, flushed: None, frames: Vec::new(),
            seen: Vec::new(), me: None, company: None, ticks: 0, said: None,
        }
    }

    // Unload does not run static destructors. Move the writer out and
    // close it explicitly, even when the flush fails. Reset *all* counters.
    fn close(&mut self, reason: Option<String>) -> io::Result<()> {
        let mut old = std::mem::replace(self, Self::new());
        self.stopped = reason;
        if let Some(writer) = old.file.as_mut()
            && let Err(e) = writer.flush()
        {
            self.stopped = Some(format!("flush failed: {e}"));
            return Err(e);
        }
        Ok(())
    }

    fn open(&mut self, folder: &Path, wall: Duration) -> io::Result<()> {
        std::fs::create_dir_all(folder)?;
        let stamp = wall.as_secs();
        let mut suffix = 0;
        let file = loop {
            let name = if suffix == 0 { format!("sixm-pvp-{stamp}.txt") }
                else { format!("sixm-pvp-{stamp}-{suffix}.txt") };
            match File::create_new(folder.join(name)) {
                Ok(file) => break file,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && suffix < 999 => suffix += 1,
                Err(e) => return Err(e),
            }
        };
        let writer = self.file.insert(BufWriter::with_capacity(64 * 1024, file));
        let head = format!("{} start unix_ms={} build={} v=1\n", ms(), wall.as_millis(), crate::update::BUILD);
        writer.write_all(head.as_bytes())?;
        self.bytes = head.len() as u64;
        Ok(())
    }

    fn append(&mut self, row: &str, limit: u64) -> io::Result<()> {
        if self.stopped.is_some() { return Ok(()); }
        if self.file.is_none() {
            let folder = dir().ok_or_else(|| io::Error::other("no logs folder"))?;
            let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            self.open(&folder, wall)?;
        }
        // Only whole lines. Flush both when a row exactly fills the file
        // and when the next row would exceed its limit.
        let bytes = self.bytes + row.len() as u64;
        if bytes <= limit {
            let f = self.file.as_mut().ok_or_else(|| io::Error::other("no open log"))?;
            f.write_all(row.as_bytes())?;
            self.bytes = bytes;
            if self.flushed.is_none_or(|at| at.elapsed() >= FLUSH) {
                f.flush()?;
                self.flushed = Some(Instant::now());
            }
        }
        if bytes >= limit {
            self.close(Some("size limit reached".into()))?;
        }
        Ok(())
    }
}

static LOG: Mutex<Log> = Mutex::new(Log::new());

fn log() -> std::sync::MutexGuard<'static, Log> {
    LOG.lock().unwrap_or_else(PoisonError::into_inner)
}

fn dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("larp").join("logs"))
}

fn marker() -> Option<PathBuf> {
    Some(dir()?.join("sixm-pvp-log.txt"))
}

pub fn on() -> bool {
    // A test run must not write into the logs folder of whoever runs it.
    if cfg!(test) {
        return false;
    }
    match ON.load(Ordering::Relaxed) {
        0 => {
            let _guard = log();
            if ON.load(Ordering::Relaxed) == 0 {
                let on = marker().is_some_and(|p| p.exists());
                ON.store(if on { 2 } else { 1 }, Ordering::Relaxed);
            }
            ON.load(Ordering::Relaxed) == 2
        }
        v => v == 2,
    }
}

/// Our clock now (ms): the one our states carry.
fn ms() -> u32 {
    crate::net::sample_clock()
}

/// Our clock at `at`.
pub fn ms_at(at: Instant) -> i64 {
    i64::from(ms()) - at.elapsed().as_millis() as i64
}

fn disable() {
    ON.store(1, Ordering::Relaxed);
    COMPANY.store(false, Ordering::Relaxed);
}

/// Keep the user's preference on reload. A stale writer waiting on the
/// mutex must see off before it can reopen a file.
pub fn stop(m: &larp_mod_api::Mod) {
    let mut l = log();
    disable();
    if let Err(e) = l.close(None) {
        drop(l);
        m.log(&format!("pvplog: flush failed: {e}"));
    }
}

pub fn command(words: &[&str]) -> Result<String, String> {
    match words.first().copied() {
        Some("on") => {
            if cfg!(test) { return Err("pvplog disabled in tests".into()); }
            let mut l = log();
            disable();
            l.close(None).map_err(|e| format!("pvplog: flush failed: {e}"))?;
            ON.store(2, Ordering::Relaxed);
            write_line(&mut l, "note", "pvplog on");
            if let Some(reason) = &l.stopped { return Err(format!("pvplog off: {reason}")); }
            let kept = marker().is_some_and(|p| std::fs::write(p, "on\n").is_ok());
            Ok(format!("pvplog on{}: {}", if kept { " (and at the next start)" } else { "" }, status(&l)))
        }
        Some("off") => {
            if cfg!(test) { return Err("pvplog disabled in tests".into()); }
            let mut l = log();
            write_line(&mut l, "note", "pvplog off");
            disable();
            let reason = l.stopped.take();
            let closed = l.close(None);
            if let Some(p) = marker()
                && let Err(e) = std::fs::remove_file(p)
                && e.kind() != io::ErrorKind::NotFound
            {
                return Err(format!("pvplog off: could not clear saved preference: {e}"));
            }
            closed.map_err(|e| format!("pvplog: flush failed: {e}"))?;
            Ok(reason.map_or_else(|| "pvplog off".into(), |why| format!("pvplog off: {why}")))
        }
        None => Ok(format!("pvplog {}: {}", if on() { "on" } else { "off" }, status(&log()))),
        _ => Err("pvplog on|off".into()),
    }
}

fn status(l: &Log) -> String {
    if let Some(reason) = &l.stopped { return reason.clone(); }
    if l.file.is_some() {
        format!("{} KB written to sixm-pvp-*.txt in the logs folder", l.bytes / 1024)
    } else {
        "no line yet (lines come while connected)".into()
    }
}

pub fn line(kind: &str, text: &str) {
    if on() { write_line(&mut log(), kind, text); }
}

fn write_line(l: &mut Log, kind: &str, text: &str) {
    if ON.load(Ordering::Relaxed) != 2 { return; }
    if let Err(e) = l.append(&format!("{} {kind} {text}\n", ms()), MOST_BYTES) {
        let _ = l.close(Some(format!("write failed: {e}")));
    }
    if l.stopped.is_some() { disable(); }
}

fn p3(v: [f32; 3]) -> String {
    format!("{:.2},{:.2},{:.2}", v[0], v[1], v[2])
}

/// A state's own fields, the same in `tx` and `rx`.
fn state_text(s: &larp_net::PlayerState) -> String {
    let mut out = format!(
        "seq={} t={} pos={} hd={:.1} spd={:.2} vel={} fl={:x} hp={} wpn={:x}",
        s.seq, s.time, p3(s.pos), s.heading, s.speed, p3(s.velocity), s.flags, s.health, s.weapon
    );
    if s.vehicle != 0 {
        let _ = write!(out, " veh={:x} seat={}", s.vehicle & 0xffff_ffff, s.seat);
    } else if s.aim != [0.0; 3] {
        let _ = write!(out, " aim={}", p3(s.aim));
    }
    out
}

/// Our state as it goes out.
pub fn sent(s: &larp_net::PlayerState, bypass: bool) {
    if !on() {
        return;
    }
    let mut text = state_text(s);
    if bypass {
        text.push_str(" early=1");
    }
    line("tx", &text);
}

// History is retained even when the puppet retires. Drop stale rows
// individually: when a peer resumes, old rows can precede one fresh row.
// Receipt time distinguishes a reused id/sequence from the same stored row.
fn visit_fresh(seen: &mut Vec<Seen>, view: &larp_net::View, now: Instant, max_age: Duration,
    mut visit: impl FnMut(u32, &larp_net::PlayerState, Instant, i64, i64) -> bool)
{
    let fresh = |at| now.saturating_duration_since(at) <= max_age;
    seen.retain(|k| view.players.contains_key(&k.id) && view.history.contains_key(&k.id)
        && k.last.is_some_and(|(_, at)| fresh(at)));
    for (&id, history) in &view.history {
        if !view.players.contains_key(&id) || !history.back().is_some_and(|(_, at)| fresh(*at)) {
            continue;
        }
        let i = seen.iter().position(|k| k.id == id).unwrap_or_else(|| {
            seen.push(Seen { id, seqs: VecDeque::new(), last: None });
            seen.len() - 1
        });
        let k = &mut seen[i];
        for (s, at) in history {
            if !fresh(*at) || k.seqs.contains(&(s.seq, *at)) { continue; }
            let (gap, step) = k.last.map_or((-1, 0), |(seq, was)| {
                (at.saturating_duration_since(was).as_millis() as i64, i64::from(s.seq) - i64::from(seq))
            });
            if !visit(id, s, *at, gap, step) { return; }
            k.seqs.push_back((s.seq, *at));
            if k.seqs.len() > larp_net::HISTORY { k.seqs.pop_front(); }
            k.last = Some((s.seq, *at));
        }
    }
}

pub fn received(view: &larp_net::View, now: Instant, max_age: Duration) {
    if !on() { return; }
    let mut l = log();
    if ON.load(Ordering::Relaxed) != 2 { return; }
    let mut seen = std::mem::take(&mut l.seen);
    visit_fresh(&mut seen, view, now, max_age, |id, s, at, gap, step| {
        let text = format!("id={id} at={} gap={gap} step={step} {}", ms_at(at), state_text(s));
        write_line(&mut l, "rx", &text);
        l.stopped.is_none()
    });
    if l.stopped.is_none() { l.seen = seen; }
}

/// Whether the copy of `id`, `away` m from us, gets a line this frame.
pub fn frame_due(id: u32, away: Option<f32>) -> bool {
    if !on() || away.is_none_or(|d| d > NEAR) {
        return false;
    }
    let now = Instant::now();
    let mut l = log();
    if ON.load(Ordering::Relaxed) != 2 { return false; }
    l.company = Some(now);
    COMPANY.store(true, Ordering::Relaxed);
    match l.frames.iter_mut().find(|(who, _)| *who == id) {
        Some((_, at)) if now.saturating_duration_since(*at) < FRAME => false,
        Some((_, at)) => {
            *at = now;
            true
        }
        None => {
            l.frames.push((id, now));
            l.frames.retain(|(_, at)| now.saturating_duration_since(*at) < Duration::from_secs(60));
            true
        }
    }
}

/// Whether our own body gets its line this frame: only in company.
pub fn me_due() -> bool {
    if !on() || !COMPANY.load(Ordering::Relaxed) {
        return false;
    }
    let now = Instant::now();
    let mut l = log();
    if l.company.is_none_or(|at| now.saturating_duration_since(at) > Duration::from_secs(1)) {
        COMPANY.store(false, Ordering::Relaxed);
        return false;
    }
    if l.me.is_some_and(|at| now.saturating_duration_since(at) < FRAME) {
        return false;
    }
    l.me = Some(now);
    true
}

/// Once a frame while connected: the `net` line when a second has gone.
/// `text` is only asked for then.
pub fn second(text: impl FnOnce() -> String) {
    if !on() {
        return;
    }
    let mut l = log();
    if ON.load(Ordering::Relaxed) != 2 { return; }
    l.ticks += 1;
    let now = Instant::now();
    let Some(was) = l.said else {
        l.said = Some(now);
        l.ticks = 0;
        return;
    };
    let took = now.saturating_duration_since(was);
    if took < Duration::from_secs(1) {
        return;
    }
    let fps = l.ticks as f32 / took.as_secs_f32();
    l.said = Some(now);
    l.ticks = 0;
    let text = format!("fps={fps:.0} {}", text());
    write_line(&mut l, "net", &text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn restart_cap_and_unload_flush_whole_rows_to_distinct_files() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path();
        let contents = |name| std::fs::read_to_string(folder.join(name)).unwrap();
        let wall = Duration::from_secs(123);
        let mut l = Log::new();
        l.open(folder, wall).unwrap();
        l.append("1 note on\n", MOST_BYTES).unwrap();
        l.append("2 shot first\n", MOST_BYTES).unwrap();
        l.frames.push((1, Instant::now()));
        l.ticks = 5;
        l.close(None).unwrap();
        assert!(l.file.is_none() && l.flushed.is_none() && l.frames.is_empty());
        assert_eq!((l.ticks, l.bytes), (0, 0));
        let first = contents("sixm-pvp-123.txt");
        assert!(first.ends_with("1 note on\n2 shot first\n"));

        l.open(folder, wall).unwrap();
        l.append("3 note on\n", MOST_BYTES).unwrap();
        let row = "4 shot last\n";
        let cap = l.bytes + row.len() as u64;
        l.append(row, cap).unwrap();
        assert!(l.file.is_none() && l.stopped.is_some());
        assert_eq!(l.bytes, 0);
        assert!(contents("sixm-pvp-123-1.txt").ends_with(row));

        l.close(None).unwrap();
        l.open(folder, wall).unwrap();
        l.append("5 note on\n", MOST_BYTES).unwrap();
        l.append("6 shot saved\n", MOST_BYTES).unwrap();
        let cap = l.bytes + 1;
        l.append("7 shot too long\n", cap).unwrap();
        assert!(l.file.is_none() && l.stopped.is_some());
        assert!(contents("sixm-pvp-123-2.txt").ends_with("6 shot saved\n"));

        l.close(None).unwrap();
        l.open(folder, wall).unwrap();
        l.append("8 note on\n", MOST_BYTES).unwrap();
        l.append("9 shot unload\n", MOST_BYTES).unwrap();
        l.close(None).unwrap();
        assert!(contents("sixm-pvp-123-3.txt").ends_with("9 shot unload\n"));
        assert_eq!(first, contents("sixm-pvp-123.txt"));
    }

    #[test]
    fn a_silent_peer_never_replays_history_and_a_reused_id_starts_fresh() {
        let mut view = larp_net::View::default();
        let mut seen = Vec::new();
        let t = Instant::now();
        let sec = Duration::from_secs;
        let player = || larp_net::PlayerInfo { id: 7, name: String::new(), key: String::new(), fluxer: None };
        let state = |seq| larp_net::PlayerState { seq, ..Default::default() };
        let mut poll = |view: &larp_net::View, now| {
            let mut rows = Vec::new();
            visit_fresh(&mut seen, view, now, sec(3), |id, s, _, gap, step| {
                rows.push((id, s.seq, gap, step));
                true
            });
            rows
        };
        view.players.insert(7, player());
        let h = view.history.entry(7).or_default();
        h.push_back((state(8), t));
        h.push_back((state(9), t + sec(1)));
        assert_eq!(poll(&view, t + sec(1)), [(7, 8, -1, 0), (7, 9, 1000, 1)]);
        for n in [2, 4, 11, 61, 62, 80] { assert!(poll(&view, t + sec(n)).is_empty()); }
        // Resume without clearing the retained history.
        view.history.get_mut(&7).unwrap().push_back((state(10), t + sec(81)));
        assert_eq!(poll(&view, t + sec(81)), [(7, 10, -1, 0)]);
        assert!(poll(&view, t + sec(81)).is_empty());
        view.players.remove(&7);
        assert!(poll(&view, t + sec(81)).is_empty());
        view.players.insert(7, player());
        view.history.insert(7, VecDeque::from([(state(10), t + sec(82))]));
        assert_eq!(poll(&view, t + sec(82)), [(7, 10, -1, 0)]);
    }

    #[test]
    fn a_state_line_has_the_aim_on_foot_and_the_seat_in_a_car() {
        let mut s = larp_net::PlayerState { seq: 7, time: 1234, pos: [1.0, 2.0, 3.0], heading: 90.0, speed: 2.5, flags: 0x601, health: 180, ..Default::default() };
        s.aim = [10.0, 20.0, 30.0];
        s.weapon = 0x1_362c_337e;
        assert_eq!(state_text(&s), "seq=7 t=1234 pos=1.00,2.00,3.00 hd=90.0 spd=2.50 vel=0.00,0.00,0.00 fl=601 hp=180 wpn=1362c337e aim=10.00,20.00,30.00");
        s.vehicle = 0xabc;
        s.seat = -1;
        assert!(state_text(&s).ends_with("wpn=1362c337e veh=abc seat=-1"));
    }
}
