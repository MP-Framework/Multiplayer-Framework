//! Coalesced discovery. No native pointer or COM interface leaves its owner.
//! The read side never waits for enumeration, including a slow or failed scan.
use super::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::thread::{self, JoinHandle};

struct Mail<T> {
    requested: AtomicBool,
    closed: AtomicBool,
    generation: AtomicU64,
    latest: Mutex<Option<(u64, T)>>,
}
impl<T> Mail<T> {
    fn new() -> Self {
        Self {
            requested: AtomicBool::new(true),
            closed: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            latest: Mutex::new(None),
        }
    }
    fn send(&self, generation: u64, result: T) {
        *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = Some((generation, result));
    }
    fn take(&self) -> Option<T> {
        let (generation, value) = self.latest.try_lock().ok()?.take()?;
        (generation == self.generation.load(Ordering::Acquire)).then_some(value)
    }
}

pub(super) struct Search<T> {
    mail: Arc<Mail<T>>,
    thread: Option<JoinHandle<()>>,
}
impl<T: Send + 'static> Search<T> {
    // The factory runs on the scanner. Its captured native context need not,
    // and must not, be Send. Notice polling only consumes an atomic flag.
    pub(super) fn start<S: 'static>(
        create: impl FnOnce() -> Option<S> + Send + 'static,
        changed: fn(&mut S, bool) -> bool,
        scan: fn(&mut S) -> T,
    ) -> Option<Self> {
        let mail = Arc::new(Mail::new());
        let m = mail.clone();
        let thread = thread::Builder::new()
            .name("wheel-discovery".into())
            .spawn(move || {
                let Some(mut source) = create() else {
                    return;
                };
                while !m.closed.load(Ordering::Acquire) {
                    let notice = changed(&mut source, false);
                    if m.requested.swap(false, Ordering::AcqRel) || notice {
                        let generation = m.generation.load(Ordering::Acquire);
                        let result = scan(&mut source);
                        if changed(&mut source, true) {
                            m.generation.fetch_add(1, Ordering::AcqRel);
                            m.requested.store(true, Ordering::Release);
                        } else {
                            m.send(generation, result);
                        }
                    }
                    thread::sleep(Duration::from_millis(50));
                }
            })
            .ok()?;
        Some(Self {
            mail,
            thread: Some(thread),
        })
    }
    pub(super) fn request(&self) {
        self.mail.generation.fetch_add(1, Ordering::AcqRel);
        self.mail.requested.store(true, Ordering::Release);
    }
    pub(super) fn take(&self) -> Option<T> {
        self.mail.take()
    }
    pub(super) fn failed(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
}
impl<T> Drop for Search<T> {
    fn drop(&mut self) {
        // Only the private polling worker owns this object. Its shutdown
        // waits for the scanner to unregister and release on its own thread.
        self.mail.closed.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slow_enumeration_never_blocks_a_held_pedal() {
        let (tx, rx) = std::sync::mpsc::channel();
        let search = Search::start(
            move || Some(tx),
            |_, _| false,
            |tx| {
                tx.send(()).unwrap();
                thread::sleep(Duration::from_secs(2));
                7u32
            },
        )
        .unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut input = super::super::tests::held_fixture();
        let mut p = polling::Poller::new();
        let start = Instant::now();
        for i in 0..500 {
            let now = start + Duration::from_millis(i * 4);
            assert_eq!(search.take(), None);
            let f = p.poll(&mut input, now, 0).unwrap();
            assert_eq!(f.devices[0].axes[0], 0.7);
            assert!(f.fresh(now));
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while search.take() != Some(7) {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn old_discovery_after_focus_change_cannot_be_consumed() {
    let m = Mail::new();
    m.generation.store(3, Ordering::Release);
    m.send(2, 42);
    assert_eq!(m.take(), None);
    m.send(3, 43);
    assert_eq!(m.take(), Some(43));
}
