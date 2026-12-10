//! Exercise the public composition ABI against a hidden window owned by this executable.
#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        ptr::{null, null_mut},
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::FreeLibrary,
        System::LibraryLoader::{GetProcAddress, LoadLibraryW},
        UI::WindowsAndMessaging::*,
    };
    let path = std::env::args()
        .nth(1)
        .ok_or("pass the composition DLL path")?;
    let path = std::fs::canonicalize(path)?;
    let file: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let module = unsafe { LoadLibraryW(file.as_ptr()) };
    if module.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    macro_rules! proc {
        ($name:ident, $sig:ty) => {{
            let name = concat!(stringify!($name), "\0");
            let p = unsafe { GetProcAddress(module, name.as_ptr()) }.ok_or(name)?;
            unsafe { std::mem::transmute::<_, $sig>(p) }
        }};
    }
    let abi = proc!(sixm_composition_abi, extern "system" fn() -> u32);
    let start = proc!(sixm_composition_start, extern "system" fn(isize) -> u64);
    let stop = proc!(sixm_composition_stop, extern "system" fn(u64) -> bool);
    let send = proc!(
        sixm_composition_send,
        unsafe extern "system" fn(u64, *const u8, usize) -> bool
    );
    let poll = proc!(
        sixm_composition_poll,
        unsafe extern "system" fn(u64, *mut u8, usize) -> isize
    );
    assert_eq!(abi(), 1);
    assert_eq!(start(0), 0);
    let class: Vec<u16> = "STATIC".encode_utf16().chain(Some(0)).collect();
    let h = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            1024,
            720,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        )
    };
    if h.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    let pump = || unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        std::thread::sleep(Duration::from_millis(8));
    };
    let mut buf = vec![0u8; 64 * 1024];
    let id = start(h as isize);
    assert!(id > 0);
    assert_eq!(start(h as isize), 0);
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        pump();
        let n = unsafe { poll(id, buf.as_mut_ptr(), buf.len()) };
        if n > 0 {
            let v = serde_json::from_slice::<serde_json::Value>(&buf[..n as usize])?;
            if v["op"] != "ready" {
                return Err(format!("Unexpected startup event: {v}").into());
            }
            break;
        }
        if n < 0 || Instant::now() > deadline {
            return Err("composition did not become ready".into());
        }
    }
    let message = br#"{"op":"msg","data":{"type":"sixm-directory","servers":[]}}"#;
    assert!(unsafe { send(id, message.as_ptr(), message.len()) });
    assert!(stop(id));
    assert!(!unsafe { send(id, message.as_ptr(), message.len()) });
    assert_eq!(unsafe { poll(id, buf.as_mut_ptr(), buf.len()) }, -1);
    let retry = Instant::now() + Duration::from_secs(4);
    let id2 = loop {
        pump();
        let next = start(h as isize);
        if next > 0 {
            break next;
        }
        if Instant::now() > retry {
            return Err("composition did not relinquish the window".into());
        }
    };
    assert_ne!(id, id2);
    assert!(!stop(id));
    assert!(stop(id2)); // teardown while startup can still be outstanding
    assert_ne!(unsafe { FreeLibrary(module) }, 0);
    let after = Instant::now() + Duration::from_millis(700);
    while Instant::now() < after {
        pump();
    }
    assert_ne!(unsafe { IsWindow(h) }, 0);
    unsafe {
        DestroyWindow(h);
    }
    println!(
        "PASS: DLL ABI, hidden directory ready, stale session rejected, safe stop and restart, stop during startup"
    );
    Ok(())
}
#[cfg(not(windows))]
fn main() {}
