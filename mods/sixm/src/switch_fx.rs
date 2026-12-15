//! The title's own character-switch sounds, for the sky camera
//! ([`crate::sky_cam`]).
//!
//! Found in the title's switch code (title+0x264F650 on), which posts named
//! sound events through one function. Every one of them was heard in game
//! (2026-12-14). The switch's screen effect, a blur (`9bf22e99`, found by
//! recording with `fxtrace`), is not used: it hid the view.

use larp_mod_api::{Args, Mod};

/// Every screen effect off ([`clear`]).
const STOP_ALL_EFFECTS: u64 = 0xB39B_02DE_99A9_F5F2;

/// `skycam clear`: every screen effect off, should one be left on.
pub fn clear(m: &Mod) -> String {
    crate::sky_cam::with_ready(|| {
        let _ = m.call(STOP_ALL_EFFECTS, &Args::new());
    });
    "every screen effect off".into()
}

/// The title's switch sound events: `(name, switch type, a second value)`.
/// Its switch code (title+0x264F650 on) posts "In", "close_range", "Out",
/// "Camera_Move", "Hit_1" and "Hit_2" through it; the name is hashed and
/// looked up among the audio events, the two values go with it ("switchtype"
/// is the first's name). 0 and -1 are what the code posts most.
const SOUND_EVENT: usize = 0x43D_E250;
const SOUND_EVENT_ENTRY: [u8; 15] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xD8, 0x03, 0x00, 0x00,
];

/// Posts the switch's sound event `name`; false when the title's function
/// is not the one expected, or the camera set-up is not this build's.
pub fn sound(name: &str, kind: i32, value: i32) -> bool {
    let Some(at) = crate::pool::title().map(|t| t + SOUND_EVENT) else {
        return false;
    };
    let mut entry = [0u8; 15];
    if !crate::pool::copy(at, &mut entry) || entry != SOUND_EVENT_ENTRY {
        return false;
    }
    let Ok(name) = std::ffi::CString::new(name) else {
        return false;
    };
    // SAFETY: the title's function, its entry checked just above, with the
    // arguments its own switch code passes it: a string, two 32-bit values.
    let post: extern "system" fn(*const std::ffi::c_char, i32, i32) =
        unsafe { std::mem::transmute(at) };
    crate::sky_cam::with_ready(|| post(name.as_ptr(), kind, value)).is_some()
}

/// `skycam sound <name> [type value]`.
pub fn sound_command(args: &[&str]) -> Result<String, String> {
    let name = args
        .first()
        .ok_or("skycam sound <In|Out|close_range|Camera_Move|Hit_1|Hit_2> [type value]")?;
    let kind = args
        .get(1)
        .map_or(Ok(0), |a| a.parse::<i32>())
        .map_err(|e| e.to_string())?;
    let value = args
        .get(2)
        .map_or(Ok(-1), |a| a.parse::<i32>())
        .map_err(|e| e.to_string())?;
    if sound(name, kind, value) {
        Ok(format!("sound event {name} ({kind}, {value}) posted"))
    } else {
        Err("the sound event function is not where it was expected".into())
    }
}
