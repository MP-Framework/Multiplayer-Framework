//! What the mod host takes from `larp-hle`, read from Windows itself.
//!
//! Mods see the keys and the pad; unlike in larp, capture cannot keep them
//! from the title.

use std::time::Duration;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};

pub mod modinput;

/// XInput's bits are not the mod ABI's bits. In particular physical D-pad
/// Left/Right (4/8) must not masquerade as the ABI's A/B (4/8).
fn buttons(raw: u16) -> u32 {
    const MAP: [(u16,u32);14] = [
        (0x10,1),(0x20,2),(0x1000,4),(0x2000,8),(0x4000,0x10),(0x8000,0x20),
        (1,0x40),(2,0x80),(4,0x100),(8,0x200),(0x100,0x400),(0x200,0x800),
        (0x40,0x1000),(0x80,0x2000),
    ];
    MAP.iter().filter(|(bit,_)| raw & bit != 0).fold(0,|all,(_,bit)| all | bit)
}

pub mod control {
    use std::io::{Read, Seek, SeekFrom};
    use std::sync::OnceLock;

    pub(crate) static HANDLER: OnceLock<fn(&str, &str)> = OnceLock::new();

    pub fn set_mod_handler(handler: fn(&str, &str)) {
        let _ = HANDLER.set(handler);
    }

    /// `LARP_CONTROL`'s `mod` lines (`<id> mod <args>`), for tests.
    pub(crate) fn follow() {
        let Some(path) = std::env::var_os("LARP_CONTROL") else { return };
        std::thread::spawn(move || {
            let mut at = std::fs::metadata(&path).map_or(0, |m| m.len());
            loop {
                std::thread::sleep(std::time::Duration::from_millis(100));
                let mut text = String::new();
                if let Ok(mut f) = std::fs::File::open(&path)
                    && f.seek(SeekFrom::Start(at)).is_ok()
                    && f.read_to_string(&mut text).is_ok()
                {
                    let whole = text.rfind('\n').map_or(0, |n| n + 1);
                    at += whole as u64;
                    for line in text[..whole].lines() {
                        if let Some((id, rest)) = line.trim().split_once(' ')
                            && let Some(args) = rest.strip_prefix("mod ")
                            && let Some(handler) = HANDLER.get()
                        {
                            handler(id, args);
                        }
                    }
                }
            }
        });
    }
}

fn focused() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut owner = 0;
    // SAFETY: asks who owns the window in front.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut owner) };
    owner == std::process::id()
}

/// Polls the host's input for mods.
pub fn start() {
    control::follow();
    std::thread::spawn(|| {
        let mut f8_was = false;
        loop {
            std::thread::sleep(Duration::from_millis(8));
            // SAFETY: reads a key's state.
            let keys: Vec<u8> = if focused() { (8..=254u8).filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0).collect() } else { Vec::new() };
            let mut state = XINPUT_STATE::default();
            // SAFETY: pad 0 into our structure.
            let pad = (unsafe { XInputGetState(0, &mut state) } == 0).then(|| {
                let p = state.Gamepad;
                let axis = |v: i16| (f32::from(v) / 32767.0).max(-1.0);
                modinput::Pad {
                    connected: true,
                    buttons: buttons(p.wButtons),
                    left_trigger: f32::from(p.bLeftTrigger) / 255.0,
                    right_trigger: f32::from(p.bRightTrigger) / 255.0,
                    left_x: axis(p.sThumbLX),
                    left_y: axis(p.sThumbLY),
                    right_x: axis(p.sThumbRX),
                    right_y: axis(p.sThumbRY),
                }
            });
            // F8 is sixm's console: say when it is seen, for a log sent back.
            let f8 = keys.contains(&0x77);
            if f8 && !f8_was {
                tracing::info!("input: F8 seen");
                static BANNER: std::sync::Once = std::sync::Once::new();
                BANNER.call_once(|| larp_gpu::overlay::hide_mod(larp_gpu::overlay::ModSurface::Menu));
            }
            f8_was = f8;
            modinput::observe(keys.into_iter(), pad);
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn xinput_directions_and_face_buttons_use_the_mod_abi() {
        for (raw, expected) in [(1,0x40),(2,0x80),(4,0x100),(8,0x200),(0x1000,4),(0x2000,8)] {
            assert_eq!(super::buttons(raw), expected);
        }
        assert_eq!(super::buttons(0x10|0x100|0x1000),1|0x400|4);
    }
}
