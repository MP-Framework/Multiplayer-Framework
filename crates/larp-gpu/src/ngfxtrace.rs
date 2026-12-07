//! An Nsight Graphics GPU Trace started by the layer itself, for a run
//! launched by Nsight with `--start-with-ngfx-sdk` (`runs/nsight-trace.ps1`).
//!
//! `LARP_NGFX_TRACE_AFTER_S=<s>`: once the title has drawn its world (over
//! [`WORLD_DRAWS`] draws a frame) for that many seconds, the trace starts;
//! Nsight's own `--limit-to-frames` ends it. Under Nsight the driver keeps no
//! pipeline cache, so how long the world takes to load is not known ahead:
//! a start by time from launch caught the loading screen.
//!
//! The calls are those of the Nsight Graphics SDK's headers
//! (`NGFX_GPUTrace_D3D12.h`, `Impl/NGFX_Core.h`): the injected target
//! library's exports, found by name, each taking a struct whose first field
//! is its version (`sizeof | 1 << 16`).

use std::sync::Mutex;
use std::time::Duration;

use windows::Win32::Graphics::Direct3D12::ID3D12CommandQueue;
use windows::core::Interface;

/// Draws a frame over which the title is taken to be drawing its world (its
/// menus draw some tens).
const WORLD_DRAWS: f64 = 500.0;

/// The GPU Trace target library Nsight injects (`NGFX_GPU_TRACE_TARGET_LIB_NAME`).
const TARGET_LIB: &str = "WarpVizTarget.dll";

struct State {
    /// Seconds of the world drawn so far.
    world: Duration,
    /// Whether the trace was asked for (once a run).
    done: bool,
}

static STATE: Mutex<State> = Mutex::new(State { world: Duration::ZERO, done: false });

fn after() -> Option<Duration> {
    static AFTER: std::sync::OnceLock<Option<Duration>> = std::sync::OnceLock::new();
    *AFTER.get_or_init(|| {
        let s = std::env::var("LARP_NGFX_TRACE_AFTER_S").ok()?.trim().parse::<f64>().ok()?;
        tracing::info!(seconds = s, "Nsight trace: started by the layer after this many seconds of the world drawn");
        Some(Duration::from_secs_f64(s.max(0.0)))
    })
}

/// A frame-rate window of `elapsed` with `draws` draws a frame: counts the
/// world's time and starts the trace once it is due, on `queue`.
pub(crate) fn window(draws: f64, elapsed: Duration, queue: impl FnOnce() -> Option<ID3D12CommandQueue>) {
    let Some(after) = after() else { return };
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if s.done {
        return;
    }
    if draws > WORLD_DRAWS {
        s.world += elapsed;
    }
    if s.world < after {
        return;
    }
    s.done = true;
    drop(s);
    match queue().ok_or("no graphics queue").and_then(|q| start(&q)) {
        Ok(()) => tracing::info!("Nsight trace: started"),
        Err(e) => tracing::warn!(error = e, "Nsight trace: not started"),
    }
}

#[repr(C)]
struct Version {
    version: u32,
}

#[repr(C)]
struct Activate {
    version: u32,
    queue: *mut std::ffi::c_void,
}

const fn version<T>() -> u32 {
    size_of::<T>() as u32 | 1 << 16
}

type Call<T> = unsafe extern "C" fn(*mut T) -> i32;

fn start(queue: &ID3D12CommandQueue) -> Result<(), &'static str> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let name: Vec<u16> = TARGET_LIB.encode_utf16().chain([0]).collect();
    // SAFETY: a plain lookup of a loaded module by name.
    let module = unsafe { GetModuleHandleW(name.as_ptr()) };
    if module.is_null() {
        return Err("Nsight's GPU Trace library is not loaded (launched without Nsight's GPU Trace?)");
    }
    let find = |export: &'static [u8]| {
        // SAFETY: a lookup of a NUL-terminated name in a loaded module.
        unsafe { GetProcAddress(module, export.as_ptr()) }
    };
    let (Some(init), Some(activate), Some(begin)) = (
        find(b"NGFX_GPUTrace_InitializeTraceActivityD3D12\0"),
        find(b"NGFX_GPUTrace_ActivateTraceD3D12\0"),
        find(b"NGFX_GPUTrace_StartTraceD3D12\0"),
    ) else {
        return Err("Nsight's GPU Trace library lacks the SDK's D3D12 calls");
    };
    // SAFETY: the exports' signatures are the SDK headers' (one struct
    // pointer in, a result out, 0 success); the structs are laid out as theirs.
    unsafe {
        let init: Call<Version> = std::mem::transmute(init);
        let activate: Call<Activate> = std::mem::transmute(activate);
        let begin: Call<Version> = std::mem::transmute(begin);
        let r = init(&mut Version { version: version::<Version>() });
        if r != 0 {
            tracing::warn!(result = r, "Nsight trace: InitializeTraceActivityD3D12 failed");
            return Err("InitializeTraceActivityD3D12 failed");
        }
        let r = activate(&mut Activate { version: version::<Activate>(), queue: queue.as_raw() });
        if r != 0 {
            tracing::warn!(result = r, "Nsight trace: ActivateTraceD3D12 failed");
            return Err("ActivateTraceD3D12 failed");
        }
        let r = begin(&mut Version { version: version::<Version>() });
        if r != 0 {
            tracing::warn!(result = r, "Nsight trace: StartTraceD3D12 failed");
            return Err("StartTraceD3D12 failed");
        }
    }
    Ok(())
}
