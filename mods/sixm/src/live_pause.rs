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
/// In the notes' page: the count of calls, then the last calls.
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

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleA(name: *const u8) -> usize;
    fn VirtualAlloc(at: *const core::ffi::c_void, len: usize, kind: u32, protect: u32) -> *mut u8;
}

fn base() -> Option<usize> {
    // SAFETY: a lookup of a loaded module by a NUL-terminated name.
    Some(unsafe { GetModuleHandleA(IMAGE.as_ptr()) }).filter(|&b| b != 0)
}

/// Whether the menus' tokens are refused: online, in free roam, and not
/// while the game is switching mode or loading the save again.
pub fn keeps_running(joined: bool, story: bool, switching: bool) -> bool {
    joined && !story && !switching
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
    s.extend_from_slice(&[0xF0, 0x0F, 0xC1, 0x02]); // lock xadd [rdx], eax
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
    s.extend_from_slice(&[0x31, 0xC0]); // xor eax, eax: no token
    s.push(0xC3); // ret
    land(&mut s, to_go); // go:
    land(&mut s, to_go_too);
    s.extend_from_slice(&[0x4C, 0x89, 0x44, 0xC2, 0x08]); // mov [rdx+rax*8+8], r8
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

/// Puts the hook in, once, on this build of the title only.
pub fn start(m: &Mod) {
    let Some(base) = base() else {
        return m.log("pause: another build of the title; the pause menu stops the game");
    };
    // SAFETY: a new page of our own for the hook's notes.
    let page = unsafe { VirtualAlloc(std::ptr::null(), 4096, 0x3000, 0x04) } as usize;
    if page == 0 {
        return m.log("pause: no memory for the hook; the pause menu stops the game");
    }
    let code = token_stub(
        page + RING,
        page + KEEP,
        REFUSED.map(|at| base + at),
        base + TOKEN_LOCK,
        base + TOKEN_AT + TOKEN_EXPECT.len(),
    );
    let put = crate::crashfix::install(base + TOKEN_AT, &TOKEN_EXPECT, TOKEN_EXPECT.len(), &code);
    NOTES.store(page, Ordering::Release);
    m.log(&format!(
        "pause: the world runs behind the pause menu online: {put}"
    ));
}

/// The calls the hook noted, latest first, as title offsets where they are
/// in the title, with the kind and whether they were refused; and how many
/// calls there were in all.
fn callers(ring: usize, base: usize) -> (u32, Vec<String>) {
    // SAFETY: the page is ours and stays; the hook only adds to it.
    let count = unsafe { std::ptr::read_volatile(ring as *const u32) };
    let seen = (count as usize).min(KEPT);
    let named = (0..seen)
        .map(|back| {
            let slot = (count as usize + KEPT - 1 - back) % KEPT;
            // SAFETY: as above, inside the page.
            let noted = unsafe { std::ptr::read_volatile((ring + 8 + slot * 8) as *const u64) };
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
            format!("{at} (kind {kind}{refused})")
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
        crate::story::active(m),
        crate::modeswitch::busy(),
    );
    // SAFETY: a byte of our own page, which the hook only reads.
    unsafe { std::ptr::write_volatile((page + KEEP) as *mut u8, keep as u8) };
    // SAFETY: as above.
    let count = unsafe { std::ptr::read_volatile((page + RING) as *const u32) } as usize;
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
                "pause: {}; refusing the menus' tokens {keep}; tokens held {} and {} (bits {bits}); clock paused {} system {}; game timer {timer:?}",
                crate::map_visibility::report(),
                held[0],
                held[1],
                paused[0],
                paused[1],
            )
        }
        Some("trace") => {
            if page == 0 {
                return Err("pause: the hook is not in (or from before a reload)".into());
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

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualFree(at: *mut u8, len: usize, kind: u32) -> i32;
    }

    #[test]
    fn only_a_game_online_in_free_roam_keeps_running() {
        assert!(keeps_running(true, false, false));
        assert!(!keeps_running(false, false, false), "not joined");
        assert!(!keeps_running(true, true, false), "story mode");
        assert!(!keeps_running(true, false, true), "switching mode");
    }

    /// Every call goes through here, so all come from one place.
    #[inline(never)]
    fn take(f: extern "system" fn(u8) -> u64, kind: u8) -> u64 {
        f(kind)
    }

    /// Runs the hook's code into a stand-in for the rest of the title's
    /// function, which gives back the lock plus the kind it was left with
    /// (in `rcx` and `ebx`) and undoes the first instructions.
    #[test]
    fn the_hook_refuses_only_the_menus_while_online_and_notes_every_call() {
        let rest = [
            0x48, 0x89, 0xC8, // mov rax, rcx
            0x0F, 0xB6, 0xDB, // movzx ebx, bl: the kind is a byte, as the title reads it
            0x48, 0x01, 0xD8, // add rax, rbx
            0x48, 0x83, 0xC4, 0x30, // add rsp, 30h
            0x5B, 0x5F, 0x5E, // pop rbx; pop rdi; pop rsi
            0xC3, // ret
        ];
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
                std::mem::transmute::<*mut u8, extern "system" fn(u8) -> u64>(at)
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

    #[test]
    fn short_jumps_land_where_they_are_set() {
        let mut s = vec![0x90];
        let at = jump_from(&mut s, 0x74);
        s.extend_from_slice(&[0x90; 5]);
        land(&mut s, at);
        assert_eq!(s[1..3], [0x74, 5]);
    }
}
