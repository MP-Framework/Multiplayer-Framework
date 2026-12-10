//! Typed text for mods (a chat box, a name field): the characters the
//! keys make, with the host's keyboard layout, shift, caps lock, AltGr and
//! key repeat, as Windows would type them in a text box.
//!
//! The title reads the keyboard as key states (GameInput), which knows no
//! characters. Both window procedures that can have the keyboard (the
//! title's, which `larp-hle` hooks, and ours) pass each message to
//! [`window_message`] first; while something wants text ([`set_wanted`])
//! a key going down (or repeating) is turned into its characters with
//! `ToUnicodeEx` and queued. Enter queues `'\r'`, Backspace `'\u{8}'`,
//! Escape `'\u{1b}'`, Tab `'\t'`. Nothing is queued while nobody wants
//! text, so typing in the game is never kept.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardState, ToUnicodeEx};

/// The most characters kept until they are taken.
const MOST: usize = 512;

static WANTED: AtomicU32 = AtomicU32::new(0);
static QUEUE: Mutex<Vec<char>> = Mutex::new(Vec::new());

const WM_KEYDOWN: u32 = 0x0100;
const WM_SYSKEYDOWN: u32 = 0x0104;

/// Adds (true) or drops (false) a want of text. The queue is emptied when
/// the last want goes.
pub fn set_wanted(on: bool) {
    if on {
        WANTED.fetch_add(1, Ordering::AcqRel);
    } else if WANTED.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1)) == Ok(1) {
        QUEUE.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

pub fn wanted() -> bool {
    WANTED.load(Ordering::Acquire) > 0
}

/// Queues `text` as if typed (the control file's `type`), wanted or not.
pub fn inject(text: impl IntoIterator<Item = char>) {
    let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    for c in text {
        if q.len() < MOST {
            q.push(c);
        }
    }
}

/// The characters typed since the last take.
pub fn take() -> Vec<char> {
    std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// For a window procedure, before anything else: queues what a key going
/// down types while text is wanted. Never consumes the message.
pub fn window_message(message: u32, wparam: usize, lparam: isize) {
    if !(message == WM_KEYDOWN || message == WM_SYSKEYDOWN) || !wanted() {
        return;
    }
    let vk = wparam as u32;
    let scan = ((lparam >> 16) & 0xFF) as u32;
    let mut state = [0u8; 256];
    let mut out = [0u16; 8];
    // SAFETY: on the window's thread, during its message: the key state is
    // this message's. Flag 4 (Windows 10 1607 on) leaves the keyboard's
    // state, dead keys included, as it was, so the title's own reading of
    // keys is not disturbed.
    let n = unsafe {
        if GetKeyboardState(state.as_mut_ptr()) == 0 {
            return;
        }
        ToUnicodeEx(vk, scan, state.as_ptr(), out.as_mut_ptr(), out.len() as i32, 4, GetKeyboardLayout(0))
    };
    if n <= 0 {
        return;
    }
    // Ctrl with a letter makes a control character: not text.
    let typed: Vec<char> = char::decode_utf16(out[..n as usize].iter().copied())
        .filter_map(Result::ok)
        .filter(|c| !c.is_control() || matches!(c, '\r' | '\u{8}' | '\u{1b}' | '\t'))
        .collect();
    inject(typed);
}
