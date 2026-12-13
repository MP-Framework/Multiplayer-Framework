//! The world behind the pause menu. Opening the pause menu or the map stops
//! the game for that player: the title's clock keeps two "paused" flags
//! (title+0xABBE2E0, +0xABBE2E1) that some 470 places check before they do
//! their work. Asked for through title+0x2226A50 (`mov byte [744627Ah],1;
//! mov byte [744627Bh],0; ret`: pause requested, unpause not), which the
//! clock's update (title+0x22265C3) applies; title+0x2226A70 sets the
//! system's own flag (+0x7446279).
//!
//! Neither is what the pause menu uses (traced 2026-12-13: no calls while
//! it was open, and the world still stopped). The clock is also paused while
//! anyone holds a pause token of kind 1 (counted at title+0x74462F0 each
//! update, then bit 1 of title+0x7446278, which the "paused" test reads with
//! the two flags). Tokens come from title+0x22269B0(kind), which returns the
//! token for its caller to give back later.
//!
//! First step: see which code asks for the pause. The three are hooked to
//! note the return addresses of their last 16 callers (with the token's
//! kind), then do what they did; `pause trace` lists them. Online, the pause
//! menu's token is to be refused, so the world keeps running behind it as it
//! does in other online games.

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
/// A pause token is taken (`push rsi; push rdi; push rbx; sub rsp,30h; mov
/// ebx,ecx; lea rcx,[7446280h]`); the function goes on at +16.
const TOKEN_AT: usize = 0x222_69B0;
const TOKEN_EXPECT: [u8; 16] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x89, 0xCB, 0x48, 0x8D, 0x0D, 0xC0, 0xF8, 0x21, 0x05,
];
/// The tokens' lock, the address that `lea` takes.
const TOKEN_LOCK: usize = 0x744_6280;
/// Tokens of kind 1 and of kind 2 held, as of the clock's last update.
const TOKENS: usize = 0x744_62F0;
/// The bits the tokens held set: 2 for kind 1 (the game's pause), 4 for 2.
const HELD: usize = 0x744_6278;
/// Pause requested; unpause requested is the byte after it.
const REQUESTED: usize = 0x744_627A;
/// The system's pause flag.
const SYSTEM: usize = 0x744_6279;
/// The clock's paused flags: the game's, then the system's.
const PAUSED: usize = 0xABB_E2E0;

/// Callers kept for each hook.
const KEPT: usize = 16;
/// Where each hook's notes start in the page: a count, then the callers.
const RINGS: [usize; 3] = [0, 0x100, 0x200];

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

/// The token hook's code: note the caller with the token's kind (`cl`) in
/// its top byte, then the function's own first instructions, and on into
/// it at `back`. At a function's entry only `rcx` (the kind) is the
/// caller's to keep, so `rax`, `rdx`, `r8` and `r9` are used freely.
fn token_stub(ring: usize, lock: usize, back: usize) -> Vec<u8> {
    let mut s = vec![0x48, 0xBA]; // mov rdx, ring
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
        0x02, // lock xadd [rdx], eax
        0x83,
        0xE0,
        (KEPT - 1) as u8, // and eax, KEPT - 1
        0x4C,
        0x8B,
        0x04,
        0x24, // mov r8, [rsp]: the caller
        0x4C,
        0x0F,
        0xB6,
        0xC9, // movzx r9, cl: the kind
        0x49,
        0xC1,
        0xE1,
        0x38, // shl r9, 56
        0x4D,
        0x09,
        0xC8, // or r8, r9
        0x4C,
        0x89,
        0x44,
        0xC2,
        0x08, // mov [rdx+rax*8+8], r8
        0x56,
        0x57,
        0x53, // push rsi; push rdi; push rbx
        0x48,
        0x83,
        0xEC,
        0x30, // sub rsp, 30h
        0x89,
        0xCB, // mov ebx, ecx
        0x48,
        0xB9, // mov rcx, lock
    ]);
    s.extend_from_slice(&(lock as u64).to_le_bytes());
    s.extend_from_slice(&crate::crashfix::jump(back));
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
    let token = crate::crashfix::install(
        base + TOKEN_AT,
        &TOKEN_EXPECT,
        TOKEN_EXPECT.len(),
        &token_stub(
            page + RINGS[2],
            base + TOKEN_LOCK,
            base + TOKEN_AT + TOKEN_EXPECT.len(),
        ),
    );
    NOTES.store(page, Ordering::Release);
    m.log(&format!(
        "pause: trace of the pause request: {pause}; of the system's: {system}; of pause tokens: {token}"
    ));
}

/// How many of each hook's calls were logged as they came.
static LOGGED: [AtomicUsize; 3] = [
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
];

/// Each frame: logs the calls the hooks noted since the last frame, with
/// whether the pause menu or the map was open then, to tell which of them
/// is the menu's.
pub fn tick(m: &Mod) {
    let (Some(base), page) = (base(), NOTES.load(Ordering::Acquire)) else {
        return;
    };
    if page == 0 {
        return;
    }
    for (hook, ring) in RINGS.iter().enumerate() {
        // SAFETY: the page is ours and stays.
        let count = unsafe { std::ptr::read_volatile((page + ring) as *const u32) } as usize;
        let logged = LOGGED[hook].swap(count, Ordering::Relaxed);
        if count == logged {
            continue;
        }
        let (_, by) = callers(page + ring, base);
        let new = (count - logged).min(by.len());
        let what = ["pause request", "system pause", "pause token"][hook];
        // Oldest first, as they came.
        let by: Vec<&str> = by[..new].iter().rev().map(String::as_str).collect();
        m.log(&format!(
            "pause: {what} by [{}]; menu or map open {}; screen faded in {}",
            by.join(", "),
            crate::map_visibility::open(),
            crate::world::screen_faded_in(m),
        ));
    }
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
            let noted = unsafe { std::ptr::read_volatile((ring + 8 + slot * 8) as *const usize) };
            // The token hook keeps the kind in the top byte.
            let (at, kind) = (noted & 0x00FF_FFFF_FFFF_FFFF, noted >> 56);
            let at = match at.checked_sub(base) {
                Some(off) if off < 0x1000_0000 => format!("title+{off:#x}"),
                _ => format!("{at:#x}"),
            };
            if kind == 0 {
                at
            } else {
                format!("{at} (kind {kind})")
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
            // SAFETY: two counts in the title's data, mapped for good.
            let held = unsafe { std::ptr::read_volatile((base + TOKENS) as *const [u32; 2]) };
            let line = format!(
                "pause: {}; requested {} unpause {} system {}; clock paused {} system {}; tokens held {} and {} (bits {}); game timer {timer:?}",
                crate::map_visibility::report(),
                flag(base + REQUESTED),
                flag(base + REQUESTED + 1),
                flag(base + SYSTEM),
                flag(base + PAUSED),
                flag(base + PAUSED + 1),
                held[0],
                held[1],
                flag(base + HELD),
            );
            m.log(&line);
            Ok(line)
        }
        Some("trace") => {
            let page = NOTES.load(Ordering::Acquire);
            if page == 0 {
                return Err("pause: no trace (not in, or from before a reload)".into());
            }
            let (pauses, by) = callers(page + RINGS[0], base);
            let (systems, sys_by) = callers(page + RINGS[1], base);
            let (tokens, token_by) = callers(page + RINGS[2], base);
            let line = format!(
                "pause: {pauses} pause requests, latest first: [{}]; {systems} system pauses: [{}]; {tokens} pause tokens: [{}]",
                by.join(", "),
                sys_by.join(", "),
                token_by.join(", ")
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

    /// Runs the token hook's code into a stand-in for the rest of the
    /// title's function, which gives back the lock plus the kind it was
    /// left with (in `rcx` and `ebx`) and undoes the first instructions.
    #[test]
    fn the_token_hook_notes_the_caller_and_kind_and_goes_on_as_before() {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn VirtualFree(at: *mut u8, len: usize, kind: u32) -> i32;
        }
        let rest = [
            0x48, 0x89, 0xC8, // mov rax, rcx
            0x48, 0x01, 0xD8, // add rax, rbx
            0x48, 0x83, 0xC4, 0x30, // add rsp, 30h
            0x5B, 0x5F, 0x5E, // pop rbx; pop rdi; pop rsi
            0xC3, // ret
        ];
        let mut ring = vec![0u64; 1 + KEPT];
        let lock = 0x7000_0000usize;
        // SAFETY: executable memory of our own for both pieces of code.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), 4096, 0x3000, 0x40);
            assert!(!at.is_null());
            let code = token_stub(ring.as_mut_ptr() as usize, lock, at as usize + 0x800);
            std::ptr::copy_nonoverlapping(code.as_ptr(), at, code.len());
            std::ptr::copy_nonoverlapping(rest.as_ptr(), at.add(0x800), rest.len());
            let take: extern "system" fn(u8) -> u64 = std::mem::transmute(at);
            assert_eq!(take(1), lock as u64 + 1);
            assert_eq!(take(2), lock as u64 + 2);
            assert_eq!(VirtualFree(at, 0, 0x8000), 1);
        }
        assert_eq!(ring[0], 2);
        assert_eq!((ring[1] >> 56, ring[2] >> 56), (1, 2), "each call's kind");
        let caller = |n: usize| ring[n] & 0x00FF_FFFF_FFFF_FFFF;
        assert!(
            caller(1) != 0 && caller(2) > caller(1),
            "the two calls, in order"
        );
        let (count, by) = callers(ring.as_ptr() as usize, 0);
        assert_eq!(count, 2);
        assert!(
            by[0].ends_with("(kind 2)") && by[1].ends_with("(kind 1)"),
            "{by:?}"
        );
    }

    #[test]
    fn the_system_hook_sets_only_its_flag() {
        let s = stub(0x1000, 0x2000, false);
        assert!(!s.windows(4).any(|w| w == [0xC6, 0x41, 0x01, 0x00]));
        assert_eq!(s.last(), Some(&0xC3));
    }
}
