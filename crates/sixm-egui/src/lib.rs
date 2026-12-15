//! egui drawn into the game's own frames.
//!
//! The mod has no window or graphics device of its own, so this hooks the
//! swap chain's presents ([`hook`]) and draws the last interface it was
//! handed with a small D3D12 painter ([`paint`]). The interface is built
//! and tessellated on the game's thread ([`submit`]); the present only
//! draws triangles.
//!
//! The mod is reloaded while the game runs, so everything hooked here is
//! put back by [`uninstall`].
//!
//! The way a mod that arrives after the swap chain was made finds its
//! presents and its queue (a swap chain of our own for the vtable, then the
//! queue from the chain or from the next lists executed) follows
//! GotTwoApples' `gottwoapples-hookhub/src/present_host.rs` by TideOPL
//! (GPL-3.0-or-later).

#[cfg(windows)]
mod hook;
#[cfg(windows)]
mod paint;

pub use egui;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// One interface to draw until the next is handed over.
pub struct Frame {
    pub primitives: Vec<egui::ClippedPrimitive>,
    pub textures: egui::TexturesDelta,
    pub pixels_per_point: f32,
}

pub(crate) struct Pending {
    pub primitives: std::sync::Arc<Vec<egui::ClippedPrimitive>>,
    pub pixels_per_point: f32,
    /// Texture changes not yet taken by the painter, oldest first.
    pub textures: Vec<egui::TexturesDelta>,
}

pub(crate) static PENDING: Mutex<Option<Pending>> = Mutex::new(None);
/// Something is to be drawn: read by every present, so kept apart from the lock.
pub(crate) static SHOWN: AtomicBool = AtomicBool::new(false);
pub(crate) static DRAWN: AtomicU64 = AtomicU64::new(0);
pub(crate) static WIDTH: AtomicU32 = AtomicU32::new(0);
pub(crate) static HEIGHT: AtomicU32 = AtomicU32::new(0);
pub(crate) static WINDOW: AtomicUsize = AtomicUsize::new(0);
pub(crate) static ERROR: Mutex<Option<String>> = Mutex::new(None);
/// Presents drawn into, and the time they took on the present's thread.
pub(crate) static TIMED: AtomicU64 = AtomicU64::new(0);
pub(crate) static NANOS: AtomicU64 = AtomicU64::new(0);
/// Textures (or parts of them) sent to the GPU, and their bytes.
pub(crate) static SENT: AtomicU64 = AtomicU64::new(0);
pub(crate) static SENT_BYTES: AtomicU64 = AtomicU64::new(0);

/// What drawing has cost since [`install`]: take two and subtract.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Presents drawn into.
    pub frames: u64,
    /// Their time on the present's thread, in all.
    pub nanos: u64,
    /// Textures, or the changed parts of them, sent to the GPU.
    pub sent: u64,
    pub sent_bytes: u64,
}

impl Stats {
    /// What `self` has more than `before`.
    pub fn since(self, before: Stats) -> Stats {
        Stats {
            frames: self.frames.saturating_sub(before.frames),
            nanos: self.nanos.saturating_sub(before.nanos),
            sent: self.sent.saturating_sub(before.sent),
            sent_bytes: self.sent_bytes.saturating_sub(before.sent_bytes),
        }
    }
}

pub fn stats() -> Stats {
    Stats {
        frames: TIMED.load(Ordering::Relaxed),
        nanos: NANOS.load(Ordering::Relaxed),
        sent: SENT.load(Ordering::Relaxed),
        sent_bytes: SENT_BYTES.load(Ordering::Relaxed),
    }
}

pub(crate) fn fail(why: String) {
    let mut error = ERROR.lock().unwrap_or_else(|e| e.into_inner());
    if error.is_none() {
        *error = Some(why);
    }
}

/// What the drawing layer has seen so far.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// The presents are hooked.
    pub hooked: bool,
    /// Frames drawn into since [`install`].
    pub drawn: u64,
    /// The frame's size in pixels, once a present was seen.
    pub size: Option<(u32, u32)>,
    /// The game's window (an `HWND`), once a present was seen.
    pub window: usize,
    /// The first thing that went wrong.
    pub error: Option<String>,
}

pub fn status() -> Status {
    let (w, h) = (
        WIDTH.load(Ordering::Relaxed),
        HEIGHT.load(Ordering::Relaxed),
    );
    Status {
        hooked: installed(),
        drawn: DRAWN.load(Ordering::Relaxed),
        size: (w > 0 && h > 0).then_some((w, h)),
        window: WINDOW.load(Ordering::Relaxed),
        error: ERROR.lock().unwrap_or_else(|e| e.into_inner()).clone(),
    }
}

/// Hooks the presents. Safe to call again.
pub fn install() -> Result<(), String> {
    #[cfg(windows)]
    {
        hook::install().inspect_err(|e| fail(e.clone()))
    }
    #[cfg(not(windows))]
    {
        Err("sixm-egui draws on Windows only".into())
    }
}

pub fn installed() -> bool {
    #[cfg(windows)]
    {
        hook::installed()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Puts back what [`install`] hooked and frees what the painter made. Call
/// before the mod is unloaded.
pub fn uninstall() {
    SHOWN.store(false, Ordering::Release);
    #[cfg(windows)]
    hook::uninstall();
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Hands over the interface to draw from the next present on.
pub fn submit(frame: Frame) {
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    let mut textures = pending.take().map(|p| p.textures).unwrap_or_default();
    if !frame.textures.is_empty() {
        textures.push(frame.textures);
    }
    let shown = !frame.primitives.is_empty();
    *pending = Some(Pending {
        primitives: std::sync::Arc::new(frame.primitives),
        pixels_per_point: frame.pixels_per_point,
        textures,
    });
    SHOWN.store(shown, Ordering::Release);
}

/// Draws nothing from the next present on. Texture changes handed over are kept.
pub fn hide() {
    if !SHOWN.swap(false, Ordering::AcqRel) {
        return;
    }
    if let Some(p) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        p.primitives = std::sync::Arc::new(Vec::new());
    }
}
