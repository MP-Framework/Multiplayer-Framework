//! A trace of the natives scripts call (`LARP_SCRIPT_TRACE`): for finding
//! what a script does, by the natives it calls and their text arguments.
//!
//! The title's script interpreter calls every native from one place: the
//! native opcode does `lea rcx, [rsp+0A8h]` (the call context: +0 the
//! arguments, +10h their count), `vzeroupper`, `call r15` (the handler). A
//! stub of ours stands in for those three instructions; it hands the
//! context and the handler to [`traced_call`], which logs and calls the
//! handler.
//!
//! `LARP_SCRIPT_TRACE` names the scripts to trace by name hash, in hex,
//! comma separated (`72e73a29`), or `all`; `t<id>` adds a thread by id, `*` every thread
//! (the story's own script, which the game mode starts, not a script). Scripts are known by the thread
//! ids `world.rs` sees them start with. For each traced script the log gets
//! every native the first time it is called, then every call with a text
//! argument, up to `LINES_PER_SCRIPT` lines.
//!
//! `LARP_SCRIPT_BLOCK` (native hashes in hex, comma separated): those
//! natives are not called for traced scripts; their result is zero. For
//! finding which call does what.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// The native opcode's three instructions (title+`SITE`): `lea rcx,
/// [rsp+0A8h]`, `vzeroupper`, `call r15`.
const SITE: usize = 0x3DE_7503;
const SITE_BYTES: [u8; 14] = [0x48, 0x8D, 0x8C, 0x24, 0xA8, 0x00, 0x00, 0x00, 0xC5, 0xF8, 0x77, 0x41, 0xFF, 0xD7];
/// In the title's TLS block: the run context, whose +8 is the thread; the
/// thread's id is at +348h.
const HOLDER_AT: usize = 0x1478;
const THREAD_ID_AT: usize = 0x348;
const LINES_PER_SCRIPT: u32 = 3000;

static ON: AtomicBool = AtomicBool::new(false);
static BASE: AtomicUsize = AtomicUsize::new(0);
static START: OnceLock<Instant> = OnceLock::new();

#[derive(Default)]
struct State {
    /// `None`: every script; else the name hashes to trace.
    wanted: Option<HashSet<u32>>,
    /// Traced thread ids, and their script's name hash (0 when named by
    /// id: `t<id>` in the variable, for scripts world.rs does not see start).
    threads: HashMap<u32, u32>,
    /// Natives seen per thread, and lines logged.
    seen: HashMap<u32, HashSet<usize>>,
    lines: HashMap<u32, u32>,
    /// Natives not called for traced scripts (`LARP_SCRIPT_BLOCK`), and the
    /// (thread, handler) pairs already logged as blocked.
    blocked: HashSet<u64>,
    blocked_lines: u32,
    /// `*` in the variable: every thread, started or not.
    every_thread: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// `LARP_SCRIPT_WATCH`: natives (hashes) whose calls from any script are
/// logged whole, with their result: every argument slot, the result slots,
/// and, when the first result slot points at readable memory, the 64 bytes
/// there (natives that make entities give a box from the script's arena).
static WATCH: OnceLock<Vec<u64>> = OnceLock::new();
static WATCH_LINES: AtomicUsize = AtomicUsize::new(0);

/// Installs the trace if `LARP_SCRIPT_TRACE` is set. Before the title runs.
pub fn install(base: usize) {
    let names = std::env::var("LARP_SCRIPT_TRACE").unwrap_or_default();
    let hooked = !names.trim().is_empty()
        || std::env::var("LARP_SCRIPT_BLOCK").is_ok_and(|v| !v.trim().is_empty())
        || std::env::var("LARP_SCRIPT_HOOK").is_ok_and(|v| !v.trim().is_empty())
        || std::env::var("LARP_SCRIPT_WATCH").is_ok_and(|v| !v.trim().is_empty());
    let _ = WATCH.set(
        std::env::var("LARP_SCRIPT_WATCH")
            .unwrap_or_default()
            .split(',')
            .filter_map(|n| u64::from_str_radix(n.trim().trim_start_matches("0x"), 16).ok())
            .collect(),
    );
    if !hooked {
        return;
    }
    let wanted = if names.trim().eq_ignore_ascii_case("all") {
        None
    } else {
        Some(names.split(',').filter_map(|n| u32::from_str_radix(n.trim().trim_start_matches("0x"), 16).ok()).collect())
    };
    let threads = names.split(',').filter_map(|n| n.trim().strip_prefix('t')?.parse::<u32>().ok()).map(|id| (id, 0)).collect();
    BASE.store(base, Ordering::Relaxed);
    let blocked = std::env::var("LARP_SCRIPT_BLOCK")
        .unwrap_or_default()
        .split(',')
        .filter_map(|n| u64::from_str_radix(n.trim().trim_start_matches("0x"), 16).ok())
        .collect();
    let every_thread = names.split(',').any(|n| n.trim() == "*");
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(State { wanted, threads, blocked, every_thread, ..State::default() });
    let hook = traced_call as *const () as usize as u64;
    // lea rcx, [rsp+0B0h] (the context, past our return address); mov rdx,
    // r15; vzeroupper; sub rsp, 28h; mov rax, hook; call rax; add rsp, 28h;
    // ret. At the site rsp is 16-aligned, so after our call it is 8 off and
    // the 28h makes it aligned with the shadow space.
    let mut stub = vec![0x48, 0x8D, 0x8C, 0x24, 0xB0, 0x00, 0x00, 0x00, 0x4C, 0x89, 0xFA, 0xC5, 0xF8, 0x77, 0x48, 0x83, 0xEC, 0x28, 0x48, 0xB8];
    stub.extend_from_slice(&hook.to_le_bytes());
    stub.extend_from_slice(&[0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x28, 0xC3]);
    // SAFETY: the bytes are compared first; no title code runs yet; the
    // stub does what the three instructions did (the call through
    // `traced_call`) and keeps every register the code after needs
    // (the call clobbered the volatile ones anyway).
    match unsafe { larp_loader::call_stub(base + SITE, &SITE_BYTES, &stub) } {
        Ok(()) => {
            START.get_or_init(Instant::now);
            ON.store(true, Ordering::Release);
            tracing::info!("script trace: on for {}", names.trim());
        }
        Err(e) => tracing::warn!("script trace: not installed at title+{SITE:#x}: {e}"),
    }
}

/// The engine's "add" of the map-marker manager (title+`ADD_AT`):
/// `fn(manager, description) -> id`. Every blip, script or not, is made
/// through it. `LARP_BLIP_TRACE=1` logs each call with the description's
/// type (+8, a u16), its +10h value, the id it returns and the title
/// frames of the stack that made it.
const ADD_AT: usize = 0xD3_B910;
const ADD_ENTRY: [u8; 8] = [0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0x01];
static ADD_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static ADD_LINES: AtomicUsize = AtomicUsize::new(0);

pub fn install_blip_trace(base: usize) {
    if std::env::var("LARP_BLIP_TRACE").is_err() {
        return;
    }
    BASE.store(base, Ordering::Relaxed);
    START.get_or_init(Instant::now);
    // SAFETY: the function's first eight bytes are three whole instructions
    // with no RIP-relative operand or branch (compared first); the title
    // has not run yet.
    match unsafe { larp_loader::detour(base + ADD_AT, &ADD_ENTRY, &[], blip_add as *const () as usize, &ADD_ORIGINAL) } {
        Ok(()) => tracing::info!("blip trace: on"),
        Err(e) => tracing::warn!("blip trace: not installed at title+{ADD_AT:#x}: {e}"),
    }
}

extern "system" fn blip_add(manager: usize, description: usize) -> u32 {
    // SAFETY: the original function, with its own arguments.
    let original: extern "system" fn(usize, usize) -> u32 = unsafe { std::mem::transmute(ADD_ORIGINAL.load(Ordering::Acquire)) };
    let id = original(manager, description);
    if ADD_LINES.fetch_add(1, Ordering::Relaxed) < 400 {
        use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
        let base = BASE.load(Ordering::Relaxed);
        let mut frames = [std::ptr::null_mut(); 24];
        // SAFETY: a stack walk of this thread into our own buffer.
        let n = unsafe { RtlCaptureStackBackTrace(1, frames.len() as u32, frames.as_mut_ptr(), std::ptr::null_mut()) } as usize;
        let title: Vec<String> = frames[..n]
            .iter()
            .map(|&f| (f as usize).wrapping_sub(base))
            .filter(|&r| r < 0x0C00_0000)
            .take(10)
            .map(|r| format!("{r:x}"))
            .collect();
        // SAFETY: the description the caller passed: vtable, +8 type, +10h value.
        let (vtable, kind, value) = unsafe {
            ((description as *const usize).read(), ((description + 8) as *const u16).read(), ((description + 0x10) as *const u32).read())
        };
        let at = START.get().map_or(0.0, |s| s.elapsed().as_secs_f32());
        tracing::info!(
            "blip trace: {at:.1}s t{} add type {kind} value {value:#x} vt {:x} -> {id:#x} from {}",
            current_thread_id().unwrap_or(0),
            vtable.wrapping_sub(base),
            title.join(" ")
        );
    }
    id
}

/// `mod block` / `mod unblock`: a native no script may call from now on
/// (its result is zero), or may again. Needs the hook in (any of
/// `LARP_SCRIPT_TRACE`, `LARP_SCRIPT_BLOCK`, `LARP_SCRIPT_HOOK`).
pub fn set_blocked(native: u64, on: bool) -> Result<(), String> {
    if !ON.load(Ordering::Relaxed) {
        return Err("the native hook is not in this run (start with LARP_SCRIPT_HOOK=1)".into());
    }
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = g.as_mut() else { return Err("no state".into()) };
    if on {
        s.blocked.insert(native);
    } else {
        s.blocked.remove(&native);
    }
    Ok(())
}

pub fn blocked_list() -> String {
    let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let all: Vec<String> = g.as_ref().map(|s| s.blocked.iter().map(|n| format!("{n:016X}")).collect()).unwrap_or_default();
    if all.is_empty() { "none".into() } else { all.join(", ") }
}

/// A script started (from world.rs): traced if it is wanted.
pub fn started(hash: u32, id: u32) {
    if !ON.load(Ordering::Relaxed) || id == 0 {
        return;
    }
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = g.as_mut() else { return };
    if s.wanted.as_ref().is_none_or(|w| w.contains(&hash)) {
        s.threads.insert(id, hash);
        tracing::info!("script trace: tracing {hash:08x} (thread {id})");
    }
}

fn current_thread_id() -> Option<u32> {
    let block = crate::hooks::title_tls_block();
    if block == 0 {
        return None;
    }
    // SAFETY: the title's TLS block of this thread and the run context the
    // interpreter put there for the native it is calling.
    unsafe {
        let context = ((block + HOLDER_AT) as *const usize).read();
        if context == 0 {
            return None;
        }
        let thread = ((context + 8) as *const usize).read();
        if thread == 0 {
            return None;
        }
        Some(((thread + THREAD_ID_AT) as *const u32).read())
    }
}

/// Text at `p`, if it is readable memory holding 3 to 120 printable bytes
/// and a terminator.
fn text_at(p: u64) -> Option<String> {
    use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery};
    if !(0x10000..0x7FFF_FFFF_0000).contains(&p) {
        return None;
    }
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a query of our own address space.
    if unsafe { VirtualQuery(p as *const _, &mut info, std::mem::size_of_val(&info)) } == 0 {
        return None;
    }
    if info.State != MEM_COMMIT || info.Protect & (PAGE_NOACCESS | PAGE_GUARD) != 0 || info.Protect == 0 {
        return None;
    }
    let end = info.BaseAddress as u64 + info.RegionSize as u64;
    let mut out = Vec::new();
    for i in 0..121u64 {
        if p + i >= end {
            return None;
        }
        // SAFETY: committed, readable memory (checked above).
        let b = unsafe { ((p + i) as *const u8).read() };
        if b == 0 {
            break;
        }
        if !(0x20..0x7F).contains(&b) {
            return None;
        }
        out.push(b);
    }
    (out.len() >= 3 && out.len() <= 120).then(|| String::from_utf8_lossy(&out).into_owned())
}

/// In place of the native opcode's call: logs it for a traced script, then
/// calls the handler with the context, as the opcode did.
extern "system" fn traced_call(context: *mut u64, handler: usize) {
    if ON.load(Ordering::Relaxed) && log_call(context, handler) {
        return;
    }
    if WATCH.get().is_some_and(|w| !w.is_empty())
        && let Some(native) = crate::mods::native_of_handler(handler)
        && WATCH.get().is_some_and(|w| w.contains(&native))
    {
        watched_call(context, handler, native);
        return;
    }
    // SAFETY: the handler and context the interpreter was about to call.
    let call: extern "system" fn(*mut u64) = unsafe { std::mem::transmute(handler) };
    call(context);
}

/// Calls a watched native and logs it whole (see [`WATCH`]).
fn watched_call(context: *mut u64, handler: usize, native: u64) {
    // SAFETY: the interpreter's call context: +0 the arguments, +8 the
    // result slots, +10h the argument count.
    let (args, result, count) = unsafe { (context.read() as *const u64, context.add(1).read() as *const u64, (context.add(2) as *const u32).read()) };
    // SAFETY: `count` arguments at `args`.
    let values: Vec<String> = (0..count.min(32) as usize).map(|i| format!("{:#x}", unsafe { args.add(i).read() })).collect();
    // SAFETY: the handler and context the interpreter was about to call.
    let call: extern "system" fn(*mut u64) = unsafe { std::mem::transmute(handler) };
    call(context);
    if WATCH_LINES.fetch_add(1, Ordering::Relaxed) >= 400 {
        return;
    }
    let id = current_thread_id().unwrap_or(0);
    // SAFETY: four result slots at `result`, as the interpreter gives.
    let out: Vec<u64> = if result.is_null() { Vec::new() } else { (0..4).map(|i| unsafe { result.add(i).read() }).collect() };
    let boxed = out.first().copied().filter(|&p| p >= 0x10000 && p % 8 == 0 && crate::mods::readable_pub(p as usize, 64)).map(|p| {
        // SAFETY: checked readable above.
        let bytes: Vec<String> = (0..8).map(|i| format!("{:016x}", unsafe { ((p as usize + 8 * i) as *const u64).read() })).collect();
        format!(" box at {p:#x}: {}", bytes.join(" "))
    });
    let at = START.get().map_or(0.0, |s| s.elapsed().as_secs_f32());
    tracing::info!(
        "script watch: {at:.1}s t{id} {}({}) -> [{}]{}",
        crate::mods::native_name_pub(native),
        values.join(", "),
        out.iter().map(|v| format!("{v:#x}")).collect::<Vec<_>>().join(", "),
        boxed.unwrap_or_default()
    );
}

/// Logs a traced script's call; true if the native is blocked for it
/// (`LARP_SCRIPT_BLOCK`): then it is not called and its result is zero.
fn log_call(context: *mut u64, handler: usize) -> bool {
    let id = current_thread_id().unwrap_or(0);
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = g.as_mut() else { return false };
    let native = if s.blocked.is_empty() { None } else { crate::mods::native_of_handler(handler) };
    if native.is_some_and(|n| s.blocked.contains(&n)) {
        // SAFETY: the interpreter's call context: +0 the arguments, +8 the
        // result slot, +10h the argument count.
        unsafe {
            let (args, count) = (context.read() as *const u64, (context.add(2) as *const u32).read());
            let values: Vec<String> = (0..count.min(12) as usize).map(|i| format!("{:#x}", args.add(i).read())).collect();
            let result = context.add(1).read() as *mut u64;
            if !result.is_null() {
                result.write(0);
            }
            if s.blocked_lines < 300 {
                s.blocked_lines += 1;
                let at = START.get().map_or(0.0, |s| s.elapsed().as_secs_f32());
                tracing::info!("script trace: {at:.1}s t{id} blocked {:016X}({})", native.unwrap_or(0), values.join(", "));
            }
        }
        return true;
    }
    if s.every_thread && id != 0 && !s.threads.contains_key(&id) {
        s.threads.insert(id, 0);
    }
    let Some(&hash) = s.threads.get(&id) else { return false };
    let lines = s.lines.entry(id).or_default();
    if *lines >= LINES_PER_SCRIPT {
        return false;
    }
    // SAFETY: the interpreter's call context: +0 the arguments, +10h
    // their count.
    let (args, count) = unsafe { (context.read() as *const u64, (context.add(2) as *const u32).read()) };
    let values: Vec<u64> = (0..count.min(8) as usize)
        // SAFETY: `count` arguments at `args`.
        .map(|i| unsafe { args.add(i).read() })
        .collect();
    let texts: Vec<String> = values.iter().filter_map(|&v| text_at(v)).collect();
    let first = s.seen.entry(id).or_default().insert(handler);
    if !first && texts.is_empty() {
        return false;
    }
    *lines += 1;
    let base = BASE.load(Ordering::Relaxed);
    let name = match crate::mods::native_of_handler(handler) {
        Some(hash) => format!("{}@{:x}", crate::mods::native_name_pub(hash), handler.wrapping_sub(base)),
        None => format!("title+{:#x}", handler.wrapping_sub(base)),
    };
    let at = START.get().map_or(0.0, |s| s.elapsed().as_secs_f32());
    let shown: Vec<String> = values.iter().map(|v| format!("{v:#x}")).collect();
    tracing::info!(
        "script trace: {at:.1}s t{id} {hash:08x} {}{name}({}){}",
        if first { "" } else { "again " },
        shown.join(", "),
        if texts.is_empty() { String::new() } else { format!(" text {texts:?}") }
    );
    false
}
