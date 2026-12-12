//! Where the game crashed, told to the server at the next join.
//!
//! The game's own crash handler catches most crashes and writes down
//! everything but the place, so a day's 25 crashes on the public server named none
//! (2026-12-12). Ours stands in front of it: it writes one line to a small
//! file and lets the others have the crash.
//!
//! The line has the exception's number, which module it was in and how far
//! into it, and the same for the calls that led there: places in code, the
//! same on every PC. Never an address, a name, a file or text. Nothing is
//! written or sent with `mod sixm reports off`.
use std::fs::File;
use std::os::windows::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use larp_mod_api::Mod;
use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, EXCEPTION_STACK_OVERFLOW};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, EXCEPTION_POINTERS, RtlLookupFunctionEntry, RtlVirtualUnwind, SetUnhandledExceptionFilter, UNW_FLAG_NHANDLER,
};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleA, GetModuleHandleExW,
};
use windows_sys::Win32::System::Threading::{GetCurrentThreadId, GetCurrentThreadStackLimits};

const FILE: &str = "crash-place.txt";
/// The server's `stats` resource takes lines shorter than 400.
const LONGEST: usize = 360;
const FRAMES: usize = 16;

/// The modules told apart; any other is `other`.
const KNOWN: [(&str, &std::ffi::CStr); 12] = [
    ("title", c"larp-image-b99f876b74d4a77f.dll"),
    ("ntdll", c"ntdll.dll"),
    ("kernel32", c"kernel32.dll"),
    ("kernelbase", c"kernelbase.dll"),
    ("ucrt", c"ucrtbase.dll"),
    ("vcrt", c"vcruntime140.dll"),
    ("d3d12", c"d3d12core.dll"),
    ("dxgi", c"dxgi.dll"),
    ("nvidia", c"nvwgf2umx.dll"),
    ("amd", c"amdxc64.dll"),
    ("intel", c"igd12umd64.dll"),
    ("sixmhost", c"sixm_host.dll"),
];

/// Where each lies: looked up beforehand, as asking in a crash may wait for
/// a lock the crashed thread holds.
static MODULES: OnceLock<Vec<(&'static str, usize, usize)>> = OnceLock::new();
/// Kept open, so writing needs no memory.
static MARK: OnceLock<File> = OnceLock::new();
static FILTER_BEFORE: AtomicUsize = AtomicUsize::new(0);
static REPORTS: AtomicBool = AtomicBool::new(true);
/// The thread sixm's own work is on, while it is.
static WORKING: AtomicU32 = AtomicU32::new(0);
static TOLD: Mutex<Option<String>> = Mutex::new(None);

type Filter = unsafe extern "system" fn(*const EXCEPTION_POINTERS) -> i32;

pub fn start(m: &Mod) {
    REPORTS.store(crate::crash::enabled(), Ordering::Release);
    open(&m.data_dir().join(FILE));
    watch();
    let (module, off) = place(FILTER_BEFORE.load(Ordering::Acquire) as u64);
    let known = MODULES.get().map_or(0, Vec::len);
    m.log(&format!("crash place: watching, in front of {module}+0x{off:x}, {known} modules known"));
}

fn open(path: &Path) {
    let ago = std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).unwrap_or_default().as_secs() / 60;
    *TOLD.lock().unwrap_or_else(PoisonError::into_inner) =
        std::fs::read(path).ok().and_then(|t| checked(&t)).map(|l| l.replacen("ev=crash_place", &format!("ev=crash_place min_ago={ago}"), 1));
    // Not emptied: the line stays until a server has been told.
    if let Ok(f) = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(path) {
        let _ = MARK.set(f);
    }
    set_reports(REPORTS.load(Ordering::Acquire));
}

/// Off forgets the crash already written down, too.
pub fn set_reports(on: bool) {
    REPORTS.store(on, Ordering::Release);
    if !on {
        told();
    }
}

fn told() -> Option<String> {
    let line = TOLD.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(f) = MARK.get() {
        let _ = f.set_len(0);
    }
    line
}

/// In a server now: the line about the last crash, once. The watch is set
/// again too, as the game may have set a filter of its own since.
pub fn joined() -> Option<String> {
    watch();
    told()
}

/// While it lives, what this thread does is sixm's work.
pub struct Working;

impl Working {
    pub fn now() -> Self {
        // SAFETY: a plain query.
        WORKING.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
        Working
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        WORKING.store(0, Ordering::Release);
    }
}

/// Only what [`record`] writes: the file is on a player's disk.
fn checked(text: &[u8]) -> Option<String> {
    let line = std::str::from_utf8(text).ok()?.split('\n').next()?.trim_end();
    let plain = line.bytes().all(|b| b.is_ascii_alphanumeric() || b" _=.-".contains(&b));
    (line.len() <= LONGEST && plain && line.starts_with("ev=crash_place code=")).then(|| line.to_owned())
}

fn size_of_image(base: usize) -> usize {
    // SAFETY: `base` is a loaded module: its headers are mapped.
    unsafe {
        let pe = base + ((base + 0x3C) as *const u32).read_unaligned() as usize;
        ((pe + 0x50) as *const u32).read_unaligned() as usize
    }
}

fn modules() -> Vec<(&'static str, usize, usize)> {
    let mut out = Vec::new();
    let mut add = |name, base: usize| {
        if base != 0 && !out.iter().any(|&(_, b, _)| b == base) {
            out.push((name, base, base + size_of_image(base)));
        }
    };
    // SAFETY: looks modules up; no references taken.
    unsafe {
        let mut own = std::ptr::null_mut();
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            modules as *const () as *const u16,
            &mut own,
        );
        add("sixm", own as usize);
        for (name, file) in KNOWN {
            add(name, GetModuleHandleA(file.as_ptr().cast()) as usize);
        }
        add("larp", GetModuleHandleA(std::ptr::null()) as usize);
    }
    out
}

fn watch() {
    MODULES.get_or_init(modules);
    // SAFETY: a filter of the right type; the one it replaces is called by it.
    let before = unsafe { SetUnhandledExceptionFilter(Some(filter)) }.map_or(0, |f| f as *const () as usize);
    if before != filter as *const () as usize {
        FILTER_BEFORE.store(before, Ordering::Release);
    }
}

/// Before the mod unloads: the one before ours again, unless another came.
pub fn stop() {
    // SAFETY: both were registered filters.
    unsafe {
        let before: Option<Filter> = std::mem::transmute(FILTER_BEFORE.load(Ordering::Acquire));
        let there = SetUnhandledExceptionFilter(before);
        if there.is_some_and(|f| f as *const () as usize != filter as *const () as usize) {
            SetUnhandledExceptionFilter(there);
        }
    }
}

unsafe extern "system" fn filter(info: *const EXCEPTION_POINTERS) -> i32 {
    static FIRST: AtomicBool = AtomicBool::new(true);
    if REPORTS.load(Ordering::Acquire) && FIRST.swap(false, Ordering::AcqRel) {
        // SAFETY: the system passes the exception being dispatched.
        unsafe { record(info) };
    }
    match FILTER_BEFORE.load(Ordering::Acquire) {
        0 => 0, // EXCEPTION_CONTINUE_SEARCH
        // SAFETY: the filter that was there before ours.
        f => unsafe { std::mem::transmute::<usize, Filter>(f)(info) },
    }
}

/// A line made in place: no memory is taken.
struct Line {
    text: [u8; LONGEST],
    len: usize,
}

impl Line {
    /// All of it or, with no room left, nothing.
    fn put(&mut self, parts: &[&[u8]]) -> bool {
        let start = self.len;
        for p in parts {
            let Some(to) = self.text.get_mut(self.len..self.len + p.len()) else {
                self.len = start;
                return false;
            };
            to.copy_from_slice(p);
            self.len += p.len();
        }
        true
    }

    /// Written whole, ended and blanked to the same length each time.
    fn save(&self) {
        let mut out = [b' '; LONGEST + 1];
        out[..self.len].copy_from_slice(&self.text[..self.len]);
        out[LONGEST] = b'\n';
        if let Some(f) = MARK.get() {
            let _ = f.seek_write(&out, 0);
        }
    }
}

struct Hex([u8; 16], usize);

fn hex(mut n: u64) -> Hex {
    let mut h = Hex([b'0'; 16], 15);
    let mut at = 16;
    while n != 0 || at == 16 {
        at -= 1;
        h.0[at] = b"0123456789abcdef"[n as usize & 15];
        n >>= 4;
    }
    h.1 = at;
    h
}

impl Hex {
    fn text(&self) -> &[u8] {
        &self.0[self.1..]
    }
}

fn place(at: u64) -> (&'static str, u64) {
    MODULES.get().into_iter().flatten().find(|(_, from, to)| (*from..*to).contains(&(at as usize))).map_or(("other", 0), |&(n, from, _)| (n, at - from as u64))
}

/// SAFETY: `info` is the exception being dispatched, on its own thread.
unsafe fn record(info: *const EXCEPTION_POINTERS) {
    // SAFETY: as above.
    let (what, context) = unsafe { (&*(*info).ExceptionRecord, &*(*info).ContextRecord) };
    let mut line = Line { text: [0; LONGEST], len: 0 };
    let (module, off) = place(what.ExceptionAddress as u64);
    line.put(&[b"ev=crash_place code=", hex(u64::from(what.ExceptionCode as u32)).text(), b" build=", decimal(crate::update::BUILD).text()]);
    line.put(&[b" in=", module.as_bytes(), b" off=", hex(off).text()]);
    if what.ExceptionCode == EXCEPTION_ACCESS_VIOLATION {
        let how: &[u8] = match what.ExceptionInformation[0] { 0 => b"read", 1 => b"write", _ => b"run" };
        // Near nothing it says which field was wanted; elsewhere it would be an address.
        let at = what.ExceptionInformation[1] as u64;
        if at < 0x10000 { line.put(&[b" ", how, b"=", hex(at).text()]) } else { line.put(&[b" ", how, b"=wild"]) };
    }
    // SAFETY: a plain query.
    if WORKING.load(Ordering::Acquire) == unsafe { GetCurrentThreadId() } {
        line.put(&[b" sixm_working=1"]);
    }
    // First without the calls: following them may fail on a broken stack.
    line.save();
    if what.ExceptionCode != EXCEPTION_STACK_OVERFLOW {
        line.put(&[b" calls="]);
        // SAFETY: this thread's context, copied.
        unsafe { calls(context, &mut line) };
        line.save();
    }
}

fn decimal(mut n: u32) -> Hex {
    let mut h = Hex([b'0'; 16], 15);
    let mut at = 16;
    while n != 0 || at == 16 {
        at -= 1;
        h.0[at] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    h.1 = at;
    h
}

/// `CONTEXT` is read and written with aligned moves, and windows-sys does
/// not say so.
#[repr(C, align(16))]
struct Aligned(CONTEXT);

/// The places that called, nearest first: `<offset>` in the title,
/// `<module>-<offset>` elsewhere.
///
/// SAFETY: `context` is of this thread.
unsafe fn calls(context: &CONTEXT, line: &mut Line) {
    let (mut low, mut high) = (0, 0);
    let mut c = Aligned(*context);
    let c = &mut c.0;
    // SAFETY: the stack is read only inside its bounds, the images through
    // the system's own tables.
    unsafe {
        GetCurrentThreadStackLimits(&mut low, &mut high);
        for n in 0..FRAMES {
            let rsp = c.Rsp as usize;
            if rsp < low || rsp + 8 > high || rsp % 8 != 0 {
                return;
            }
            let mut image = 0;
            let entry = RtlLookupFunctionEntry(c.Rip, &mut image, std::ptr::null_mut());
            if entry.is_null() {
                c.Rip = (rsp as *const u64).read();
                c.Rsp += 8;
            } else {
                let (mut data, mut frame) = (std::ptr::null_mut(), 0);
                RtlVirtualUnwind(UNW_FLAG_NHANDLER, image, c.Rip, entry, c, &mut data, &mut frame, std::ptr::null_mut());
            }
            if c.Rip == 0 {
                return;
            }
            let (module, off) = place(c.Rip);
            let dot: &[u8] = if n == 0 { b"" } else { b"." };
            let off = hex(off);
            let fits = match module {
                "title" => line.put(&[dot, off.text()]),
                "other" => line.put(&[dot, b"other"]),
                _ => line.put(&[dot, module.as_bytes(), b"-", off.text()]),
            };
            if !fits {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_line_is_sent() {
        let good = "ev=crash_place code=c0000005 build=181 in=title off=33adb05 read=30 calls=33ae997.sixm-12";
        assert_eq!(checked(format!("{good}     \n").as_bytes()).as_deref(), Some(good));
        for bad in ["", "ev=crash_place code=c0000005 C:\\Users\\x\n", "ev=join build=1\n", &format!("ev=crash_place code={}\n", "1".repeat(400))] {
            assert_eq!(checked(bad.as_bytes()), None, "{bad}");
        }
    }

    #[test]
    fn a_full_line_stays_whole() {
        let mut l = Line { text: [0; LONGEST], len: 0 };
        while l.put(&[b".", hex(0x1234567).text()]) {}
        assert!(l.len <= LONGEST && l.text[..l.len].ends_with(b".1234567"));
        assert_eq!((hex(0).text(), hex(0xC0000005).text(), decimal(180).text()), (&b"0"[..], &b"c0000005"[..], &b"180"[..]));
    }

    /// A game of its own for the test below; nothing in an ordinary run.
    #[test]
    fn a_game_that_crashes() {
        let Ok(how) = std::env::var("SIXM_TEST_CRASH") else { return };
        unsafe extern "system" fn the_games_own(_: *const EXCEPTION_POINTERS) -> i32 {
            std::process::exit(77)
        }
        #[inline(never)]
        fn deeper(n: u32, at: usize) -> u32 {
            if n == 0 {
                // SAFETY: there is nothing there: the crash asked for.
                return unsafe { (std::hint::black_box(at) as *const u32).read_volatile() };
            }
            deeper(n - 1, at).wrapping_add(std::hint::black_box(n))
        }
        #[allow(unconditional_recursion)]
        fn forever(n: u64) -> u64 {
            let big = std::hint::black_box([n; 64]);
            forever(n + 1).wrapping_add(big[3])
        }
        // SAFETY: as the title does.
        unsafe { SetUnhandledExceptionFilter(Some(the_games_own)) };
        open(Path::new(&std::env::var("SIXM_TEST_FILE").unwrap()));
        watch();
        watch();
        REPORTS.store(how != "off", Ordering::Release);
        let _working = (how == "working").then(Working::now);
        match how.as_str() {
            "stack" => std::process::exit(forever(0) as i32),
            "wild" => std::process::exit(deeper(3, 0x7FFF_1234_0000) as i32),
            // SAFETY: the game's own asserts end so.
            "assert" => unsafe { std::arch::asm!("int3") },
            _ => std::process::exit(deeper(3, 0x30) as i32),
        }
        std::process::exit(1);
    }

    /// Real crashes in a process of their own: what the next start would send.
    #[test]
    fn a_real_crash_says_where() {
        let run = |how: &str| {
            let file = std::env::temp_dir().join(format!("sixm-crash-{how}-{}", std::process::id()));
            let _ = std::fs::remove_file(&file);
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "crash_place::tests::a_game_that_crashes", "--nocapture"])
                .env("SIXM_TEST_CRASH", how).env("SIXM_TEST_FILE", &file).output().unwrap();
            let line = std::fs::read(&file).ok().and_then(|t| checked(&t));
            let _ = std::fs::remove_file(&file);
            eprintln!("{how}: exit {:?}: {line:?}", out.status.code());
            (out.status.code(), line)
        };
        for how in ["null", "working", "wild", "assert"] {
            let (code, line) = run(how);
            let line = line.expect(how);
            assert_eq!(code, Some(77), "{how}: the game's own handler still gets it");
            assert!(line.contains(" in=sixm off=") && line.contains(&format!("build={}", crate::update::BUILD)), "{line}");
            assert!(line.contains(if how == "assert" { "code=80000003" } else { "code=c0000005" }), "{line}");
            assert_eq!(line.contains("sixm_working=1"), how == "working", "{line}");
            assert_eq!(line.contains(" read=30 "), how == "null" || how == "working", "{line}");
            assert_eq!(line.contains(" read=wild "), how == "wild", "{line}");
            assert!(line.split("calls=").nth(1).unwrap().split('.').count() >= 4, "{line}");
        }
        let (_, line) = run("stack");
        assert!(line.is_some_and(|l| l.contains("code=c00000fd")));
        assert_eq!(run("off"), (Some(77), None));
    }
}
