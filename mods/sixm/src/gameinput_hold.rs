//! Keeps a pad that sixm reads from HID (`hid_pad`) from the game while sixm
//! holds the input.
//!
//! `game_input` keeps the runner's XInput reads at rest while sixm holds the
//! input, and `sdl_pad` its SDL3 reads. A runner that reads a PlayStation pad
//! from HID itself uses neither, so a menu press on such a pad also moved the
//! game. Every runner hands the game its pads through the GameInput object
//! the game imports (`GameInputCreate`, gameinput.dll); so sixm asks that
//! object for a gamepad reading, and stands a filter in the reading's table
//! for `IGameInputReading::GetGamepadState`. While a HID pad is the one sixm
//! uses, the filter shows the game the pad at rest when sixm holds the input,
//! and leaves out a sixm shortcut's button while its modifier is held, as
//! `sdl_pad` does. Otherwise it hands on what the runner gave.
//!
//! The entry points into a gate (`call_gate`), as `sdl_pad`'s do, so sixm can
//! unload safely. Found the way Kerosene's `src/pads.cpp` finds it
//! (https://github.com/ACDevkit/Kerosene, by ACDevkit and the Kerosene
//! contributors, MIT: see `mods/sixm/KEROSENE-LICENSE`): the title's import of gameinput.dll, or, where the runner has
//! pointed the import directory at its empty end after binding, the import
//! entry found by the DLL's name.
//!
//! GameInput's layout (GDK GameInput.h, v0): `IGameInput` slot 4
//! `GetCurrentReading(kind, device, reading**)`; `IGameInputReading` slot 2
//! `Release`, 22 `GetGamepadState(state*) -> bool`; the gamepad state is the
//! buttons (the same bits as `larp_mod_api::pad`), then the triggers and the
//! sticks as floats.

use std::sync::atomic::{AtomicBool, Ordering};

/// `GameInputGamepadState`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct GamepadState {
    pub buttons: u32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
}

/// What the game is to see of `state`: at rest while sixm holds the input,
/// else without the buttons `kept` names (a sixm shortcut's).
pub(crate) fn for_game(
    state: GamepadState,
    held: bool,
    kept: impl FnOnce(u32) -> u32,
) -> GamepadState {
    if held {
        return GamepadState::default();
    }
    let mut out = state;
    out.buttons &= !kept(state.buttons);
    out
}

/// Whether the pad sixm uses now is one it reads from HID: only then does
/// the filter change anything.
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_active(on: bool) {
    ACTIVE.store(on, Ordering::Release);
}
pub(crate) fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

/// Reads of a module's image, inside its extent.
pub(crate) trait Image {
    fn size(&self) -> usize;
    fn bytes(&self, offset: usize, len: usize) -> Option<&[u8]>;
    fn u16_at(&self, offset: usize) -> Option<u16> {
        self.bytes(offset, 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32_at(&self, offset: usize) -> Option<u32> {
        self.bytes(offset, 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64_at(&self, offset: usize) -> Option<u64> {
        self.bytes(offset, 8)
            .map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])))
    }
}

impl Image for &[u8] {
    fn size(&self) -> usize {
        self.len()
    }
    fn bytes(&self, offset: usize, len: usize) -> Option<&[u8]> {
        self.get(offset..offset.checked_add(len)?)
    }
}

/// A NUL-ended name at `offset`, of at most 256 bytes.
fn name_at(image: &impl Image, offset: usize) -> Option<&[u8]> {
    let most = image.size().checked_sub(offset)?.min(256);
    let bytes = image.bytes(offset, most)?;
    bytes.iter().position(|&b| b == 0).map(|end| &bytes[..end])
}

/// The address the title's import of `GameInputCreate` was bound to, if it
/// lies outside the image (the runner's own function): `base` is where the
/// image is mapped.
pub(crate) fn create_import(image: &impl Image, base: usize) -> Option<usize> {
    if image.u16_at(0)? != 0x5A4D {
        return None;
    }
    let pe = image.u32_at(0x3C)? as usize;
    if image.u32_at(pe)? != 0x4550 {
        return None;
    }
    let optional = pe + 24;
    if image.u16_at(optional)? != 0x20B {
        return None;
    }
    let bound = |entry: usize| -> Option<usize> {
        let target = image.u64_at(entry)? as usize;
        let outside = target != 0 && (target < base || target >= base + image.size());
        (outside && target >> 63 == 0).then_some(target)
    };
    // The import directory.
    let directory = image.u32_at(optional + 120)? as usize;
    let mut descriptor = directory;
    while directory != 0 {
        let names = image.u32_at(descriptor)? as usize;
        let dll = image.u32_at(descriptor + 12)? as usize;
        let entries = image.u32_at(descriptor + 16)? as usize;
        if dll == 0 || entries == 0 {
            break;
        }
        descriptor += 20;
        if !name_at(image, dll).is_some_and(|n| n.eq_ignore_ascii_case(b"gameinput.dll")) {
            continue;
        }
        for i in 0..64 {
            let entry = entries + i * 8;
            if image.u64_at(entry)? == 0 {
                break;
            }
            let wanted = if names == 0 {
                // No names: GameInputCreate is gameinput.dll's only export.
                true
            } else {
                let thunk = image.u64_at(names + i * 8)?;
                if thunk >> 63 == 1 {
                    thunk & 0xFFFF == 1
                } else {
                    name_at(image, thunk as usize + 2) == Some(b"GameInputCreate".as_slice())
                }
            };
            if wanted {
                return bound(entry);
            }
        }
        return None;
    }
    // Some runners point the directory at its empty end once they have bound
    // the imports; the entries are still there. Find gameinput.dll's by its
    // name: the 20-byte entry whose name field (at 12) holds the name's place.
    let sections = image.u16_at(pe + 6)? as usize;
    let first = optional + image.u16_at(pe + 20)? as usize;
    for s in 0..sections {
        let header = first + s * 40;
        let (len, at, flags) = (
            image.u32_at(header + 8)? as usize,
            image.u32_at(header + 12)? as usize,
            image.u32_at(header + 36)?,
        );
        // Readable data, not code.
        if flags & 0x2000_0000 != 0 || flags & 0x4000_0000 == 0 || at >= image.size() {
            continue;
        }
        let len = len.min(image.size() - at);
        let Some(data) = image.bytes(at, len) else {
            continue;
        };
        let name = b"GameInput.dll\0";
        let mut from = 0;
        while let Some(i) = data[from..]
            .windows(name.len())
            .position(|w| w.eq_ignore_ascii_case(name))
        {
            let place = (at + from + i) as u32;
            from += i + 1;
            let mut j = 12;
            while j + 8 <= data.len() {
                if u32::from_le_bytes([data[j], data[j + 1], data[j + 2], data[j + 3]]) == place {
                    let entries = image.u32_at(at + j + 4)? as usize;
                    if entries != 0 && entries < image.size() {
                        return bound(entries);
                    }
                }
                j += 4;
            }
        }
    }
    None
}

#[cfg(windows)]
pub use win::{take_note, tick, uninstall};

#[cfg(not(windows))]
pub fn tick() {}
#[cfg(not(windows))]
pub fn uninstall() {}
#[cfg(not(windows))]
pub fn take_note() -> Option<String> {
    None
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    use crate::call_gate::Gate;

    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW,
    };
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
        PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE,
        PAGE_WRITECOPY, VirtualProtect, VirtualQuery,
    };

    const GAMEPAD_KIND: u32 = 0x4_0000;
    const SLOT_CURRENT_READING: usize = 4;
    const SLOT_RELEASE: usize = 2;
    const SLOT_GAMEPAD_STATE: usize = 22;

    type Create = unsafe extern "system" fn(*mut *mut c_void) -> i32;
    type CurrentReading =
        unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut *mut c_void) -> i32;
    type Release = unsafe extern "system" fn(*mut c_void) -> u32;
    type GetState = unsafe extern "system" fn(*mut c_void, *mut GamepadState) -> bool;

    #[derive(Default)]
    struct State {
        /// The runner's IGameInput, made once and kept.
        input: usize,
        /// Given up: no GameInput to be had.
        unreachable: bool,
        /// The table entry swapped: (entry, ours, theirs).
        patch: Option<(usize, usize, usize)>,
        gate: Option<Gate>,
        next: Option<Instant>,
    }
    static STATE: Mutex<State> = Mutex::new(State {
        input: 0,
        unreachable: false,
        patch: None,
        gate: None,
        next: None,
    });
    static REAL: AtomicUsize = AtomicUsize::new(0);
    static NOTE: Mutex<Option<String>> = Mutex::new(None);

    fn note(text: String) {
        *NOTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(text);
    }
    pub fn take_note() -> Option<String> {
        NOTE.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// The reading's GetGamepadState, as the game calls it.
    unsafe extern "system" fn held_state(reading: *mut c_void, out: *mut GamepadState) -> bool {
        let real = REAL.load(Ordering::Acquire);
        if real == 0 {
            return false;
        }
        // SAFETY: the runner's own function, with the game's arguments.
        let ok = unsafe { std::mem::transmute::<usize, GetState>(real)(reading, out) };
        if ok && !out.is_null() && active() {
            // SAFETY: the runner just wrote it.
            let state = unsafe { out.read_unaligned() };
            let shown = for_game(state, crate::game_input::blocked(), |held| {
                crate::keys::kept_from_game(crate::keys::PadId::GameInput, held, !0)
            });
            // SAFETY: as above.
            unsafe { out.write_unaligned(shown) };
        }
        ok
    }

    /// The title's image, read only where its memory is committed and
    /// readable.
    struct Live {
        base: usize,
        size: usize,
    }
    fn readable(at: usize, len: usize) -> bool {
        let end = match at.checked_add(len) {
            Some(e) => e,
            None => return false,
        };
        let mut p = at;
        while p < end {
            let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: a query, into our own structure.
            if unsafe {
                VirtualQuery(
                    p as *const c_void,
                    &mut info,
                    size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            } == 0
            {
                return false;
            }
            let readable = PAGE_READONLY
                | PAGE_READWRITE
                | PAGE_WRITECOPY
                | PAGE_EXECUTE_READ
                | PAGE_EXECUTE_READWRITE
                | PAGE_EXECUTE_WRITECOPY;
            if info.State != MEM_COMMIT
                || info.Protect & readable == 0
                || info.Protect & (PAGE_GUARD | PAGE_NOACCESS) != 0
            {
                return false;
            }
            p = info.BaseAddress as usize + info.RegionSize;
        }
        true
    }
    impl Image for Live {
        fn size(&self) -> usize {
            self.size
        }
        fn bytes(&self, offset: usize, len: usize) -> Option<&[u8]> {
            if offset.checked_add(len)? > self.size || !readable(self.base + offset, len) {
                return None;
            }
            // SAFETY: inside the image, committed and readable.
            Some(unsafe { std::slice::from_raw_parts((self.base + offset) as *const u8, len) })
        }
    }

    fn image_size(base: usize) -> Option<usize> {
        let head = Live { base, size: 0x1000 };
        let pe = head.u32_at(0x3C)? as usize;
        Some(head.u32_at(pe + 24 + 56)? as usize)
    }

    /// Writes `ours` into the table entry at `entry` if it still holds
    /// `theirs`.
    fn swap(entry: usize, theirs: usize, ours: usize) -> bool {
        let mut old = 0u32;
        // SAFETY: one entry of the runner's table, found through its object;
        // its protection is put back after.
        unsafe {
            if VirtualProtect(entry as *const c_void, 8, PAGE_READWRITE, &mut old) == 0 {
                return false;
            }
            let swapped = (*(entry as *const AtomicUsize))
                .compare_exchange(theirs, ours, Ordering::AcqRel, Ordering::Acquire)
                .is_ok();
            VirtualProtect(entry as *const c_void, 8, old, &mut old);
            swapped
        }
    }

    /// The game thread, each frame: while a HID pad is in use, the filter put
    /// in the runner's gamepad reading (tried every few seconds until the
    /// runner has a reading to hand out).
    pub fn tick() {
        if !active() {
            return;
        }
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if s.unreachable || s.patch.is_some() || s.next.is_some_and(|at| Instant::now() < at) {
            return;
        }
        s.next = Some(Instant::now() + Duration::from_secs(3));
        if s.input == 0 {
            let Some(base) = crate::pool::title() else {
                return;
            };
            let Some(size) = image_size(base) else { return };
            let Some(create) = create_import(&Live { base, size }, base) else {
                s.unreachable = true;
                note("pad: the game's GameInput can't be found: a HID pad's presses in sixm's menus also reach the game".into());
                return;
            };
            let mut input = std::ptr::null_mut();
            // SAFETY: the runner's GameInputCreate, as the game calls it.
            let hr = unsafe { std::mem::transmute::<usize, Create>(create)(&mut input) };
            if hr < 0 || input.is_null() {
                s.unreachable = true;
                note(format!(
                    "pad: GameInputCreate failed ({hr:#x}): a HID pad's presses in sixm's menus also reach the game"
                ));
                return;
            }
            s.input = input as usize;
        }
        // SAFETY: the runner's IGameInput and the reading it hands out, used
        // through their tables as GameInput declares them.
        unsafe {
            let input = s.input as *mut c_void;
            let table = *(input as *const *const usize);
            let current =
                std::mem::transmute::<usize, CurrentReading>(*table.add(SLOT_CURRENT_READING));
            let mut reading = std::ptr::null_mut();
            if current(input, GAMEPAD_KIND, std::ptr::null_mut(), &mut reading) < 0
                || reading.is_null()
            {
                return; // no gamepad reading yet
            }
            let rtable = *(reading as *const *const usize);
            let entry = rtable.add(SLOT_GAMEPAD_STATE) as usize;
            let theirs = *(entry as *const usize);
            let release = std::mem::transmute::<usize, Release>(*rtable.add(SLOT_RELEASE));
            if let Some(gate) = Gate::new([theirs, theirs]) {
                REAL.store(theirs, Ordering::Release);
                gate.open(0, held_state as *const c_void);
                if swap(entry, theirs, gate.entry(0)) {
                    s.patch = Some((entry, gate.entry(0), theirs));
                    s.gate = Some(gate);
                    note("pad: the game's GameInput gamepad held back while sixm holds the input (HID pad)".into());
                } else {
                    s.unreachable = true;
                    note("pad: the game's GameInput reading couldn't be changed: a HID pad's presses in sixm's menus also reach the game".into());
                }
            }
            release(reading);
        }
    }

    /// Closes the gate and waits until no call is in sixm or can reach it,
    /// then puts the runner's entry back. A call still in sixm after 2 s
    /// keeps this copy of the mod loaded.
    pub fn uninstall() {
        set_active(false);
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let quiet = s
            .gate
            .take()
            .is_none_or(|gate| gate.close(Duration::from_secs(2)));
        if let Some((entry, ours, theirs)) = s.patch.take() {
            // One left pointing at the gate goes from it to the runner's.
            swap(entry, ours, theirs);
        }
        if !quiet {
            let mut module = std::ptr::null_mut();
            // SAFETY: pins the module our functions are in.
            unsafe {
                GetModuleHandleExW(
                    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
                    held_state as *const () as *const u16,
                    &mut module,
                )
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_mod_api::pad;

    #[test]
    fn held_shows_the_pad_at_rest() {
        let s = GamepadState {
            buttons: pad::A | pad::DOWN,
            left_trigger: 1.0,
            left_x: 0.5,
            right_y: -1.0,
            ..Default::default()
        };
        assert_eq!(for_game(s, true, |_| 0), GamepadState::default());
    }

    #[test]
    fn not_held_leaves_out_only_kept_buttons() {
        let s = GamepadState {
            buttons: pad::RIGHT_SHOULDER | pad::DOWN | pad::A,
            right_trigger: 0.7,
            ..Default::default()
        };
        let shown = for_game(s, false, |held| {
            assert_eq!(held, s.buttons);
            pad::DOWN
        });
        assert_eq!(shown.buttons, pad::RIGHT_SHOULDER | pad::A);
        assert_eq!(shown.right_trigger, 0.7);
    }

    #[test]
    fn the_layout_is_gameinputs() {
        assert_eq!(size_of::<GamepadState>(), 28);
        assert_eq!(std::mem::offset_of!(GamepadState, left_trigger), 4);
        assert_eq!(std::mem::offset_of!(GamepadState, right_y), 24);
    }

    /// A small PE32+ image: headers, one data section, an import directory
    /// with `dlls` (name, function names) bound to `target`.
    fn image(dlls: &[(&str, &[&str])], target: u64, directory_at_end: bool) -> Vec<u8> {
        let mut img = vec![0u8; 0x4000];
        img[0..2].copy_from_slice(b"MZ");
        img[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        img[0x80..0x84].copy_from_slice(b"PE\0\0");
        img[0x86..0x88].copy_from_slice(&1u16.to_le_bytes()); // one section
        img[0x94..0x96].copy_from_slice(&0xF0u16.to_le_bytes()); // optional header size
        let optional = 0x80 + 24;
        img[optional..optional + 2].copy_from_slice(&0x20Bu16.to_le_bytes());
        img[optional + 56..optional + 60].copy_from_slice(&0x4000u32.to_le_bytes());
        // The section: 0x1000.., readable initialized data.
        let section = optional + 0xF0;
        img[section..section + 8].copy_from_slice(b".rdata\0\0");
        img[section + 8..section + 12].copy_from_slice(&0x3000u32.to_le_bytes());
        img[section + 12..section + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        img[section + 36..section + 40].copy_from_slice(&0x4000_0040u32.to_le_bytes());
        // Descriptors at 0x1000, names from 0x2000, thunks from 0x3000.
        let (mut name_at, mut thunk_at) = (0x2000usize, 0x3000usize);
        for (d, (dll, fns)) in dlls.iter().enumerate() {
            let desc = 0x1000 + d * 20;
            let dll_name = name_at;
            img[name_at..name_at + dll.len()].copy_from_slice(dll.as_bytes());
            name_at += dll.len() + 1;
            let (names, entries) = (thunk_at, thunk_at + 0x100);
            thunk_at += 0x200;
            for (i, f) in fns.iter().enumerate() {
                let hint = name_at;
                img[hint + 2..hint + 2 + f.len()].copy_from_slice(f.as_bytes());
                name_at += f.len() + 3;
                img[names + i * 8..names + i * 8 + 8].copy_from_slice(&(hint as u64).to_le_bytes());
                img[entries + i * 8..entries + i * 8 + 8]
                    .copy_from_slice(&(target + i as u64).to_le_bytes());
            }
            img[desc..desc + 4].copy_from_slice(&(names as u32).to_le_bytes());
            img[desc + 12..desc + 16].copy_from_slice(&(dll_name as u32).to_le_bytes());
            img[desc + 16..desc + 20].copy_from_slice(&(entries as u32).to_le_bytes());
        }
        let dir = if directory_at_end {
            0x1000 + dlls.len() * 20
        } else {
            0x1000
        };
        img[optional + 120..optional + 124].copy_from_slice(&(dir as u32).to_le_bytes());
        img
    }

    const BASE: usize = 0x1_4000_0000;
    const RUNNER: u64 = 0x7FF6_0000_0000;

    #[test]
    fn finds_gameinputcreate_in_the_import_directory() {
        let img = image(
            &[
                ("KERNEL32.dll", &["Sleep"]),
                ("GameInput.dll", &["Other", "GameInputCreate"]),
            ],
            RUNNER,
            false,
        );
        assert_eq!(
            create_import(&img.as_slice(), BASE),
            Some(RUNNER as usize + 1)
        );
    }

    #[test]
    fn finds_it_by_name_when_the_directory_points_at_its_end() {
        let img = image(
            &[
                ("KERNEL32.dll", &["Sleep"]),
                ("GameInput.dll", &["GameInputCreate"]),
            ],
            RUNNER,
            true,
        );
        assert_eq!(create_import(&img.as_slice(), BASE), Some(RUNNER as usize));
    }

    #[test]
    fn an_unbound_or_missing_import_is_nothing() {
        let img = image(&[("KERNEL32.dll", &["Sleep"])], RUNNER, false);
        assert_eq!(create_import(&img.as_slice(), BASE), None);
        // Bound inside the image: not bound to a runner yet.
        let img = image(
            &[("GameInput.dll", &["GameInputCreate"])],
            (BASE + 0x2000) as u64,
            false,
        );
        assert_eq!(create_import(&img.as_slice(), BASE), None);
        assert_eq!(create_import(&[0u8; 64].as_slice(), BASE), None);
    }
}
