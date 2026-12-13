//! Free roam's own save. The title keeps its saves as containers named
//! `SARC0000` to `SARC0015` (the last is the autosave) and continues from the
//! newest. In free roam it sees a single one of those, which is really
//! [`OURS`]: it starts as the save SixM brings, and everything the title saves
//! while online goes into it. Story mode sees the player's own saves, as they
//! are, and never ours.
//!
//! The title asks the console's runtime for its save interface through a
//! pointer it keeps ([`QUERY`]) and calls methods of its table. Five of them
//! name or list containers: those are ours while this mod is loaded, and all
//! they change is the name. Reading, writing and where it is all kept stay the
//! runtime's work, so this is the same on every host.
//!
//! Without a save to start from, or if ours can't be made, nothing is changed.

use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use larp_mod_api::Mod;

use crate::{pool, story};

/// Where the title keeps the runtime's `QueryApiImpl`.
const QUERY: usize = 0x6E0_4EB0;
/// The ids it asks with, one after the other: the provider's and the
/// interface's. They also say that this is the build we know.
const IDS: usize = 0x5F4_10A0;
const IDS_ARE: [u8; 32] = [
    0x58, 0x3f, 0x4c, 0x70, 0x29, 0xe6, 0xc2, 0x4c, 0xb1, 0x97, 0x30, 0x51, 0x1b, 0x99, 0x6f, 0xe2, //
    0xaf, 0xf3, 0xff, 0x1b, 0x4a, 0xf1, 0xa3, 0x40, 0x8e, 0x35, 0x9a, 0xda, 0x90, 0x65, 0x93, 0xf9,
];

/// Free roam's save as it is really kept, and as the title sees it.
const OURS: &CStr = c"SIXM0015";
const SEEN: &CStr = c"SARC0015";
/// Where saves made between two modes go: nobody reads it.
const NOWHERE: &CStr = c"SIXM0000";
const HEADER: &CStr = c"Save Game Header";
const DATA: &CStr = c"Save Game Data";
const HEADER_LEN: usize = 296;

/// The save to start from: the title's header, then its data. Beside our
/// settings, `free-roam.save` is taken instead.
static BUILT_IN: &[u8] = &[];
const FILE: &str = "free-roam.save";
/// There: free roam goes on with the player's own saves, as it did up to 188.
const OFF_FILE: &str = "free-roam-own-save.txt";

type This = *const c_void;
type Handle = *mut c_void;
type Hr = i32;
const FAIL: Hr = 0x8000_4005_u32 as i32;
const E_PENDING: Hr = 0x8000_000A_u32 as i32;

/// What the runtime says about a container.
#[repr(C)]
#[derive(Clone, Copy)]
struct Info {
    name: *const c_char,
    display: *const c_char,
    blobs: u32,
    size: u64,
    modified: i64,
    needs_sync: bool,
}
type Told = extern "system" fn(*const Info, *mut c_void) -> u8;

type Create = extern "system" fn(This, Handle, *const c_char, *mut Handle) -> Hr;
type Delete = extern "system" fn(This, Handle, *const c_char, *mut c_void) -> Hr;
type About = extern "system" fn(This, Handle, *const c_char, *mut c_void, Option<Told>) -> Hr;
type List = extern "system" fn(This, Handle, *mut c_void, Option<Told>) -> Hr;
type Update = extern "system" fn(This, Handle, *const c_char, *mut Handle) -> Hr;
type Close = extern "system" fn(This, Handle);
type Write = extern "system" fn(This, Handle, *const c_char, *const u8, usize) -> Hr;
type Submit = extern "system" fn(This, Handle) -> Hr;
type SubmitAsync = extern "system" fn(This, Handle, *mut Block) -> Hr;
type SubmitResult = extern "system" fn(This, *mut Block) -> Hr;
type Query = extern "system" fn(*const u8, *const u8, *mut *const *mut usize) -> Hr;

/// The runtime's async block: no queue of its own and no callback.
#[repr(C)]
struct Block([usize; 7]);

/// Slots of the interface's table.
const DELETE: usize = 0x58 / 8;
const ABOUT: usize = 0x68 / 8;
const LIST: usize = 0x70 / 8;
const CREATE: usize = 0x80 / 8;
const CLOSE: usize = 0x88 / 8;
const UPDATE: usize = 0xB8 / 8;
const CLOSE_UPDATE: usize = 0xC0 / 8;
const WRITE: usize = 0xC8 / 8;
const SUBMIT: usize = 0xD8 / 8;
const SUBMIT_ASYNC: usize = 0xE0 / 8;
const SUBMIT_RESULT: usize = 0xE8 / 8;

/// The slots we take, and what was in them.
const TAKEN: [usize; 5] = [DELETE, ABOUT, LIST, CREATE, UPDATE];
static WAS: [AtomicUsize; 5] = [const { AtomicUsize::new(0) }; 5];
static TABLE: AtomicUsize = AtomicUsize::new(0);
/// Title threads inside one of our functions.
static INSIDE: AtomicU32 = AtomicU32::new(0);
static STOP: AtomicBool = AtomicBool::new(false);
static WORKER: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static MOD: Mutex<Option<Mod>> = Mutex::new(None);

/// Between two modes: the one that comes ([`FREE`] or [`STORY`]), else 0.
static COMING: AtomicU8 = AtomicU8::new(0);
const FREE: u8 = 1;
const STORY: u8 = 2;

/// Whether our save is there: 0 not looked, 1 yes, 2 no (nothing is changed).
static READY: AtomicU8 = AtomicU8::new(0);
/// Made anew the next time the title looks.
static AGAIN: AtomicBool = AtomicBool::new(false);
/// The save interface's provider as last seen, for [`NOWHERE`].
static PROVIDER: AtomicUsize = AtomicUsize::new(0);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn log(text: &str) {
    if let Some(m) = &*lock(&MOD) {
        m.log(&format!("save: {text}"));
    }
}

/// Counts a title thread in and out: the mod isn't unloaded under it.
struct Inside;
impl Inside {
    fn now() -> Inside {
        INSIDE.fetch_add(1, Ordering::SeqCst);
        Inside
    }
}
impl Drop for Inside {
    fn drop(&mut self) {
        INSIDE.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What was in the slot `slot` before us, or is in it if we don't take it.
///
/// # Safety
/// `F` is the method's type; the table was found ([`TABLE`]).
unsafe fn real<F: Copy>(slot: usize) -> F {
    let at = match TAKEN.iter().position(|s| *s == slot) {
        Some(i) => WAS[i].load(Ordering::Acquire),
        // SAFETY: a slot of the runtime's table, which never goes.
        None => unsafe { *(TABLE.load(Ordering::Acquire) as *const usize).add(slot) },
    };
    assert_eq!(size_of::<F>(), size_of::<usize>());
    // SAFETY: a function pointer, as the caller says.
    unsafe { std::mem::transmute_copy(&at) }
}

/// One of the title's own saves.
fn title_save(name: &CStr) -> bool {
    name.to_bytes().starts_with(b"SARC")
}

/// Whether the title is to see our save instead of the player's: in free
/// roam, or on the way there.
fn online() -> bool {
    match COMING.load(Ordering::Acquire) {
        FREE => true,
        STORY => false,
        _ => {
            let m = lock(&MOD).clone();
            m.is_some_and(|m| story::online_now(&m))
        }
    }
}

/// What the title is told of the container `name` in a list: by which name,
/// or nothing.
fn listed(name: &CStr, online: bool) -> Option<&CStr> {
    match (name == OURS, name.to_bytes().starts_with(b"SIXM")) {
        (true, _) => online.then_some(SEEN),
        (false, true) => None,
        _ => (!online || !title_save(name)).then_some(name),
    }
}

/// [`online`], with our save there.
fn ours(this: This, provider: Handle) -> bool {
    online() && ready(this, provider)
}

extern "system" fn create(this: This, provider: Handle, name: *const c_char, out: *mut Handle) -> Hr {
    let _inside = Inside::now();
    PROVIDER.store(provider as usize, Ordering::Release);
    // SAFETY: the slot's own type; the title passes a string.
    let real: Create = unsafe { real(CREATE) };
    let ours = !name.is_null() && title_save(unsafe { CStr::from_ptr(name) }) && ours(this, provider);
    real(this, provider, if ours { OURS.as_ptr() } else { name }, out)
}

extern "system" fn delete(this: This, provider: Handle, name: *const c_char, block: *mut c_void) -> Hr {
    let _inside = Inside::now();
    // SAFETY: as in `create`.
    let real: Delete = unsafe { real(DELETE) };
    let ours = !name.is_null() && title_save(unsafe { CStr::from_ptr(name) }) && ours(this, provider);
    if ours {
        // A new one is made the next time the title looks.
        READY.store(0, Ordering::Release);
    }
    real(this, provider, if ours { OURS.as_ptr() } else { name }, block)
}

/// A title callback, and the name it asked about (none: a list).
struct Asked {
    told: Told,
    context: *mut c_void,
    name: *const c_char,
    online: bool,
}

extern "system" fn tell(info: *const Info, asked: *mut c_void) -> u8 {
    // SAFETY: the runtime passes what it knows and our own context.
    let (mut info, asked) = unsafe { (*info, &*asked.cast::<Asked>()) };
    if !asked.name.is_null() {
        info.name = asked.name;
    } else if !info.name.is_null() {
        // SAFETY: the runtime's string.
        match listed(unsafe { CStr::from_ptr(info.name) }, asked.online) {
            Some(name) => info.name = name.as_ptr(),
            None => return 1,
        }
    }
    (asked.told)(&info, asked.context)
}

extern "system" fn about(this: This, provider: Handle, name: *const c_char, context: *mut c_void, told: Option<Told>) -> Hr {
    let _inside = Inside::now();
    // SAFETY: as in `create`.
    let real: About = unsafe { real(ABOUT) };
    match told {
        Some(told) if !name.is_null() && title_save(unsafe { CStr::from_ptr(name) }) && ours(this, provider) => {
            let mut asked = Asked { told, context, name, online: true };
            real(this, provider, OURS.as_ptr(), (&raw mut asked).cast(), Some(tell))
        }
        _ => real(this, provider, name, context, told),
    }
}

extern "system" fn list(this: This, provider: Handle, context: *mut c_void, told: Option<Told>) -> Hr {
    let _inside = Inside::now();
    // SAFETY: as in `create`.
    let real: List = unsafe { real(LIST) };
    let Some(told) = told else { return real(this, provider, context, told) };
    let mut asked = Asked { told, context, name: std::ptr::null(), online: ours(this, provider) };
    real(this, provider, (&raw mut asked).cast(), Some(tell))
}

/// A save begins. Between two modes what the title has is neither's: it would
/// put free roam into the story's save, or the other way round.
extern "system" fn update(this: This, container: Handle, display: *const c_char, out: *mut Handle) -> Hr {
    let _inside = Inside::now();
    // SAFETY: as in `create`.
    let (real, create, close): (Update, Create, Close) = unsafe { (real(UPDATE), real(CREATE), real(CLOSE)) };
    if COMING.load(Ordering::Acquire) == 0 || READY.load(Ordering::Acquire) != 1 {
        return real(this, container, display, out);
    }
    let provider = PROVIDER.load(Ordering::Acquire) as Handle;
    let mut nowhere = std::ptr::null_mut();
    if provider.is_null() || create(this, provider, NOWHERE.as_ptr(), &mut nowhere) < 0 {
        return FAIL;
    }
    let hr = real(this, nowhere, display, out);
    close(this, nowhere);
    log("the game saved between two modes: not kept");
    hr
}

extern "system" fn count(info: *const Info, blobs: *mut c_void) -> u8 {
    // SAFETY: the runtime's answer and our own number.
    unsafe { *blobs.cast::<u32>() = (*info).blobs };
    0
}

/// Whether our save is there; made now if it isn't.
fn ready(this: This, provider: Handle) -> bool {
    static MAKING: Mutex<()> = Mutex::new(());
    let _making = lock(&MAKING);
    if !AGAIN.load(Ordering::Acquire) && READY.load(Ordering::Acquire) != 0 {
        return READY.load(Ordering::Acquire) == 1;
    }
    let m = lock(&MOD).clone();
    let Some(m) = m else { return false };
    let there = || {
        let mut blobs = 0_u32;
        // SAFETY: as in `create`.
        let real: About = unsafe { real(ABOUT) };
        real(this, provider, OURS.as_ptr(), (&raw mut blobs).cast(), Some(count)) >= 0 && blobs >= 2
    };
    let off = m.data_dir().join(OFF_FILE).exists();
    let again = AGAIN.swap(false, Ordering::AcqRel);
    let good = if off {
        false
    } else if there() && !again {
        true
    } else {
        match start_from(&m) {
            Some(save) => match make(this, provider, &save) {
                Ok(()) => {
                    log("free roam starts from the save SixM brings");
                    there()
                }
                Err(why) => {
                    log(&format!("SixM's save for free roam was not made ({why}); the player's own is used"));
                    false
                }
            },
            None => false,
        }
    };
    READY.store(if good { 1 } else { 2 }, Ordering::Release);
    good
}

/// The save free roam starts from, if there is a whole one.
fn start_from(m: &Mod) -> Option<Vec<u8>> {
    let save = std::fs::read(m.data_dir().join(FILE)).unwrap_or_else(|_| BUILT_IN.to_vec());
    whole(&save).then_some(save)
}

/// Whether `save` is a header of the title's and as much data as it says.
fn whole(save: &[u8]) -> bool {
    let word = |at: usize| save.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    save.len() > HEADER_LEN && word(0) == Some(6) && word(4) == Some(save.len() - HEADER_LEN)
}

/// Writes `save` as [`OURS`], through the runtime.
fn make(this: This, provider: Handle, save: &[u8]) -> Result<(), String> {
    let (header, data) = save.split_at(HEADER_LEN);
    // SAFETY: the slots' own types.
    let (create, close, update, close_update, write, submit): (Create, Close, Update, Close, Write, Submit) =
        unsafe { (real(CREATE), real(CLOSE), real(UPDATE), real(CLOSE_UPDATE), real(WRITE), real(SUBMIT)) };
    let good = |what: &str, hr: Hr| if hr >= 0 { Ok(()) } else { Err(format!("{what}: {hr:#010x}")) };
    let mut container = std::ptr::null_mut();
    good("container", create(this, provider, OURS.as_ptr(), &mut container))?;
    let mut changes = std::ptr::null_mut();
    let mut done = good("update", update(this, container, SEEN.as_ptr(), &mut changes));
    if done.is_ok() {
        done = good("header", write(this, changes, HEADER.as_ptr(), header.as_ptr(), header.len()))
            .and_then(|()| good("data", write(this, changes, DATA.as_ptr(), data.as_ptr(), data.len())))
            // A host may know only one of the two ways.
            .and_then(|()| good("submit", submit(this, changes)).or_else(|_| submit_waiting(this, changes)));
        close_update(this, changes);
    }
    close(this, container);
    done
}

fn submit_waiting(this: This, changes: Handle) -> Result<(), String> {
    // SAFETY: the slots' own types.
    let (submit, result): (SubmitAsync, SubmitResult) = unsafe { (real(SUBMIT_ASYNC), real(SUBMIT_RESULT)) };
    // Never freed: a host that is late still writes into it.
    let block: *mut Block = Box::leak(Box::new(Block([0; 7])));
    let mut hr = submit(this, changes, block);
    if hr >= 0 {
        hr = result(this, block);
        for _ in 0..100 {
            if hr != E_PENDING {
                break;
            }
            thread::sleep(Duration::from_millis(10));
            hr = result(this, block);
        }
    }
    if hr >= 0 { Ok(()) } else { Err(format!("submit: {hr:#010x}")) }
}

/// Writes `value` into a slot of the runtime's table, which is read-only.
#[cfg(windows)]
fn put(slot: *const AtomicUsize, value: usize) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    let mut old = 0;
    // SAFETY: one aligned word of a mapped page, made writable for the store
    // and put back as it was.
    unsafe {
        if VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut old) == 0 {
            return false;
        }
        (*slot).store(value, Ordering::SeqCst);
        VirtualProtect(slot.cast(), 8, old, &mut old);
    }
    true
}
#[cfg(not(windows))]
fn put(_: *const AtomicUsize, _: usize) -> bool {
    false
}

/// Our functions, for the slots in [`TAKEN`].
fn ours_for() -> [usize; 5] {
    [
        delete as Delete as usize,
        about as About as usize,
        list as List as usize,
        create as Create as usize,
        update as Update as usize,
    ]
}

/// Takes the five slots once the title has the runtime; whether it is done.
fn install() -> Option<Result<(), String>> {
    let base = pool::title_if_there()?;
    // SAFETY: inside the title, which is mapped.
    if unsafe { std::slice::from_raw_parts((base + IDS) as *const u8, 32) } != IDS_ARE {
        return Some(Err("another build of the game".into()));
    }
    // SAFETY: as above; the title writes it once.
    let query = unsafe { (*((base + QUERY) as *const AtomicUsize)).load(Ordering::Acquire) };
    if query == 0 {
        return None;
    }
    // SAFETY: the title's own pointer, of this type.
    let query: Query = unsafe { std::mem::transmute(query) };
    let mut object: *const *mut usize = std::ptr::null();
    // Before the runtime is up it has no such interface.
    if query((base + IDS) as *const u8, (base + IDS + 16) as *const u8, &mut object) < 0 || object.is_null() {
        return None;
    }
    // SAFETY: an interface begins with its table.
    let table = unsafe { *object } as usize;
    TABLE.store(table, Ordering::Release);
    let taken = ours_for();
    let slot = |i: usize| (table + TAKEN[i] * 8) as *const AtomicUsize;
    for (i, was) in WAS.iter().enumerate() {
        // SAFETY: a slot of the table.
        was.store(unsafe { (*slot(i)).load(Ordering::Acquire) }, Ordering::Release);
    }
    // Saving first, listing last: none ever sees a list it can't open.
    for i in [4, 3, 0, 1, 2] {
        if !put(slot(i), taken[i]) {
            restore();
            return Some(Err("the runtime's table can't be changed".into()));
        }
    }
    Some(Ok(()))
}

/// Gives back the slots that are still ours.
fn restore() {
    let table = TABLE.load(Ordering::Acquire);
    if table == 0 {
        return;
    }
    let ours = ours_for();
    for i in [2, 1, 0, 3, 4] {
        let slot = (table + TAKEN[i] * 8) as *const AtomicUsize;
        // SAFETY: a slot of the table.
        if unsafe { (*slot).load(Ordering::Acquire) } == ours[i] {
            put(slot, WAS[i].load(Ordering::Acquire));
        }
    }
}

/// Waits for the title's runtime on a thread of its own: the title looks for
/// its saves long before the first tick.
pub fn start(m: &Mod) {
    *lock(&MOD) = Some(m.clone());
    if start_from(m).is_none() {
        // Nothing to start from in this build: one made before is still used.
        m.log("save: this build brings no save for free roam");
    }
    let worker = thread::Builder::new().name("sixm-save".into()).spawn(|| {
        let since = Instant::now();
        while !STOP.load(Ordering::Acquire) {
            match install() {
                Some(Ok(())) => return log("free roam and story mode keep separate saves"),
                Some(Err(why)) => return log(&format!("free roam uses the player's own save: {why}")),
                None => thread::sleep(Duration::from_millis(if since.elapsed() < Duration::from_secs(120) { 2 } else { 250 })),
            }
        }
    });
    *lock(&WORKER) = worker.ok();
}

/// Gives the title its runtime back, before this code goes.
pub fn stop() {
    STOP.store(true, Ordering::Release);
    let worker = lock(&WORKER).take();
    if let Some(w) = worker {
        let _ = w.join();
    }
    restore();
    let until = Instant::now() + Duration::from_secs(3);
    while INSIDE.load(Ordering::SeqCst) > 0 && Instant::now() < until {
        thread::sleep(Duration::from_millis(1));
    }
}

/// A switch of modes begins (`Some`: to story mode, or online): until it is
/// done the title sees the saves of the one that comes, and what it saves is
/// not kept.
pub fn coming(story: Option<bool>) {
    COMING.store(match story { Some(true) => STORY, Some(false) => FREE, None => 0 }, Ordering::Release);
}

/// `save`: which one free roam uses; `save new|sixm|own`.
pub fn command(m: &Mod, arg: Option<&str>) -> Result<String, String> {
    let off = m.data_dir().join(OFF_FILE);
    let said = |e: std::io::Error| format!("not changed: {e}");
    match arg {
        None => Ok(match READY.load(Ordering::Acquire) {
            1 => "free roam has a save of its own; your story's saves are left alone",
            2 => "free roam uses your own save",
            _ => "free roam's save wasn't needed yet",
        }
        .into()),
        Some("new") => {
            if start_from(m).is_none() {
                return Err("this build brings no save to start from".into());
            }
            AGAIN.store(true, Ordering::Release);
            Ok("free roam starts afresh the next time it loads".into())
        }
        Some("own") => {
            std::fs::create_dir_all(m.data_dir()).and_then(|()| std::fs::write(&off, "")).map_err(said)?;
            Ok("free roam uses your own save again, from the next start of the game".into())
        }
        Some("sixm") => {
            if off.exists() {
                std::fs::remove_file(&off).map_err(said)?;
            }
            Ok("free roam uses a save of its own, from the next start of the game".into())
        }
        _ => Err("save [new|sixm|own]".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mode_sees_only_its_own_saves() {
        let online = [(c"SARC0000", None), (c"SARC0015", None), (OURS, Some(SEEN)), (NOWHERE, None), (c"Player", Some(c"Player"))];
        for (name, seen) in online {
            assert_eq!(listed(name, true), seen, "{name:?} online");
        }
        let story = [(c"SARC0000", Some(c"SARC0000")), (c"SARC0015", Some(SEEN)), (OURS, None), (NOWHERE, None), (c"Player", Some(c"Player"))];
        for (name, seen) in story {
            assert_eq!(listed(name, false), seen, "{name:?} in the story");
        }
        assert!(title_save(c"SARC0003") && !title_save(c"Player") && !title_save(OURS));
    }

    #[test]
    fn only_a_whole_save_is_started_from() {
        let mut save = vec![0_u8; HEADER_LEN + 100];
        save[0] = 6;
        save[4] = 100;
        assert!(whole(&save));
        assert!(!whole(&save[..HEADER_LEN + 99]));
        save[0] = 5;
        assert!(!whole(&save));
        assert!(!whole(&[]) && !whole(&save[..3]));
    }

    #[test]
    fn a_list_is_passed_on_under_the_names_the_title_knows() {
        extern "system" fn note(info: *const Info, context: *mut c_void) -> u8 {
            // SAFETY: the test's own list and strings.
            unsafe { (*context.cast::<Vec<String>>()).push(CStr::from_ptr((*info).name).to_str().unwrap().into()) };
            1
        }
        let mut seen: Vec<String> = Vec::new();
        let mut asked = Asked { told: note, context: (&raw mut seen).cast(), name: std::ptr::null(), online: true };
        for name in [c"Player", c"SARC0002", OURS, c"SARC0015"] {
            let info = Info { name: name.as_ptr(), display: name.as_ptr(), blobs: 2, size: 1, modified: 0, needs_sync: false };
            assert_eq!(tell(&info, (&raw mut asked).cast()), 1);
        }
        assert_eq!(seen, ["Player", "SARC0015"]);
    }
}
