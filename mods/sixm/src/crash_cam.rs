//! Online, a car crash no longer cuts to the game's crash camera, so a race
//! goes on from behind the car; offline the crash camera shows as before.
//!
//! The camera director (the pointer at title+0x98C1478) asks each of its
//! camera contexts every frame whether it wants to show (title+0x50696F0,
//! the list at +280h, its count at +27Ch). A context that wants to show sets
//! bit 1 of its flags (+34h) and becomes the camera that shows; bit 8 says
//! it shows without the cinematic button. Traced 2026-12-14 by crashing a
//! car: the crash camera is the context whose settings (what the context
//! points at first) begin with the hash 8EDAEADB, and it was the only one
//! to set bit 8 while driving. Bit 4 of the director's +3F6h is the
//! player's own cinematic view, which the button toggles.
//!
//! The director's test of a context's flags (title+0x50697FF) is hooked:
//! while online, the crash context's bits 1 and 8 are cleared there unless
//! the player turned the cinematic view on, so the director passes it by.
//! Every other context, and the crash context offline, are left alone.
//!
//! sixm can be replaced while the game runs (`update now`, a reload). The
//! hook stays and keeps reading the page the copy before made, so a new copy
//! finds that page in the hook and goes on with it; a copy unloading clears
//! its answer, so the crash camera shows again if none comes back.

use larp_mod_api::Mod;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const IMAGE: &[u8] = b"larp-image-b99f876b74d4a77f.dll\0";
/// The director's test of a context's flags: `mov al,[rdi+34h]; test al,1;
/// jne`, then `test al,8; je`, then `cmp [rsi+290h],rdi` (`rdi` the context,
/// `rsi` the director). Nothing jumps into these 18 bytes.
const TEST_AT: usize = 0x506_97FF;
const TEST_EXPECT: [u8; 18] = [
    0x8A, 0x47, 0x34, 0xA8, 0x01, 0x75, 0x2B, 0xA8, 0x08, 0x74, 0x0D, 0x48, 0x39, 0xBE, 0x90, 0x02,
    0x00, 0x00,
];
/// Where those instructions go on: the context shows; it showed the frame
/// before (the `je` after the `cmp`); the next context.
const SHOWS: usize = 0x506_9831;
const SHOWED_BEFORE: usize = 0x506_98B9;
const NEXT: usize = 0x506_9817;
/// The crash camera's hash, the first word of its context's settings.
const CRASH: u32 = 0x8EDA_EADB;

/// In the hook's page: frames the crash camera was kept off, then the byte
/// that says to keep it off.
const KEPT_OFF: usize = 0;
const KEEP: usize = 0x800;

/// The page the hook counts in and reads `KEEP` from (0 before it is in).
static PAGE: AtomicUsize = AtomicUsize::new(0);
/// Frames kept off as of the last tick, to log each crash once.
static SEEN: AtomicUsize = AtomicUsize::new(0);
/// When a frame was last kept off.
static LAST: Mutex<Option<Instant>> = Mutex::new(None);
/// The crash camera asks every other frame or so while a crash lasts; a
/// frame kept off after this long without one starts another crash.
const APART: Duration = Duration::from_secs(1);

/// Whether a frame kept off now starts a crash, `since` the last one.
fn starts_a_crash(since: Option<Duration>) -> bool {
    since.is_none_or(|gap| gap >= APART)
}

#[cfg_attr(windows, link(name = "kernel32"))]
unsafe extern "win64" {
    fn GetModuleHandleA(name: *const u8) -> usize;
    fn VirtualAlloc(at: *const core::ffi::c_void, len: usize, kind: u32, protect: u32) -> *mut u8;
    #[cfg(test)]
    fn VirtualFree(at: *mut u8, len: usize, kind: u32) -> i32;
}

fn base() -> Option<usize> {
    // SAFETY: a lookup of a loaded module by a NUL-terminated name.
    Some(unsafe { GetModuleHandleA(IMAGE.as_ptr()) }).filter(|&b| b != 0)
}

/// Whether the crash camera is kept off: online, in free roam, and not while
/// the game is switching mode or loading the save again.
pub fn keeps_off(joined: bool, story: bool, switching: bool) -> bool {
    joined && !story && !switching
}

/// Where the hook goes back into the title.
#[derive(Clone, Copy)]
struct Back {
    shows: usize,
    showed_before: usize,
    next: usize,
}

fn backs(base: usize) -> Back {
    Back {
        shows: base + SHOWS,
        showed_before: base + SHOWED_BEFORE,
        next: base + NEXT,
    }
}

/// The hook's code, run with `rdi` the context and `rsi` the director. If
/// the byte at `page + KEEP` is set, the context is the crash camera, wants
/// to show without the cinematic button and the player's cinematic view is
/// off, it clears the context's bits 1 and 8 and counts the frame. Then it
/// runs the instructions it replaced. `rax` is the title's to overwrite
/// here (it is loaded again before it is read); `rcx` is kept.
fn stub(page: usize, back: Back) -> Vec<u8> {
    let mut s = Vec::new();
    s.push(0x51); // push rcx
    s.extend_from_slice(&[0x48, 0xB9]); // mov rcx, page
    s.extend_from_slice(&(page as u64).to_le_bytes());
    s.extend_from_slice(&[0x80, 0xB9]); // cmp byte [rcx+KEEP], 0
    s.extend_from_slice(&(KEEP as u32).to_le_bytes());
    s.push(0x00);
    let off = jump_from(&mut s, 0x74); // je as_it_was
    s.extend_from_slice(&[0x48, 0x8B, 0x07]); // mov rax, [rdi]: its settings
    s.extend_from_slice(&[0x48, 0x85, 0xC0]); // test rax, rax
    let none = jump_from(&mut s, 0x74); // je as_it_was
    s.extend_from_slice(&[0x81, 0x38]); // cmp dword [rax], CRASH
    s.extend_from_slice(&CRASH.to_le_bytes());
    let other = jump_from(&mut s, 0x75); // jne as_it_was
    s.extend_from_slice(&[0xF6, 0x47, 0x34, 0x08]); // test byte [rdi+34h], 8
    let asked = jump_from(&mut s, 0x74); // je as_it_was
    s.extend_from_slice(&[0xF6, 0x86, 0xF6, 0x03, 0x00, 0x00, 0x04]); // test byte [rsi+3F6h], 4
    let own_view = jump_from(&mut s, 0x75); // jne as_it_was
    s.extend_from_slice(&[0xF0, 0x80, 0x67, 0x34, 0xF6]); // lock and byte [rdi+34h], ~9
    s.extend_from_slice(&[0xF0, 0xFF, 0x01]); // lock inc dword [rcx+KEPT_OFF]
    for at in [off, none, other, asked, own_view] {
        land(&mut s, at); // as_it_was:
    }
    s.push(0x59); // pop rcx
    s.extend_from_slice(&[0x8A, 0x47, 0x34]); // mov al, [rdi+34h]
    s.extend_from_slice(&[0xA8, 0x01]); // test al, 1
    let quiet = jump_from(&mut s, 0x74); // je quiet
    s.extend_from_slice(&crate::crashfix::jump(back.shows));
    land(&mut s, quiet); // quiet:
    s.extend_from_slice(&[0xA8, 0x08]); // test al, 8
    let next = jump_from(&mut s, 0x74); // je next
    s.extend_from_slice(&[0x48, 0x39, 0xBE, 0x90, 0x02, 0x00, 0x00]); // cmp [rsi+290h], rdi
    let next_too = jump_from(&mut s, 0x75); // jne next
    s.extend_from_slice(&crate::crashfix::jump(back.showed_before));
    land(&mut s, next); // next:
    land(&mut s, next_too);
    s.extend_from_slice(&crate::crashfix::jump(back.next));
    s
}

/// A short jump (`op`) whose target is set by `land`; where its offset is.
fn jump_from(s: &mut Vec<u8>, op: u8) -> usize {
    s.extend_from_slice(&[op, 0]);
    s.len() - 1
}

/// The short jump at `at` lands here.
fn land(s: &mut [u8], at: usize) {
    let distance = s.len() - (at + 1);
    s[at] = u8::try_from(distance)
        .ok()
        .filter(|&d| d < 0x80)
        .expect("a short jump");
}

/// The page of the hook at `at`, if it is this one: a jump to code that is
/// the stub made for that page. After a reload it is the copy before's.
fn ours(at: usize, back: Back) -> Option<usize> {
    let mut code = [0u8; 14];
    if !crate::pool::copy(at, &mut code) || code[..6] != [0xFF, 0x25, 0, 0, 0, 0] {
        return None;
    }
    let to = u64::from_le_bytes(code[6..].try_into().ok()?) as usize;
    // `push rcx; mov rcx, page`.
    let mut head = [0u8; 11];
    if !crate::pool::copy(to, &mut head) || head[..3] != [0x51, 0x48, 0xB9] {
        return None;
    }
    let page = u64::from_le_bytes(head[3..].try_into().ok()?) as usize;
    let want = stub(page, back);
    let mut now = vec![0u8; want.len()];
    (crate::pool::copy(to, &mut now) && now == want && crate::pool::readable(page, 4096))
        .then_some(page)
}

/// Puts the hook in at `at`, or finds the one a copy before this left in:
/// the page it reads, and whether it was put in now; or why there is none.
fn hook(at: usize, back: Back) -> Result<(usize, bool), String> {
    if let Some(page) = ours(at, back) {
        return Ok((page, false));
    }
    let mut head = [0u8; 2];
    if crate::pool::copy(at, &mut head) && head == [0xFF, 0x25] {
        return Err("another hook is in there (from an older sixm?)".into());
    }
    // SAFETY: a new page of our own for the hook's count and byte.
    let page = unsafe { VirtualAlloc(std::ptr::null(), 4096, 0x3000, 0x04) } as usize;
    if page == 0 {
        return Err("no memory for the hook".into());
    }
    let code = stub(page, back);
    let put = crate::crashfix::install("crash camera", at, &TEST_EXPECT, TEST_EXPECT.len(), &code);
    // Only a hook that reads this page counts as in.
    match ours(at, back) {
        Some(read) if read == page => Ok((page, true)),
        // The page stays: not finding the hook again is no proof that the
        // title doesn't run it. Its byte is 0, so it changes nothing then.
        _ => Err(put),
    }
}

/// Puts the hook in, once, on this build of the title only.
pub fn start(m: &Mod) {
    let Some(base) = base() else {
        return m.log("crashcam: another build of the title; the crash camera shows online");
    };
    match hook(base + TEST_AT, backs(base)) {
        Ok((page, new)) => {
            SEEN.store(kept_off(page), Ordering::Relaxed);
            PAGE.store(page, Ordering::Release);
            m.log(if new {
                "crashcam: the crash camera is kept off online: the hook is in"
            } else {
                "crashcam: the crash camera is kept off online: the hook from before the reload is in, and used again"
            });
        }
        Err(why) => m.log(&format!("crashcam: the crash camera shows online: {why}")),
    }
}

/// On unload: the crash camera shows again, unless a new copy says otherwise.
pub fn stop() {
    let page = PAGE.swap(0, Ordering::AcqRel);
    if page != 0 {
        keep(page, false);
    }
}

/// Sets whether the hook keeps the crash camera off.
fn keep(page: usize, on: bool) {
    // SAFETY: a byte of the hook's page, which stays; the hook only reads it.
    unsafe { std::ptr::write_volatile((page + KEEP) as *mut u8, on as u8) };
}

fn keeping(page: usize) -> bool {
    // SAFETY: as above.
    unsafe { std::ptr::read_volatile((page + KEEP) as *const u8) != 0 }
}

/// The frames the hook kept the crash camera off.
fn kept_off(page: usize) -> usize {
    // SAFETY: the hook's page, which stays.
    unsafe { std::ptr::read_volatile((page + KEPT_OFF) as *const u32) as usize }
}

/// Each frame: says whether to keep the crash camera off, and logs each
/// crash it was kept off for, once, as it starts.
pub fn tick(m: &Mod) {
    let page = PAGE.load(Ordering::Acquire);
    if page == 0 {
        return;
    }
    keep(
        page,
        keeps_off(
            crate::net::joined(),
            crate::story::active(m),
            crate::modeswitch::busy(),
        ),
    );
    let now = kept_off(page);
    if SEEN.swap(now, Ordering::Relaxed) == now {
        return;
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if starts_a_crash(last.map(|at| at.elapsed())) {
        m.log("crashcam: a crash; the crash camera was kept off");
    }
    *last = Some(Instant::now());
}

/// `crashcam`: whether the hook is in, keeps the crash camera off now, and
/// for how many frames it has.
pub fn command(m: &Mod) -> Result<String, String> {
    let page = PAGE.load(Ordering::Acquire);
    let line = if page == 0 {
        "crashcam: the hook is not in; the crash camera shows".to_owned()
    } else {
        format!(
            "crashcam: hook in; keeping the crash camera off now {} (online only); frames kept off so far {}",
            keeping(page),
            kept_off(page)
        )
    };
    m.log(&line);
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_game_online_in_free_roam_keeps_the_crash_camera_off() {
        assert!(keeps_off(true, false, false));
        assert!(!keeps_off(false, false, false), "not joined");
        assert!(!keeps_off(true, true, false), "story mode");
        assert!(!keeps_off(true, false, true), "switching mode");
    }

    #[test]
    fn a_crash_is_logged_once_however_often_the_camera_asks() {
        assert!(starts_a_crash(None), "the first");
        assert!(
            !starts_a_crash(Some(Duration::from_millis(33))),
            "the same crash"
        );
        assert!(starts_a_crash(Some(Duration::from_secs(5))), "another");
    }

    /// A context as the director sees it: its settings, then the rest, with
    /// its flags at +34h.
    #[repr(C)]
    struct Context {
        settings: *const u32,
        rest: [u8; 0x40],
    }

    /// Runs the hook's code for a context with `hash` and `flags`, under
    /// `director` (which, if `showed_before`, names it as the camera that
    /// showed the frame before), as the title would. Where it went back
    /// (1 shows, 2 showed before, 3 the next context) and its flags after.
    fn run(
        page: &mut [u8],
        hash: u32,
        flags: u8,
        director: &mut [u8],
        showed_before: bool,
    ) -> (u64, u8) {
        let settings = [hash, 0, 0, 0];
        let mut context = Context {
            settings: settings.as_ptr(),
            rest: [0; 0x40],
        };
        context.rest[0x34 - 8] = flags;
        let at = &mut context as *mut Context as usize;
        let before = if showed_before { at } else { 0 };
        director[0x290..0x298].copy_from_slice(&(before as u64).to_le_bytes());
        // SAFETY: executable memory of our own for the stub, the places it
        // goes back to (each sets eax and returns) and a caller that sets
        // rdi and rsi around it, as the title has them.
        unsafe {
            let code = VirtualAlloc(std::ptr::null(), 4096, 0x3000, 0x40);
            assert!(!code.is_null());
            let base = code as usize;
            for (i, pad) in [0x800usize, 0x810, 0x820].into_iter().enumerate() {
                let back = [0xB8, i as u8 + 1, 0, 0, 0, 0xC3]; // mov eax, n; ret
                std::ptr::copy_nonoverlapping(back.as_ptr(), code.add(pad), back.len());
            }
            let back = Back {
                shows: base + 0x800,
                showed_before: base + 0x810,
                next: base + 0x820,
            };
            let hook = stub(page.as_mut_ptr() as usize, back);
            assert!(hook.len() < 0x700);
            std::ptr::copy_nonoverlapping(hook.as_ptr(), code.add(0x100), hook.len());
            // push rsi; push rdi; mov rdi, rcx; mov rsi, rdx; mov rax, hook;
            // call rax; pop rdi; pop rsi; ret
            let mut caller = vec![0x56, 0x57, 0x48, 0x89, 0xCF, 0x48, 0x89, 0xD6, 0x48, 0xB8];
            caller.extend_from_slice(&((base + 0x100) as u64).to_le_bytes());
            caller.extend_from_slice(&[0xFF, 0xD0, 0x5F, 0x5E, 0xC3]);
            std::ptr::copy_nonoverlapping(caller.as_ptr(), code, caller.len());
            let call =
                std::mem::transmute::<*mut u8, extern "win64" fn(usize, usize) -> u64>(code);
            let went = call(at, director.as_mut_ptr() as usize);
            VirtualFree(code, 0, 0x8000);
            (went, context.rest[0x34 - 8])
        }
    }

    #[test]
    fn the_hook_keeps_only_the_crash_camera_off_and_only_when_asked() {
        let other = 0x5B52_79AC;
        let mut page = vec![0u8; 4096];
        let mut director = vec![0u8; 0x400];
        // Offline: the crash camera shows.
        assert_eq!(run(&mut page, CRASH, 0x19, &mut director, false), (1, 0x19));
        page[KEEP] = 1;
        // Online: it is passed by, and the frame counted.
        assert_eq!(run(&mut page, CRASH, 0x19, &mut director, false), (3, 0x10));
        assert_eq!(page[KEPT_OFF], 1);
        // Another context, and the crash camera asked for by the cinematic
        // view: as before.
        assert_eq!(run(&mut page, other, 0x19, &mut director, false), (1, 0x19));
        assert_eq!(run(&mut page, CRASH, 0x05, &mut director, false), (1, 0x05));
        // The player's own cinematic view on: as before.
        director[0x3F6] = 0x04;
        assert_eq!(run(&mut page, CRASH, 0x19, &mut director, false), (1, 0x19));
        assert_eq!(page[KEPT_OFF], 1);
        director[0x3F6] = 0;
    }

    #[test]
    fn the_hook_does_what_the_instructions_it_replaced_did() {
        let mut page = vec![0u8; 4096];
        let mut director = vec![0u8; 0x400];
        for keep in [0, 1] {
            page[KEEP] = keep;
            let mut go =
                |flags, before| run(&mut page, 0x5B52_79AC, flags, &mut director, before).0;
            assert_eq!(go(0x01, false), 1, "it wants to show");
            assert_eq!(go(0x00, true), 3, "it does not");
            assert_eq!(go(0x08, false), 3, "on its own, not the camera before");
            assert_eq!(go(0x08, true), 2, "on its own, the camera before");
        }
    }

    #[test]
    fn the_hook_is_the_bytes_it_replaced_on_this_build() {
        assert_eq!(TEST_EXPECT.len(), 18, "room for the 14-byte jump");
        assert_eq!(&TEST_EXPECT[..3], &[0x8A, 0x47, 0x34], "mov al, [rdi+34h]");
        let s = stub(0x1234_5678, backs(0x1_4000_0000));
        assert_eq!(
            &s[..3],
            &[0x51, 0x48, 0xB9],
            "what ours() reads the page from"
        );
        assert_eq!(&s[3..11], &0x1234_5678u64.to_le_bytes());
    }
}
