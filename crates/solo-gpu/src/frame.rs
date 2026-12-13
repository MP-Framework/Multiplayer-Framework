//! Panels copied into each frame on its way to the screen: the factory's
//! swap chain creation is hooked to learn the queue, then the chain's
//! presents. Nothing of larp is needed, and no window can cover the result.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows_core::{HRESULT, IUnknown, Interface};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

use crate::overlay;

type ForHwnd = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void, *const c_void, *const c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
type Create = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
type Present = unsafe extern "system" fn(*mut c_void, u32, u32) -> HRESULT;
type Present1 = unsafe extern "system" fn(*mut c_void, u32, u32, *const c_void) -> HRESULT;

static FOR_HWND: Methods = Methods::new();
static CREATE: Methods = Methods::new();
static PRESENT: Methods = Methods::new();
static PRESENT1: Methods = Methods::new();

/// A method as it was before our hook, for every class hooked.
///
/// Frame generation brings a swap chain class of its own, whose present
/// calls the system's. One remembered method for both sent the system's
/// swap chain into the other class's present.
struct Methods([(AtomicUsize, AtomicUsize); 8]);

impl Methods {
    const fn new() -> Self {
        Self([const { (AtomicUsize::new(0), AtomicUsize::new(0)) }; 8])
    }

    /// Remembers what vtable slot `slot` held. `false`: no room, leave it unhooked.
    fn keep(&self, slot: usize, was: usize) -> bool {
        for (at, method) in &self.0 {
            let seen = at.load(Ordering::Acquire);
            if seen == slot {
                method.store(was, Ordering::Release);
                return true;
            }
            if seen == 0 {
                // The method first: a present may look the slot up at once.
                method.store(was, Ordering::Release);
                at.store(slot, Ordering::Release);
                return true;
            }
        }
        false
    }

    /// The method `object`'s own class had at `index`. A class we never
    /// hooked got here with a copy of a hooked vtable: the first one's.
    unsafe fn of(&self, object: *mut c_void, index: usize) -> usize {
        // SAFETY: a COM object, its first word is its vtable; not read, only its address.
        let slot = unsafe { (*(object as *const *mut usize)).wrapping_add(index) } as usize;
        let found = self.0.iter().find(|(at, _)| at.load(Ordering::Acquire) == slot);
        found.unwrap_or(&self.0[0]).1.load(Ordering::Acquire)
    }
}

/// One at a time writes vtables.
static HOOKING: Mutex<()> = Mutex::new(());
/// Each swap chain and the queue it was made with.
static CHAINS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
static DRAWER: Mutex<Option<Drawer>> = Mutex::new(None);

const SLOTS: usize = 4;

struct Slot {
    allocator: ID3D12CommandAllocator,
    upload: Option<(ID3D12Resource, u64)>,
    done: u64,
}

struct Drawer {
    queue: usize,
    device: ID3D12Device,
    list: ID3D12GraphicsCommandList,
    fence: ID3D12Fence,
    next: u64,
    slots: Vec<Slot>,
    painted: (u64, u32, u32),
    pictures: Vec<overlay::Picture>,
}

// SAFETY: D3D12 objects may be used from any thread; the mutex serialises us.
unsafe impl Send for Drawer {}

/// Puts `hook` in `object`'s vtable at `index`, keeping what was there in
/// `original`. A second object of the same class finds it done.
unsafe fn swap(object: *mut c_void, index: usize, hook: usize, original: &Methods) {
    let _one = HOOKING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: a COM object: its first word is its vtable.
    unsafe {
        let slot = (*(object as *const *mut usize)).add(index);
        let was = slot.read();
        if was == hook {
            return;
        }
        let mut old = 0;
        if VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut old) == 0 {
            return;
        }
        if original.keep(slot as usize, was) {
            slot.write(hook);
        }
        VirtualProtect(slot.cast(), 8, old, &mut old);
    }
}

/// Hooks swap chain creation. Call before the game makes its swap chain.
pub fn hook() {
    // SAFETY: a factory of our own, whose class the game's shares.
    match unsafe { CreateDXGIFactory2::<IDXGIFactory2>(DXGI_CREATE_FACTORY_FLAGS(0)) } {
        Ok(factory) => {
            // SAFETY: slots 10 and 15 are CreateSwapChain and CreateSwapChainForHwnd.
            unsafe {
                swap(factory.as_raw(), 10, create as *const () as usize, &CREATE);
                swap(factory.as_raw(), 15, for_hwnd as *const () as usize, &FOR_HWND);
            }
            tracing::info!("frame: swap chain creation hooked");
            // Kept for the process, so the vtable's module stays.
            std::mem::forget(factory);
        }
        Err(e) => tracing::error!("frame: no DXGI factory: {e}"),
    }
}

unsafe extern "system" fn for_hwnd(this: *mut c_void, device: *mut c_void, window: *mut c_void, desc: *const c_void, full: *const c_void, output: *mut c_void, chain: *mut *mut c_void) -> HRESULT {
    // SAFETY: the method as it was, with its arguments.
    unsafe {
        let original: ForHwnd = std::mem::transmute(FOR_HWND.of(this, 15));
        let result = original(this, device, window, desc, full, output, chain);
        if result.is_ok() {
            made(device, *chain);
        }
        result
    }
}

unsafe extern "system" fn create(this: *mut c_void, device: *mut c_void, desc: *mut c_void, chain: *mut *mut c_void) -> HRESULT {
    // SAFETY: the method as it was, with its arguments.
    unsafe {
        let original: Create = std::mem::transmute(CREATE.of(this, 10));
        let result = original(this, device, desc, chain);
        if result.is_ok() {
            made(device, *chain);
        }
        result
    }
}

unsafe fn made(device: *mut c_void, chain: *mut c_void) {
    // SAFETY: the creation's own device argument and the chain it returned.
    unsafe {
        let Some(unknown) = IUnknown::from_raw_borrowed(&device) else { return };
        let Ok(queue) = unknown.cast::<ID3D12CommandQueue>() else { return };
        let mut chains = CHAINS.lock().unwrap_or_else(|e| e.into_inner());
        chains.retain(|c| c.0 != chain as usize);
        chains.push((chain as usize, queue.as_raw() as usize));
        // The queue outlives its swap chain: held for the process.
        std::mem::forget(queue);
        swap(chain, 8, present as *const () as usize, &PRESENT);
        swap(chain, 22, present1 as *const () as usize, &PRESENT1);
        tracing::info!("frame: a swap chain made; its presents hooked");
    }
}

unsafe extern "system" fn present(chain: *mut c_void, interval: u32, flags: u32) -> HRESULT {
    // SAFETY: draws on the chain presenting, then the method as it was.
    unsafe {
        draw(chain, flags);
        let original: Present = std::mem::transmute(PRESENT.of(chain, 8));
        original(chain, interval, flags)
    }
}

unsafe extern "system" fn present1(chain: *mut c_void, interval: u32, flags: u32, parameters: *const c_void) -> HRESULT {
    // SAFETY: as `present`.
    unsafe {
        draw(chain, flags);
        let original: Present1 = std::mem::transmute(PRESENT1.of(chain, 22));
        original(chain, interval, flags, parameters)
    }
}

unsafe fn draw(chain: *mut c_void, flags: u32) {
    // A test present shows nothing.
    if flags & DXGI_PRESENT_TEST.0 != 0 {
        return;
    }
    let queue = CHAINS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|c| c.0 == chain as usize).map(|c| c.1);
    let Some(queue) = queue else { return };
    // SAFETY: the chain presenting now and the queue it was made with.
    if let Err(e) = unsafe { copy(chain, queue) } {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::error!("frame: panels not drawn: {e}"));
    }
}

/// A channel as the frame's format holds it.
fn half(v: f32) -> u16 {
    if v <= 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let exponent = ((bits >> 23) as i32 - 112).clamp(0, 30);
    ((exponent as u16) << 10) | ((bits >> 13) & 0x3FF) as u16
}

fn write(format: DXGI_FORMAT, bgrx: u32, out: &mut [u8]) {
    let [b, g, r, _] = bgrx.to_le_bytes();
    match format {
        DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => out.copy_from_slice(&[b, g, r, 255]),
        // HDR10 expects PQ: scaled down so white is not at full brightness.
        DXGI_FORMAT_R10G10B10A2_UNORM => {
            let c = |v: u8| u32::from(v) * 3;
            out.copy_from_slice(&(c(r) | c(g) << 10 | c(b) << 20 | 3 << 30).to_le_bytes());
        }
        // scRGB: linear, 1.0 is 80 nits.
        DXGI_FORMAT_R16G16B16A16_FLOAT => {
            for (i, v) in [r, g, b].into_iter().enumerate() {
                let linear = (f32::from(v) / 255.0).powf(2.2) * 2.5;
                out[i * 2..i * 2 + 2].copy_from_slice(&half(linear).to_le_bytes());
            }
            out[6..8].copy_from_slice(&0x3C00u16.to_le_bytes());
        }
        _ => out.copy_from_slice(&[r, g, b, 255]),
    }
}

unsafe fn copy(chain: *mut c_void, queue_at: usize) -> windows_core::Result<()> {
    // SAFETY: all objects are the chain's, its queue's or our own; the copies stay inside the back buffer.
    unsafe {
        let Some(unknown) = IUnknown::from_raw_borrowed(&chain) else { return Ok(()) };
        let swap_chain: IDXGISwapChain3 = unknown.cast()?;
        let back: ID3D12Resource = swap_chain.GetBuffer(swap_chain.GetCurrentBackBufferIndex())?;
        let desc = back.GetDesc();
        let (width, height, format) = (desc.Width as u32, desc.Height, desc.Format);

        let mut held = DRAWER.lock().unwrap_or_else(|e| e.into_inner());
        if held.as_ref().is_none_or(|d| d.queue != queue_at) {
            let raw = queue_at as *mut c_void;
            let Some(queue) = ID3D12CommandQueue::from_raw_borrowed(&raw) else { return Ok(()) };
            let mut device: Option<ID3D12Device> = None;
            queue.GetDevice(&mut device)?;
            let Some(device) = device else { return Ok(()) };
            let mut slots = Vec::new();
            for _ in 0..SLOTS {
                slots.push(Slot { allocator: device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?, upload: None, done: 0 });
            }
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &slots[0].allocator, None)?;
            list.Close()?;
            let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            *held = Some(Drawer { queue: queue_at, device, list, fence, next: 0, slots, painted: (0, 0, 0), pictures: Vec::new() });
        }
        let Some(d) = held.as_mut() else { return Ok(()) };

        let wanted = (overlay::change(), width, height);
        if d.painted != wanted {
            d.pictures = overlay::pictures(width as i32, height as i32);
            d.painted = wanted;
        }
        if d.pictures.is_empty() {
            return Ok(());
        }

        let size = if format == DXGI_FORMAT_R16G16B16A16_FLOAT { 8usize } else { 4 };
        // Where each picture lies in the upload buffer: rows 256 apart, starts 512.
        let mut places = Vec::new();
        let mut total = 0u64;
        for p in &d.pictures {
            let pitch = (p.width as usize * size).next_multiple_of(256);
            places.push((total, pitch));
            total += (pitch * p.height as usize).next_multiple_of(512) as u64;
        }

        d.next += 1;
        let index = d.next as usize % SLOTS;
        let done = d.slots[index].done;
        if d.fence.GetCompletedValue() < done {
            // No event: returns when the value is reached.
            d.fence.SetEventOnCompletion(done, Default::default())?;
        }
        if d.slots[index].upload.as_ref().is_none_or(|u| u.1 < total) {
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
            let buffer = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: total,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let mut made: Option<ID3D12Resource> = None;
            d.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &buffer, D3D12_RESOURCE_STATE_GENERIC_READ, None, &mut made)?;
            let Some(made) = made else { return Ok(()) };
            d.slots[index].upload = Some((made, total));
        }
        let Some((upload, _)) = d.slots[index].upload.clone() else { return Ok(()) };
        let mut mapped = std::ptr::null_mut();
        upload.Map(0, None, Some(&mut mapped))?;
        for (p, &(at, pitch)) in d.pictures.iter().zip(&places) {
            for y in 0..p.height as usize {
                let row = std::slice::from_raw_parts_mut((mapped as *mut u8).add(at as usize + y * pitch), p.width as usize * size);
                for (x, out) in row.chunks_exact_mut(size).enumerate() {
                    write(format, p.pixels[y * p.width as usize + x], out);
                }
            }
        }
        upload.Unmap(0, None);

        let allocator = &d.slots[index].allocator;
        allocator.Reset()?;
        d.list.Reset(allocator, None)?;
        let barrier = |before, after| D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: std::mem::transmute_copy(&back),
                    Subresource: 0,
                    StateBefore: before,
                    StateAfter: after,
                }),
            },
        };
        d.list.ResourceBarrier(&[barrier(D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_DEST)]);
        for (p, &(at, pitch)) in d.pictures.iter().zip(&places) {
            if p.x + p.width > width || p.y + p.height > height {
                continue;
            }
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&upload),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: at,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: p.width, Height: p.height, Depth: 1, RowPitch: pitch as u32 },
                    },
                },
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&back),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            d.list.CopyTextureRegion(&to, p.x, p.y, 0, &from, None);
        }
        d.list.ResourceBarrier(&[barrier(D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PRESENT)]);
        d.list.Close()?;
        let raw = queue_at as *mut c_void;
        let Some(queue) = ID3D12CommandQueue::from_raw_borrowed(&raw) else { return Ok(()) };
        queue.ExecuteCommandLists(&[Some(d.list.cast::<ID3D12CommandList>()?)]);
        queue.Signal(&d.fence, d.next)?;
        d.slots[index].done = d.next;
        static DRAWN: std::sync::Once = std::sync::Once::new();
        DRAWN.call_once(|| tracing::info!("frame: first panels drawn into a {width}x{height} frame, format {}", format.0));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static HOOKED: Methods = Methods::new();
    static CALLS: Mutex<Vec<&str>> = Mutex::new(Vec::new());

    /// A swap chain: its vtable, and the one it passes frames on to.
    #[repr(C)]
    struct Chain {
        vtable: *mut usize,
        inner: *mut c_void,
    }

    unsafe extern "system" fn system(chain: *mut c_void, _: u32, _: u32) -> HRESULT {
        // SAFETY: only ever called on a `Chain`.
        assert!(unsafe { (*(chain as *const Chain)).inner.is_null() }, "the system's present on another class");
        CALLS.lock().unwrap().push("system");
        HRESULT(0)
    }

    unsafe extern "system" fn generator(chain: *mut c_void, interval: u32, flags: u32) -> HRESULT {
        // SAFETY: as `system`.
        let inner = unsafe { (*(chain as *const Chain)).inner };
        assert!(!inner.is_null(), "the generator's present on the system's swap chain");
        CALLS.lock().unwrap().push("generator");
        // SAFETY: the inner chain's own method, from its vtable.
        unsafe {
            let present: Present = std::mem::transmute((*(*(inner as *const Chain)).vtable.add(8)));
            present(inner, interval, flags)
        }
    }

    unsafe extern "system" fn hook(chain: *mut c_void, interval: u32, flags: u32) -> HRESULT {
        // SAFETY: as `present`.
        unsafe {
            let original: Present = std::mem::transmute(HOOKED.of(chain, 8));
            original(chain, interval, flags)
        }
    }

    #[test]
    fn each_class_gets_its_own_present() {
        let mut ours = [system as *const () as usize; 23];
        let mut theirs = [generator as *const () as usize; 23];
        let mut real = Chain { vtable: ours.as_mut_ptr(), inner: std::ptr::null_mut() };
        let real = (&raw mut real).cast::<c_void>();
        let mut made = Chain { vtable: theirs.as_mut_ptr(), inner: real };
        let made = (&raw mut made).cast::<c_void>();
        // SAFETY: two chains of ours, whose methods are the ones above.
        unsafe {
            for chain in [real, made, made, real] {
                swap(chain, 8, hook as *const () as usize, &HOOKED);
            }
            assert!(hook(made, 1, 0).is_ok());
            assert!(hook(real, 1, 0).is_ok());
        }
        assert_eq!(*CALLS.lock().unwrap(), ["generator", "system", "system"]);
        assert_eq!((ours[8], theirs[8]), (hook as *const () as usize, hook as *const () as usize));
    }

    #[test]
    fn no_room_leaves_the_class_alone() {
        let full = Methods::new();
        assert!((1..=8).all(|slot| full.keep(slot, slot * 10)));
        assert!(!full.keep(9, 90));
        assert!(full.keep(3, 31));
    }
}
