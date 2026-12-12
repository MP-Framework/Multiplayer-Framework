//! The swap chain's presents, hooked after the fact.
//!
//! A swap chain of our own (on a hidden window) shares its vtable with the
//! game's, so patching ours patches the game's. The queue the game presents
//! with is asked of its swap chain; where that is refused, it is the first
//! direct queue seen executing lists on the swap chain's device.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows_core::{HRESULT, IUnknown, Interface};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

use crate::paint;

type Present = unsafe extern "system" fn(*mut c_void, u32, u32) -> HRESULT;
type Present1 = unsafe extern "system" fn(*mut c_void, u32, u32, *const c_void) -> HRESULT;
type Execute = unsafe extern "system" fn(*mut c_void, u32, *const *mut c_void);

const SLOT_PRESENT: usize = 8;
const SLOT_PRESENT1: usize = 22;
const SLOT_EXECUTE: usize = 10;

static PRESENT: AtomicUsize = AtomicUsize::new(0);
static PRESENT1: AtomicUsize = AtomicUsize::new(0);
static EXECUTE: AtomicUsize = AtomicUsize::new(0);
static INSTALLED: AtomicBool = AtomicBool::new(false);
/// The hooks pass straight through: set while they are being taken out.
static OFF: AtomicBool = AtomicBool::new(false);
/// Hooked calls in flight.
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
/// A direct queue seen executing lists, held with a reference.
static SEEN_QUEUE: AtomicUsize = AtomicUsize::new(0);
/// Where each hook was put: the slot, our function and what was there.
static PATCHES: Mutex<Vec<(usize, usize, usize)>> = Mutex::new(Vec::new());

struct Call;

impl Call {
    fn enter() -> Self {
        ACTIVE.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::AcqRel);
    }
}

pub fn installed() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

/// The presents as the system's library has them, under every hook, and
/// where in the vtable they are kept.
static PRESENT_REAL: AtomicUsize = AtomicUsize::new(0);
static PRESENT1_REAL: AtomicUsize = AtomicUsize::new(0);
static PRESENT_SLOT: AtomicUsize = AtomicUsize::new(0);
static PRESENT1_SLOT: AtomicUsize = AtomicUsize::new(0);

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn u32_at(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// The pointer a 64-bit library's file holds at `rva`, as an offset from
/// where the library is loaded: what a vtable slot held before any hook.
fn in_file(file: &[u8], rva: usize) -> Option<usize> {
    let pe = u32_at(file, 0x3C)?;
    if file.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let sections = u16_at(file, pe + 6)?;
    let optional = pe + 24;
    if u16_at(file, optional)? != 0x20B {
        return None;
    }
    let base = u64_at(file, optional + 24)?;
    let size = u32_at(file, optional + 56)? as u64;
    let table = optional + u16_at(file, pe + 20)?;
    for i in 0..sections {
        let at = table + i * 40;
        let (start, raw_size, raw) = (
            u32_at(file, at + 12)?,
            u32_at(file, at + 16)?,
            u32_at(file, at + 20)?,
        );
        if rva >= start && rva + 8 <= start + raw_size {
            let offset = u64_at(file, raw + (rva - start))?.checked_sub(base)?;
            return (offset < size).then_some(offset as usize);
        }
    }
    None
}

/// The method the library that owns the vtable slot `slot` put there,
/// whatever hooks have been written over it since. Hooks that save "what
/// was there" can come to call each other in a ring (ours over the host's,
/// then the host's again over ours for the next swap chain); this is the
/// way out of the ring.
unsafe fn pristine(slot: *const usize) -> Option<usize> {
    // SAFETY: plain queries about the module the slot is in.
    unsafe {
        let mut module = std::ptr::null_mut();
        let flags =
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        if GetModuleHandleExW(flags, slot.cast(), &mut module) == 0 || module.is_null() {
            return None;
        }
        let mut path = [0u16; 1024];
        let len = GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) as usize;
        if len == 0 || len >= path.len() {
            return None;
        }
        let file = std::fs::read(String::from_utf16(&path[..len]).ok()?).ok()?;
        let offset = in_file(&file, (slot as usize).checked_sub(module as usize)?)?;
        Some(module as usize + offset)
    }
}

/// What a present of ours calls next. `original` is what the slot held
/// when we were put in. The real method is called instead when we are
/// being taken out, when this present is already inside another of ours,
/// and when the slot now holds `original` itself: that hook was laid over
/// us after we were laid over it, so it calls us and we must not call it.
fn next(
    original: &AtomicUsize,
    real: &AtomicUsize,
    slot: &AtomicUsize,
    hook: usize,
    outermost: bool,
) -> usize {
    let original = original.load(Ordering::Acquire);
    let real = real.load(Ordering::Acquire);
    let slot = slot.load(Ordering::Acquire);
    if real == 0 || slot == 0 {
        return original;
    }
    // SAFETY: a slot of a vtable in a library that stays loaded.
    let now = unsafe { (slot as *const usize).read_volatile() };
    if !outermost || OFF.load(Ordering::Acquire) || (now != hook && now == original) {
        real
    } else {
        original
    }
}

/// Puts `hook` in `object`'s vtable at `index`, keeping what was there.
unsafe fn patch(object: *mut c_void, index: usize, hook: usize, original: &AtomicUsize) -> bool {
    // SAFETY: a COM object: its first word is its vtable, which has this slot.
    unsafe {
        let slot = (*(object as *const *mut usize)).add(index);
        let was = slot.read();
        if was == hook {
            return true;
        }
        let mut old = 0;
        if VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut old) == 0 {
            return false;
        }
        original.store(was, Ordering::Release);
        slot.write(hook);
        VirtualProtect(slot.cast(), 8, old, &mut old);
        PATCHES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((slot as usize, hook, was));
        true
    }
}

pub fn install() -> Result<(), String> {
    if INSTALLED.load(Ordering::Acquire) {
        return Ok(());
    }
    OFF.store(false, Ordering::Release);
    // SAFETY: objects of our own, used and dropped here; only their classes' vtables are kept.
    unsafe {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            0,
            0,
            8,
            8,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        if window.is_null() {
            return Err("egui: no window for a swap chain of our own".into());
        }
        let result = (|| -> Result<(), String> {
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(None, D3D_FEATURE_LEVEL_11_0, &mut device)
                .map_err(|e| format!("egui: no D3D12 device: {e}"))?;
            let device = device.ok_or("egui: no D3D12 device")?;
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                    ..Default::default()
                })
                .map_err(|e| format!("egui: no queue: {e}"))?;
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))
                .map_err(|e| format!("egui: no DXGI factory: {e}"))?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: 8,
                Height: 8,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                ..Default::default()
            };
            let chain = factory
                .CreateSwapChainForHwnd(&queue, HWND(window), &desc, None, None)
                .map_err(|e| format!("egui: no swap chain of our own: {e}"))?;
            let vtable = *(chain.as_raw() as *const *const usize);
            for (index, real, slot) in [
                (SLOT_PRESENT, &PRESENT_REAL, &PRESENT_SLOT),
                (SLOT_PRESENT1, &PRESENT1_REAL, &PRESENT1_SLOT),
            ] {
                let at = vtable.add(index);
                let Some(method) = pristine(at) else {
                    return Err(
                        "egui: the presents under the hooks already there were not found".into(),
                    );
                };
                real.store(method, Ordering::Release);
                slot.store(at as usize, Ordering::Release);
            }
            let ok = patch(
                queue.as_raw(),
                SLOT_EXECUTE,
                execute as *const () as usize,
                &EXECUTE,
            ) && patch(
                chain.as_raw(),
                SLOT_PRESENT,
                present as *const () as usize,
                &PRESENT,
            ) && patch(
                chain.as_raw(),
                SLOT_PRESENT1,
                present1 as *const () as usize,
                &PRESENT1,
            );
            if ok {
                Ok(())
            } else {
                Err("egui: a vtable could not be written".into())
            }
        })();
        DestroyWindow(window);
        if result.is_err() {
            restore();
        } else {
            INSTALLED.store(true, Ordering::Release);
        }
        result
    }
}

/// Puts back every slot that still holds our hook. `false` if another hook
/// was put over one of ours, which must then stay.
fn restore() -> bool {
    let mut clean = true;
    let mut patches = PATCHES.lock().unwrap_or_else(|e| e.into_inner());
    for &(slot, hook, was) in patches.iter().rev() {
        let slot = slot as *mut usize;
        // SAFETY: a vtable slot written before, in a module held for the process.
        unsafe {
            if slot.read() != hook {
                clean = false;
                continue;
            }
            let mut old = 0;
            if VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut old) == 0 {
                clean = false;
                continue;
            }
            slot.write(was);
            VirtualProtect(slot.cast(), 8, old, &mut old);
        }
    }
    patches.clear();
    clean
}

pub fn uninstall() {
    if !INSTALLED.swap(false, Ordering::AcqRel) {
        return;
    }
    OFF.store(true, Ordering::Release);
    if !restore() {
        // Someone hooked over us and still calls our functions: keep this
        // module in the process, where they now only pass through.
        let mut module = std::ptr::null_mut();
        // SAFETY: an address inside this module.
        unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
                uninstall as *const () as *const u16,
                &mut module,
            )
        };
    }
    let until = Instant::now() + Duration::from_secs(1);
    while ACTIVE.load(Ordering::Acquire) != 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(1));
    }
    paint::release();
    let queue = SEEN_QUEUE.swap(0, Ordering::AcqRel) as *mut c_void;
    if !queue.is_null() {
        // SAFETY: the reference taken in `execute`.
        drop(unsafe { ID3D12CommandQueue::from_raw(queue) });
    }
}

/// The queue `chain` presents with.
pub unsafe fn queue_of(chain: &IDXGISwapChain3) -> Option<ID3D12CommandQueue> {
    // SAFETY: the chain presenting now; the seen queue is held with a reference.
    unsafe {
        if let Ok(queue) = chain.GetDevice::<ID3D12CommandQueue>() {
            return Some(queue);
        }
        let seen = SEEN_QUEUE.load(Ordering::Acquire) as *mut c_void;
        let queue = ID3D12CommandQueue::from_raw_borrowed(&seen)?.clone();
        let device: ID3D12Device = chain.GetDevice().ok()?;
        let mut of_queue: Option<ID3D12Device> = None;
        queue.GetDevice(&mut of_queue).ok()?;
        (of_queue?.as_raw() == device.as_raw()).then_some(queue)
    }
}

unsafe extern "system" fn execute(queue: *mut c_void, count: u32, lists: *const *mut c_void) {
    let _call = Call::enter();
    // SAFETY: the queue executing now, then the method as it was.
    unsafe {
        if SEEN_QUEUE.load(Ordering::Acquire) == 0
            && !OFF.load(Ordering::Acquire)
            && let Some(unknown) = IUnknown::from_raw_borrowed(&queue)
            && let Ok(found) = unknown.cast::<ID3D12CommandQueue>()
            && found.GetDesc().Type == D3D12_COMMAND_LIST_TYPE_DIRECT
        {
            let raw = found.into_raw();
            if SEEN_QUEUE
                .compare_exchange(0, raw as usize, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                drop(ID3D12CommandQueue::from_raw(raw));
            }
        }
        let original: Execute = std::mem::transmute(EXECUTE.load(Ordering::Acquire));
        original(queue, count, lists);
    }
}

thread_local! {
    /// Presents of ours under way on this thread.
    static DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// One present of ours on this thread, counted while it runs: a present
/// that reaches us again from inside another (one method calling the other,
/// or a hook laid over ours calling back) draws nothing more.
struct Present0;

impl Present0 {
    /// Whether this is the outermost present.
    fn enter() -> (Self, bool) {
        let depth = DEPTH.with(|d| {
            d.set(d.get() + 1);
            d.get()
        });
        (Self, depth == 1)
    }
}

impl Drop for Present0 {
    fn drop(&mut self) {
        DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

unsafe fn draw(chain: *mut c_void, flags: u32, outermost: bool) {
    // A test present shows nothing.
    if !outermost || OFF.load(Ordering::Acquire) || flags & DXGI_PRESENT_TEST.0 != 0 {
        return;
    }
    // SAFETY: the chain presenting now.
    if let Err(e) = unsafe { paint::frame(chain) } {
        crate::fail(format!("egui: not drawn: {e}"));
    }
}

unsafe extern "system" fn present(chain: *mut c_void, interval: u32, flags: u32) -> HRESULT {
    let _call = Call::enter();
    let (_present, outermost) = Present0::enter();
    // SAFETY: draws on the chain presenting, then the method as it was.
    unsafe {
        draw(chain, flags, outermost);
        let original: Present = std::mem::transmute(next(
            &PRESENT,
            &PRESENT_REAL,
            &PRESENT_SLOT,
            present as *const () as usize,
            outermost,
        ));
        original(chain, interval, flags)
    }
}

unsafe extern "system" fn present1(
    chain: *mut c_void,
    interval: u32,
    flags: u32,
    parameters: *const c_void,
) -> HRESULT {
    let _call = Call::enter();
    let (_present, outermost) = Present0::enter();
    // SAFETY: as `present`.
    unsafe {
        draw(chain, flags, outermost);
        let original: Present1 = std::mem::transmute(next(
            &PRESENT1,
            &PRESENT1_REAL,
            &PRESENT1_SLOT,
            present1 as *const () as usize,
            outermost,
        ));
        original(chain, interval, flags, parameters)
    }
}

#[cfg(test)]
mod tests {
    use super::in_file;

    /// A library file with one section at `rva` 0x1000, kept at 0x400 in the file.
    fn library(base: u64, pointer: u64) -> Vec<u8> {
        let mut file = vec![0u8; 0x600];
        file[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        file[0x80..0x84].copy_from_slice(b"PE\0\0");
        file[0x86..0x88].copy_from_slice(&1u16.to_le_bytes());
        file[0x94..0x96].copy_from_slice(&240u16.to_le_bytes());
        let optional = 0x98;
        file[optional..optional + 2].copy_from_slice(&0x20Bu16.to_le_bytes());
        file[optional + 24..optional + 32].copy_from_slice(&base.to_le_bytes());
        file[optional + 56..optional + 60].copy_from_slice(&0x3000u32.to_le_bytes());
        let section = optional + 240;
        file[section + 12..section + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        file[section + 16..section + 20].copy_from_slice(&0x200u32.to_le_bytes());
        file[section + 20..section + 24].copy_from_slice(&0x400u32.to_le_bytes());
        file[0x410..0x418].copy_from_slice(&pointer.to_le_bytes());
        file
    }

    #[test]
    fn a_slot_is_read_from_the_library_file_as_it_was_before_any_hook() {
        let base = 0x1_8000_0000;
        let file = library(base, base + 0x2040);
        assert_eq!(in_file(&file, 0x1010), Some(0x2040));
        // Outside every section, across a section's end, and a pointer that
        // is not into the library.
        assert_eq!(in_file(&file, 0x2000), None);
        assert_eq!(in_file(&file, 0x11FC), None);
        assert_eq!(in_file(&library(base, base + 0x9000), 0x1010), None);
        assert_eq!(in_file(&library(base, 0x10), 0x1010), None);
        assert_eq!(in_file(b"MZ", 0x1010), None);
    }
}
