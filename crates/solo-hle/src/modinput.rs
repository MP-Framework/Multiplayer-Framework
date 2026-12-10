//! The input's share for mods (`larp`'s `mods.rs`, `larp_mod_api`) and for
//! the control file's `press`.
//!
//! Each poll of the host's input (`modules::gameinput`) passes through here
//! twice: first [`inject`] adds the keys the control file holds down, as if
//! typed on the host's keyboard; then, after the layer's own menu took its
//! share, [`observe`] records what mods may read (the keys held, those that
//! went down since the mods last looked, and the first host pad) and, while
//! a mod captures the input ([`set_capture`]), gives the title pads at rest
//! and no keys.
//!
//! Nothing here touches the title; it is read on the game thread by the
//! mods' ticks ([`take`]) and written by the input's poll.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// A host pad as mods see it: XInput-style button bits (`gameinput`'s:
/// menu 0x1, view 0x2, A 0x4, B 0x8, X 0x10, Y 0x20, d-pad up/down/left/
/// right 0x40/0x80/0x100/0x200, shoulders 0x400/0x800, sticks 0x1000/
/// 0x2000), triggers 0 to 1 and sticks -1 to 1 (up positive).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pad {
    pub connected: bool,
    pub buttons: u32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
}

/// What mods read at their tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    /// Virtual keys held at the last poll, a bit each.
    pub down: [u64; 4],
    /// Virtual keys that went down since the mods last took this.
    pub pressed: [u64; 4],
    /// Pad buttons that went down since the mods last took this.
    pub pad_pressed: u32,
    pub pad: Pad,
}

struct Shared {
    seen: Seen,
    /// The pad's buttons at the last poll, to find those going down.
    pad_held: u32,
    /// Keys the control file holds down, and until when.
    injected: Vec<(u8, Instant)>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { seen: SEEN_NONE, pad_held: 0, injected: Vec::new() });
const SEEN_NONE: Seen = Seen {
    down: [0; 4],
    pressed: [0; 4],
    pad_pressed: 0,
    pad: Pad {
        connected: false,
        buttons: 0,
        left_trigger: 0.0,
        right_trigger: 0.0,
        left_x: 0.0,
        left_y: 0.0,
        right_x: 0.0,
        right_y: 0.0,
    },
};

/// How many holders keep the title from the input (mods' menus).
static CAPTURE: AtomicU32 = AtomicU32::new(0);

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Holds `virtual_key` down for `held` from the next poll on, as if typed
/// on the host's keyboard (the title, the layer's menu and mods all see it).
pub fn press(virtual_key: u8, held: Duration) {
    let until = Instant::now() + held;
    let mut s = shared();
    s.injected.retain(|(vk, _)| *vk != virtual_key);
    s.injected.push((virtual_key, until));
}

/// What the control file's `pad` holds on the first pad: buttons (the
/// [`Pad`] bits) and sticks/triggers (`None`: the host pad's own), until when.
#[derive(Clone, Copy, Debug, Default)]
pub struct PadHold {
    pub buttons: u32,
    pub left_x: Option<f32>,
    pub left_y: Option<f32>,
    pub right_x: Option<f32>,
    pub right_y: Option<f32>,
    pub left_trigger: Option<f32>,
    pub right_trigger: Option<f32>,
}

static PAD_HOLDS: Mutex<Vec<(PadHold, Instant)>> = Mutex::new(Vec::new());

/// Holds `hold` on the title's first pad for `held` from the next poll on,
/// as if done on a real pad (a pad is made up if none is connected).
pub fn pad(hold: PadHold, held: Duration) {
    PAD_HOLDS.lock().unwrap_or_else(|e| e.into_inner()).push((hold, Instant::now() + held));
}

/// The pad holds in force now, merged (buttons or'd, the latest axis wins);
/// `None` when there are none.
pub(crate) fn pad_injected() -> Option<PadHold> {
    let now = Instant::now();
    let mut holds = PAD_HOLDS.lock().unwrap_or_else(|e| e.into_inner());
    holds.retain(|(_, until)| *until > now);
    if holds.is_empty() {
        return None;
    }
    let mut all = PadHold::default();
    for (h, _) in holds.iter() {
        all.buttons |= h.buttons;
        all.left_x = h.left_x.or(all.left_x);
        all.left_y = h.left_y.or(all.left_y);
        all.right_x = h.right_x.or(all.right_x);
        all.right_y = h.right_y.or(all.right_y);
        all.left_trigger = h.left_trigger.or(all.left_trigger);
        all.right_trigger = h.right_trigger.or(all.right_trigger);
    }
    Some(all)
}

/// A pad button by name: `a b x y menu view up down left right lb rb ls rs`
/// (also `start` for menu, `back` for view).
pub fn pad_button(name: &str) -> Option<u32> {
    Some(match name.to_ascii_lowercase().as_str() {
        "menu" | "start" => 0x1,
        "view" | "back" | "select" => 0x2,
        "a" => 0x4,
        "b" => 0x8,
        "x" => 0x10,
        "y" => 0x20,
        "up" | "dup" => 0x40,
        "down" | "ddown" => 0x80,
        "left" | "dleft" => 0x100,
        "right" | "dright" => 0x200,
        "lb" => 0x400,
        "rb" => 0x800,
        "ls" | "l3" => 0x1000,
        "rs" | "r3" => 0x2000,
        _ => return None,
    })
}

/// The virtual keys the control file holds down now, dropping those whose
/// time is up.
pub(crate) fn injected() -> Vec<u8> {
    let now = Instant::now();
    let mut s = shared();
    s.injected.retain(|(_, until)| *until > now);
    s.injected.iter().map(|(vk, _)| *vk).collect()
}

/// Records a poll's keys (`virtual_keys`) and first host pad for mods.
/// Returns true if the title is to get no input from this poll.
pub(crate) fn observe(virtual_keys: impl Iterator<Item = u8>, pad: Option<Pad>) -> bool {
    let mut down = [0u64; 4];
    for vk in virtual_keys {
        down[usize::from(vk) / 64] |= 1 << (vk % 64);
    }
    let mut s = shared();
    for i in 0..4 {
        s.seen.pressed[i] |= down[i] & !s.seen.down[i];
    }
    s.seen.down = down;
    let pad = pad.unwrap_or_default();
    s.seen.pad_pressed |= pad.buttons & !s.pad_held;
    s.pad_held = pad.buttons;
    s.seen.pad = pad;
    CAPTURE.load(Ordering::Acquire) > 0
}

/// What mods may read now; the presses since the last take are cleared.
pub fn take() -> Seen {
    let mut s = shared();
    let seen = s.seen;
    s.seen.pressed = [0; 4];
    s.seen.pad_pressed = 0;
    seen
}

/// Adds (true) or drops (false) a hold on the input: while any is held the
/// title gets pads at rest and no keys.
pub fn set_capture(on: bool) {
    if on {
        CAPTURE.fetch_add(1, Ordering::AcqRel);
    } else {
        let _ = CAPTURE.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1));
    }
}

/// Whether a hold on the input is in place.
pub fn captured() -> bool {
    CAPTURE.load(Ordering::Acquire) > 0
}

/// A virtual key by its name as people write it (`F5`, `Enter`, `Up`,
/// `A`, `0x74`), for the control file.
pub fn virtual_key(name: &str) -> Option<u8> {
    let n = name.trim();
    if let Some(hex) = n.strip_prefix("0x").or_else(|| n.strip_prefix("0X")) {
        return u8::from_str_radix(hex, 16).ok();
    }
    let upper = n.to_ascii_uppercase();
    if let Some(f) = upper.strip_prefix('F').and_then(|d| d.parse::<u8>().ok()).filter(|f| (1..=24).contains(f)) {
        return Some(0x6F + f);
    }
    if upper.len() == 1 {
        let c = upper.as_bytes()[0];
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            return Some(c);
        }
    }
    Some(match upper.as_str() {
        "ENTER" | "RETURN" => 0x0D,
        "ESC" | "ESCAPE" => 0x1B,
        "TAB" => 0x09,
        "BACKSPACE" | "BACK" => 0x08,
        "SPACE" => 0x20,
        "UP" => 0x26,
        "DOWN" => 0x28,
        "LEFT" => 0x25,
        "RIGHT" => 0x27,
        "PAGEUP" | "PGUP" => 0x21,
        "PAGEDOWN" | "PGDN" => 0x22,
        "HOME" => 0x24,
        "END" => 0x23,
        "INSERT" | "INS" => 0x2D,
        "DELETE" | "DEL" => 0x2E,
        "LSHIFT" | "SHIFT" => 0xA0,
        "RSHIFT" => 0xA1,
        "LCTRL" | "CTRL" => 0xA2,
        "RCTRL" => 0xA3,
        "LALT" | "ALT" => 0xA4,
        "RALT" => 0xA5,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(virtual_key("F5"), Some(0x74));
        assert_eq!(virtual_key("f10"), Some(0x79));
        assert_eq!(virtual_key("enter"), Some(0x0D));
        assert_eq!(virtual_key("x"), Some(b'X'));
        assert_eq!(virtual_key("0x74"), Some(0x74));
        assert_eq!(virtual_key("nope"), None);
    }

    #[test]
    fn presses_accumulate_until_taken() {
        observe([0x74u8].into_iter(), None);
        observe(std::iter::empty(), None);
        let seen = take();
        assert_ne!(seen.pressed[1] & (1 << (0x74 % 64)), 0);
        assert_eq!(seen.down, [0; 4]);
        assert_eq!(take().pressed, [0; 4]);
    }
}
