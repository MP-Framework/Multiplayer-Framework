//! What sixm needs of the system that differs off Windows (PengVIn on Linux).
//!
//! On Windows sixm keeps calling Win32 where it always did: nothing here is
//! built there, so the Windows build is unchanged. On Linux the title is
//! mapped by the runner (PengVIn), which hands us its base and, when it has
//! them, its own guarded memory and live-patch services ([`Host`]); without
//! them we fall back to `mprotect` and `/proc/self/maps`.
#![cfg(not(windows))]

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

static TITLE_BASE: AtomicUsize = AtomicUsize::new(0);
static TITLE_SIZE: AtomicUsize = AtomicUsize::new(0);
static HOST: OnceLock<Host> = OnceLock::new();

/// The runner's own services, when it has them (PengVIn's memory API).
#[derive(Clone, Copy)]
pub struct Host {
    /// Replaces `expected` with `new` at an address (PengVIn's `patch_live`:
    /// checked and written under the right protection; threads are not stopped).
    pub patch: Option<fn(usize, &[u8], &[u8]) -> bool>,
    /// The title's Win32 thread id of the calling thread.
    pub thread_id: Option<fn() -> u32>,
    /// Guarded reads and writes of any address.
    pub read: Option<fn(usize, *mut u8, usize) -> bool>,
    pub write: Option<fn(usize, *const u8, usize) -> bool>,
}

/// Called once by the runner's entry, before `larp_mod_main`.
pub fn set_title(base: usize, size: usize, host: Host) {
    TITLE_BASE.store(base, Ordering::Release);
    TITLE_SIZE.store(size, Ordering::Release);
    let _ = HOST.set(host);
}

/// The mapped title's base: what `GetModuleHandleA("larp-image-…")` gives on Windows.
pub fn title_base() -> Option<usize> {
    Some(TITLE_BASE.load(Ordering::Acquire)).filter(|&b| b != 0)
}

pub fn title_size() -> usize {
    TITLE_SIZE.load(Ordering::Acquire)
}

/// The calling thread's id, as the title knows it when the runner tells us.
pub fn thread_id() -> u32 {
    // The runner knows only its title threads (0 for ours): those keep their own id.
    if let Some(id) = HOST.get().and_then(|h| h.thread_id).map(|f| f()).filter(|&id| id != 0) {
        return id;
    }
    // SAFETY: gettid has no preconditions.
    unsafe { libc::gettid() as u32 }
}

pub fn process_id() -> u32 {
    std::process::id()
}

/// Off with `SIXM_LINUX_PATCHES=0`: every code patch is refused, and the
/// features that need one stay off (the kill switch for the riskiest part).
pub fn patches_allowed() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("SIXM_LINUX_PATCHES").map_or(true, |v| v.trim() != "0"))
}

/// One `/proc/self/maps` line's span and rights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub start: usize,
    pub end: usize,
    pub read: bool,
    pub write: bool,
    pub exec: bool,
}

/// The regions that together hold `[at, at+len)` with the rights they all
/// share, or None when part of it is unmapped.
pub fn region(at: usize, len: usize) -> Option<Region> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    covering(&maps, at, len)
}

pub(crate) fn covering(maps: &str, at: usize, len: usize) -> Option<Region> {
    let end = at.checked_add(len.max(1))?;
    let mut all: Option<Region> = None;
    let mut next = at;
    for line in maps.lines() {
        let mut parts = line.split_whitespace();
        let (Some(span), Some(perms)) = (parts.next(), parts.next()) else { continue };
        let Some((a, b)) = span.split_once('-') else { continue };
        let (Ok(a), Ok(b)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) else { continue };
        if b <= next || a > next {
            continue;
        }
        let p = perms.as_bytes();
        let r = Region { start: a, end: b, read: p.first() == Some(&b'r'), write: p.get(1) == Some(&b'w'), exec: p.get(2) == Some(&b'x') };
        all = Some(match all {
            None => r,
            Some(s) => Region { start: s.start, end: b, read: s.read && r.read, write: s.write && r.write, exec: s.exec && r.exec },
        });
        next = b;
        if next >= end {
            return all;
        }
    }
    None
}

const PAGE: usize = 4096;

/// Writes `bytes` over code that must hold `expected` now. The runner's
/// live patch when it has one; else
/// `mprotect` around the copy, putting back the rights the pages had.
///
/// # Safety
/// `at` must be code of the title that nothing runs through while the
/// bytes change, unless the runner's patch keeps them out.
pub unsafe fn patch_code(at: usize, expected: &[u8], bytes: &[u8]) -> Result<(), &'static str> {
    if !patches_allowed() {
        return Err("code patches are off (SIXM_LINUX_PATCHES=0)");
    }
    if expected.len() != bytes.len() {
        return Err("expected and new bytes differ in length");
    }
    if let Some(patch) = HOST.get().and_then(|h| h.patch) {
        return if patch(at, expected, bytes) { Ok(()) } else { Err("the runner refused the patch") };
    }
    let Some(was) = region(at, bytes.len()) else { return Err("code is not mapped") };
    // SAFETY: the caller's promise; mapped per `region`.
    if unsafe { std::slice::from_raw_parts(at as *const u8, expected.len()) } != expected {
        return Err("code changed during installation");
    }
    let first = at & !(PAGE - 1);
    let span = (at + bytes.len()).div_ceil(PAGE) * PAGE - first;
    let rights = |r: Region| {
        (if r.read { libc::PROT_READ } else { 0 }) | (if r.write { libc::PROT_WRITE } else { 0 }) | (if r.exec { libc::PROT_EXEC } else { 0 })
    };
    // SAFETY: whole pages of a mapped region.
    if unsafe { libc::mprotect(first as *mut _, span, libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC) } != 0 {
        return Err("code protection could not be changed");
    }
    // SAFETY: writable now; x86 needs no instruction-cache flush.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    // SAFETY: as above.
    if unsafe { libc::mprotect(first as *mut _, span, rights(was)) } != 0 {
        return Err("patched, but the code's protection was not put back");
    }
    Ok(())
}

/// `pages` fresh pages, readable and writable, never freed.
pub fn alloc_pages(pages: usize) -> Option<usize> {
    // SAFETY: a fresh private anonymous mapping.
    let p = unsafe {
        libc::mmap(std::ptr::null_mut(), pages * PAGE, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0)
    };
    (p != libc::MAP_FAILED).then_some(p as usize)
}

/// Turns a page of ours from writable into executable code.
pub fn make_executable(page: usize) -> bool {
    // SAFETY: the caller's own page from `alloc_pages`.
    unsafe { libc::mprotect(page as *mut _, PAGE, libc::PROT_READ | libc::PROT_EXEC) == 0 }
}

/// A positioned write that leaves the file's cursor alone (`seek_write`).
pub fn write_at(file: &std::fs::File, bytes: &[u8], offset: u64) -> std::io::Result<usize> {
    std::os::unix::fs::FileExt::write_at(file, bytes, offset)
}

/// The few Win32 calls sixm's title code declares itself (`extern "win64"`
/// blocks: `VirtualAlloc`, `VirtualQuery`, `ReadProcessMemory`...), made of
/// Linux calls under the same names, so those files run unchanged under
/// PengVIn. The .so is linked `-Bsymbolic`: these names bind to ours.
/// Thread enumeration and unwind tables have no Linux meaning here: those
/// calls fail or do nothing, and their callers already handle a failure.
#[allow(non_snake_case, clippy::missing_safety_doc)]
pub mod win32 {
    use super::{PAGE, Region, region, title_base, title_size};
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::{Mutex, PoisonError};

    const MEM_COMMIT: u32 = 0x1000;
    const MEM_RESERVE: u32 = 0x2000;
    const MEM_DECOMMIT: u32 = 0x4000;
    const MEM_RELEASE: u32 = 0x8000;
    const MEM_FREE: u32 = 0x1_0000;
    const MEM_PRIVATE: u32 = 0x2_0000;
    const MEM_IMAGE: u32 = 0x100_0000;
    /// The end of the user half of the address space.
    const TOP: usize = 0x7FFF_FFFF_F000;

    /// Our allocations' lengths, for `MEM_RELEASE` (which gives none).
    static SIZES: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);

    pub(crate) fn prot(page: u32) -> i32 {
        match page & 0xFF {
            0x02 => libc::PROT_READ,
            0x04 | 0x08 => libc::PROT_READ | libc::PROT_WRITE,
            0x10 => libc::PROT_EXEC,
            0x20 => libc::PROT_READ | libc::PROT_EXEC,
            0x40 | 0x80 => libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
            _ => libc::PROT_NONE,
        }
    }

    pub(crate) fn page_of(r: Region) -> u32 {
        match (r.read, r.write, r.exec) {
            (false, false, false) => 0x01,
            (true, false, false) => 0x02,
            (_, true, false) => 0x04,
            (false, false, true) => 0x10,
            (true, false, true) => 0x20,
            (_, true, true) => 0x40,
        }
    }

    fn span(at: usize, len: usize) -> (usize, usize) {
        let first = at & !(PAGE - 1);
        (first, (at + len.max(1)).div_ceil(PAGE) * PAGE - first)
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "win64" fn VirtualAlloc(at: *const c_void, len: usize, kind: u32, protect: u32) -> *mut u8 {
        if len == 0 {
            return std::ptr::null_mut();
        }
        let p = prot(protect);
        if kind & MEM_RESERVE == 0 {
            // Committing pages of a reservation of ours.
            let (first, bytes) = span(at as usize, len);
            // SAFETY: whole pages the caller reserved.
            return if !at.is_null() && unsafe { libc::mprotect(first as *mut _, bytes, p) } == 0 { first as *mut u8 } else { std::ptr::null_mut() };
        }
        let len = len.div_ceil(PAGE) * PAGE;
        let fixed = if at.is_null() { 0 } else { libc::MAP_FIXED_NOREPLACE };
        let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | fixed | if kind & MEM_COMMIT == 0 { libc::MAP_NORESERVE } else { 0 };
        let p = if kind & MEM_COMMIT == 0 { libc::PROT_NONE } else { p };
        // SAFETY: a fresh anonymous mapping, never over one there.
        let got = unsafe { libc::mmap(at as *mut _, len, p, flags, -1, 0) };
        if got == libc::MAP_FAILED {
            return std::ptr::null_mut();
        }
        if !at.is_null() && got as usize != at as usize {
            // An old kernel took NOREPLACE as a hint: not the place asked for.
            // SAFETY: the mapping just made.
            unsafe { libc::munmap(got, len) };
            return std::ptr::null_mut();
        }
        SIZES.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(HashMap::new).insert(got as usize, len);
        got.cast()
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "win64" fn VirtualFree(at: *mut u8, len: usize, kind: u32) -> i32 {
        if kind & MEM_RELEASE != 0 {
            let Some(size) = SIZES.lock().unwrap_or_else(PoisonError::into_inner).as_mut().and_then(|m| m.remove(&(at as usize))) else { return 0 };
            // SAFETY: a whole allocation of ours.
            return i32::from(unsafe { libc::munmap(at.cast(), size) } == 0);
        }
        if kind & MEM_DECOMMIT != 0 {
            let (first, bytes) = span(at as usize, len);
            // SAFETY: pages of an allocation of ours; their contents go, as on Windows.
            return i32::from(unsafe {
                libc::madvise(first as *mut _, bytes, libc::MADV_DONTNEED) == 0 && libc::mprotect(first as *mut _, bytes, libc::PROT_NONE) == 0
            });
        }
        0
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "win64" fn VirtualProtect(at: *const u8, len: usize, protect: u32, old: *mut u32) -> i32 {
        let Some(was) = region(at as usize, len) else { return 0 };
        let (first, bytes) = span(at as usize, len);
        // SAFETY: whole mapped pages, per `region`.
        if unsafe { libc::mprotect(first as *mut _, bytes, prot(protect)) } != 0 {
            return 0;
        }
        if !old.is_null() {
            // SAFETY: the caller's out value.
            unsafe { old.write(page_of(was)) };
        }
        1
    }

    /// `MEMORY_BASIC_INFORMATION`, as the callers lay it out.
    #[repr(C)]
    struct Info {
        base: usize,
        allocation: usize,
        allocation_protect: u32,
        partition: u16,
        size: usize,
        state: u32,
        protect: u32,
        kind: u32,
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "win64" fn VirtualQuery(at: *const u8, info: *mut c_void, size: usize) -> usize {
        let at = at as usize & !(PAGE - 1);
        if info.is_null() || size < size_of::<Info>() || at >= TOP {
            return 0;
        }
        let Ok(maps) = std::fs::read_to_string("/proc/self/maps") else { return 0 };
        let i = query(&maps, at, title_base().unwrap_or(0), title_size());
        // SAFETY: the caller's buffer, as big as an Info per the check above.
        unsafe { info.cast::<Info>().write(i) };
        size_of::<Info>()
    }

    /// What `VirtualQuery` says of the page at `at`: the run of pages with
    /// the same rights from there, or the free gap up to the next mapping.
    fn query(maps: &str, at: usize, image: usize, image_len: usize) -> Info {
        let mut lines = maps.lines().filter_map(|line| {
            let mut parts = line.split_whitespace();
            let (span, perms) = (parts.next()?, parts.next()?.as_bytes());
            let (a, b) = span.split_once('-')?;
            let r = Region {
                start: usize::from_str_radix(a, 16).ok()?,
                end: usize::from_str_radix(b, 16).ok()?,
                read: perms.first() == Some(&b'r'),
                write: perms.get(1) == Some(&b'w'),
                exec: perms.get(2) == Some(&b'x'),
            };
            Some(r)
        }).peekable();
        while let Some(r) = lines.next() {
            if r.end <= at {
                continue;
            }
            if r.start > at {
                return Info { base: at, allocation: 0, allocation_protect: 0, partition: 0, size: r.start - at, state: MEM_FREE, protect: 1, kind: 0 };
            }
            let mut end = r.end;
            while let Some(n) = lines.peek().filter(|n| n.start == end && page_of(**n) == page_of(r)) {
                end = n.end;
                lines.next();
            }
            let kind = if image != 0 && (image..image + image_len).contains(&at) { MEM_IMAGE } else { MEM_PRIVATE };
            let allocation = if kind == MEM_IMAGE { image } else { r.start };
            return Info { base: at, allocation, allocation_protect: page_of(r), partition: 0, size: end - at, state: MEM_COMMIT, protect: page_of(r), kind };
        }
        Info { base: at, allocation: 0, allocation_protect: 0, partition: 0, size: TOP - at, state: MEM_FREE, protect: 1, kind: 0 }
    }

    /// A read of our own process that can't fault: the runner's guarded read,
    /// else `process_vm_readv` (which some of the title's GPU memory refuses).
    #[unsafe(no_mangle)]
    pub unsafe extern "win64" fn ReadProcessMemory(_: isize, at: *const u8, out: *mut u8, size: usize, got: *mut usize) -> i32 {
        let ok = super::read(at as usize, out, size);
        if !got.is_null() {
            // SAFETY: the caller's out value.
            unsafe { got.write(if ok { size } else { 0 }) };
        }
        i32::from(ok)
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "win64" fn WriteProcessMemory(_: isize, at: *mut u8, data: *const u8, size: usize, done: *mut usize) -> i32 {
        let ok = super::write(at as usize, data, size);
        if !done.is_null() {
            // SAFETY: the caller's out value.
            unsafe { done.write(if ok { size } else { 0 }) };
        }
        i32::from(ok)
    }

    /// Only the title's image is ever asked for by name (`larp-image-…`).
    #[unsafe(no_mangle)]
    pub unsafe extern "win64" fn GetModuleHandleA(name: *const u8) -> usize {
        if name.is_null() {
            return 0;
        }
        // SAFETY: a NUL-ended name from the caller.
        let name = unsafe { std::ffi::CStr::from_ptr(name.cast()) }.to_bytes();
        if name.starts_with(b"larp-image-") { title_base().unwrap_or(0) } else { 0 }
    }

    #[unsafe(no_mangle)]
    pub extern "win64" fn FlushInstructionCache(_: isize, _: *const u8, _: usize) -> i32 {
        1 // x86 keeps the instruction cache coherent.
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn GetCurrentThreadId() -> u32 {
        super::thread_id()
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn GetCurrentProcessId() -> u32 {
        super::process_id()
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn GetCurrentProcess() -> isize {
        -1
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn Sleep(ms: u32) {
        std::thread::sleep(std::time::Duration::from_millis(ms.into()));
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn CloseHandle(_: isize) -> i32 {
        1
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn LocalFree(_: *mut u16) -> *mut u16 {
        std::ptr::null_mut()
    }
    /// No thread lists on Linux: INVALID_HANDLE_VALUE, as for a failed snapshot.
    #[unsafe(no_mangle)]
    pub extern "win64" fn CreateToolhelp32Snapshot(_: u32, _: u32) -> isize {
        -1
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn Thread32First(_: isize, _: *mut c_void) -> i32 {
        0
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn Thread32Next(_: isize, _: *mut c_void) -> i32 {
        0
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn OpenThread(_: u32, _: i32, _: u32) -> isize {
        0
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn SuspendThread(_: isize) -> u32 {
        u32::MAX
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn ResumeThread(_: isize) -> u32 {
        u32::MAX
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn TerminateThread(_: isize, _: u32) -> i32 {
        0
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn GetThreadDescription(_: isize, _: *mut *mut u16) -> i32 {
        -1
    }
    /// Unwind tables are the runner's business on Linux.
    #[unsafe(no_mangle)]
    pub extern "win64" fn RtlAddFunctionTable(_: usize, _: u32, _: usize) -> u8 {
        1
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn RtlDeleteFunctionTable(_: usize) -> u8 {
        1
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn RtlLookupFunctionEntry(_: usize, _: *mut usize, _: usize) -> usize {
        0
    }
    #[unsafe(no_mangle)]
    pub extern "win64" fn RtlVirtualUnwind(_: u32, _: usize, _: usize, _: usize, _: *mut c_void, _: *mut usize, _: *mut usize, _: usize) -> usize {
        0
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const MAPS: &str = "\
140000000-140001000 r--p 00000000 00:00 0  /title
140001000-140200000 r-xp 00000000 00:00 0  /title
140200000-140300000 rw-p 00000000 00:00 0  /title
140300000-140400000 rw-p 00000000 00:00 0
150000000-150001000 rw-p 00000000 00:00 0
";

        #[test]
        fn a_page_in_the_image_is_committed_image_with_its_rights() {
            let i = query(MAPS, 0x140_002_000, 0x140_000_000, 0x300_000);
            assert_eq!((i.state, i.kind, i.protect, i.allocation), (MEM_COMMIT, MEM_IMAGE, 0x20, 0x140_000_000));
            assert_eq!(i.size, 0x140_200_000 - 0x140_002_000);
        }

        #[test]
        fn same_rights_run_together_past_the_image() {
            let i = query(MAPS, 0x140_200_000, 0x140_000_000, 0x300_000);
            assert_eq!((i.protect, i.size), (0x04, 0x200_000));
        }

        #[test]
        fn a_gap_is_free_up_to_the_next_mapping() {
            let i = query(MAPS, 0x140_400_000, 0, 0);
            assert_eq!((i.state, i.size), (MEM_FREE, 0x150_000_000 - 0x140_400_000));
        }

        #[test]
        fn alloc_query_protect_and_free_round_trip() {
            // SAFETY: our own fresh memory throughout.
            unsafe {
                let p = VirtualAlloc(std::ptr::null(), 3 * 4096, MEM_RESERVE, 1);
                assert!(!p.is_null());
                assert!(!VirtualAlloc(p.cast(), 4096, MEM_COMMIT, 0x04).is_null());
                p.write(7);
                let mut old = 0;
                assert_eq!(VirtualProtect(p, 4096, 0x20, &mut old), 1);
                assert_eq!(old, 0x04);
                let mut info = [0usize; 6];
                assert_eq!(VirtualQuery(p, info.as_mut_ptr().cast(), 48), 48);
                assert_eq!(info[4] as u32, MEM_COMMIT);
                assert_eq!((info[4] >> 32) as u32, 0x20);
                let mut byte = 0u8;
                let mut got = 0;
                assert_eq!(ReadProcessMemory(-1, p, &mut byte, 1, &mut got), 1);
                assert_eq!((byte, got), (7, 1));
                assert_eq!(ReadProcessMemory(-1, p.add(4096), &mut byte, 1, &mut got), 0);
                assert_eq!(VirtualFree(p, 0, MEM_RELEASE), 1);
            }
        }

        #[test]
        fn only_the_title_image_has_a_module_handle() {
            // SAFETY: NUL-ended names.
            unsafe {
                assert_eq!(GetModuleHandleA(c"ntdll.dll".as_ptr().cast()), 0);
                assert_eq!(GetModuleHandleA(std::ptr::null()), 0);
            }
        }
    }
}

/// Reads `len` bytes at `at` into `out` without faulting.
pub fn read(at: usize, out: *mut u8, len: usize) -> bool {
    if let Some(r) = HOST.get().and_then(|h| h.read) {
        return r(at, out, len);
    }
    let local = libc::iovec { iov_base: out.cast(), iov_len: len };
    let remote = libc::iovec { iov_base: at as *mut _, iov_len: len };
    // SAFETY: our own process; a bad address is EFAULT, not a fault.
    unsafe { libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0) == len as isize }
}

/// Writes `len` bytes from `data` at `at` without faulting.
pub fn write(at: usize, data: *const u8, len: usize) -> bool {
    if let Some(w) = HOST.get().and_then(|h| h.write) {
        return w(at, data, len);
    }
    let local = libc::iovec { iov_base: data as *mut _, iov_len: len };
    let remote = libc::iovec { iov_base: at as *mut _, iov_len: len };
    // SAFETY: as in `read`.
    unsafe { libc::process_vm_writev(libc::getpid(), &local, 1, &remote, 1, 0) == len as isize }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAPS: &str = "\
00400000-00401000 r--p 00000000 00:00 0  /title
00401000-00500000 r-xp 00000000 00:00 0  /title
00500000-00600000 rw-p 00000000 00:00 0  /title
00700000-00701000 rw-p 00000000 00:00 0
";

    #[test]
    fn a_span_inside_one_region_has_its_rights() {
        let r = covering(MAPS, 0x401_100, 16).unwrap();
        assert!(r.read && r.exec && !r.write);
    }

    #[test]
    fn a_span_over_two_regions_keeps_only_shared_rights() {
        let r = covering(MAPS, 0x4F_FFF0, 0x20).unwrap();
        assert!(r.read && !r.exec && !r.write);
        assert_eq!((r.start, r.end), (0x401_000, 0x600_000));
    }

    #[test]
    fn a_gap_is_not_mapped() {
        assert_eq!(covering(MAPS, 0x5F_FFF0, 0x20), None);
        assert_eq!(covering(MAPS, 0x10, 1), None);
    }

    #[test]
    fn patches_and_pages_work_on_our_own_memory() {
        let page = alloc_pages(1).unwrap();
        // SAFETY: our own writable page.
        unsafe { std::ptr::copy_nonoverlapping([0x90u8, 0x90, 0xC3].as_ptr(), page as *mut u8, 3) };
        assert!(make_executable(page));
        assert!(!region(page, 3).unwrap().write);
        // SAFETY: no one runs this page.
        unsafe { patch_code(page, &[0x90, 0x90], &[0xCC, 0xCC]) }.unwrap();
        // SAFETY: readable page.
        assert_eq!(unsafe { std::slice::from_raw_parts(page as *const u8, 3) }, [0xCC, 0xCC, 0xC3]);
        let back = region(page, 3).unwrap();
        assert!(back.exec && !back.write);
        // SAFETY: as above.
        assert_eq!(unsafe { patch_code(page, &[0x90, 0x90], &[0, 0]) }, Err("code changed during installation"));
    }

    #[test]
    fn a_positioned_write_keeps_the_rest() {
        let dir = std::env::temp_dir().join(format!("sixm-write-at-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("f");
        std::fs::write(&path, b"I        ").unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        write_at(&f, b"L", 0).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"L        ");
        let _ = std::fs::remove_dir_all(dir);
    }
}
