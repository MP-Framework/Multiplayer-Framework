//! PlayStation and Switch Pro pads, read by sixm itself from HID.
//!
//! Runners that read these pads from HID themselves (LarpCity does when no
//! SDL3.dll is beside the game, so as to drive the DualSense's adaptive
//! triggers, light bar and rumble) show them to neither XInput nor SDL3, the two ways sixm reads a
//! pad (`pad_source`): the pad works in the game and does nothing in sixm.
//! So sixm opens such a pad too, **for reading only, and shared**: Windows
//! hands every open handle its own copy of each input report, and nothing is
//! ever written to the device, so the runner's own reading and everything it
//! drives on the pad are untouched. The game still gets the pad from the
//! runner; `gameinput_hold` keeps it from the game while sixm holds the
//! input.
//!
//! The approach and the report layouts follow Kerosene's `src/pads.cpp`
//! (https://github.com/ACDevkit/Kerosene, by ACDevkit and the Kerosene
//! contributors, MIT: see `mods/sixm/KEROSENE-LICENSE`), which reads them the same way for its menu; the layouts
//! are the public ones Linux's hid-sony, hid-playstation and hid-nintendo
//! drivers read.
//!
//! One thread of its own reads them, so a pad that stalls (a Bluetooth drop)
//! never holds up a frame. It looks for pads every few seconds and ends when
//! sixm unloads.

use larp_mod_api::{RawPad, pad};

/// What kind of pad a HID device is, by its vendor and product.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Ds4,
    DualSense,
    SwitchPro,
}

impl Kind {
    pub(crate) fn of(vendor: u16, product: u16) -> Option<Kind> {
        match (vendor, product) {
            // DualShock 4 v1 and v2, and Sony's DS4 wireless adapter.
            // Not the Sony wireless adapter (0x0BA0): it sends reports with no pad
            // paired, which would be read as a pad holding whatever it reports.
            (0x054C, 0x05C4 | 0x09CC) => Some(Kind::Ds4),
            // DualSense and DualSense Edge.
            (0x054C, 0x0CE6 | 0x0DF2) => Some(Kind::DualSense),
            // Switch Pro (and 8BitDo pads in Switch mode).
            (0x057E, 0x2009) => Some(Kind::SwitchPro),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Ds4 => "DualShock 4",
            Kind::DualSense => "DualSense",
            Kind::SwitchPro => "Switch Pro controller",
        }
    }
}

/// A stick byte (0 to 255, centre 128) as -1 to 1.
fn stick(v: u8) -> f32 {
    ((f32::from(v) - 127.5) / 127.5).clamp(-1.0, 1.0)
}
fn trigger(v: u8) -> f32 {
    f32::from(v) / 255.0
}

/// The D-pad from a hat: 0 up, then clockwise; 8 or more, none.
fn hat(h: u8) -> u32 {
    const HAT: [u32; 8] = [
        pad::UP,
        pad::UP | pad::RIGHT,
        pad::RIGHT,
        pad::DOWN | pad::RIGHT,
        pad::DOWN,
        pad::DOWN | pad::LEFT,
        pad::LEFT,
        pad::UP | pad::LEFT,
    ];
    HAT.get(usize::from(h)).copied().unwrap_or(0)
}

/// A PlayStation pad's hat and face buttons (`b0`), then shoulders, sticks,
/// share and options (`b1`), by place: Cross is A, Circle B. The PS button
/// and the touchpad click have no bit.
fn sony_buttons(b0: u8, b1: u8) -> u32 {
    let bits = [
        (b0 & 0x10, pad::X), // square
        (b0 & 0x20, pad::A), // cross
        (b0 & 0x40, pad::B), // circle
        (b0 & 0x80, pad::Y), // triangle
        (b1 & 0x01, pad::LEFT_SHOULDER),
        (b1 & 0x02, pad::RIGHT_SHOULDER),
        (b1 & 0x10, pad::VIEW), // share / create
        (b1 & 0x20, pad::MENU), // options
        (b1 & 0x40, pad::LEFT_STICK),
        (b1 & 0x80, pad::RIGHT_STICK),
    ];
    bits.iter()
        .filter(|(on, _)| *on != 0)
        .fold(hat(b0 & 0x0F), |all, (_, bit)| all | bit)
}

/// The DualShock 4 layout (also the short report either pad sends over
/// Bluetooth until something asks for the full one): lx ly rx ry b0 b1 b2 l2 r2.
fn ds4_layout(p: &[u8]) -> Option<RawPad> {
    let p = p.get(..9)?;
    Some(RawPad {
        connected: 1,
        buttons: sony_buttons(p[4], p[5]),
        left_trigger: trigger(p[7]),
        right_trigger: trigger(p[8]),
        left_x: stick(p[0]),
        left_y: -stick(p[1]),
        right_x: stick(p[2]),
        right_y: -stick(p[3]),
    })
}

/// The DualSense layout (full report): lx ly rx ry l2 r2 counter b0 b1 b2.
fn dualsense_layout(p: &[u8]) -> Option<RawPad> {
    let p = p.get(..9)?;
    Some(RawPad {
        connected: 1,
        buttons: sony_buttons(p[7], p[8]),
        left_trigger: trigger(p[4]),
        right_trigger: trigger(p[5]),
        left_x: stick(p[0]),
        left_y: -stick(p[1]),
        right_x: stick(p[2]),
        right_y: -stick(p[3]),
    })
}

/// A PlayStation pad's input report `r` (report id first). `report_size`:
/// the device's input report length, which tells a DualSense on USB (64)
/// from one on Bluetooth.
pub(crate) fn parse_sony(kind: Kind, report_size: usize, r: &[u8]) -> Option<RawPad> {
    if r.len() < 10 {
        return None;
    }
    match r[0] {
        // A DualSense on USB sends the full layout as report 1; over
        // Bluetooth report 1 is the short DS4-style one.
        0x01 if kind == Kind::DualSense && report_size == 64 => dualsense_layout(&r[1..]),
        0x01 => ds4_layout(&r[1..]),
        // DualShock 4 over Bluetooth, full report.
        0x11 => ds4_layout(r.get(3..)?),
        // DualSense over Bluetooth, full report.
        0x31 => dualsense_layout(r.get(2..)?),
        _ => None,
    }
}

/// A 12-bit stick value (centre about 2048, up positive) as -1 to 1.
fn stick12(v: u16) -> f32 {
    ((f32::from(v) - 2048.0) / 2047.0).clamp(-1.0, 1.0)
}

/// A Switch Pro controller's input report, by place: its bottom face button
/// (B) is A, as on an Xbox pad. Full reports 0x30 (and 0x21 and 0x31, which
/// carry the same state) once something has switched the pad to them; 0x3F,
/// the simple report it sends over Bluetooth until then.
pub(crate) fn parse_switch(r: &[u8]) -> Option<RawPad> {
    match *r.first()? {
        0x30 | 0x21 | 0x31 => {
            let r = r.get(..12)?;
            let (right, middle, left) = (r[3], r[4], r[5]);
            let bits = [
                (left & 0x02, pad::UP),
                (left & 0x01, pad::DOWN),
                (left & 0x08, pad::LEFT),
                (left & 0x04, pad::RIGHT),
                (right & 0x04, pad::A), // B, bottom
                (right & 0x08, pad::B), // A, right
                (right & 0x01, pad::X), // Y, left
                (right & 0x02, pad::Y), // X, top
                (left & 0x40, pad::LEFT_SHOULDER),
                (right & 0x40, pad::RIGHT_SHOULDER),
                (middle & 0x01, pad::VIEW), // minus
                (middle & 0x02, pad::MENU), // plus
                (middle & 0x08, pad::LEFT_STICK),
                (middle & 0x04, pad::RIGHT_STICK),
            ];
            let twelve = |lo: u8, hi: u8, high_nibble: bool| -> u16 {
                if high_nibble {
                    u16::from(lo >> 4) | (u16::from(hi) << 4)
                } else {
                    u16::from(lo) | (u16::from(hi & 0x0F) << 8)
                }
            };
            Some(RawPad {
                connected: 1,
                buttons: bits
                    .iter()
                    .filter(|(on, _)| *on != 0)
                    .fold(0, |all, (_, bit)| all | bit),
                left_trigger: if left & 0x80 != 0 { 1.0 } else { 0.0 }, // ZL
                right_trigger: if right & 0x80 != 0 { 1.0 } else { 0.0 }, // ZR
                left_x: stick12(twelve(r[6], r[7], false)),
                left_y: stick12(twelve(r[7], r[8], true)),
                right_x: stick12(twelve(r[9], r[10], false)),
                right_y: stick12(twelve(r[10], r[11], true)),
            })
        }
        0x3F => {
            let r = r.get(..12)?;
            let (b1, b2) = (r[1], r[2]);
            let bits = [
                (b1 & 0x01, pad::A),
                (b1 & 0x02, pad::B),
                (b1 & 0x04, pad::X),
                (b1 & 0x08, pad::Y),
                (b1 & 0x10, pad::LEFT_SHOULDER),
                (b1 & 0x20, pad::RIGHT_SHOULDER),
                (b2 & 0x01, pad::VIEW),
                (b2 & 0x02, pad::MENU),
                (b2 & 0x04, pad::LEFT_STICK),
                (b2 & 0x08, pad::RIGHT_STICK),
            ];
            // 0 to 65535, centre 0x8000, down positive.
            let axis = |o: usize| {
                ((f32::from(u16::from_le_bytes([r[o], r[o + 1]])) - 32768.0) / 32767.0)
                    .clamp(-1.0, 1.0)
            };
            Some(RawPad {
                connected: 1,
                buttons: bits
                    .iter()
                    .filter(|(on, _)| *on != 0)
                    .fold(hat(r[3]), |all, (_, bit)| all | bit),
                left_trigger: if b1 & 0x40 != 0 { 1.0 } else { 0.0 },
                right_trigger: if b1 & 0x80 != 0 { 1.0 } else { 0.0 },
                left_x: axis(4),
                left_y: -axis(6),
                right_x: axis(8),
                right_y: -axis(10),
            })
        }
        _ => None,
    }
}

#[cfg(windows)]
pub use win::{read, start, stop, take_note};

#[cfg(not(windows))]
pub fn read() -> Option<RawPad> {
    None
}
#[cfg(not(windows))]
pub fn start() {}
#[cfg(not(windows))]
pub fn stop() {}
#[cfg(not(windows))]
pub fn take_note() -> Option<String> {
    None
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
        SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    };
    use windows_sys::Win32::Devices::HumanInterfaceDevice::{
        HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData,
        HidD_GetAttributes, HidD_GetHidGuid, HidD_GetPreparsedData, HidP_GetCaps,
        PHIDP_PREPARSED_DATA,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        ReadFile,
    };
    use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows_sys::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForMultipleObjects};

    const GENERIC_READ: u32 = 0x8000_0000;
    /// How often to look for pads that came.
    const LOOK: Duration = Duration::from_secs(3);
    /// A pad whose last report is older than this is not used.
    const STALE: Duration = Duration::from_millis(1500);

    struct Latest {
        pad: RawPad,
        at: Instant,
    }
    static LATEST: Mutex<Option<Latest>> = Mutex::new(None);
    static RUN: AtomicBool = AtomicBool::new(false);
    static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
    static NOTES: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn note(line: String) {
        let mut notes = NOTES.lock().unwrap_or_else(|e| e.into_inner());
        if notes.len() < 16 {
            notes.push(line);
        }
    }

    /// A line for sixm's log, if one is waiting.
    pub fn take_note() -> Option<String> {
        let mut notes = NOTES.lock().unwrap_or_else(|e| e.into_inner());
        (!notes.is_empty()).then(|| notes.remove(0))
    }

    /// The newest state of a pad read from HID, if one is open and sending.
    pub fn read() -> Option<RawPad> {
        let latest = LATEST.lock().unwrap_or_else(|e| e.into_inner());
        latest
            .as_ref()
            .filter(|l| l.at.elapsed() < STALE)
            .map(|l| l.pad)
    }

    pub fn start() {
        let mut h = THREAD.lock().unwrap_or_else(|e| e.into_inner());
        if h.is_none() {
            RUN.store(true, Ordering::Release);
            *h = thread::Builder::new()
                .name("sixm-hid-pad".into())
                .spawn(run)
                .ok();
            if h.is_none() {
                RUN.store(false, Ordering::Release);
            }
        }
    }

    pub fn stop() {
        RUN.store(false, Ordering::Release);
        if let Some(h) = THREAD.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = h.join();
        }
        *LATEST.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Whether a report from the pad at `path` is the one used: it is the
    /// pad in use, or there is none, or that one has gone quiet.
    fn takes_over(owner: Option<&[u16]>, path: &[u16], quiet: bool) -> bool {
        owner.is_none_or(|o| o == path) || quiet
    }

    /// The pad at `path` is gone: if it was the one in use, its buttons and
    /// sticks go with it (they stayed held until stale before).
    fn forget(owner: &mut Option<Vec<u16>>, path: &[u16]) {
        if owner.as_deref() == Some(path) {
            *owner = None;
            *LATEST.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    #[test]
    fn one_pad_at_a_time_and_the_next_only_when_it_goes_quiet() {
        let (a, b) = ([1u16, 2].as_slice(), [3u16].as_slice());
        assert!(takes_over(None, a, false), "the first pad sending");
        assert!(takes_over(Some(a), a, false), "the pad in use");
        assert!(!takes_over(Some(a), b, false), "a second pad is not mixed in");
        assert!(takes_over(Some(a), b, true), "it takes over once the first is quiet");
    }

    struct Dev {
        path: Vec<u16>,
        kind: Kind,
        handle: HANDLE,
        event: HANDLE,
        overlapped: Box<OVERLAPPED>,
        buf: Vec<u8>,
        pending: bool,
    }

    impl Dev {
        fn close(&mut self) {
            // SAFETY: our own handles; a read still running is cancelled and
            // waited for, so the buffer and OVERLAPPED stay ours until done.
            unsafe {
                if self.pending {
                    CancelIoEx(self.handle, &*self.overlapped);
                    let mut got = 0;
                    GetOverlappedResult(self.handle, &*self.overlapped, &mut got, 1);
                    self.pending = false;
                }
                if self.handle != INVALID_HANDLE_VALUE {
                    CloseHandle(self.handle);
                    self.handle = INVALID_HANDLE_VALUE;
                }
                if !self.event.is_null() {
                    CloseHandle(self.event);
                    self.event = std::ptr::null_mut();
                }
            }
        }
    }

    /// Every HID device interface present now, by path (NUL-ended).
    fn hid_paths() -> Vec<Vec<u16>> {
        let mut paths = Vec::new();
        // SAFETY: SetupAPI's enumeration, with buffers of the size it asks for.
        unsafe {
            let mut guid = std::mem::zeroed();
            HidD_GetHidGuid(&mut guid);
            let set = SetupDiGetClassDevsW(
                &guid,
                std::ptr::null(),
                std::ptr::null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            );
            if set as isize == -1 {
                return paths;
            }
            let mut iface: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            iface.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            let mut i = 0;
            while SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, i, &mut iface) != 0 {
                i += 1;
                let mut need = 0u32;
                SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &iface,
                    std::ptr::null_mut(),
                    0,
                    &mut need,
                    std::ptr::null_mut(),
                );
                if (need as usize) < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() {
                    continue;
                }
                // u64s, for the structure's alignment.
                let mut mem = vec![0u64; (need as usize).div_ceil(8)];
                let detail = mem.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
                (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &iface,
                    detail,
                    need,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                ) == 0
                {
                    continue;
                }
                let start = std::ptr::addr_of!((*detail).DevicePath).cast::<u16>();
                let most = (need as usize
                    - std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath))
                    / 2;
                let chars = std::slice::from_raw_parts(start, most);
                let end = chars.iter().position(|&c| c == 0).unwrap_or(chars.len());
                let mut path = chars[..end].to_vec();
                path.push(0);
                paths.push(path);
            }
            SetupDiDestroyDeviceInfoList(set);
        }
        paths
    }

    /// A pad's kind and input report length, if the device at `path` is the
    /// main collection of a pad sixm reads (a pad has other collections).
    /// `None` for anything else; `Err` if it could not be asked.
    fn probe(path: &[u16]) -> Result<Option<(Kind, usize)>, ()> {
        // SAFETY: a handle with no access asked (keyboards and mice can be
        // opened so too, harmlessly), closed before returning.
        unsafe {
            let h = CreateFileW(
                path.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            );
            if h == INVALID_HANDLE_VALUE {
                return Err(());
            }
            let mut attrs: HIDD_ATTRIBUTES = std::mem::zeroed();
            attrs.Size = size_of::<HIDD_ATTRIBUTES>() as u32;
            let known = HidD_GetAttributes(h, &mut attrs);
            let kind = known
                .then(|| Kind::of(attrs.VendorID, attrs.ProductID))
                .flatten();
            let mut found = Ok(None);
            if !known {
                found = Err(());
            } else if let Some(kind) = kind {
                let mut data: PHIDP_PREPARSED_DATA = 0;
                if HidD_GetPreparsedData(h, &mut data) {
                    let mut caps: HIDP_CAPS = std::mem::zeroed();
                    if HidP_GetCaps(data, &mut caps) == HIDP_STATUS_SUCCESS {
                        // Generic desktop: gamepad (5) or joystick (4).
                        if caps.UsagePage == 0x01 && (caps.Usage == 0x05 || caps.Usage == 0x04) {
                            found = Ok(Some((
                                kind,
                                usize::from(caps.InputReportByteLength).max(16),
                            )));
                        }
                    } else {
                        found = Err(());
                    }
                    HidD_FreePreparsedData(data);
                } else {
                    found = Err(());
                }
            }
            CloseHandle(h);
            found
        }
    }

    fn open(path: Vec<u16>, kind: Kind, size: usize) -> Option<Dev> {
        // SAFETY: read only, and shared, so the runner's own handle and
        // everything it writes to the pad are left as they are.
        unsafe {
            let handle = CreateFileW(
                path.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE {
                return None;
            }
            let event = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
            if event.is_null() {
                CloseHandle(handle);
                return None;
            }
            Some(Dev {
                path,
                kind,
                handle,
                event,
                overlapped: Box::new(std::mem::zeroed()),
                buf: vec![0; size],
                pending: false,
            })
        }
    }

    fn bluetooth(path: &[u16]) -> bool {
        let p = String::from_utf16_lossy(path).to_ascii_lowercase();
        p.contains("00001124-0000-1000-8000-00805f9b34fb") || p.contains("bthledevice")
    }

    fn run() {
        let mut devs: Vec<Dev> = Vec::new();
        // Devices found not to be a pad sixm reads: never opened again.
        let mut not_pads: Vec<Vec<u16>> = Vec::new();
        let mut said: Vec<Vec<u16>> = Vec::new();
        // The pad whose state is in LATEST: the first one sending. Another
        // takes over only once it is gone or has gone quiet, so two pads are
        // never mixed into one (that made presses flicker on and off).
        let mut owner: Option<Vec<u16>> = None;
        let mut look = Instant::now();
        while RUN.load(Ordering::Acquire) {
            if Instant::now() >= look {
                look = Instant::now() + LOOK;
                for path in hid_paths() {
                    if devs.iter().any(|d| d.path == path) || not_pads.contains(&path) {
                        continue;
                    }
                    match probe(&path) {
                        Ok(None) => {
                            if not_pads.len() < 512 {
                                not_pads.push(path);
                            }
                        }
                        Err(()) => {}
                        Ok(Some((kind, size))) => match open(path.clone(), kind, size) {
                            Some(dev) => {
                                note(format!(
                                    "pad: {} ({}) read from HID by sixm itself (read only; the runner keeps its own reading)",
                                    kind.name(),
                                    if bluetooth(&path) { "Bluetooth" } else { "USB" }
                                ));
                                devs.push(dev);
                            }
                            None if !said.contains(&path) => {
                                note(format!(
                                    "pad: a {} is connected but can't be opened for reading (hidden, or held by another program)",
                                    kind.name()
                                ));
                                said.push(path);
                            }
                            None => {}
                        },
                    }
                }
            }
            // A read running on every pad.
            for d in devs.iter_mut().filter(|d| !d.pending) {
                // SAFETY: the OVERLAPPED and buffer live in `d` until the
                // read is done or cancelled (`Dev::close`).
                unsafe {
                    ResetEvent(d.event);
                    *d.overlapped = std::mem::zeroed();
                    d.overlapped.hEvent = d.event;
                    let started = ReadFile(
                        d.handle,
                        d.buf.as_mut_ptr(),
                        d.buf.len() as u32,
                        std::ptr::null_mut(),
                        &mut *d.overlapped,
                    ) != 0;
                    if started || GetLastError() == ERROR_IO_PENDING {
                        d.pending = true;
                    } else {
                        note(format!("pad: {} disconnected", d.kind.name()));
                        forget(&mut owner, &d.path);
                        d.close();
                    }
                }
            }
            devs.retain(|d| d.handle != INVALID_HANDLE_VALUE);
            let events: Vec<HANDLE> = devs
                .iter()
                .filter(|d| d.pending)
                .map(|d| d.event)
                .take(64)
                .collect();
            if events.is_empty() {
                thread::sleep(Duration::from_millis(50));
                continue;
            }
            // SAFETY: our own events.
            unsafe { WaitForMultipleObjects(events.len() as u32, events.as_ptr(), 0, 20) };
            for d in devs.iter_mut().filter(|d| d.pending) {
                let mut got = 0u32;
                // SAFETY: the read started above, with this OVERLAPPED.
                let done =
                    unsafe { GetOverlappedResult(d.handle, &*d.overlapped, &mut got, 0) } != 0;
                if !done {
                    // SAFETY: as above.
                    if unsafe { GetLastError() } == ERROR_IO_INCOMPLETE {
                        continue;
                    }
                    d.pending = false;
                    note(format!("pad: {} disconnected", d.kind.name()));
                    forget(&mut owner, &d.path);
                    d.close();
                    continue;
                }
                d.pending = false;
                let report = &d.buf[..(got as usize).min(d.buf.len())];
                let parsed = match d.kind {
                    Kind::SwitchPro => parse_switch(report),
                    kind => parse_sony(kind, d.buf.len(), report),
                };
                if let Some(pad) = parsed {
                    let mut latest = LATEST.lock().unwrap_or_else(|e| e.into_inner());
                    let quiet = latest.as_ref().is_none_or(|l| l.at.elapsed() >= STALE);
                    if takes_over(owner.as_deref(), &d.path, quiet) {
                        owner = Some(d.path.clone());
                        *latest = Some(Latest { pad, at: Instant::now() });
                    }
                }
            }
            devs.retain(|d| d.handle != INVALID_HANDLE_VALUE);
        }
        for d in &mut devs {
            d.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DualSense USB report 1: lx ly rx ry l2 r2 counter b0 b1 b2, padded.
    fn dualsense_usb(sticks: [u8; 4], l2: u8, r2: u8, b0: u8, b1: u8) -> Vec<u8> {
        let mut r = vec![0u8; 64];
        r[0] = 0x01;
        r[1..5].copy_from_slice(&sticks);
        r[5] = l2;
        r[6] = r2;
        r[8] = b0;
        r[9] = b1;
        r
    }

    #[test]
    fn kinds_by_vendor_and_product() {
        assert_eq!(Kind::of(0x054C, 0x0CE6), Some(Kind::DualSense));
        assert_eq!(Kind::of(0x054C, 0x0DF2), Some(Kind::DualSense));
        assert_eq!(Kind::of(0x054C, 0x09CC), Some(Kind::Ds4));
        assert_eq!(Kind::of(0x057E, 0x2009), Some(Kind::SwitchPro));
        assert_eq!(Kind::of(0x045E, 0x0B12), None, "an Xbox pad is XInput's");
        assert_eq!(Kind::of(0x054C, 0x1234), None);
    }

    #[test]
    fn a_dualsense_on_usb_at_rest_presses_nothing() {
        let p = parse_sony(Kind::DualSense, 64, &dualsense_usb([128; 4], 0, 0, 0x08, 0)).unwrap();
        assert_eq!(p.buttons, 0, "hat 8 is no direction");
        assert!(p.left_x.abs() < 0.01 && p.left_y.abs() < 0.01 && p.right_x.abs() < 0.01);
        assert_eq!((p.left_trigger, p.right_trigger), (0.0, 0.0));
    }

    #[test]
    fn dualsense_buttons_by_place() {
        // Hat 2 (right), cross and circle; R1 and options.
        let p = parse_sony(
            Kind::DualSense,
            64,
            &dualsense_usb([128; 4], 0, 255, 0x02 | 0x20 | 0x40, 0x02 | 0x20),
        )
        .unwrap();
        assert_eq!(
            p.buttons,
            pad::RIGHT | pad::A | pad::B | pad::RIGHT_SHOULDER | pad::MENU
        );
        assert_eq!(p.right_trigger, 1.0);
        // Hat 7: up and left together; square, triangle, L1, share, both sticks.
        let p = parse_sony(
            Kind::DualSense,
            64,
            &dualsense_usb(
                [128; 4],
                0,
                0,
                0x07 | 0x10 | 0x80,
                0x01 | 0x10 | 0x40 | 0x80,
            ),
        )
        .unwrap();
        assert_eq!(
            p.buttons,
            pad::UP
                | pad::LEFT
                | pad::X
                | pad::Y
                | pad::LEFT_SHOULDER
                | pad::VIEW
                | pad::LEFT_STICK
                | pad::RIGHT_STICK
        );
    }

    #[test]
    fn sticks_are_up_positive() {
        let p = parse_sony(
            Kind::DualSense,
            64,
            &dualsense_usb([255, 0, 0, 255], 0, 0, 0x08, 0),
        )
        .unwrap();
        assert!(p.left_x > 0.99, "right");
        assert!(p.left_y > 0.99, "pushed up: the report says 0");
        assert!(p.right_x < -0.99);
        assert!(p.right_y < -0.99);
    }

    #[test]
    fn dualsense_over_bluetooth_full_and_short() {
        // Full report 0x31: one byte more before the layout.
        let mut r = vec![0u8; 78];
        r[0] = 0x31;
        r[2..6].copy_from_slice(&[128; 4]);
        r[9] = 0x08 | 0x20; // cross
        let p = parse_sony(Kind::DualSense, 78, &r).unwrap();
        assert_eq!(p.buttons, pad::A);
        // Short report 1 over Bluetooth: the DS4 layout.
        let mut r = vec![0u8; 78];
        r[0] = 0x01;
        r[1..5].copy_from_slice(&[128; 4]);
        r[5] = 0x08 | 0x40; // circle
        r[6] = 0x02; // R1
        r[8] = 200; // L2
        let p = parse_sony(Kind::DualSense, 78, &r).unwrap();
        assert_eq!(p.buttons, pad::B | pad::RIGHT_SHOULDER);
        assert!((p.left_trigger - 200.0 / 255.0).abs() < 1e-6);
    }

    #[test]
    fn dualshock4_usb_and_bluetooth() {
        let mut r = vec![0u8; 64];
        r[0] = 0x01;
        r[1..5].copy_from_slice(&[128; 4]);
        r[5] = 0x04 | 0x80; // hat down, triangle
        let p = parse_sony(Kind::Ds4, 64, &r).unwrap();
        assert_eq!(p.buttons, pad::DOWN | pad::Y);
        let mut r = vec![0u8; 78];
        r[0] = 0x11;
        r[3..7].copy_from_slice(&[128; 4]);
        r[7] = 0x08 | 0x10; // square
        let p = parse_sony(Kind::Ds4, 78, &r).unwrap();
        assert_eq!(p.buttons, pad::X);
    }

    #[test]
    fn unknown_and_short_reports_are_nothing() {
        assert_eq!(parse_sony(Kind::DualSense, 64, &[0x01, 1, 2]), None);
        assert_eq!(
            parse_sony(Kind::DualSense, 64, &[0x05; 64]),
            None,
            "a feature or other report"
        );
        assert_eq!(parse_switch(&[0x30, 0, 0]), None);
        assert_eq!(parse_switch(&[0x80; 64]), None);
        assert_eq!(parse_switch(&[]), None);
    }

    #[test]
    fn switch_pro_full_report_by_place() {
        let mut r = vec![0u8; 64];
        r[0] = 0x30;
        r[3] = 0x04 | 0x40 | 0x80; // B (bottom), R, ZR
        r[4] = 0x02; // plus
        r[5] = 0x02 | 0x08; // up, left
        // Left stick centred (2048), right stick full right (4095) and up (4095).
        r[6] = 0x00;
        r[7] = 0x08; // lx high nibble 8 -> 0x800; ly low nibble 0
        r[8] = 0x80; // ly = 0x800
        r[9] = 0xFF;
        r[10] = 0xFF; // rx = 0xFFF, ry low nibble F
        r[11] = 0xFF; // ry = 0xFFF
        let p = parse_switch(&r).unwrap();
        assert_eq!(
            p.buttons,
            pad::A | pad::RIGHT_SHOULDER | pad::MENU | pad::UP | pad::LEFT
        );
        assert_eq!((p.left_trigger, p.right_trigger), (0.0, 1.0));
        assert!(p.left_x.abs() < 0.01 && p.left_y.abs() < 0.01);
        assert!(p.right_x > 0.99 && p.right_y > 0.99);
    }

    #[test]
    fn switch_pro_simple_report() {
        let mut r = vec![0u8; 12];
        r[0] = 0x3F;
        r[1] = 0x02 | 0x10; // A (right) -> B, L
        r[2] = 0x01; // minus
        r[3] = 0x04; // hat down
        for o in [4, 6, 8, 10] {
            r[o..o + 2].copy_from_slice(&0x8000u16.to_le_bytes());
        }
        let p = parse_switch(&r).unwrap();
        assert_eq!(
            p.buttons,
            pad::B | pad::LEFT_SHOULDER | pad::VIEW | pad::DOWN
        );
        assert!(p.left_x.abs() < 0.01 && p.left_y.abs() < 0.01);
    }
}
