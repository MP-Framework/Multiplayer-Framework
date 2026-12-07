//! The room left on the card for the layer: the card's own memory less what
//! the other programs hold on it, by the system's card-wide count.
//!
//! The system's budget for the process (`crate::cardmem` [`Figures`]) is a
//! share of the card it gives whatever the others hold: on the 10 GB card,
//! with about 1.3 GB held by the desktop, a browser and the like, the
//! budget stayed at 8.8 to 8.9 GB while only 8.3 were free, the card's
//! segment ran full, and the system moved allocations out and back hundreds
//! of times a second at the heaviest cuts of a cutscene until the driver
//! failed a submission and the device was removed (eight runs on
//! 2026-12-06, each at 90 to 140 s into the same cutscene). The layer goes
//! by the lower of the two.
//!
//! A thread asks the system's performance counter of the card's dedicated
//! use (`\GPU Adapter Memory(luid_…_phys_0)\Dedicated Usage`, every
//! process's) and the process's own use every [`EVERY`]; what the others
//! hold is the difference, the largest of the last [`HOLD_SAMPLES`] (the
//! two reads are not taken at one instant). The room is the card's size
//! less that and [`HEADROOM`].
//!
//! [`Figures`]: crate::cardmem::Figures

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

/// How often the counters are read.
const EVERY: Duration = Duration::from_millis(500);
/// How many reads the others' use is the largest of: two seconds.
const HOLD_SAMPLES: usize = 4;
/// Kept free of everyone's: what the driver and the system take on the
/// card that no process's count holds, and the others' growth between two
/// reads.
pub(crate) const HEADROOM: u64 = 512 << 20;

/// The room in bytes; `u64::MAX`: not known (no counter, no thread yet).
static ROOM: AtomicU64 = AtomicU64::new(u64::MAX);
/// What the others hold, in bytes, as the room was last worked out.
static OTHERS: AtomicU64 = AtomicU64::new(0);
/// The card's own memory, in bytes; 0: not known.
static CAPACITY: AtomicU64 = AtomicU64::new(0);

/// The room the layer has on the card, in bytes; `None` while not known.
/// The first call starts the thread that works it out.
pub(crate) fn room() -> Option<u64> {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(start);
    let room = ROOM.load(Relaxed);
    (room != u64::MAX).then_some(room)
}

/// The card's size and what the others hold, in bytes, as the room was last
/// worked out; `None` while not known.
pub(crate) fn capacity_and_others() -> Option<(u64, u64)> {
    let capacity = CAPACITY.load(Relaxed);
    (capacity != 0 && ROOM.load(Relaxed) != u64::MAX).then(|| (capacity, OTHERS.load(Relaxed)))
}

/// The room from the card's `capacity`, the card-wide use and the
/// process's own: what the others hold is `card - own`.
pub(crate) fn room_of(capacity: u64, others: u64) -> u64 {
    capacity.saturating_sub(others).saturating_sub(HEADROOM)
}

/// The largest of the last [`HOLD_SAMPLES`] of the others' use.
#[derive(Default)]
pub(crate) struct Held {
    samples: [u64; HOLD_SAMPLES],
    next: usize,
}

impl Held {
    /// Takes one read and gives the largest held.
    pub(crate) fn push(&mut self, others: u64) -> u64 {
        self.samples[self.next] = others;
        self.next = (self.next + 1) % HOLD_SAMPLES;
        self.samples.iter().copied().max().unwrap_or(0)
    }
}

/// The counter's path for the adapter of LUID `high`, `low`.
pub(crate) fn counter_path(high: i32, low: u32) -> String {
    format!("\\GPU Adapter Memory(luid_0x{:08x}_0x{low:08x}_phys_0)\\Dedicated Usage", high as u32)
}

fn start() {
    if std::env::var("LARP_CARD_ROOM").as_deref() == Ok("off") {
        tracing::info!("card memory: the room on the card is not looked at (LARP_CARD_ROOM=off): the system's budget holds");
        return;
    }
    let spawned = std::thread::Builder::new().name("larp card room".into()).spawn(|| {
        // The device is made before any figures are asked for.
        let Some((high, low, capacity)) = crate::host::host().and_then(|h| h.adapter_luid_and_size()) else {
            tracing::info!("card memory: no adapter to look at the card's room with: the system's budget holds");
            return;
        };
        let path = counter_path(high, low);
        let Some(counter) = Counter::open(&path) else {
            tracing::info!("card memory: the counter {path} cannot be read: the system's budget holds");
            return;
        };
        CAPACITY.store(capacity, Relaxed);
        tracing::info!(
            "card memory: the card has {} MB; the layer's budget is at most that less what the other programs hold on it \
             and {} MB ({path})",
            capacity >> 20,
            HEADROOM >> 20
        );
        let mut held = Held::default();
        let mut said = 0u64;
        loop {
            std::thread::sleep(EVERY);
            let (Some(card), Some(own)) = (counter.read(), crate::host::host().and_then(|h| h.own_card_use())) else {
                continue;
            };
            let others = held.push(card.saturating_sub(own));
            OTHERS.store(others, Relaxed);
            let room = room_of(capacity, others);
            ROOM.store(room, Relaxed);
            // Said when what the others hold moves by 256 MB or more.
            if others.abs_diff(said) >= 256 << 20 || said == 0 {
                said = others.max(1);
                tracing::info!(
                    "card memory: the other programs hold {} MB of the card's {} MB: the layer's room is {} MB",
                    others >> 20,
                    capacity >> 20,
                    room >> 20
                );
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("card memory: no thread to look at the card's room: {e}");
    }
}

/// One performance counter, open for the thread's run.
struct Counter {
    query: windows_sys::Win32::System::Performance::PDH_HQUERY,
    counter: windows_sys::Win32::System::Performance::PDH_HCOUNTER,
}

impl Counter {
    fn open(path: &str) -> Option<Self> {
        use windows_sys::Win32::System::Performance::*;
        let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
        let mut query = std::ptr::null_mut();
        let mut counter = std::ptr::null_mut();
        // SAFETY: plain calls filling our handles; the path is NUL-ended.
        unsafe {
            if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                return None;
            }
            let mut this = Self { query, counter };
            if PdhAddEnglishCounterW(query, wide.as_ptr(), 0, &mut counter) != 0 {
                return None;
            }
            this.counter = counter;
            // A first collection: the value is read at the next.
            (PdhCollectQueryData(query) == 0).then_some(this)
        }
    }

    /// The counter's value now, in bytes.
    fn read(&self) -> Option<u64> {
        use windows_sys::Win32::System::Performance::*;
        let mut value: PDH_FMT_COUNTERVALUE = unsafe { std::mem::zeroed() };
        // SAFETY: our open query and counter; the value is ours to fill.
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            if PdhGetFormattedCounterValue(self.counter, PDH_FMT_LARGE, std::ptr::null_mut(), &mut value) != 0 {
                return None;
            }
            u64::try_from(value.Anonymous.largeValue).ok()
        }
    }
}

impl Drop for Counter {
    fn drop(&mut self) {
        // SAFETY: our open query; it closes its counters.
        unsafe { windows_sys::Win32::System::Performance::PdhCloseQuery(self.query) };
    }
}

// SAFETY: the handles are used by the one thread that opened them, after
// being moved to it whole.
unsafe impl Send for Counter {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_is_the_card_less_the_others_and_the_headroom() {
        // The 10 GB card's segment, with 1.3 GB held by the others.
        assert_eq!(room_of(10_101_800_960, 1_311 << 20) >> 20, 9_633 - 1_311 - 512);
        assert_eq!(room_of(1 << 30, 2 << 30), 0);
    }

    #[test]
    fn the_others_are_the_largest_of_the_held_reads() {
        let mut held = Held::default();
        assert_eq!(held.push(100), 100);
        assert_eq!(held.push(50), 100);
        assert_eq!(held.push(70), 100);
        assert_eq!(held.push(60), 100);
        // The 100 is now four reads old.
        assert_eq!(held.push(10), 70);
    }

    #[test]
    fn the_counter_names_the_adapter() {
        assert_eq!(
            counter_path(0, 0xdee5),
            "\\GPU Adapter Memory(luid_0x00000000_0x0000dee5_phys_0)\\Dedicated Usage"
        );
    }
}
