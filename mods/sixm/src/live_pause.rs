//! The world behind the pause menu. Opening the pause menu or the map stops
//! the game for that player: the title's clock keeps two "paused" flags
//! (title+0xABBE2E0, +0xABBE2E1) that some 470 places check before they do
//! their work. Asked for through title+0x2226A50 (`mov byte [744627Ah],1;
//! mov byte [744627Bh],0; ret`: pause requested, unpause not), which the
//! clock's update (title+0x22265C3) applies; title+0x2226A70 sets the
//! system's own flag (+0x7446279).
//!
//! First step: see which code asks for the pause. Both are hooked to note
//! the return addresses of their last 16 callers, then do what they did;
//! `pause trace` lists them. Online, the pause menu's request is to be
//! skipped, so the world keeps running behind it as it does in other online
//! games.

use larp_mod_api::{Args, Mod, natives as n};
use std::sync::atomic::{AtomicUsize, Ordering};

const IMAGE: &[u8] = b"larp-image-b99f876b74d4a77f.dll\0";
/// The pause request, as above.
const PAUSE_AT: usize = 0x222_6A50;
const PAUSE_EXPECT: [u8; 15] = [
    0xC6, 0x05, 0x23, 0xF8, 0x21, 0x05, 0x01, 0xC6, 0x05, 0x1D, 0xF8, 0x21, 0x05, 0x00, 0xC3,
];
/// The system's pause (`mov byte [7446279h],1; ret`, then padding).
const SYSTEM_AT: usize = 0x222_6A70;
const SYSTEM_EXPECT: [u8; 16] = [
    0xC6, 0x05, 0x02, 0xF8, 0x21, 0x05, 0x01, 0xC3, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC,
];
/// Pause requested; unpause requested is the byte after it.
const REQUESTED: usize = 0x744_627A;
/// The system's pause flag.
const SYSTEM: usize = 0x744_6279;
/// The clock's paused flags: the game's, then the system's.
const PAUSED: usize = 0xABB_E2E0;

/// Callers kept for each hook.
const KEPT: usize = 16;
/// Where each hook's notes start in the page: a count, then the callers.
const RINGS: [usize; 2] = [0, 0x100];

/// The page the hooks write their notes to (0 before they are in).
static NOTES: AtomicUsize = AtomicUsize::new(0);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleA(name: *const u8) -> usize;
    fn VirtualAlloc(at: *const core::ffi::c_void, len: usize, kind: u32, protect: u32) -> *mut u8;
}

fn base() -> Option<usize> {
    // SAFETY: a lookup of a loaded module by a NUL-terminated name.
    Some(unsafe { GetModuleHandleA(IMAGE.as_ptr()) }).filter(|&b| b != 0)
}

/// A hook's code: note the caller (the return address on the stack) in the
/// ring at `ring`, then set the byte at `flag` and, with `clear_next`,
/// clear the one after it, as the original did. Every register and the
/// flags are kept.
fn stub(ring: usize, flag: usize, clear_next: bool) -> Vec<u8> {
    let mut s = vec![0x9C, 0x50, 0x51, 0x52]; // pushfq; push rax; push rcx; push rdx
    s.extend_from_slice(&[0x48, 0xB9]); // mov rcx, ring
    s.extend_from_slice(&(ring as u64).to_le_bytes());
    s.extend_from_slice(&[
        0xB8,
        0x01,
        0x00,
        0x00,
        0x00, // mov eax, 1
        0xF0,
        0x0F,
        0xC1,
        0x01, // lock xadd [rcx], eax
        0x83,
        0xE0,
        (KEPT - 1) as u8, // and eax, KEPT - 1
        0x48,
        0x8B,
        0x54,
        0x24,
        0x20, // mov rdx, [rsp+20h]: the caller
        0x48,
        0x89,
        0x54,
        0xC1,
        0x08, // mov [rcx+rax*8+8], rdx
        0x48,
        0xB9, // mov rcx, flag
    ]);
    s.extend_from_slice(&(flag as u64).to_le_bytes());
    s.extend_from_slice(&[0xC6, 0x01, 0x01]); // mov byte [rcx], 1
    if clear_next {
        s.extend_from_slice(&[0xC6, 0x41, 0x01, 0x00]); // mov byte [rcx+1], 0
    }
    s.extend_from_slice(&[0x5A, 0x59, 0x58, 0x9D, 0xC3]); // pop rdx; pop rcx; pop rax; popfq; ret
    s
}

/// Puts the hooks in, once, on this build of the title only.
pub fn start(m: &Mod) {
    let Some(base) = base() else {
        return m.log("pause: another build of the title; no trace");
    };
    // SAFETY: a new page of our own for the hooks' notes.
    let page = unsafe { VirtualAlloc(std::ptr::null(), 4096, 0x3000, 0x04) } as usize;
    if page == 0 {
        return m.log("pause: no memory for the trace");
    }
    let pause = crate::crashfix::install(
        base + PAUSE_AT,
        &PAUSE_EXPECT,
        PAUSE_EXPECT.len(),
        &stub(page + RINGS[0], base + REQUESTED, true),
    );
    let system = crate::crashfix::install(
        base + SYSTEM_AT,
        &SYSTEM_EXPECT,
        SYSTEM_EXPECT.len(),
        &stub(page + RINGS[1], base + SYSTEM, false),
    );
    NOTES.store(page, Ordering::Release);
    m.log(&format!(
        "pause: trace of the pause request: {pause}; of the system's: {system}"
    ));
}

/// The callers one hook noted, latest first, as title offsets where they
/// are in the title; and how many calls there were in all.
fn callers(ring: usize, base: usize) -> (u32, Vec<String>) {
    // SAFETY: the page is ours and stays; the hooks only add to it.
    let count = unsafe { std::ptr::read_volatile(ring as *const u32) };
    let seen = (count as usize).min(KEPT);
    let named = (0..seen)
        .map(|back| {
            let slot = (count as usize + KEPT - 1 - back) % KEPT;
            // SAFETY: as above, inside the page.
            let at = unsafe { std::ptr::read_volatile((ring + 8 + slot * 8) as *const usize) };
            match at.checked_sub(base) {
                Some(off) if off < 0x1000_0000 => format!("title+{off:#x}"),
                _ => format!("{at:#x}"),
            }
        })
        .collect();
    (count, named)
}

fn flag(at: usize) -> u8 {
    // SAFETY: a byte of the title's data, mapped for the process's life.
    unsafe { std::ptr::read_volatile(at as *const u8) }
}

/// `pause`: the flags now; `pause trace`: who asked.
pub fn command(m: &Mod, what: Option<&str>) -> Result<String, String> {
    let base = base().ok_or("pause: another build of the title")?;
    match what {
        None | Some("status") => {
            let timer = m.call(n::GET_GAME_TIMER, &Args::new()).map(|r| r.int());
            Ok(format!(
                "pause: {}; requested {} unpause {} system {}; clock paused {} system {}; game timer {timer:?}",
                crate::map_visibility::report(),
                flag(base + REQUESTED),
                flag(base + REQUESTED + 1),
                flag(base + SYSTEM),
                flag(base + PAUSED),
                flag(base + PAUSED + 1),
            ))
        }
        Some("trace") => {
            let page = NOTES.load(Ordering::Acquire);
            if page == 0 {
                return Err("pause: no trace (not in, or from before a reload)".into());
            }
            let (pauses, by) = callers(page + RINGS[0], base);
            let (systems, sys_by) = callers(page + RINGS[1], base);
            let line = format!(
                "pause: {pauses} pause requests, latest first: [{}]; {systems} system pauses: [{}]",
                by.join(", "),
                sys_by.join(", ")
            );
            m.log(&line);
            Ok(line)
        }
        Some(_) => Err("pause [status|trace]".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a hook's code over a ring and a flag of ours, as the title's
    /// callers would, and reads back what it noted and set.
    #[test]
    fn the_hook_notes_its_callers_and_does_what_the_original_did() {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn VirtualFree(at: *mut u8, len: usize, kind: u32) -> i32;
        }
        let mut ring = vec![0u64; 1 + KEPT];
        let mut flags = [0u8, 1u8, 7u8];
        let code = stub(
            ring.as_mut_ptr() as usize,
            flags.as_mut_ptr() as usize,
            true,
        );
        // SAFETY: executable memory of our own for the hook's code.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), 4096, 0x3000, 0x40);
            assert!(!at.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), at, code.len());
            let hook: extern "system" fn() = std::mem::transmute(at);
            for _ in 0..KEPT + 3 {
                hook();
            }
            assert_eq!(VirtualFree(at, 0, 0x8000), 1);
        }
        assert_eq!(
            flags,
            [1, 0, 7],
            "pause requested, unpause not, nothing else"
        );
        let (count, by) = callers(ring.as_ptr() as usize, 0);
        assert_eq!(count as usize, KEPT + 3);
        assert_eq!(by.len(), KEPT);
        // Every call came from the same place: the loop above.
        assert!(ring[1] != 0 && ring[1..].iter().all(|&at| at == ring[1]));
    }

    #[test]
    fn the_system_hook_sets_only_its_flag() {
        let s = stub(0x1000, 0x2000, false);
        assert!(!s.windows(4).any(|w| w == [0xC6, 0x41, 0x01, 0x00]));
        assert_eq!(s.last(), Some(&0xC3));
    }
}
