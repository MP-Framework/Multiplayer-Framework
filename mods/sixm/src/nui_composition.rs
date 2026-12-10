//! Opt-in adapter for the built-in directory only. The renderer is an embedded,
//! versioned DLL; no paths or native callbacks are accepted from resources.
use serde_json::Value;
use std::{collections::BTreeMap, io::Write, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE, HWND, LPARAM},
    System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    UI::WindowsAndMessaging::{
        EnumWindows, GA_ROOT, GetAncestor, GetClassNameW, GetWindowThreadProcessId,
    },
};

#[path = "directory/assets.rs"]
mod menu_assets;

static IMAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sixm-nui-composition.dll"));
const CAP: usize = 64 * 1024;
type Abi = unsafe extern "system" fn() -> u32;
type Start = unsafe extern "system" fn(isize) -> u64;
type Send = unsafe extern "system" fn(u64, *const u8, usize) -> bool;
type Poll = unsafe extern "system" fn(u64, *mut u8, usize) -> isize;
type Stop = unsafe extern "system" fn(u64) -> bool;

struct Module(usize);
// No HWNDs or Rust-owned data cross the ABI. Exports use synchronized queues.
impl Drop for Module {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0 as HMODULE);
        }
    }
}
pub struct Pane {
    _module: Module,
    _folder: tempfile::TempDir,
    send: Send,
    poll: Poll,
    stop: Stop,
    id: u64,
    buf: Vec<u8>,
    pub generation: u64,
}
unsafe extern "system" fn find(h: HWND, arg: LPARAM) -> i32 {
    let mut pid = 0;
    let mut class = [0u16; 32];
    unsafe {
        GetWindowThreadProcessId(h, &mut pid);
        if pid != std::process::id() || GetAncestor(h, GA_ROOT) != h {
            return 1;
        }
        let n = GetClassNameW(h, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
        if ["sgaWindowClass", "larp"]
            .iter()
            .any(|name| name.encode_utf16().eq(class[..n].iter().copied()))
        {
            *(arg as *mut HWND) = h;
            return 0;
        }
    }
    1
}
impl Pane {
    pub fn enabled() -> bool {
        !IMAGE.is_empty()
            && std::env::var_os("SIXM_SINGLE_WINDOW_NUI").as_deref()
                == Some(std::ffi::OsStr::new("1"))
    }
    pub fn start(generation: u64, files: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        if !Self::enabled() || !menu_assets::matches(files) {
            return Err("Single-window NUI disabled".into());
        }
        let mut hwnd: HWND = null_mut();
        unsafe {
            EnumWindows(Some(find), (&mut hwnd as *mut HWND) as LPARAM);
        }
        if hwnd.is_null() {
            return Err("No supported owned game window".into());
        }
        let folder = tempfile::Builder::new()
            .prefix("sixm-composition-module-")
            .tempdir()
            .map_err(|e| e.to_string())?;
        let path = folder.path().join("sixm-nui-composition.dll");
        {
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|e| e.to_string())?;
            f.write_all(IMAGE).map_err(|e| e.to_string())?;
            f.sync_all().map_err(|e| e.to_string())?;
        }
        use std::os::windows::ffi::OsStrExt;
        let utf: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let module =
            unsafe { LoadLibraryExW(utf.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let module = Module(module as usize);
        macro_rules! symbol {
            ($name:literal, $t:ty) => {{
                let p =
                    unsafe { GetProcAddress(module.0 as HMODULE, concat!($name, "\0").as_ptr()) }
                        .ok_or(concat!("Missing ", $name))?;
                unsafe { std::mem::transmute::<_, $t>(p) }
            }};
        }
        let abi = symbol!("sixm_composition_abi", Abi);
        let start = symbol!("sixm_composition_start", Start);
        let send = symbol!("sixm_composition_send", Send);
        let poll = symbol!("sixm_composition_poll", Poll);
        let stop = symbol!("sixm_composition_stop", Stop);
        if unsafe { abi() } != 1 {
            return Err("Unsupported composition ABI".into());
        }
        let id = unsafe { start(hwnd as isize) };
        if id == 0 {
            return Err("Could not start composition session".into());
        }
        Ok(Self {
            _module: module,
            _folder: folder,
            send,
            poll,
            stop,
            id,
            buf: vec![0; CAP],
            generation,
        })
    }
    pub fn send(&self, value: &Value) -> Result<(), String> {
        let data = serde_json::to_vec(value).map_err(|e| e.to_string())?;
        if unsafe { (self.send)(self.id, data.as_ptr(), data.len()) } {
            Ok(())
        } else {
            Err("Composition queue unavailable".into())
        }
    }
    pub fn poll(&mut self) -> Result<Option<Value>, String> {
        let n = unsafe { (self.poll)(self.id, self.buf.as_mut_ptr(), self.buf.len()) };
        if n < 0 {
            return Err("Composition session ended".into());
        }
        if n == 0 {
            return Ok(None);
        }
        serde_json::from_slice(&self.buf[..(n as usize).min(CAP)])
            .map(Some)
            .map_err(|e| e.to_string())
    }
}
impl Drop for Pane {
    fn drop(&mut self) {
        unsafe {
            (self.stop)(self.id);
        }
    }
}
