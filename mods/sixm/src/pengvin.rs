//! sixm as a PengVIn mod: PengVIn (a native Linux runner of the title) loads
//! `libsixm.so` and calls [`pengvin_mod_entry`] with its host API (ABI 1,
//! `crates/pengvin-mod/include/pengvin_mod.h` in PengVIn). This builds the
//! `larp_mod_api` v4 table on that API and starts sixm as the Windows hosts
//! do: on the title's script thread, at its first tick.
//!
//! `SIXM_PENGVIN=0` refuses the load. Commands (`mod sixm …`, as in larp's
//! control file) are lines of `sixm-control.txt` in the mod's data folder;
//! the answers go to `sixm-control.log` beside it.

use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use larp_mod_api::{Api, CommandFn, RawPad, RawRow, ScriptStartFn, TickFn, VERSION};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Utf8 {
    data: *const u8,
    len: usize,
}

impl Utf8 {
    fn of(s: &str) -> Self {
        Utf8 { data: s.as_ptr(), len: s.len() }
    }
    fn text(self) -> String {
        if self.data.is_null() {
            return String::new();
        }
        // SAFETY: the host's borrowed view, read during the entry call.
        String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(self.data, self.len) }).into_owned()
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Natives {
    resolve: extern "C" fn(Utf8) -> u64,
    exists: extern "C" fn(u64) -> bool,
    invoke: extern "C" fn(u64, *const u64, usize, *mut u64, usize) -> bool,
    on_script_thread: extern "C" fn() -> bool,
    script_thread: extern "C" fn() -> usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Memory {
    read: extern "C" fn(usize, *mut u8, usize) -> bool,
    write: extern "C" fn(usize, *const u8, usize) -> bool,
    is_readable: extern "C" fn(usize, usize) -> bool,
    find_pattern: usize,
    call_win64: usize,
    title_tls_block: extern "C" fn() -> usize,
    win32_tid: extern "C" fn() -> u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MemoryExt {
    ctx: usize,
    run_guarded: usize,
    current_script_thread: usize,
    register_script_observer: usize,
    unregister_script_observer: usize,
    patch_live: Option<extern "C" fn(usize, usize, *const u8, *const u8, usize) -> bool>,
    output_size: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Pad {
    buttons: u32,
    left_trigger: f32,
    right_trigger: f32,
    left_x: f32,
    left_y: f32,
    right_x: f32,
    right_y: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Input {
    ctx: usize,
    focus: usize,
    block_title: extern "C" fn(usize, u32),
    is_key_down: extern "C" fn(u8) -> bool,
    pad_state: extern "C" fn(u32, *mut Pad) -> bool,
    pad_vendor: usize,
    pointer_pos: usize,
    set_cursor_visible: usize,
    window_focused: extern "C" fn() -> bool,
}

/// `pengvin_host_api_t` up to `memory_ext` (ABI 1.1); the rest we don't use.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostApi {
    abi_version: u32,
    size: u32,
    title_base: usize,
    title_image_size: u32,
    title_timestamp: u32,
    mod_id: Utf8,
    data_dir: Utf8,
    ctx: usize,
    log: extern "C" fn(usize, u8, Utf8),
    toast: extern "C" fn(usize, Utf8, u32),
    actions: [usize; 2],
    config: [usize; 14],
    natives: Natives,
    memory: Memory,
    hooks: [usize; 8],
    input: Input,
    audio: [usize; 22],
    events: [usize; 4],
    world: [usize; 7],
    mod_dir: Utf8,
    actions_ext: [usize; 4],
    memory_ext: MemoryExt,
}

#[repr(C)]
pub struct Callbacks {
    size: u32,
    user: usize,
    tick: Option<extern "C" fn(usize, u32, f64, bool)>,
    overlay: usize,
    on_key: Option<extern "C" fn(usize, u8, bool, u16, u8) -> bool>,
    on_mouse: usize,
    on_gamepad: usize,
    shutdown: Option<extern "C" fn(usize)>,
}

// SAFETY: a copy of the host's table: function pointers and views of
// strings it keeps for the process's life; nothing in it is ours to mutate.
unsafe impl Send for HostApi {}
unsafe impl Sync for HostApi {}

const ABI: u32 = 1;
/// The title build sixm's addresses are for (1.0.2.1).
const TIMESTAMP: u32 = 0x6AF7_83D4;
const BLOCK_ALL: u32 = 1 | 4 | 8; // keyboard, every pad button, mouse
const SHIFT: u8 = 1 << 1;

static HOST: OnceLock<HostApi> = OnceLock::new();
static DATA: OnceLock<(PathBuf, CString)> = OnceLock::new();
static START: OnceLock<Instant> = OnceLock::new();
static STARTED: AtomicBool = AtomicBool::new(false);
static TICKS: AtomicU64 = AtomicU64::new(0);
static CAPTURE: AtomicBool = AtomicBool::new(false);
static WANT_TEXT: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct State {
    ticks: Vec<(TickFn, usize)>,
    unloads: Vec<(TickFn, usize)>,
    commands: HashMap<String, (CommandFn, usize)>,
    down: Vec<bool>,
    pressed: Vec<bool>,
    pad: RawPad,
    pad_pressed: u32,
    typed: Vec<u32>,
    replies: Vec<String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

thread_local! {
    /// Set while our tick or a command runs: natives may be called then.
    static IN_TICK: Cell<bool> = const { Cell::new(false) };
}

fn state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    f(s.get_or_insert_with(|| State { down: vec![false; 256], pressed: vec![false; 256], ..State::default() }))
}

fn host() -> Option<&'static HostApi> {
    HOST.get()
}

/// The first `max` bytes of `s` at a character boundary: PengVIn drops a log
/// line over 8192 bytes and a toast over 1024 whole.
fn cut(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn say(level: u8, line: &str) {
    if let Some(h) = host() {
        (h.log)(h.ctx, level, Utf8::of(cut(line, 8000)));
    }
}

fn text(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: by the mod ABI, a NUL-ended string.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// Whether the host gives what we need: ABI 1 with `memory_ext` (1.1).
fn fits(abi: u32, size: u32) -> bool {
    abi == ABI && size as usize >= std::mem::size_of::<HostApi>()
}

/// # Safety
/// Called by PengVIn with its host API and our callbacks to fill.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pengvin_mod_entry(api: *const HostApi, callbacks: *mut Callbacks) -> bool {
    if api.is_null() || callbacks.is_null() {
        return false;
    }
    // SAFETY: by the ABI, the header is readable.
    let (abi, size) = unsafe { ((*api).abi_version, (*api).size) };
    if !fits(abi, size) {
        return false;
    }
    // SAFETY: as big as we read, per `fits`.
    let h = unsafe { *api };
    let say_now = |line: &str| (h.log)(h.ctx, 1, Utf8::of(line));
    if std::env::var("SIXM_PENGVIN").is_ok_and(|v| v.trim() == "0") {
        say_now("sixm: not started (SIXM_PENGVIN=0)");
        return false;
    }
    if h.title_timestamp != TIMESTAMP {
        say_now(&format!("sixm: title build {:08x} is not 1.0.2.1 ({TIMESTAMP:08x}); not started", h.title_timestamp));
        return false;
    }
    let dir = PathBuf::from(h.data_dir.text());
    let _ = std::fs::create_dir_all(&dir);
    let Ok(c) = CString::new(dir.to_string_lossy().into_owned()) else { return false };
    let _ = DATA.set((dir, c));
    let _ = HOST.set(h);
    let _ = START.set(Instant::now());
    crate::platform::set_title(h.title_base, h.title_image_size as usize, crate::platform::Host {
        patch: h.memory_ext.patch_live.map(|_| patch as fn(usize, &[u8], &[u8]) -> bool),
        thread_id: Some(|| host().map_or(0, |h| (h.memory.win32_tid)())),
        read: Some(|at, out, len| host().is_some_and(|h| (h.memory.read)(at, out, len))),
        write: Some(|at, data, len| host().is_some_and(|h| (h.memory.write)(at, data, len))),
    });
    // SAFETY: by the ABI, ours to fill.
    let cb = unsafe { &mut *callbacks };
    cb.tick = Some(tick);
    cb.on_key = Some(on_key);
    cb.shutdown = Some(shutdown);
    say(2, "sixm: loaded; starts at the first script tick");
    true
}

fn patch(at: usize, expected: &[u8], new: &[u8]) -> bool {
    host().and_then(|h| h.memory_ext.patch_live.map(|f| (h, f)))
        .is_some_and(|(h, f)| f(h.memory_ext.ctx, at, expected.as_ptr(), new.as_ptr(), new.len()))
}

extern "C" fn tick(_: usize, _frame: u32, _dt: f64, _ready: bool) {
    let Some(h) = host() else { return };
    IN_TICK.with(|t| t.set(true));
    if !STARTED.swap(true, Ordering::AcqRel) {
        crate::larp_mod_main(&API);
    }
    read_input(h);
    if CAPTURE.load(Ordering::Relaxed) {
        (h.input.block_title)(h.input.ctx, BLOCK_ALL);
    }
    let ticks = state(|s| s.ticks.clone());
    for (f, user) in ticks {
        f(user as *mut c_void);
    }
    run_commands();
    TICKS.fetch_add(1, Ordering::Relaxed);
    IN_TICK.with(|t| t.set(false));
}

fn read_input(h: &HostApi) {
    let focused = (h.input.window_focused)();
    let mut pad = Pad::default();
    let connected = focused && (h.input.pad_state)(0, &mut pad);
    state(|s| {
        for vk in 1..256usize {
            let down = focused && (h.input.is_key_down)(vk as u8);
            s.pressed[vk] = down && !s.down[vk];
            s.down[vk] = down;
        }
        let buttons = if connected { pad.buttons } else { 0 };
        s.pad_pressed = buttons & !s.pad.buttons;
        s.pad = RawPad {
            connected: u32::from(connected),
            buttons,
            left_trigger: pad.left_trigger,
            right_trigger: pad.right_trigger,
            left_x: pad.left_x,
            left_y: pad.left_y,
            right_x: pad.right_x,
            right_y: pad.right_y,
        };
    });
}

/// The character a key gives, for a text box: letters, digits, the usual
/// punctuation of a US layout, and the editing keys.
fn typed_char(vk: u8, shift: bool) -> Option<char> {
    Some(match vk {
        0x41..=0x5A => if shift { vk as char } else { (vk as char).to_ascii_lowercase() },
        0x30..=0x39 if !shift => vk as char,
        0x30..=0x39 => b")!@#$%^&*("[(vk - 0x30) as usize] as char,
        0x20 => ' ',
        0x0D => '\r',
        0x08 => '\u{8}',
        0x1B => '\u{1b}',
        0x09 => '\t',
        0xBA => if shift { ':' } else { ';' },
        0xBB => if shift { '+' } else { '=' },
        0xBC => if shift { '<' } else { ',' },
        0xBD => if shift { '_' } else { '-' },
        0xBE => if shift { '>' } else { '.' },
        0xBF => if shift { '?' } else { '/' },
        0xDE => if shift { '"' } else { '\'' },
        _ => return None,
    })
}

extern "C" fn on_key(_: usize, vk: u8, down: bool, _repeats: u16, modifiers: u8) -> bool {
    if !down || !WANT_TEXT.load(Ordering::Relaxed) {
        return false;
    }
    if let Some(c) = typed_char(vk, modifiers & SHIFT != 0) {
        state(|s| s.typed.push(c as u32));
    }
    CAPTURE.load(Ordering::Relaxed)
}

extern "C" fn shutdown(_: usize) {
    let unloads = state(|s| std::mem::take(&mut s.unloads));
    for (f, user) in unloads.into_iter().rev() {
        f(user as *mut c_void);
    }
}

/// Lines of `sixm-control.txt`, as larp's control file takes them
/// (`mod sixm status` or `sixm status`), run at most once each.
fn run_commands() {
    let Some((dir, _)) = DATA.get() else { return };
    if TICKS.load(Ordering::Relaxed) % 15 != 0 {
        return;
    }
    let path = dir.join("sixm-control.txt");
    let Ok(all) = std::fs::read_to_string(&path) else { return };
    if all.trim().is_empty() {
        return;
    }
    let _ = std::fs::write(&path, b"");
    for line in all.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let line = line.strip_prefix("mod ").unwrap_or(line);
        let (name, args) = line.split_once(' ').unwrap_or((line, ""));
        let found = state(|s| s.commands.get(name).copied());
        let mut out = format!("> {line}\n");
        match found {
            Some((f, user)) => {
                let args = CString::new(args).unwrap_or_default();
                f(args.as_ptr(), user as *mut c_void);
                for r in state(|s| std::mem::take(&mut s.replies)) {
                    out.push_str(&r);
                    out.push('\n');
                }
            }
            None => out.push_str(&format!("no command {name}\n")),
        }
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("sixm-control.log")) {
            let _ = f.write_all(out.as_bytes());
        }
    }
}

extern "C" fn api_log(module: *const c_char, line: *const c_char) {
    say(2, &format!("[{}] {}", text(module), text(line)));
}
extern "C" fn api_on_tick(f: TickFn, user: *mut c_void) {
    state(|s| s.ticks.push((f, user as usize)));
}
extern "C" fn api_invoke(hash: u64, args: *const u64, count: u32, result: *mut u64) -> bool {
    let Some(h) = host() else { return false };
    if !IN_TICK.with(Cell::get) || count > 32 || (count > 0 && args.is_null()) {
        return false;
    }
    let mut out = [0u64; 16];
    let ok = (h.natives.invoke)(hash, args, count as usize, out.as_mut_ptr(), out.len());
    if ok && !result.is_null() {
        // SAFETY: by the ABI, four writable result slots.
        unsafe { std::ptr::copy_nonoverlapping(out.as_ptr(), result, 4) };
    }
    ok
}
extern "C" fn api_key_pressed(vk: u32) -> bool {
    state(|s| s.pressed.get(vk as usize).copied().unwrap_or(false))
}
extern "C" fn api_key_down(vk: u32) -> bool {
    state(|s| s.down.get(vk as usize).copied().unwrap_or(false))
}
extern "C" fn api_native_exists(hash: u64) -> bool {
    host().is_some_and(|h| (h.natives.exists)(hash))
}
extern "C" fn api_tick_count() -> u64 {
    TICKS.load(Ordering::Relaxed)
}
extern "C" fn api_on_command(name: *const c_char, f: CommandFn, user: *mut c_void) {
    let name = text(name);
    state(|s| s.commands.insert(name, (f, user as usize)));
}
extern "C" fn api_reply(line: *const c_char) {
    let line = text(line);
    state(|s| s.replies.push(line));
}
/// No panels: sixm's own UI is drawn by sixm-egui, which has no Linux
/// painter yet; the notices go to PengVIn's toasts.
extern "C" fn api_show_panel(_: u32, _: u16, _: *const RawRow, _: u32) -> bool {
    false
}
extern "C" fn api_hide_panel(_: u32) {}
extern "C" fn api_notify(line: *const c_char, ms: u32) {
    if let Some(h) = host() {
        let line = text(line);
        (h.toast)(h.ctx, Utf8::of(cut(&line, 1000)), ms);
    }
}
extern "C" fn api_capture_input(on: bool) {
    CAPTURE.store(on, Ordering::Relaxed);
}
extern "C" fn api_pad(out: *mut RawPad) -> bool {
    let p = state(|s| s.pad);
    if !out.is_null() {
        // SAFETY: by the ABI, a writable RawPad.
        unsafe { out.write(p) };
    }
    p.connected != 0
}
extern "C" fn api_pad_pressed(buttons: u32) -> bool {
    state(|s| s.pad_pressed & buttons != 0)
}
extern "C" fn api_data_dir() -> *const c_char {
    DATA.get().map_or(c"".as_ptr(), |(_, c)| c.as_ptr())
}
extern "C" fn api_on_unload(f: TickFn, user: *mut c_void) {
    state(|s| s.unloads.push((f, user as usize)));
}
extern "C" fn api_seconds() -> f64 {
    START.get().map_or(0.0, |s| s.elapsed().as_secs_f64())
}
/// PengVIn has no script-start filter for mods: every start goes ahead.
extern "C" fn api_on_script_start(_: ScriptStartFn, _: *mut c_void) {}
extern "C" fn api_bare_content(_: bool) {}
extern "C" fn api_want_text(on: bool) {
    WANT_TEXT.store(on, Ordering::Relaxed);
    if !on {
        state(|s| s.typed.clear());
    }
}
extern "C" fn api_typed(out: *mut u32, max: u32) -> u32 {
    if out.is_null() {
        return 0;
    }
    state(|s| {
        let n = s.typed.len().min(max as usize);
        // SAFETY: by the ABI, `max` writable slots.
        unsafe { std::ptr::copy_nonoverlapping(s.typed.as_ptr(), out, n) };
        s.typed.drain(..n);
        n as u32
    })
}

static API: Api = Api {
    size: std::mem::size_of::<Api>() as u32,
    version: VERSION,
    log: api_log,
    on_tick: api_on_tick,
    invoke: api_invoke,
    key_pressed: api_key_pressed,
    key_down: api_key_down,
    native_exists: api_native_exists,
    tick_count: api_tick_count,
    on_command: api_on_command,
    reply: api_reply,
    show_panel: api_show_panel,
    hide_panel: api_hide_panel,
    notify: api_notify,
    capture_input: api_capture_input,
    pad: api_pad,
    pad_pressed: api_pad_pressed,
    data_dir: api_data_dir,
    on_unload: api_on_unload,
    seconds: api_seconds,
    on_script_start: api_on_script_start,
    bare_content: api_bare_content,
    want_text: api_want_text,
    typed: api_typed,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    /// The offsets PengVIn's own `pengvin-mod` crate checks (`src/lib.rs`).
    #[test]
    fn the_host_table_matches_pengvins_layout() {
        assert_eq!(offset_of!(HostApi, title_base), 8);
        assert_eq!(offset_of!(HostApi, mod_id), 24);
        assert_eq!(offset_of!(HostApi, data_dir), 40);
        assert_eq!(offset_of!(HostApi, ctx), 56);
        assert_eq!(offset_of!(HostApi, log), 64);
        assert_eq!(offset_of!(HostApi, toast), 72);
        assert_eq!(offset_of!(HostApi, natives), 208);
        assert_eq!(offset_of!(HostApi, memory), 248);
        assert_eq!(offset_of!(HostApi, hooks), 304);
        assert_eq!(offset_of!(HostApi, input), 368);
        assert_eq!(offset_of!(HostApi, mod_dir), 704);
        assert_eq!(offset_of!(HostApi, memory_ext), 752);
        assert_eq!(size_of::<HostApi>(), 808);
        assert_eq!(size_of::<Pad>(), 28);
        assert_eq!(size_of::<Callbacks>(), 64);
        assert_eq!(offset_of!(MemoryExt, patch_live), 40);
    }

    #[test]
    fn older_or_other_hosts_are_refused() {
        assert!(fits(1, 1216));
        assert!(fits(1, 808));
        assert!(!fits(1, 807));
        assert!(!fits(2, 1216));
    }

    #[test]
    fn the_table_is_a_complete_v4_table() {
        assert!(larp_mod_api::Mod::new(&API, "pengvin-smoke").is_some());
    }

    #[test]
    fn long_lines_are_cut_at_a_character() {
        assert_eq!(cut("abc", 8000), "abc");
        assert_eq!(cut("aé", 2), "a");
    }

    #[test]
    fn keys_type_as_a_us_layout() {
        assert_eq!(typed_char(0x41, false), Some('a'));
        assert_eq!(typed_char(0x41, true), Some('A'));
        assert_eq!(typed_char(0x32, true), Some('@'));
        assert_eq!(typed_char(0x0D, false), Some('\r'));
        assert_eq!(typed_char(0x70, false), None);
    }
}
