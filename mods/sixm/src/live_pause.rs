//! The world keeps running behind the pause menu and the map while online,
//! as it does in other online games: traffic drives on, other players move,
//! and the cars and people this game looks after for everyone keep going.
//!
//! The title stops its clock while anyone holds a pause token of kind 1
//! (counted at title+0x74462F0 each update into bit 1 of title+0x7446278,
//! which its "paused" test reads in some 470 places). Tokens come from
//! title+0x22269B0(kind), which returns the token for its caller to keep and
//! give back later (title+0x1459A31D0, which does nothing with none).
//! Traced 2026-12-13: the pause menu takes one from title+0x2356A54 (kept at
//! +0B8h in its object), the map from title+0x5EA9ABB; both ask again while
//! they hold none. The token function's start is hooked: while online, those
//! two are refused (no token), so the clock never stops for them. Every call
//! is noted with its caller and kind, for `pause trace` and the log.
//!
//! sixm can be replaced while the game runs (`update now`, a reload). The
//! hook stays, and keeps reading the page the copy before made, so a new
//! copy finds that page in the hook and goes on with it; a copy unloading
//! clears its answer, so the menus pause as usual if none comes back.

use larp_mod_api::{Args, Mod, natives as n};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const IMAGE: &[u8] = b"larp-image-b99f876b74d4a77f.dll\0";
/// A pause token is taken (`push rsi; push rdi; push rbx; sub rsp,30h; mov
/// ebx,ecx; lea rcx,[7446280h]`); the function goes on at +16.
const TOKEN_AT: usize = 0x222_69B0;
const TOKEN_EXPECT: [u8; 16] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x89, 0xCB, 0x48, 0x8D, 0x0D, 0xC0, 0xF8, 0x21, 0x05,
];
/// The tokens' lock, the address that `lea` takes.
const TOKEN_LOCK: usize = 0x744_6280;
/// Where the pause menu's and the map's calls return to.
const REFUSED: [usize; 2] = [0x235_6A59, 0x5EA_9AC0];
/// Tokens of kind 1 and of kind 2 held, as of the clock's last update.
const TOKENS: usize = 0x744_62F0;
/// The bits the tokens held set: 2 for kind 1 (the game's pause), 4 for 2.
const HELD: usize = 0x744_6278;
/// The clock's paused flags: the game's, then the system's.
const PAUSED: usize = 0xABB_E2E0;

/// Calls kept in the notes.
const KEPT: usize = 16;
/// In the notes' page: the count of calls noted, the count of slots taken,
/// then the last calls.
const RING: usize = 0;
/// The byte that says to refuse the menus' tokens.
const KEEP: usize = 0x800;
/// A refused call's mark, in the top byte with the kind.
const REFUSED_MARK: u64 = 1 << 63;

/// The page the hook writes its notes to and reads `KEEP` from (0 before
/// it is in).
static NOTES: AtomicUsize = AtomicUsize::new(0);
/// Calls logged so far.
static LOGGED: AtomicUsize = AtomicUsize::new(0);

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

/// Whether the menus' tokens are refused: online, in free roam, and not
/// while the game is switching mode or loading the save again.
pub fn keeps_running(joined: bool, free: bool, switching: bool) -> bool {
    joined && free && !switching
}

/// The hook's code. Notes the caller with the token's kind (`cl`) in its
/// top byte. Then, if the byte at `keep` is set and the caller is one of
/// `refused`, marks the note and returns no token; otherwise runs the
/// function's own first instructions and goes on into it at `back`. At a
/// function's entry only `rcx` (the kind) is the caller's to keep, so
/// `rax`, `rdx` and `r8` to `r11` are used freely.
fn token_stub(ring: usize, keep: usize, refused: [usize; 2], lock: usize, back: usize) -> Vec<u8> {
    let imm = |s: &mut Vec<u8>, v: usize| s.extend_from_slice(&(v as u64).to_le_bytes());
    let mut s = Vec::new();
    s.extend_from_slice(&[0x48, 0xBA]); // mov rdx, ring
    imm(&mut s, ring);
    s.extend_from_slice(&[0xB8, 0x01, 0x00, 0x00, 0x00]); // mov eax, 1
    s.extend_from_slice(&[0xF0, 0x0F, 0xC1, 0x42, 0x04]); // lock xadd [rdx+4], eax: a slot
    s.extend_from_slice(&[0x83, 0xE0, (KEPT - 1) as u8]); // and eax, KEPT - 1
    s.extend_from_slice(&[0x4C, 0x8B, 0x04, 0x24]); // mov r8, [rsp]: the caller
    s.extend_from_slice(&[0x4C, 0x0F, 0xB6, 0xC9]); // movzx r9, cl: the kind
    s.extend_from_slice(&[0x49, 0xC1, 0xE1, 0x38]); // shl r9, 56
    s.extend_from_slice(&[0x4D, 0x09, 0xC8]); // or r8, r9
    s.extend_from_slice(&[0x49, 0xBA]); // mov r10, keep
    imm(&mut s, keep);
    s.extend_from_slice(&[0x41, 0x80, 0x3A, 0x00]); // cmp byte [r10], 0
    let to_go = jump_from(&mut s, 0x74); // je go
    s.extend_from_slice(&[0x4C, 0x8B, 0x0C, 0x24]); // mov r9, [rsp]
    s.extend_from_slice(&[0x49, 0xBB]); // mov r11, refused[0]
    imm(&mut s, refused[0]);
    s.extend_from_slice(&[0x4D, 0x39, 0xD9]); // cmp r9, r11
    let to_refuse = jump_from(&mut s, 0x74); // je refuse
    s.extend_from_slice(&[0x49, 0xBB]); // mov r11, refused[1]
    imm(&mut s, refused[1]);
    s.extend_from_slice(&[0x4D, 0x39, 0xD9]); // cmp r9, r11
    let to_go_too = jump_from(&mut s, 0x75); // jne go
    land(&mut s, to_refuse); // refuse:
    s.extend_from_slice(&[0x49, 0x0F, 0xBA, 0xE8, 0x3F]); // bts r8, 63: refused
    s.extend_from_slice(&[0x4C, 0x89, 0x44, 0xC2, 0x08]); // mov [rdx+rax*8+8], r8
    s.extend_from_slice(&[0xF0, 0xFF, 0x02]); // lock inc dword [rdx]: noted
    s.extend_from_slice(&[0x31, 0xC0]); // xor eax, eax: no token
    s.push(0xC3); // ret
    land(&mut s, to_go); // go:
    land(&mut s, to_go_too);
    s.extend_from_slice(&[0x4C, 0x89, 0x44, 0xC2, 0x08]); // mov [rdx+rax*8+8], r8
    s.extend_from_slice(&[0xF0, 0xFF, 0x02]); // lock inc dword [rdx]: noted
    s.extend_from_slice(&[0x56, 0x57, 0x53]); // push rsi; push rdi; push rbx
    s.extend_from_slice(&[0x48, 0x83, 0xEC, 0x30]); // sub rsp, 30h
    s.extend_from_slice(&[0x89, 0xCB]); // mov ebx, ecx
    s.extend_from_slice(&[0x48, 0xB9]); // mov rcx, lock
    imm(&mut s, lock);
    s.extend_from_slice(&crate::crashfix::jump(back));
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
fn ours(at: usize, refused: [usize; 2], lock: usize, back: usize) -> Option<usize> {
    // SAFETY: the start of a function in the title's code, mapped for good.
    let code = unsafe { std::ptr::read_volatile(at as *const [u8; 14]) };
    if code[..6] != [0xFF, 0x25, 0, 0, 0, 0] {
        return None;
    }
    let stub = u64::from_le_bytes(code[6..].try_into().ok()?) as usize;
    if !crate::pool::readable(stub, 10) {
        return None;
    }
    // SAFETY: readable, checked just now: `mov rdx, ring` with its ring.
    let ring = unsafe { std::ptr::read_unaligned((stub + 2) as *const u64) } as usize;
    let page = ring.checked_sub(RING)?;
    let want = token_stub(page + RING, page.checked_add(KEEP)?, refused, lock, back);
    if !crate::pool::readable(stub, want.len()) || !crate::pool::readable(page, 4096) {
        return None;
    }
    // SAFETY: all of it readable, checked just now.
    let now = unsafe { std::slice::from_raw_parts(stub as *const u8, want.len()) };
    (now == want.as_slice()).then_some(page)
}

/// Puts the hook in at `at`, or finds the one a copy before this left in:
/// the page it reads, and whether it was put in now; or why there is none.
fn hook(
    at: usize,
    expect: &[u8],
    refused: [usize; 2],
    lock: usize,
    back: usize,
) -> Result<(usize, bool), String> {
    if let Some(page) = ours(at, refused, lock, back) {
        return Ok((page, false));
    }
    // SAFETY: the start of a function in the title's code, as above.
    if unsafe { std::ptr::read_volatile(at as *const [u8; 2]) } == [0xFF, 0x25] {
        return Err("another hook is in there (from an older sixm?)".into());
    }
    // SAFETY: a new page of our own for the hook's notes.
    let page = unsafe { VirtualAlloc(std::ptr::null(), 4096, 0x3000, 0x04) } as usize;
    if page == 0 {
        return Err("no memory for the hook".into());
    }
    let code = token_stub(page + RING, page + KEEP, refused, lock, back);
    let put = crate::crashfix::install("pause", at, expect, expect.len(), &code);
    // Only a hook that reads this page counts as in.
    match ours(at, refused, lock, back) {
        Some(read) if read == page => Ok((page, true)),
        // A failed readback cannot prove the stub was never published.
        // Retain its page for the process even if installation failed.
        _ => Err(format!("cannot verify the pause hook ({put})")),
    }
}

/// Puts the hook in, once, on this build of the title only.
pub fn start(m: &Mod) {
    let Some(base) = base() else {
        return m.log("pause: another build of the title; the pause menu stops the game");
    };
    match hook(
        base + TOKEN_AT,
        &TOKEN_EXPECT,
        REFUSED.map(|at| base + at),
        base + TOKEN_LOCK,
        base + TOKEN_AT + TOKEN_EXPECT.len(),
    ) {
        Ok((page, new)) => {
            // Calls from before a reload were logged by the copy before.
            LOGGED.store(noted(page), Ordering::Relaxed);
            NOTES.store(page, Ordering::Release);
            m.log(if new {
                "pause: the world runs behind the pause menu online: the hook is in"
            } else {
                "pause: the world runs behind the pause menu online: the hook from before the reload is in, and used again"
            });
        }
        Err(why) => m.log(&format!("pause: state not controlled: {why}; restart the game")),
    }
}

/// On unload: the menus pause as usual, unless a new copy says otherwise.
pub fn stop() {
    let page = NOTES.swap(0, Ordering::AcqRel);
    if page != 0 {
        refuse(page, false);
    }
}

/// Sets whether the hook refuses the menus' tokens.
fn refuse(page: usize, on: bool) {
    // SAFETY: a byte of the hook's page, which stays; the hook only reads it.
    unsafe { std::ptr::write_volatile((page + KEEP) as *mut u8, on as u8) };
}

/// The calls the hook has noted.
fn noted(page: usize) -> usize {
    // SAFETY: the hook's page, which stays.
    unsafe { std::ptr::read_volatile((page + RING) as *const u32) as usize }
}

/// The calls the hook noted, latest first, as title offsets where they are
/// in the title, with the kind and whether they were refused; and how many
/// calls there were in all.
fn callers(ring: usize, base: usize) -> (u32, Vec<String>) {
    // SAFETY: the page is ours and stays; the hook only adds to it.
    let count = unsafe { std::ptr::read_volatile(ring as *const u32) };
    let seen = (count as usize).min(KEPT);
    let named = (0..seen)
        .filter_map(|back| {
            let slot = (count as usize + KEPT - 1 - back) % KEPT;
            // SAFETY: as above, inside the page.
            let noted = unsafe { std::ptr::read_volatile((ring + 8 + slot * 8) as *const u64) };
            // A slot taken by a call on another thread, not noted yet.
            if noted == 0 {
                return None;
            }
            let at = (noted & 0x00FF_FFFF_FFFF_FFFF) as usize;
            let kind = (noted >> 56) & 0x7F;
            let at = match at.checked_sub(base) {
                Some(off) if off < 0x1000_0000 => format!("title+{off:#x}"),
                _ => format!("{at:#x}"),
            };
            let refused = if noted & REFUSED_MARK != 0 {
                ", refused"
            } else {
                ""
            };
            Some(format!("{at} (kind {kind}{refused})"))
        })
        .collect();
    (count, named)
}

/// Each frame: says whether to refuse the menus' tokens, and logs the calls
/// noted since the last frame. A menu asks again every frame while refused,
/// so refusals are logged at most every ten seconds.
pub fn tick(m: &Mod) {
    static REFUSAL_LOGGED: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    let (Some(base), page) = (base(), NOTES.load(Ordering::Acquire)) else {
        return;
    };
    if page == 0 {
        return;
    }
    let keep = keeps_running(
        crate::net::joined(),
        crate::story::free(m),
        crate::modeswitch::busy(),
    );
    refuse(page, keep);
    let count = noted(page);
    let logged = LOGGED.swap(count, Ordering::Relaxed);
    if count == logged {
        return;
    }
    let (_, by) = callers(page + RING, base);
    let new = (count - logged).min(by.len());
    // Oldest first, as they came.
    let mut by: Vec<&str> = by[..new].iter().rev().map(String::as_str).collect();
    let mut last = REFUSAL_LOGGED.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|at| at.elapsed() < Duration::from_secs(10)) {
        by.retain(|c| !c.ends_with(", refused)"));
    } else if by.iter().any(|c| c.ends_with(", refused)")) {
        *last = Some(Instant::now());
    }
    if !by.is_empty() {
        m.log(&format!(
            "pause: tokens [{}]; menu or map open {}",
            by.join(", "),
            crate::map_visibility::open()
        ));
    }
}

/// Reuse the existing verified pause monitor only, never install anything here.
#[cfg(windows)]
pub(crate) fn clock_running() -> bool {
    if NOTES.load(Ordering::Acquire) == 0 { return false; }
    let Some(base) = base() else { return false; };
    // SAFETY: same two resident data fields as the status command below;
    // start verified the existing monitor before publishing NOTES.
    unsafe {
        std::ptr::read_volatile((base + HELD) as *const u8) & 2 == 0
            && std::ptr::read_volatile((base + PAUSED) as *const [u8; 2]) == [0, 0]
    }
}

/// `pause`: the flags and tokens now; `pause trace`: the last calls.
pub fn command(m: &Mod, what: Option<&str>) -> Result<String, String> {
    let base = base().ok_or("pause: another build of the title")?;
    let page = NOTES.load(Ordering::Acquire);
    let line = match what {
        None | Some("status") => {
            let timer = m.call(n::GET_GAME_TIMER, &Args::new()).map(|r| r.int());
            // SAFETY: bytes and counts in the title's data, mapped for good,
            // and a byte of our own page.
            let (held, bits, paused, keep) = unsafe {
                (
                    std::ptr::read_volatile((base + TOKENS) as *const [u32; 2]),
                    std::ptr::read_volatile((base + HELD) as *const u8),
                    std::ptr::read_volatile((base + PAUSED) as *const [u8; 2]),
                    page != 0 && std::ptr::read_volatile((page + KEEP) as *const u8) != 0,
                )
            };
            format!(
                "pause: {}; hook managed {}; refusal requested by this copy {keep}; tokens held {} and {} (bits {bits}); clock paused {} system {}; game timer {timer:?}",
                crate::map_visibility::report(),
                page != 0,
                held[0],
                held[1],
                paused[0],
                paused[1],
            )
        }
        Some("trace") => {
            if page == 0 {
                return Err("pause: no managed hook".into());
            }
            let (count, by) = callers(page + RING, base);
            format!(
                "pause: {count} pause tokens asked for, latest first: [{}]",
                by.join(", ")
            )
        }
        Some(_) => return Err("pause [status|trace]".into()),
    };
    m.log(&line);
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_game_online_in_free_roam_keeps_running() {
        assert!(keeps_running(true, true, false));
        assert!(!keeps_running(false, true, false), "not joined");
        assert!(!keeps_running(true, false, false), "story or unknown");
        assert!(!keeps_running(true, true, true), "switching mode");
    }

    /// Every call goes through here, so all come from one place.
    #[inline(never)]
    fn take(f: extern "win64" fn(u8) -> u64, kind: u8) -> u64 {
        // Not as the last thing: a jump would leave the test's own place as the caller.
        std::hint::black_box(f(kind))
    }

    /// A stand-in for the rest of the title's function: gives back the lock
    /// plus the kind it was left with (in `rcx` and `ebx`), and undoes the
    /// first instructions.
    const REST: [u8; 17] = [
        0x48, 0x89, 0xC8, // mov rax, rcx
        0x0F, 0xB6, 0xDB, // movzx ebx, bl: the kind is a byte, as the title reads it
        0x48, 0x01, 0xD8, // add rax, rbx
        0x48, 0x83, 0xC4, 0x30, // add rsp, 30h
        0x5B, 0x5F, 0x5E, // pop rbx; pop rdi; pop rsi
        0xC3, // ret
    ];

    /// Runs the hook's code into `REST`.
    #[test]
    fn the_hook_refuses_only_the_menus_while_online_and_notes_every_call() {
        let rest = REST;
        let mut ring = vec![0u64; 1 + KEPT];
        let mut keep = 0u8;
        let lock = 0x7000_0000usize;
        // SAFETY: executable memory of our own for both pieces of code.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), 4096, 0x3000, 0x40);
            assert!(!at.is_null());
            let back = at as usize + 0x800;
            std::ptr::copy_nonoverlapping(rest.as_ptr(), at.add(0x800), rest.len());
            let build = |refused: [usize; 2], ring: &mut Vec<u64>, keep: &mut u8| {
                let code = token_stub(
                    ring.as_mut_ptr() as usize,
                    keep as *mut u8 as usize,
                    refused,
                    lock,
                    back,
                );
                assert!(code.len() < 0x800);
                std::ptr::copy_nonoverlapping(code.as_ptr(), at, code.len());
                std::mem::transmute::<*mut u8, extern "win64" fn(u8) -> u64>(at)
            };
            // First, where `take` calls from.
            let hook = build([1, 2], &mut ring, &mut keep);
            assert_eq!(take(hook, 1), lock as u64 + 1);
            let from = (ring[1] & 0x00FF_FFFF_FFFF_FFFF) as usize;
            assert_eq!(ring[1] >> 56, 1, "the kind");
            ring.fill(0);
            let online = |keep: &mut u8, on: bool| std::ptr::write_volatile(keep, on as u8);
            // As the map (the second refused caller): refused only online.
            let hook = build([3, from], &mut ring, &mut keep);
            assert_eq!(take(hook, 1), lock as u64 + 1, "offline: a token");
            online(&mut keep, true);
            assert_eq!(take(hook, 1), 0, "online: none");
            assert_eq!(take(hook, 2), 0, "whatever the kind");
            online(&mut keep, false);
            assert_eq!(take(hook, 2), lock as u64 + 2, "offline again");
            // As the pause menu (the first).
            let hook = build([from, 3], &mut ring, &mut keep);
            online(&mut keep, true);
            assert_eq!(take(hook, 1), 0, "the pause menu online");
            // Not a menu: never refused.
            let hook = build([3, 4], &mut ring, &mut keep);
            assert_eq!(take(hook, 1), lock as u64 + 1, "another caller");
            assert_eq!(VirtualFree(at, 0, 0x8000), 1);
        }
        assert_eq!(ring[0], 6 | 6 << 32, "noted, and slots taken");
        let (count, by) = callers(ring.as_ptr() as usize, 0);
        assert_eq!(count, 6);
        let ends: Vec<&str> = by.iter().map(|c| &c[c.find('(').unwrap()..]).collect();
        assert_eq!(
            ends,
            [
                "(kind 1)",
                "(kind 1, refused)",
                "(kind 2)",
                "(kind 2, refused)",
                "(kind 1, refused)",
                "(kind 1)"
            ],
            "latest first"
        );
    }

    /// sixm is replaced while the game runs: the second start finds the hook
    /// the first put in and goes on with its page, whatever answer the copy
    /// before left there, so the new copy's answer is the one read. Unloading
    /// clears it.
    #[test]
    fn a_reload_goes_on_with_the_hook_in_and_its_own_answer() {
        let lock = 0x7000_0000usize;
        let mask = 0x00FF_FFFF_FFFF_FFFF;
        // SAFETY: executable memory of our own: a stand-in for the title's
        // function (its first instructions, then `REST`), hooked as it is.
        unsafe {
            let new_function = || {
                let at = VirtualAlloc(std::ptr::null(), 4096, 0x3000, 0x40);
                assert!(!at.is_null());
                std::ptr::copy_nonoverlapping(TOKEN_EXPECT.as_ptr(), at, TOKEN_EXPECT.len());
                std::ptr::copy_nonoverlapping(REST.as_ptr(), at.add(16), REST.len());
                at
            };
            // First, where `take` calls from, through a stub of its own.
            let probe = new_function();
            let mut ring = vec![0u64; 1 + KEPT];
            let keep = 0u8;
            let code = token_stub(
                ring.as_mut_ptr() as usize,
                &keep as *const u8 as usize,
                [1, 2],
                lock,
                probe as usize + 16,
            );
            std::ptr::copy_nonoverlapping(code.as_ptr(), probe.add(0x400), code.len());
            let f = std::mem::transmute::<*mut u8, extern "win64" fn(u8) -> u64>(probe.add(0x400));
            assert_eq!(take(f, 1), lock as u64 + 1);
            let from = (ring[1] & mask) as usize;
            assert_eq!(VirtualFree(probe, 0, 0x8000), 1);

            for old in [true, false] {
                let at = new_function();
                let (fun, back, refused) = (at as usize, at as usize + 16, [3, from]);
                let f = std::mem::transmute::<*mut u8, extern "win64" fn(u8) -> u64>(at);
                let (first, put) = hook(fun, &TOKEN_EXPECT, refused, lock, back).unwrap();
                assert!(put, "put in by the first copy");
                refuse(first, old);
                let (page, put) = hook(fun, &TOKEN_EXPECT, refused, lock, back).unwrap();
                assert_eq!(
                    (page, put),
                    (first, false),
                    "the same hook and page, left {old}"
                );
                refuse(page, !old);
                let want = if old { lock as u64 + 1 } else { 0 };
                assert_eq!(
                    take(f, 1),
                    want,
                    "the new copy's answer ({}), not the old",
                    !old
                );
                NOTES.store(page, Ordering::Release);
                stop();
                assert_eq!(NOTES.load(Ordering::Acquire), 0);
                assert_eq!(take(f, 1), lock as u64 + 1, "after unloading: a token");
                assert_eq!(noted(page), 2);
            }
        }
    }

    /// A hook that isn't this one is left alone, and not taken as in.
    #[test]
    fn another_hook_is_not_taken_for_this_one() {
        // SAFETY: memory of our own, starting with a jump elsewhere.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), 4096, 0x3000, 0x40);
            assert!(!at.is_null());
            let other = crate::crashfix::jump(at as usize + 0x800);
            std::ptr::copy_nonoverlapping(other.as_ptr(), at, other.len());
            let got = hook(
                at as usize,
                &TOKEN_EXPECT,
                [3, 4],
                0x7000_0000,
                at as usize + 16,
            );
            assert!(got.is_err(), "{got:?}");
            assert_eq!(std::slice::from_raw_parts(at, 14), other, "left as it was");
            assert_eq!(VirtualFree(at, 0, 0x8000), 1);
        }
    }

    #[test]
    fn short_jumps_land_where_they_are_set() {
        let mut s = vec![0x90];
        let at = jump_from(&mut s, 0x74);
        s.extend_from_slice(&[0x90; 5]);
        land(&mut s, at);
        assert_eq!(s[1..3], [0x74, 5]);
    }
}
