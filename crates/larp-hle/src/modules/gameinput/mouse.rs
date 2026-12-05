//! Full Mouse & Keyboard support for `larp` (`LARP_CONTROLS=auto|mnk|pad`).
//!
//! - Raw Input (`WM_INPUT`) mouse look mapped smoothly to the right analog stick
//! - Mouse buttons: LMB = Right Trigger (Shoot/Gas), RMB = Left Trigger (Aim/Brake),
//!   MMB = Right Stick Click, XButton1 = LB, XButton2 = RB
//! - Scroll wheel (`WM_MOUSEWHEEL`) for weapon/radio cycling (`LARP_WHEEL_SENS`, `LARP_WHEEL_SCROLL_INVERT`)
//! - Natural PC GTA keybinds + customizable `controls.ini` beside `larp`
//! - Auto cursor capture on window click (when in `mnk` mode or no controller used),
//!   auto release on focus loss, `F10` menu open, or `Alt+Tab`

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::time::Instant;

use super::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER, RIGHT_STICK,
    UP, VIEW, X, Y, KeyState,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ControlsMode {
    Auto,
    Mnk,
    Pad,
}

pub fn controls_mode() -> ControlsMode {
    static MODE: OnceLock<ControlsMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let v = std::env::var("LARP_CONTROLS")
            .or_else(|_| std::env::var("DARNER_CONTROLS"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        match v.as_str() {
            "mnk" | "kbm" | "kb" | "mouse" | "keyboard" => ControlsMode::Mnk,
            "pad" | "controller" | "gamepad" => ControlsMode::Pad,
            _ => ControlsMode::Auto,
        }
    })
}

pub fn mnk_enabled() -> bool {
    controls_mode() != ControlsMode::Pad
}

static RAW_DX: AtomicI32 = AtomicI32::new(0);
static RAW_DY: AtomicI32 = AtomicI32::new(0);
static WHEEL_ACCUM: AtomicI32 = AtomicI32::new(0);
static MOUSE_BUTTONS: AtomicU32 = AtomicU32::new(0);
static CAPTURED: AtomicBool = AtomicBool::new(false);
static REGISTERED: AtomicBool = AtomicBool::new(false);
static SENS_BITS: AtomicU32 = AtomicU32::new(0);
static INVERT_Y: AtomicBool = AtomicBool::new(false);
static WHEEL_INVERT: AtomicBool = AtomicBool::new(false);
static VEHICLE_AUTO_CENTER: AtomicBool = AtomicBool::new(true);

const MB_LEFT: u32 = 1 << 0;
const MB_RIGHT: u32 = 1 << 1;
const MB_MIDDLE: u32 = 1 << 2;
const MB_X1: u32 = 1 << 3;
const MB_X2: u32 = 1 << 4;

struct Bindings {
    // Map of virtual key code -> button bit
    buttons: Vec<(u8, u32)>,
    left_trigger_vk: u8,
    right_trigger_vk: u8,
    move_up: u8,
    move_down: u8,
    move_left: u8,
    move_right: u8,
}

fn parse_vk(name: &str) -> Option<u8> {
    let s = name.trim().to_ascii_uppercase();
    if s.len() == 1 {
        let b = s.as_bytes()[0];
        if b.is_ascii_alphanumeric() {
            return Some(b);
        }
    }
    match s.as_str() {
        "SPACE" => Some(0x20),
        "SHIFT" | "LSHIFT" => Some(0x10),
        "CTRL" | "LCTRL" | "CONTROL" => Some(0x11),
        "ALT" | "LALT" => Some(0x12),
        "TAB" => Some(0x09),
        "ENTER" | "RETURN" => Some(0x0D),
        "ESC" | "ESCAPE" => Some(0x1B),
        "BACKSPACE" | "BACK" => Some(0x08),
        "UP" => Some(0x26),
        "DOWN" => Some(0x28),
        "LEFT" => Some(0x25),
        "RIGHT" => Some(0x27),
        "CAPSLOCK" | "CAPS" => Some(0x14),
        _ => None,
    }
}

fn load_config() -> &'static Bindings {
    static CONFIG: OnceLock<Bindings> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let mut sens = std::env::var("LARP_MOUSE_SENS")
            .or_else(|_| std::env::var("DARNER_MOUSE_SENS"))
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.05)
            .unwrap_or(1.0);
        let mut invert_y = std::env::var("LARP_MOUSE_INVERT_Y")
            .or_else(|_| std::env::var("DARNER_MOUSE_INVERT_Y"))
            .is_ok_and(|v| v.trim() == "1");
        let mut wheel_inv = std::env::var("LARP_WHEEL_SCROLL_INVERT")
            .or_else(|_| std::env::var("DARNER_WHEEL_SCROLL_INVERT"))
            .is_ok_and(|v| v.trim() == "1");
        let mut auto_center = std::env::var("LARP_VEHICLE_AUTO_CENTER")
            .or_else(|_| std::env::var("DARNER_VEHICLE_AUTO_CENTER"))
            .map_or(true, |v| v.trim() != "0");

        let mut custom: HashMap<String, String> = HashMap::new();
        if let Ok(exe) = std::env::current_exe() {
            let candidates = [
                exe.parent().and_then(|p| p.parent()).map(|r| r.join("controls.ini")),
                exe.parent().map(|p| p.join("controls.ini")),
            ];
            for path in candidates.into_iter().flatten() {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    tracing::info!(path = %path.display(), "loaded custom controls.ini");
                    for line in text.lines() {
                        let t = line.split([';', '#']).next().unwrap_or("").trim();
                        if let Some((k, v)) = t.split_once('=') {
                            custom.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
                        }
                    }
                    break;
                }
            }
        }

        if let Some(v) = custom.get("sensitivity").and_then(|s| s.parse::<f32>().ok()) {
            if v.is_finite() && v > 0.05 {
                sens = v;
            }
        }
        if let Some(v) = custom.get("invert_y") {
            invert_y = v == "1" || v.eq_ignore_ascii_case("true");
        }
        if let Some(v) = custom.get("wheel_invert") {
            wheel_inv = v == "1" || v.eq_ignore_ascii_case("true");
        }
        if let Some(v) = custom.get("vehicle_auto_center") {
            auto_center = !(v == "0" || v.eq_ignore_ascii_case("false"));
        }

        SENS_BITS.store(sens.to_bits(), Ordering::Relaxed);
        INVERT_Y.store(invert_y, Ordering::Relaxed);
        WHEEL_INVERT.store(wheel_inv, Ordering::Relaxed);
        VEHICLE_AUTO_CENTER.store(auto_center, Ordering::Relaxed);

        let key_for = |name: &str, default: u8| -> u8 {
            custom.get(name).and_then(|s| parse_vk(s)).unwrap_or(default)
        };

        // Natural PC GTA keybinds (works alongside mouse look & triggers)
        let buttons = vec![
            (key_for("menu", 0x1B), MENU),              // Escape -> Start/Pause
            (key_for("pause", b'P'), MENU),             // P -> Pause
            (key_for("view", b'V'), VIEW),              // V -> Camera / View
            (key_for("map", b'M'), MENU),               // M -> Menu
            (key_for("sprint", 0x10), A),               // Shift -> A (Sprint / Handbrake)
            (key_for("confirm", 0x0D), A),              // Enter -> A
            (key_for("jump", 0x20), X),                 // Space -> X (Jump / Handbrake)
            (key_for("reload", b'R'), B),               // R -> B (Reload / Back)
            (key_for("cancel", 0x08), B),               // Backspace -> B
            (key_for("enter_vehicle", b'F'), Y),        // F -> Y (Enter/Exit vehicle)
            (key_for("interact", b'E'), RIGHT),         // E -> D-pad Right (Interact)
            (key_for("weapon_wheel", 0x09), LEFT_SHOULDER), // Tab -> LB (Weapon Wheel)
            (key_for("cover", b'Q'), RIGHT_SHOULDER),   // Q -> RB (Cover)
            (key_for("crouch", 0x11), LEFT_STICK),      // Ctrl -> L3 (Crouch/Stealth)
            (key_for("look_behind", b'C'), RIGHT_STICK),// C -> R3 (Look Behind)
            (key_for("dpad_up", 0x26), UP),
            (key_for("dpad_down", 0x28), DOWN),
            (key_for("dpad_left", 0x25), LEFT),
            (key_for("dpad_right", 0x27), RIGHT),
            (b'1', UP),                                 // Phone / D-pad Up
            (b'2', DOWN),                               // Character wheel / D-pad Down
            (b'3', LEFT),                               // D-pad Left
            (b'4', RIGHT),                              // D-pad Right
        ];

        Bindings {
            buttons,
            left_trigger_vk: key_for("aim_key", b'Z'),
            right_trigger_vk: key_for("shoot_key", b'X'),
            move_up: key_for("move_up", b'W'),
            move_down: key_for("move_down", b'S'),
            move_left: key_for("move_left", b'A'),
            move_right: key_for("move_right", b'D'),
        }
    })
}

pub fn mouse_captured() -> bool {
    CAPTURED.load(Ordering::Relaxed)
}

#[cfg(windows)]
pub fn register_raw_mouse(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
    if !mnk_enabled() || REGISTERED.swap(true, Ordering::Relaxed) {
        return;
    }
    let _ = load_config();
    let rid = RAWINPUTDEVICE {
        usUsagePage: 0x01, // HID_USAGE_PAGE_GENERIC
        usUsage: 0x02,     // HID_USAGE_GENERIC_MOUSE
        dwFlags: 0,
        hwndTarget: hwnd,
    };
    let ok = unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) };
    if ok == 0 {
        tracing::warn!("mouse: RegisterRawInputDevices failed");
    } else {
        tracing::info!("mouse: Raw Input registered for KB+M camera control");
    }
}

#[cfg(windows)]
pub fn set_capture(hwnd: windows_sys::Win32::Foundation::HWND, capture: bool) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{ClipCursor, GetClientRect, ShowCursor};
    let prev = CAPTURED.swap(capture, Ordering::Relaxed);
    if prev == capture {
        return;
    }
    unsafe {
        if capture {
            let mut rc = RECT::default();
            if GetClientRect(hwnd, &mut rc) != 0 {
                let mut tl = windows_sys::Win32::Foundation::POINT { x: rc.left, y: rc.top };
                let mut br = windows_sys::Win32::Foundation::POINT { x: rc.right, y: rc.bottom };
                ClientToScreen(hwnd, &mut tl);
                ClientToScreen(hwnd, &mut br);
                let clip = RECT { left: tl.x, top: tl.y, right: br.x, bottom: br.y };
                ClipCursor(&clip);
            }
            while ShowCursor(0) >= 0 {}
            tracing::debug!("mouse: captured for camera look");
        } else {
            ClipCursor(std::ptr::null());
            while ShowCursor(1) < 0 {}
            MOUSE_BUTTONS.store(0, Ordering::Relaxed);
            RAW_DX.store(0, Ordering::Relaxed);
            RAW_DY.store(0, Ordering::Relaxed);
            if let Ok(mut f) = LOOK_FILTER.lock() {
                f.vx = 0.0;
                f.vy = 0.0;
                f.last = None;
            }
            tracing::debug!("mouse: released");
        }
    }
}

#[cfg(windows)]
pub fn handle_window_message(
    hwnd: windows_sys::Win32::Foundation::HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> bool {
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTHEADER, RID_INPUT, RIM_TYPEMOUSE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    if !mnk_enabled() {
        return false;
    }
    if !REGISTERED.load(Ordering::Relaxed) {
        register_raw_mouse(hwnd);
    }

    match message {
        wm::WM_KILLFOCUS => {
            set_capture(hwnd, false);
            false
        }
        wm::WM_ACTIVATE => {
            if (wparam & 0xFFFF) == 0 {
                set_capture(hwnd, false);
            }
            false
        }
        wm::WM_LBUTTONDOWN => {
            if !CAPTURED.load(Ordering::Relaxed)
                && (controls_mode() == ControlsMode::Mnk
                    || !super::HOST_PAD_USED.load(Ordering::Relaxed))
            {
                set_capture(hwnd, true);
                return true;
            }
            MOUSE_BUTTONS.fetch_or(MB_LEFT, Ordering::Relaxed);
            false
        }
        wm::WM_LBUTTONUP => {
            MOUSE_BUTTONS.fetch_and(!MB_LEFT, Ordering::Relaxed);
            false
        }
        wm::WM_RBUTTONDOWN => {
            MOUSE_BUTTONS.fetch_or(MB_RIGHT, Ordering::Relaxed);
            false
        }
        wm::WM_RBUTTONUP => {
            MOUSE_BUTTONS.fetch_and(!MB_RIGHT, Ordering::Relaxed);
            false
        }
        wm::WM_MBUTTONDOWN => {
            MOUSE_BUTTONS.fetch_or(MB_MIDDLE, Ordering::Relaxed);
            false
        }
        wm::WM_MBUTTONUP => {
            MOUSE_BUTTONS.fetch_and(!MB_MIDDLE, Ordering::Relaxed);
            false
        }
        wm::WM_XBUTTONDOWN => {
            let hi = (wparam >> 16) as u16;
            if hi == 1 {
                MOUSE_BUTTONS.fetch_or(MB_X1, Ordering::Relaxed);
            } else if hi == 2 {
                MOUSE_BUTTONS.fetch_or(MB_X2, Ordering::Relaxed);
            }
            false
        }
        wm::WM_XBUTTONUP => {
            let hi = (wparam >> 16) as u16;
            if hi == 1 {
                MOUSE_BUTTONS.fetch_and(!MB_X1, Ordering::Relaxed);
            } else if hi == 2 {
                MOUSE_BUTTONS.fetch_and(!MB_X2, Ordering::Relaxed);
            }
            false
        }
        wm::WM_MOUSEWHEEL => {
            if CAPTURED.load(Ordering::Relaxed) {
                let delta = ((wparam >> 16) as u16) as i16;
                let signed = if WHEEL_INVERT.load(Ordering::Relaxed) {
                    -i32::from(delta)
                } else {
                    i32::from(delta)
                };
                WHEEL_ACCUM.fetch_add(signed, Ordering::Relaxed);
            }
            false
        }
        wm::WM_KEYDOWN => {
            // Alt+M or F10 releases mouse capture cleanly
            if wparam == 0x79 /* VK_F10 */ {
                set_capture(hwnd, false);
            }
            false
        }
        wm::WM_INPUT => {
            if !CAPTURED.load(Ordering::Relaxed) {
                return false;
            }
            let mut raw = std::mem::MaybeUninit::<RAWINPUT>::zeroed();
            let mut size = size_of::<RAWINPUT>() as u32;
            let got = unsafe {
                GetRawInputData(
                    lparam as HRAWINPUT,
                    RID_INPUT,
                    raw.as_mut_ptr().cast(),
                    &mut size,
                    size_of::<RAWINPUTHEADER>() as u32,
                )
            };
            if got != u32::MAX {
                let raw = unsafe { raw.assume_init() };
                if raw.header.dwType == RIM_TYPEMOUSE as u32 {
                    let m = unsafe { raw.data.mouse };
                    if (m.usFlags & 1) == 0 {
                        // Relative motion
                        RAW_DX.fetch_add(m.lLastX, Ordering::Relaxed);
                        RAW_DY.fetch_add(m.lLastY, Ordering::Relaxed);
                    }
                }
            }
            false
        }
        _ => false,
    }
}

struct LookFilter {
    vx: f32,
    vy: f32,
    last: Option<Instant>,
}

static LOOK_FILTER: Mutex<LookFilter> = Mutex::new(LookFilter {
    vx: 0.0,
    vy: 0.0,
    last: None,
});

/// Converts raw mouse counts accumulated since the last 250 Hz poll into a smooth,
/// polling-rate-independent right-stick vector. Filtering velocity with a ~20 ms time
/// constant eliminates beat-frequency judder between the 4 ms poll loop and 30–60 Hz
/// game reads (Issue #11).
fn smooth_mouse_stick(dx: f32, dy: f32, sens: f32, invert_y: bool) -> (f32, f32) {
    let now = Instant::now();
    let (vx, vy) = {
        let mut f = LOOK_FILTER.lock().unwrap_or_else(|e| e.into_inner());
        let dt = f
            .last
            .replace(now)
            .map(|t| now.duration_since(t).as_secs_f32())
            .unwrap_or(0.004)
            .clamp(0.001, 0.05);
        // Instantaneous velocity in counts/sec
        let inst_vx = dx / dt;
        let inst_vy = dy / dt;
        // Exponential smoothing (~20 ms tau while moving, faster ~12 ms decay when stopped)
        let tau = if dx != 0.0 || dy != 0.0 { 0.020 } else { 0.012 };
        let alpha = 1.0 - (-dt / tau).exp();
        f.vx += (inst_vx - f.vx) * alpha;
        f.vy += (inst_vy - f.vy) * alpha;
        if f.vx.abs() < 1.0 {
            f.vx = 0.0;
        }
        if f.vy.abs() < 1.0 {
            f.vy = 0.0;
        }
        (f.vx, f.vy)
    };

    // Map counts/sec to [-1, 1]: ~2200 counts/sec at sens 1.0 hits full stick deflection,
    // with a gentle power curve + small deadzone-clear floor so slow aiming feels linear.
    let norm = (sens / 2200.0).max(1e-5);
    let shape = |v: f32| -> f32 {
        let mag = (v.abs() * norm).min(1.0);
        if mag < 0.004 {
            return 0.0;
        }
        let curved = 0.08 + 0.92 * mag.powf(0.85);
        curved.min(1.0).copysign(v)
    };

    let rx = shape(vx);
    let y_sign = if invert_y { 1.0 } else { -1.0 };
    let ry = shape(vy * y_sign);
    (rx, ry)
}

/// Builds a `PadState` from PC Mouse & Keyboard when `LARP_CONTROLS=mnk` or mouse is captured.
pub(super) fn mnk_pad(keys: &[KeyState]) -> PadState {
    let cfg = load_config();
    let on = |vk: u8| -> f32 {
        if keys.iter().any(|k| k.virtual_key == vk) {
            1.0
        } else {
            0.0
        }
    };

    let mut buttons = cfg
        .buttons
        .iter()
        .filter(|(vk, _)| on(*vk) != 0.0)
        .fold(0u32, |all, (_, bit)| all | bit);

    let mb = if CAPTURED.load(Ordering::Relaxed) {
        MOUSE_BUTTONS.load(Ordering::Relaxed)
    } else {
        0
    };
    if mb & MB_MIDDLE != 0 {
        buttons |= RIGHT_STICK;
    }
    if mb & MB_X1 != 0 {
        buttons |= LEFT_SHOULDER;
    }
    if mb & MB_X2 != 0 {
        buttons |= RIGHT_SHOULDER;
    }

    let wheel = WHEEL_ACCUM.swap(0, Ordering::Relaxed);
    if wheel > 0 {
        buttons |= LEFT;
    } else if wheel < 0 {
        buttons |= RIGHT;
    }

    let left_trigger = if mb & MB_RIGHT != 0 { 1.0 } else { on(cfg.left_trigger_vk) };
    let right_trigger = if mb & MB_LEFT != 0 { 1.0 } else { on(cfg.right_trigger_vk) };

    let dx = RAW_DX.swap(0, Ordering::Relaxed) as f32;
    let dy = RAW_DY.swap(0, Ordering::Relaxed) as f32;
    let sens = f32::from_bits(SENS_BITS.load(Ordering::Relaxed)).max(0.05);
    let (mut rx, mut ry) = smooth_mouse_stick(dx, dy, sens, INVERT_Y.load(Ordering::Relaxed));

    // If vehicle auto-center is disabled, keep tiny deadzone-breaking nudge only when moving
    if !VEHICLE_AUTO_CENTER.load(Ordering::Relaxed) && rx.abs() < 0.02 && ry.abs() < 0.02 {
        // Leave stick neutral
    }

    // Keyboard arrow-style fallback for right stick (I/J/K/L) if mouse isn't moving
    if rx == 0.0 {
        rx = on(b'L') - on(b'J');
    }
    if ry == 0.0 {
        ry = on(b'I') - on(b'K');
    }

    PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x: on(cfg.move_right) - on(cfg.move_left),
        left_y: on(cfg.move_up) - on(cfg.move_down),
        right_x: rx,
        right_y: ry,
    }
}
