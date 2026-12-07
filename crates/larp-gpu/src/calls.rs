//! Each thread's last calls into D3D12 that the driver may end the device
//! in: submissions, presents, pipeline creation, memory and resource
//! creation. On a removal ([`report`]) every thread's call still in
//! progress and its last few are logged with their times (UTC to the
//! microsecond, to set beside a GPU trace's `VidSchMarkDeviceAsError`):
//! the card driver marks the device in one of the process's own calls,
//! and the device-removed data and the debug layer did not say which.
//!
//! A record is a few words under a lock of the thread's own: cheap
//! enough for the calls kept (a few hundred a frame).
//!
//! **Apart** (`LARP_PIPELINES_APART=1`, a test): no pipeline creation runs
//! while a submission is handed to the driver, and none starts until it
//! returns. Two removals in two runs, both 3 minutes into a cutscene,
//! came from the card driver inside `ExecuteCommandLists` (the same driver
//! code both times, a different list each time) while pipelines were being
//! created on other threads, as three earlier ones each came within 5 ms of
//! a creation (`crate::host`'s `TRAIL`). A submission waits for the
//! creations running when it comes (a turnstile keeps new ones from
//! starving it); creations still run side by side with each other.
//! Result: the run with it on lost the device the same way, at the same
//! point of the cutscene (3m34s, the same driver code inside a submission,
//! no creation running): not the cause. Kept, off, for later tests.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Instant, SystemTime};

/// `LARP_PIPELINES_APART=1` (module comment).
fn apart() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_PIPELINES_APART").is_ok_and(|v| v == "1");
        if on {
            tracing::info!("pipelines apart: no pipeline creation runs while a submission is handed to the driver (LARP_PIPELINES_APART)");
        }
        on
    })
}

/// Taken shared by creations and alone by submissions; the turnstile is
/// passed by creations and held by a submission until it has the gate.
static GATE: RwLock<()> = RwLock::new(());
static TURNSTILE: Mutex<()> = Mutex::new(());
/// Submissions that waited for a creation, the microseconds they waited in
/// all, and the longest wait.
static WAITS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

#[allow(dead_code)]
enum Held {
    Submission(RwLockWriteGuard<'static, ()>),
    Creation(RwLockReadGuard<'static, ()>),
}

/// The gate for a call `what`, with apart on (module comment).
fn hold(what: &str) -> Option<Held> {
    if !apart() {
        return None;
    }
    if what == "ExecuteCommandLists" {
        let began = Instant::now();
        let turn = TURNSTILE.lock().unwrap_or_else(|e| e.into_inner());
        let gate = match GATE.try_write() {
            Ok(g) => g,
            Err(_) => {
                let g = GATE.write().unwrap_or_else(|e| e.into_inner());
                let us = began.elapsed().as_micros() as u64;
                WAITS[0].fetch_add(1, Ordering::Relaxed);
                WAITS[1].fetch_add(us, Ordering::Relaxed);
                WAITS[2].fetch_max(us, Ordering::Relaxed);
                g
            }
        };
        drop(turn);
        // What the waits cost, every 30 s.
        static SAID: Mutex<Option<Instant>> = Mutex::new(None);
        if let Ok(mut said) = SAID.try_lock()
            && said.is_none_or(|t| t.elapsed().as_secs() >= 30)
        {
            *said = Some(Instant::now());
            tracing::info!("{}", waits_line("pipelines apart"));
        }
        Some(Held::Submission(gate))
    } else if what.starts_with("CreatePipelineState") {
        drop(TURNSTILE.lock().unwrap_or_else(|e| e.into_inner()));
        Some(Held::Creation(GATE.read().unwrap_or_else(|e| e.into_inner())))
    } else {
        None
    }
}

/// Calls kept per thread.
const KEPT: usize = 12;

struct Entry {
    what: &'static str,
    detail: String,
    at: SystemTime,
    began: Instant,
    /// How long it took, once it returned.
    took: Option<std::time::Duration>,
}

#[derive(Default)]
struct Ring {
    thread: String,
    entries: VecDeque<Entry>,
    seq: u64,
}

type Shared = Arc<Mutex<Ring>>;

fn all() -> std::sync::MutexGuard<'static, Vec<Shared>> {
    static ALL: Mutex<Vec<Shared>> = Mutex::new(Vec::new());
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

thread_local! {
    static MINE: Shared = {
        let t = std::thread::current();
        // SAFETY: a plain query.
        let id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        let ring = Arc::new(Mutex::new(Ring {
            thread: format!("{} (thread {id})", t.name().unwrap_or("unnamed")),
            ..Ring::default()
        }));
        all().push(ring.clone());
        ring
    };
}

/// What the submissions waited for creations, since the start.
fn waits_line(prefix: &str) -> String {
    let n = WAITS[0].load(Ordering::Relaxed);
    let us = WAITS[1].load(Ordering::Relaxed);
    format!(
        "{prefix}: {n} submission(s) waited for a pipeline creation, {:.1} ms in all, {:.1} ms on average, longest {:.1} ms",
        us as f64 / 1000.0,
        if n == 0 { 0.0 } else { us as f64 / n as f64 / 1000.0 },
        WAITS[2].load(Ordering::Relaxed) as f64 / 1000.0
    )
}

/// A call in progress; its time is kept when it is dropped.
pub(crate) struct Call {
    seq: u64,
    /// With apart on (module comment): the gate, let go after the record
    /// (fields drop in order).
    #[allow(dead_code)]
    held: Option<Held>,
}

/// A call `what` begins on this thread (`detail`: what it is given). With
/// apart on, a submission or pipeline creation first waits at the gate.
pub(crate) fn enter(what: &'static str, detail: impl Into<String>) -> Call {
    let detail = detail.into();
    let held = hold(what);
    MINE.with(|ring| {
        let mut r = ring.lock().unwrap_or_else(|e| e.into_inner());
        r.seq += 1;
        let seq = r.seq;
        if r.entries.len() == KEPT {
            r.entries.pop_front();
        }
        r.entries.push_back(Entry { what, detail, at: SystemTime::now(), began: Instant::now(), took: None });
        Call { seq, held }
    })
}

impl Drop for Call {
    fn drop(&mut self) {
        let seq = self.seq;
        let _ = MINE.try_with(|ring| {
            let mut r = ring.lock().unwrap_or_else(|e| e.into_inner());
            let n = r.entries.len() as u64;
            // The entry of `seq`, if still kept: entries are in seq order,
            // the last one `r.seq`.
            if let Some(back) = r.seq.checked_sub(seq).filter(|&b| b < n)
                && let Some(e) = r.entries.get_mut((n - 1 - back) as usize)
            {
                e.took = Some(e.began.elapsed());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With apart on, a submission waits for a creation running, and the
    /// creation it waited for finishes first.
    #[test]
    fn apart_keeps_submission_behind_creation() {
        // SAFETY: set before any thread of this test reads it; other tests
        // calling `enter` only take the gate too.
        unsafe { std::env::set_var("LARP_PIPELINES_APART", "1") };
        assert!(apart());
        let order = Arc::new(Mutex::new(Vec::new()));
        let creating = enter("CreatePipelineState (compile)", "test");
        let o = order.clone();
        let submitter = std::thread::spawn(move || {
            let _s = enter("ExecuteCommandLists", "test");
            o.lock().unwrap().push("submitted");
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        order.lock().unwrap().push("created");
        drop(creating);
        submitter.join().unwrap();
        assert_eq!(*order.lock().unwrap(), ["created", "submitted"]);
        assert!(WAITS[0].load(Ordering::Relaxed) >= 1);
        // Creations side by side with each other do not wait.
        let a = enter("CreatePipelineState (from blob)", "a");
        let b = std::thread::spawn(|| drop(enter("CreatePipelineState (from blob)", "b")));
        b.join().unwrap();
        drop(a);
    }
}

fn utc(t: SystemTime) -> String {
    let us = t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros());
    let day = us % 86_400_000_000;
    format!(
        "{:02}:{:02}:{:02}.{:06}",
        day / 3_600_000_000,
        day / 60_000_000 % 60,
        day / 1_000_000 % 60,
        day % 1_000_000
    )
}

/// After a removal: each thread's calls, those in progress first, as
/// lines for the log. A thread busy with its lock is passed over.
pub(crate) fn report() -> Vec<String> {
    let now = Instant::now();
    let rings: Vec<Shared> = all().clone();
    let mut busy = Vec::new();
    let mut lately = Vec::new();
    for ring in rings {
        let Ok(r) = ring.try_lock() else {
            busy.push("a thread in the middle of noting a call".to_owned());
            continue;
        };
        for e in &r.entries {
            if e.took.is_none() {
                busy.push(format!(
                    "removal calls: IN PROGRESS on {}: {} {} — since {} UTC, {:.1} ms",
                    r.thread,
                    e.what,
                    e.detail,
                    utc(e.at),
                    now.duration_since(e.began).as_secs_f64() * 1000.0
                ));
            }
        }
        let done: Vec<String> = r
            .entries
            .iter()
            .rev()
            .filter_map(|e| e.took.map(|t| (e, t)))
            .take(4)
            .map(|(e, t)| format!("{} {} at {} ({:.2} ms)", e.what, e.detail, utc(e.at), t.as_secs_f64() * 1000.0))
            .collect();
        if !done.is_empty() {
            let last = r.entries.back().map_or(SystemTime::UNIX_EPOCH, |e| e.at);
            lately.push((last, format!("removal calls: last on {}: {}", r.thread, done.join("; "))));
        }
    }
    // The threads that called last first.
    lately.sort_by_key(|l| std::cmp::Reverse(l.0));
    let mut out = vec![format!(
        "removal calls: {} call(s) in progress at {} UTC (when the layer saw the removal)",
        busy.len(),
        utc(SystemTime::now())
    )];
    if apart() {
        out.push(waits_line("removal calls: pipelines apart was on"));
    }
    out.extend(busy);
    out.extend(lately.into_iter().take(16).map(|l| l.1));
    out
}
