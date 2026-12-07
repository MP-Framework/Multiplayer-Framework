//! A test (`LARP_UMD_CATCH=1`, `run-larp.ps1 -UmdCatch`): catches the
//! NVIDIA driver's own report of a submission it failed, and says what it
//! failed with.
//!
//! The device removals 90 to 140 s into the cutscene start inside
//! `ExecuteCommandLists`: the driver hands the lists to an object of its own
//! in batches of up to 256 (`nvwgf2umx` +0x8cd8b0 and two variants), that
//! object's call fails with no kernel call made (the trace has none from
//! the thread after its last good submission), and the driver reports the
//! failure to the runtime through its device's error call (`[r10+0x38]`,
//! with the error in `edx` and the address that raised it in `r9`); the
//! device is then marked in error as the driver's (reason 6). Neither the
//! error nor which of the driver's functions failed reaches the layer.
//!
//! Each of those error calls of driver 32.0.16.2140 is replaced by a
//! breakpoint, only where the bytes there are the call: a breakpoint stops
//! nothing on the paths that do not fail. At one, the handler logs the
//! error, the raising address, the function the failed call went to and the
//! registers (and the debug layer's messages, where it is on), puts the
//! call back and lets it run; with `LARP_UMD_DUMP=1` it then writes a
//! minidump beside the run logs (which one run waited on forever).
//!
//! The batch's call returns E_INVALIDARG from deep in the driver, which
//! says nothing of which check failed. With `LARP_UMD_EINVAL=1` as well,
//! each of the driver's 940 `mov r32, 80070057h` ([`EINVAL`]) is a
//! breakpoint too: a hit is kept with its unwound frames in a ring of the
//! latest, and put back behind a single step, until a site has been hit
//! [`KEEP_ARMED`] times; after that it is put back every [`SAMPLE`] by a
//! thread of its own, so a frequent site still shows in the ring near a
//! failure. The error catch above logs the ring.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::Foundation::{EXCEPTION_BREAKPOINT, EXCEPTION_SINGLE_STEP, HANDLE, HMODULE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, CONTEXT, EXCEPTION_POINTERS, FlushInstructionCache, MINIDUMP_EXCEPTION_INFORMATION,
    MiniDumpWithDataSegs, MiniDumpWithIndirectlyReferencedMemory, MiniDumpWithThreadInfo, MiniDumpWriteDump,
    ReadProcessMemory, RtlLookupFunctionEntry, RtlVirtualUnwind, UNW_FLAG_NHANDLER,
};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW,
    GetModuleHandleExW, GetModuleHandleW,
};
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId};

/// The error calls of the driver's submission functions, as RVAs: each is
/// `call qword ptr [r10+38h]` (`41 ff 52 38`).
const SITES: [usize; 8] = [0x8cdaed, 0x8cdb29, 0x8cddf2, 0x8cde2e, 0x8ce103, 0x8ce13f, 0x8ce325, 0x8ce361];
const CALL: [u8; 4] = [0x41, 0xff, 0x52, 0x38];

mod einval {
    include!("umdcatch_einval.rs");
}
use einval::EINVAL;

/// The size check of the driver's two lists of 256-byte entries whose
/// growth fails at the device removals (`nvwgf2umx+0x247ef8`, reached from
/// `+0x3c3ac9`): `cmp rax, rcx` with the bytes the list needs in `rax`
/// (its count, `[rsi+0x38]`, times 256) and what it holds in `rcx`. A
/// breakpoint there is put back every [`SAMPLE`]: each hit logs the
/// figures, so a run shows the lists grow towards their limit.
const PROBE: usize = 0x3c3a8f;
const PROBE_BYTES: [u8; 3] = [0x48, 0x3b, 0xc1];
static PROBE_ON: AtomicBool = AtomicBool::new(false);

/// The list the probe first saw (its count at +0x38 is watched by a
/// hardware breakpoint on every thread: [`watch_threads`]); 0: none yet.
static LIST: AtomicUsize = AtomicUsize::new(0);
/// The count's last value seen, and what changed it: per caller (its
/// frames), the writes and the net change.
static LAST_COUNT: AtomicU32 = AtomicU32::new(0);
type Callers = std::collections::HashMap<[u64; FRAMES], (u64, i64)>;
static WRITERS: std::sync::Mutex<Option<Callers>> = std::sync::Mutex::new(None);
/// Writes seen; past [`MOST_WRITES`] each is only counted, not unwound.
static WRITES: AtomicU64 = AtomicU64::new(0);
const MOST_WRITES: u64 = 20_000_000;

/// Puts the write watch of the list's count on every thread of the process
/// that has not had it (`done`), but this one.
fn watch_threads(done: &mut std::collections::HashSet<u32>) {
    use windows_sys::Win32::System::Diagnostics::Debug::{GetThreadContext, SetThreadContext};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{
        OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_SET_CONTEXT, THREAD_SUSPEND_RESUME,
    };
    let list = LIST.load(Relaxed);
    if list == 0 {
        return;
    }
    // SAFETY: plain queries.
    let (me, pid) = unsafe { (GetCurrentThreadId(), GetCurrentProcessId()) };
    // SAFETY: a snapshot of the threads, closed below.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snap.is_null() || snap as isize == -1 {
        return;
    }
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<THREADENTRY32>() as u32;
    let mut placed = 0;
    // SAFETY: the snapshot is live; entry is ours and sized.
    let mut more = unsafe { Thread32First(snap, &mut entry) } != 0;
    while more {
        let tid = entry.th32ThreadID;
        if entry.th32OwnerProcessID == pid && tid != me && done.insert(tid) {
            // SAFETY: a thread of this process, suspended while its debug
            // registers are set, and resumed.
            unsafe {
                let thread = OpenThread(THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME, 0, tid);
                if !thread.is_null() {
                    if SuspendThread(thread) != u32::MAX {
                        let mut aligned = Aligned(std::mem::zeroed());
                        let ctx = &mut aligned.0;
                        ctx.ContextFlags = 0x0010_0010; // CONTEXT_DEBUG_REGISTERS (AMD64)
                        if GetThreadContext(thread, ctx) != 0 {
                            ctx.Dr0 = (list + 0x38) as u64;
                            // L0, written, 4 bytes.
                            ctx.Dr7 = (ctx.Dr7 & !0x000f_0003) | 1 | (0b01 << 16) | (0b11 << 18);
                            if SetThreadContext(thread, ctx) != 0 {
                                placed += 1;
                            }
                        }
                        ResumeThread(thread);
                    }
                    windows_sys::Win32::Foundation::CloseHandle(thread);
                }
            }
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snap, &mut entry) } != 0;
    }
    // SAFETY: ours.
    unsafe { windows_sys::Win32::Foundation::CloseHandle(snap) };
    if placed > 0 {
        tracing::info!("driver catch: the list's count {:#x} watched on {placed} more threads", list + 0x38);
    }
}

/// A write of the watched count, at `context`.
fn count_written(context: &CONTEXT) {
    let list = LIST.load(Relaxed);
    let Some(now) = read::<u32>(list + 0x38) else { return };
    let before = LAST_COUNT.swap(now, Relaxed);
    let n = WRITES.fetch_add(1, Relaxed);
    let frames = if n < MOST_WRITES { unwind(context) } else { [0; FRAMES] };
    let mut writers = WRITERS.lock().unwrap_or_else(|e| e.into_inner());
    let entry = writers.get_or_insert_with(Default::default).entry(frames).or_insert((0, 0));
    entry.0 += 1;
    entry.1 += i64::from(now) - i64::from(before);
}

/// The writers of the count so far, most growth first.
fn say_writers() {
    let list = LIST.load(Relaxed);
    if list == 0 || WRITES.load(Relaxed) == 0 {
        return;
    }
    let mut top: Vec<([u64; FRAMES], (u64, i64))> = {
        let writers = WRITERS.lock().unwrap_or_else(|e| e.into_inner());
        writers.as_ref().map(|w| w.iter().map(|(k, v)| (*k, *v)).collect()).unwrap_or_default()
    };
    top.sort_by_key(|(_, (_, net))| std::cmp::Reverse(net.abs()));
    tracing::info!(
        "driver watch: count {:?}, {} writes by {} callers; the most change:",
        read::<u32>(list + 0x38),
        WRITES.load(Relaxed),
        top.len()
    );
    for (frames, (writes, net)) in top.iter().take(8) {
        tracing::info!("driver watch:   net {net:+} in {writes} writes from {}", frames_text(frames));
    }
}

/// How often a site past [`KEEP_ARMED`] hits is put back.
const SAMPLE: std::time::Duration = std::time::Duration::from_secs(2);
/// Hits after which an E_INVALIDARG site is only sampled ([`SAMPLE`]): one hit that
/// often is the driver's ordinary path, not the failure.
const KEEP_ARMED: u32 = 64;
/// The E_INVALIDARG sites are breakpoints.
static EINVAL_ON: AtomicBool = AtomicBool::new(false);
/// Each site's first byte, and its hits.
static ORIGINAL: [AtomicU8; EINVAL.len()] = [const { AtomicU8::new(0) }; EINVAL.len()];
static HITS: [AtomicU32; EINVAL.len()] = [const { AtomicU32::new(0) }; EINVAL.len()];
const FRAMES: usize = 10;
/// One hit of an E_INVALIDARG site: the site, when, the thread, its frames.
#[derive(Clone, Copy)]
struct Hit {
    site: u32,
    at: std::time::Instant,
    thread: u32,
    frames: [u64; FRAMES],
}
/// The latest hits, every thread's, at most [`RING`] of them.
static LATEST: std::sync::Mutex<std::collections::VecDeque<Hit>> = std::sync::Mutex::new(std::collections::VecDeque::new());
const RING: usize = 64;

thread_local! {
    /// The site this thread's single step puts its breakpoint back on.
    static REARM: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The driver's base; 0: no catch placed.
static BASE: AtomicUsize = AtomicUsize::new(0);

/// Whether the catch is placed: lists of the layer are then described
/// before they go ([`about_to_send`]).
pub(crate) fn on() -> bool {
    BASE.load(Relaxed) != 0
}

/// Texture objects uploaded into ([`about_to_send`]): the host copy's
/// address, its uploads and the first one's time.
static SEEN: std::sync::Mutex<Vec<(usize, u64, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());

thread_local! {
    /// This thread's last list described, with the time it went.
    static LAST: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// What the list this thread is about to submit holds (`crate::host`
/// `describe_object_send`): logged with a failure the catch sees on it.
pub(crate) fn about_to_send(what: String) {
    // One that breaks a rule is said at once, the first few times.
    static SAID: AtomicUsize = AtomicUsize::new(0);
    if what.contains("BAD") && SAID.fetch_add(1, Relaxed) < 5 {
        tracing::warn!("driver catch: a list of uploads into texture objects breaks a rule of CopyTextureRegion: {what}");
    }
    // Each texture shape the first time one goes up (a new video's planes
    // and the like), at most a few hundred.
    static SHAPES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    for part in what.split(") texture ").skip(1) {
        let shape = part.split(" flags").next().unwrap_or(part);
        let mut shapes = SHAPES.lock().unwrap_or_else(|e| e.into_inner());
        if shapes.len() < 300 && !shapes.iter().any(|s| s == shape) {
            shapes.push(shape.to_owned());
            tracing::info!("driver catch: first upload into a texture object of shape {shape}");
        }
    }
    // Each texture object's uploads: how many, since when.
    {
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        for part in what.split("host 0x").skip(1) {
            let Some(at) = part.split(' ').next().and_then(|h| usize::from_str_radix(h, 16).ok()) else { continue };
            match seen.iter_mut().find(|(a, ..)| *a == at) {
                Some((_, n, _)) => *n += 1,
                None => {
                    if seen.len() >= 4096 {
                        seen.remove(0);
                    }
                    seen.push((at, 1, std::time::Instant::now()));
                }
            }
        }
    }
    LAST.with(|l| *l.borrow_mut() = what);
}

/// Places the catch where asked for and the driver is the build of the
/// sites. Call once the device is made.
pub(crate) fn install() {
    if std::env::var("LARP_UMD_CATCH").as_deref() != Ok("1") {
        return;
    }
    let name: Vec<u16> = "nvwgf2umx.dll".encode_utf16().chain([0]).collect();
    // SAFETY: a lookup of a loaded module; no reference taken.
    let base = unsafe { GetModuleHandleW(name.as_ptr()) } as usize;
    if base == 0 {
        tracing::info!("driver catch: no nvwgf2umx.dll in the process: not placed");
        return;
    }
    // Every site must be the call, or the driver is another build.
    for &site in &SITES {
        if read::<[u8; 4]>(base + site) != Some(CALL) {
            tracing::info!("driver catch: nvwgf2umx.dll+{site:#x} is not the error call: another driver build, not placed");
            return;
        }
    }
    BASE.store(base, Relaxed);
    // SAFETY: a handler of ours, for the process's run.
    unsafe { AddVectoredExceptionHandler(1, Some(handler)) };
    for &site in &SITES {
        patch(base + site, 0xcc);
    }
    tracing::info!("driver catch: placed at {} error calls of nvwgf2umx.dll's submission functions", SITES.len());
    if std::env::var("LARP_UMD_EINVAL").as_deref() == Ok("1") {
        place_einval(base);
    }
}

/// Makes each E_INVALIDARG site a breakpoint, where every one is the
/// `mov` of the table (else none is).
fn place_einval(base: usize) {
    const VALUE: [u8; 4] = 0x8007_0057u32.to_le_bytes();
    for (i, &site) in EINVAL.iter().enumerate() {
        let bytes = read::<[u8; 6]>(base + site as usize);
        let fits = bytes.is_some_and(|b| {
            ((0xb8..=0xbf).contains(&b[0]) && b[1..5] == VALUE)
                || (b[0] == 0x41 && (0xb8..=0xbf).contains(&b[1]) && b[2..6] == VALUE)
        });
        let Some(bytes) = bytes.filter(|_| fits) else {
            tracing::info!("driver catch: nvwgf2umx.dll+{site:#x} is not a mov of E_INVALIDARG: the second catch not placed");
            return;
        };
        ORIGINAL[i].store(bytes[0], Relaxed);
    }
    EINVAL_ON.store(true, Relaxed);
    for &site in &EINVAL {
        patch(base + site as usize, 0xcc);
    }
    tracing::info!("driver catch: placed at {} sites of nvwgf2umx.dll that give E_INVALIDARG", EINVAL.len());
    if read::<[u8; 3]>(base + PROBE) == Some(PROBE_BYTES) {
        PROBE_ON.store(true, Relaxed);
        patch(base + PROBE, 0xcc);
        tracing::info!("driver catch: probe placed at the lists' size check nvwgf2umx+{PROBE:#x}");
    } else {
        tracing::info!("driver catch: nvwgf2umx+{PROBE:#x} is not the lists' size check: no probe");
    }
    let sampler = std::thread::Builder::new().name("larp driver catch sampler".into()).spawn(move || {
        let mut watched = std::collections::HashSet::new();
        let mut rounds = 0u64;
        loop {
            std::thread::sleep(SAMPLE);
            rounds += 1;
            if std::env::var("LARP_UMD_WATCH").as_deref() == Ok("1") {
                watch_threads(&mut watched);
                if rounds % 3 == 0 {
                    say_writers();
                }
            }
            if PROBE_ON.load(Relaxed) && read::<u8>(base + PROBE) == Some(PROBE_BYTES[0]) {
                patch(base + PROBE, 0xcc);
            }
            for (i, &site) in EINVAL.iter().enumerate() {
                let at = base + site as usize;
                if HITS[i].load(Relaxed) >= KEEP_ARMED && read::<u8>(at) == Some(ORIGINAL[i].load(Relaxed)) {
                    patch(at, 0xcc);
                }
            }
        }
    });
    if let Err(e) = sampler {
        tracing::warn!("driver catch: no sampler thread ({e}): a site past {KEEP_ARMED} hits stays as it is");
    }
}

/// A breakpoint at E_INVALIDARG site `i` hit with `context`: kept, put
/// back behind a single step while the site is not hit too often.
fn einval_hit(i: usize, context: &mut CONTEXT) {
    let site = EINVAL[i];
    let at = context.Rip as usize;
    patch(at, ORIGINAL[i].load(Relaxed));
    let n = HITS[i].fetch_add(1, Relaxed) + 1;
    let hit = Hit {
        site,
        at: std::time::Instant::now(),
        // SAFETY: a plain query.
        thread: unsafe { GetCurrentThreadId() },
        frames: unwind(context),
    };
    {
        let mut latest = LATEST.lock().unwrap_or_else(|e| e.into_inner());
        if latest.len() >= RING {
            latest.pop_front();
        }
        latest.push_back(hit);
    }
    if n <= 2 {
        tracing::info!(
            "driver catch: nvwgf2umx+{site:#x} gives E_INVALIDARG (hit {n}) from {}; rax {:#x} rbx {:#x} rcx {:#x} rdx {:#x}              rsi {:#x} rdi {:#x} rbp {:#x} r8 {:#x} r9 {:#x} r12 {:#x} r13 {:#x} r14 {:#x} r15 {:#x}{}",
            frames_text(&hit.frames),
            context.Rax,
            context.Rbx,
            context.Rcx,
            context.Rdx,
            context.Rsi,
            context.Rdi,
            context.Rbp,
            context.R8,
            context.R9,
            context.R12,
            context.R13,
            context.R14,
            context.R15,
            // The lists' grow: the size asked for (`[rbp-0x40]`, its high
            // half already in ebx) and the limit, `[r13]` pages.
            if site == 0x247ef8 {
                format!(
                    "; asked {:?} bytes, current {:#x}, limit {:?} pages, next {:?}",
                    read::<u32>((context.Rbp as usize).wrapping_sub(0x40)).map(|lo| u64::from(lo) | (context.Rbx << 32)),
                    context.R8,
                    read::<u32>(context.R13 as usize),
                    read::<u32>(context.R13 as usize + 4),
                )
            } else {
                String::new()
            }
        );
    }
    if n < KEEP_ARMED {
        REARM.with(|r| r.set(site));
        context.EFlags |= 0x100;
    } else {
        // Put back by the sampler; said at the first, then every 100th.
        if n == KEEP_ARMED || n % 100 == 0 {
            tracing::info!("driver catch: nvwgf2umx+{site:#x} hit {n} times: sampled every {SAMPLE:?} from now");
        }
    }
}

/// A CONTEXT on the 16-byte boundary the system's context calls and the
/// unwinder need (windows-sys's has 8).
#[repr(C, align(16))]
struct Aligned(CONTEXT);

/// The frames from `context` up, its own first: at most [`FRAMES`].
fn unwind(context: &CONTEXT) -> [u64; FRAMES] {
    let mut frames = [0u64; FRAMES];
    let mut aligned = Aligned(*context);
    let ctx = &mut aligned.0;
    for slot in frames.iter_mut() {
        let pc = ctx.Rip;
        if pc == 0 {
            break;
        }
        *slot = pc;
        let mut image = 0u64;
        // SAFETY: plain lookups and an unwind of a copied context; the stack
        // it reads is this thread's own, which is live.
        unsafe {
            let entry = RtlLookupFunctionEntry(pc, &mut image, std::ptr::null_mut());
            if entry.is_null() {
                let Some(back) = read::<u64>(ctx.Rsp as usize) else { break };
                ctx.Rip = back;
                ctx.Rsp += 8;
            } else {
                let mut data = std::ptr::null_mut();
                let mut frame = 0u64;
                RtlVirtualUnwind(UNW_FLAG_NHANDLER, image, pc, entry, ctx, &mut data, &mut frame, std::ptr::null_mut());
            }
        }
    }
    frames
}

/// `frames` as `module+offset` names.
fn frames_text(frames: &[u64]) -> String {
    frames.iter().take_while(|&&f| f != 0).map(|&f| module_named(f)).collect::<Vec<_>>().join(" < ")
}

/// `module+offset` for an address in a loaded module, else the address.
fn module_named(address: u64) -> String {
    let mut module: HMODULE = std::ptr::null_mut();
    // SAFETY: a lookup by address, with no reference taken.
    let found = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            address as *const u16,
            &mut module,
        )
    } != 0;
    if !found {
        return format!("{address:#x}");
    }
    let mut name = [0u16; 260];
    // SAFETY: a buffer of ours of the length given.
    let n = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) } as usize;
    let path = String::from_utf16_lossy(&name[..n]);
    let file = path.rsplit('\\').next().unwrap_or(&path).trim_end_matches(".dll").trim_end_matches(".DLL").to_owned();
    format!("{file}+{:#x}", address - module as u64)
}

/// Writes `byte` at `at`, code of the driver.
fn patch(at: usize, byte: u8) {
    // One at a time: two threads' protections of one page cross (one put
    // it back read-only under the other's write, which faulted).
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut old = 0;
    // SAFETY: one byte of a loaded image's code, made writable for the write
    // and put back; the instruction cache is flushed after.
    unsafe {
        if VirtualProtect(at as *const _, 1, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return;
        }
        (at as *mut u8).write_volatile(byte);
        VirtualProtect(at as *const _, 1, old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, 1);
    }
}

/// A `T` read at `at`, or `None` where it cannot be read.
fn read<T: Copy>(at: usize) -> Option<T> {
    let mut value = std::mem::MaybeUninit::<T>::uninit();
    let mut got = 0;
    // SAFETY: the system copies what can be read and says how much.
    let ok = unsafe {
        ReadProcessMemory(GetCurrentProcess(), at as *const _, value.as_mut_ptr().cast(), size_of::<T>(), &mut got)
    };
    // SAFETY: all of `T` was written.
    (ok != 0 && got == size_of::<T>()).then(|| unsafe { value.assume_init() })
}

/// `nvwgf2umx+rva` where `address` is in the driver's code, else the address.
fn named(address: u64) -> String {
    let base = BASE.load(Relaxed) as u64;
    if (base..base + 0x0600_0000).contains(&address) {
        format!("nvwgf2umx+{:#x}", address - base)
    } else {
        format!("{address:#x}")
    }
}

unsafe extern "system" fn handler(info: *mut EXCEPTION_POINTERS) -> i32 {
    const CONTINUE_SEARCH: i32 = 0;
    const CONTINUE_EXECUTION: i32 = -1;
    let base = BASE.load(Relaxed);
    // SAFETY: the system passes valid exception pointers.
    let (code, context) = unsafe { ((*(*info).ExceptionRecord).ExceptionCode, &mut *(*info).ContextRecord) };
    if base == 0 {
        return CONTINUE_SEARCH;
    }
    // The single step behind an E_INVALIDARG site's breakpoint: back on.
    if code == EXCEPTION_SINGLE_STEP {
        // The list's count written (debug register 0 hit).
        if context.Dr6 & 1 != 0 && LIST.load(Relaxed) != 0 {
            context.Dr6 = 0;
            count_written(context);
            if REARM.with(|r| r.get()) == 0 {
                return CONTINUE_EXECUTION;
            }
        }
        let site = REARM.with(|r| r.replace(0));
        if site == 0 {
            return CONTINUE_SEARCH;
        }
        patch(base + site as usize, 0xcc);
        context.EFlags &= !0x100;
        return CONTINUE_EXECUTION;
    }
    if code != EXCEPTION_BREAKPOINT {
        return CONTINUE_SEARCH;
    }
    let rip = context.Rip as usize;
    if PROBE_ON.load(Relaxed) && rip == base + PROBE {
        patch(rip, PROBE_BYTES[0]);
        let count = read::<u32>(context.Rsi as usize + 0x38);
        if LIST.compare_exchange(0, context.Rsi as usize, Relaxed, Relaxed).is_ok() {
            LAST_COUNT.store(count.unwrap_or(0), Relaxed);
        }
        tracing::info!(
            "driver probe: list {:#x} (slot {}) needs {:#x} bytes ({count:?} entries), holds {:#x}",
            context.Rsi,
            context.Rbp,
            context.Rax,
            context.Rcx
        );
        return CONTINUE_EXECUTION;
    }
    if EINVAL_ON.load(Relaxed)
        && let Some(rva) = rip.checked_sub(base).and_then(|r| u32::try_from(r).ok())
        && let Ok(i) = EINVAL.binary_search(&rva)
    {
        einval_hit(i, context);
        return CONTINUE_EXECUTION;
    }
    let Some(&site) = SITES.iter().find(|&&s| base + s == rip) else {
        return CONTINUE_SEARCH;
    };
    // The call goes back first: another thread may reach it meanwhile.
    patch(rip, CALL[0]);
    let hr = context.Rdx as u32;
    // The failed call of the batch's function: `[[[rsi+0x18]+0xd378]]+0x50`
    // (the first function's registers; the variants' may differ).
    let callee = read::<u64>(context.Rsi as usize + 0x18)
        .and_then(|p| read::<u64>(p as usize + 0xd378))
        .and_then(|object| read::<u64>(object as usize).map(|table| (object, table)))
        .and_then(|(object, table)| read::<u64>(table as usize + 0x50).map(|f| (object, table, f)));
    let callee = callee.map_or("not readable from rsi".to_owned(), |(object, table, f)| {
        format!("{} (object {object:#x}, table {})", named(f), named(table))
    });
    // The debug layer's word on the list, where it is on (`LARP_D3D12_DEBUG`).
    if let Some(host) = crate::host::host() {
        host.log_messages();
    }
    let last = LAST.with(|l| l.borrow().clone());
    if !last.is_empty() {
        tracing::error!("driver catch: this thread's last list of uploads into texture objects: {last}");
        let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        for part in last.split("host 0x").skip(1) {
            let Some(at) = part.split(' ').next().and_then(|h| usize::from_str_radix(h, 16).ok()) else { continue };
            if let Some((_, n, first)) = seen.iter().find(|(a, ..)| *a == at) {
                tracing::error!(
                    "driver catch: host {at:#x}: {n} uploads, the first {:.1} s ago",
                    first.elapsed().as_secs_f64()
                );
            }
        }
    }
    tracing::error!(
        "driver catch: nvwgf2umx+{site:#x} reports error {hr:#010x} to the runtime, raised at {}; the batch's call went to \
         {callee}; thread {}; rax {:#x} rbx {:#x} rcx {:#x} rdx {:#x} rsi {:#x} rdi {:#x} rbp {:#x} rsp {:#x} r8 {:#x} \
         r9 {:#x} r10 {:#x} r11 {:#x} r12 {:#x} r13 {:#x} r14 {:#x} r15 {:#x}",
        named(context.R9),
        // SAFETY: a plain query.
        unsafe { GetCurrentThreadId() },
        context.Rax,
        context.Rbx,
        context.Rcx,
        context.Rdx,
        context.Rsi,
        context.Rdi,
        context.Rbp,
        context.Rsp,
        context.R8,
        context.R9,
        context.R10,
        context.R11,
        context.R12,
        context.R13,
        context.R14,
        context.R15,
    );
    say_writers();
    // The E_INVALIDARG sites hit last, newest first: the failed check.
    if EINVAL_ON.load(Relaxed) {
        let latest: Vec<Hit> = LATEST.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().copied().collect();
        tracing::error!("driver catch: the {} latest E_INVALIDARG sites hit, newest first:", latest.len());
        for hit in &latest {
            tracing::error!(
                "driver catch:   {:.1} ms ago, thread {}: nvwgf2umx+{:#x} (hit {}) from {}",
                hit.at.elapsed().as_secs_f64() * 1000.0,
                hit.thread,
                hit.site,
                EINVAL.binary_search(&hit.site).map_or(0, |i| HITS[i].load(Relaxed)),
                frames_text(&hit.frames)
            );
        }
    }
    // Last, and only where asked: the dump's writing can wait forever on a
    // lock a stopped thread holds (one run hung in it).
    if std::env::var("LARP_UMD_DUMP").as_deref() == Ok("1") {
        let dump = write_dump(info);
        tracing::error!("driver catch: {dump}");
    }
    CONTINUE_EXECUTION
}

/// Writes a minidump of the process at the exception `info` of this thread
/// beside the run logs, from a thread of its own; what was written, or why
/// not.
fn write_dump(info: *mut EXCEPTION_POINTERS) -> String {
    let dir = std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("larp").join("logs"));
    let Some(dir) = dir else { return "no minidump: no LOCALAPPDATA".to_owned() };
    // SAFETY: the system's exception pointers, valid while the handler runs.
    let rip = unsafe { (*(*info).ContextRecord).Rip } as usize;
    let path = dir.join(format!("umd-catch-{}-{:x}.dmp", std::process::id(), rip.saturating_sub(BASE.load(Relaxed))));
    let file = match std::fs::File::create(&path) {
        Ok(f) => f,
        Err(e) => return format!("no minidump: {} ({e})", path.display()),
    };
    // SAFETY: a plain query.
    let thread = unsafe { GetCurrentThreadId() };
    let pointers = info as usize;
    let written = std::thread::scope(|s| {
        s.spawn(|| {
            use std::os::windows::io::AsRawHandle;
            let exception = MINIDUMP_EXCEPTION_INFORMATION {
                ThreadId: thread,
                ExceptionPointers: pointers as *mut EXCEPTION_POINTERS,
                ClientPointers: 0,
            };
            // SAFETY: this process, an open file of ours, and the exception
            // of a thread waiting on this one.
            unsafe {
                MiniDumpWriteDump(
                    GetCurrentProcess(),
                    GetCurrentProcessId(),
                    file.as_raw_handle() as HANDLE,
                    MiniDumpWithDataSegs | MiniDumpWithIndirectlyReferencedMemory | MiniDumpWithThreadInfo,
                    &exception,
                    std::ptr::null(),
                    std::ptr::null(),
                ) != 0
            }
        })
        .join()
        .unwrap_or(false)
    });
    if written {
        format!("minidump {}", path.display())
    } else {
        format!("no minidump: {} ({})", path.display(), std::io::Error::last_os_error())
    }
}
