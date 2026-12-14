//! Input-only DirectInput worker. No driver calls or waiting on the UI thread.
use super::*;
use polling::{Lease, Pace, Poller, Timing};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::thread::{self, JoinHandle};

struct Shared {
    origin: Instant,
    beat: AtomicU64,
    stop: AtomicBool,
    generation: AtomicU64,
    slot: Mutex<(Option<Frame>, Timing, usize)>,
}
impl Shared {
    fn ms(&self) -> u64 {
        self.origin.elapsed().as_millis() as u64
    }
}

pub(super) enum Reading {
    Fresh(Frame, Timing),
    Busy,
    Invalid,
}

fn snapshot(
    slot: &Mutex<(Option<Frame>, Timing, usize)>,
    previous: Option<(Instant, u64, usize)>,
    now: Instant,
    generation: u64,
    current: usize,
) -> Reading {
    let slot = match slot.try_lock() {
        Ok(s) => s,
        Err(std::sync::TryLockError::WouldBlock)
            if previous.is_some_and(|(at, g, w)| {
                g == generation
                    && w == current
                    && now.checked_duration_since(at).is_some_and(|age| age < AGE)
            }) =>
        {
            return Reading::Busy;
        }
        Err(_) => return Reading::Invalid,
    };
    match &slot.0 {
        Some(f) if slot.2 == current && f.generation == generation && f.fresh(now) => {
            Reading::Fresh(f.clone(), slot.1)
        }
        _ => Reading::Invalid,
    }
}

pub(super) struct Reader {
    previous: Option<(Instant, u64, usize)>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    lease: Lease,
}
impl Reader {
    pub(super) fn start(pace: Pace) -> Option<Self> {
        Self::recording(pace, None)
    }
    pub(super) fn recording(pace: Pace, mut log: Option<test_log::Edges>) -> Option<Self> {
        let shared = Arc::new(Shared {
            origin: Instant::now(),
            beat: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            slot: Mutex::new((None, Timing::default(), 0)),
        });
        let s = shared.clone();
        let thread = thread::Builder::new()
            .name("wheel-setup".into())
            .spawn(move || {
                let Some(mut source) = direct::Direct::start() else {
                    return;
                };
                let mut poller = Poller::new();
                let mut timing = Timing::default();
                let mut previous = None;
                let mut owner = 0;
                while !s.stop.load(Ordering::Acquire) {
                    if s.ms().saturating_sub(s.beat.load(Ordering::Acquire)) >= 200 {
                        previous = None;
                        thread::sleep(pace.period());
                        continue;
                    }
                    let generation = s.generation.load(Ordering::Acquire);
                    if generation != owner {
                        source.invalidate();
                        owner = generation;
                    }
                    let start = Instant::now();
                    let frame = poller.poll(&mut source, start, generation);
                    let interval = previous
                        .replace(start)
                        .map_or(Duration::ZERO, |old| start.duration_since(old));
                    if let Some(log) = &mut log {
                        log.observe(frame.as_ref(), |id| source.facts(id));
                    }
                    timing.record(start.elapsed(), interval, pace);
                    if let Some(log) = &mut log { log.timing(timing); }
                    *s.slot.lock().unwrap_or_else(|e| e.into_inner()) =
                        (frame, timing, source.window);
                    thread::sleep(pace.period().saturating_sub(start.elapsed()));
                }
            })
            .ok()?;
        Some(Self {
            shared,
            thread: Some(thread),
            lease: Lease::default(),
            previous: None,
        })
    }
    pub(super) fn latest(&mut self) -> Reading {
        if self.finished() || self.shared.stop.load(Ordering::Acquire) {
            self.previous = None;
            return Reading::Invalid;
        }

        let current = sixm_egui::status().window;
        if !direct::foreground(current) {
            self.lease.generation += 1;
            self.shared
                .generation
                .store(self.lease.generation, Ordering::Release);
            self.previous = None;
            return Reading::Invalid;
        }
        let generation = self.lease.beat(Instant::now());
        self.shared.generation.store(generation, Ordering::Release);
        self.shared.beat.store(self.shared.ms(), Ordering::Release);
        let reading = snapshot(
            &self.shared.slot,
            self.previous,
            Instant::now(),
            generation,
            current,
        );
        match &reading {
            Reading::Fresh(f, _) => self.previous = Some((f.at, generation, current)),
            Reading::Busy => {}
            Reading::Invalid => self.previous = None,
        }
        reading
    }
    pub(super) fn stop(&self) {
        self.shared.stop.store(true, Ordering::Release);
    }
    pub(super) fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
    pub(super) fn join(mut self) {
        self.stop();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

// Only unload joins. A discarded reader must not poll forever on a stale beat.
impl Drop for Reader {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contention_has_no_value_and_cannot_extend_freshness() {
        let now = Instant::now();
        let f = Frame {
            at: now,
            generation: 1,
            devices: vec![],
            skipped: vec![],
        };
        let slot = Mutex::new((Some(f), Timing::default(), 7));
        let previous = Some((now, 1, 7));
        let guard = slot.lock().unwrap();
        assert!(matches!(
            snapshot(&slot, previous, now, 1, 7),
            Reading::Busy
        ));
        assert!(matches!(
            snapshot(&slot, previous, now + AGE, 1, 7),
            Reading::Invalid
        ));
        assert!(matches!(
            snapshot(&slot, previous, now, 2, 7),
            Reading::Invalid
        ));
        assert!(matches!(
            snapshot(&slot, previous, now, 1, 9),
            Reading::Invalid
        ));
        drop(guard);
        assert!(matches!(
            snapshot(&slot, previous, now, 1, 7),
            Reading::Fresh(..)
        ));
        slot.lock().unwrap().0 = None;
        assert!(matches!(
            snapshot(&slot, previous, now, 1, 7),
            Reading::Invalid
        ));
    }
}
