use larp_mod_api::{Mod, RawPad, pad};

#[cfg(any(windows, test))]
fn xinput_buttons(raw: u16) -> u32 {
    // XInput uses 0x0004/0x0008 for D-pad Left/Right. The mod
    // API uses those same two bits for A/B. Translate before routing.
    const MAP: [(u16, u32); 14] = [
        (0x0001, pad::UP), (0x0002, pad::DOWN), (0x0004, pad::LEFT), (0x0008, pad::RIGHT),
        (0x0010, pad::MENU), (0x0020, pad::VIEW), (0x0040, pad::LEFT_STICK),
        (0x0080, pad::RIGHT_STICK), (0x0100, pad::LEFT_SHOULDER), (0x0200, pad::RIGHT_SHOULDER),
        (0x1000, pad::A), (0x2000, pad::B), (0x4000, pad::X), (0x8000, pad::Y),
    ];
    MAP.iter().fold(0, |buttons, &(bit, mapped)| if raw & bit != 0 { buttons | mapped } else { buttons })
}

#[cfg(windows)]
mod physical {
    use super::*;
    use std::sync::{Mutex, atomic::{AtomicBool, Ordering}};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;
    use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};

    #[derive(Clone, Copy, Default)]
    pub(super) struct Frame {
        pub raw: Option<RawPad>,
        pub edges: u32,
    }
    static LATEST: Mutex<Frame> = Mutex::new(Frame { raw: None, edges: 0 });
    static FRAME: Mutex<Frame> = Mutex::new(Frame { raw: None, edges: 0 });
    static RUN: AtomicBool = AtomicBool::new(false);
    static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

    fn read(slot: u32) -> Option<RawPad> {
        let mut state = XINPUT_STATE::default();
        // The OS owns device selection, and fills only our local structure.
        if unsafe { XInputGetState(slot, &mut state) } != 0 { return None; }
        let p = state.Gamepad;
        let axis = |v: i16| (f32::from(v) / 32767.0).clamp(-1.0, 1.0);
        Some(RawPad {
            connected: 1,
            buttons: xinput_buttons(p.wButtons),
            left_trigger: f32::from(p.bLeftTrigger) / 255.0,
            right_trigger: f32::from(p.bRightTrigger) / 255.0,
            left_x: axis(p.sThumbLX), left_y: axis(p.sThumbLY),
            right_x: axis(p.sThumbRX), right_y: axis(p.sThumbRY),
        })
    }
    fn poll() {
        let mut active = None;
        while RUN.load(Ordering::Acquire) {
            let previous = active;
            let next = if let Some(slot) = previous {
                read(slot).map(|p| (slot, p))
            } else {
                (0..4).find_map(|slot| read(slot).map(|p| (slot, p)))
            };
            let delay = if next.is_some() { 4 } else { 400 };
            {
                let mut q = LATEST.lock().unwrap_or_else(|e| e.into_inner());
                active = next.map(|(slot, _)| slot);
                let raw = next.map(|(_, p)| p);
                if let (Some(new), Some(old)) = (raw, q.raw)
                    && previous == active
                {
                    q.edges |= new.buttons & !old.buttons;
                } else {
                    q.edges = 0;
                }
                q.raw = raw;
            }
            if RUN.load(Ordering::Acquire) {
                thread::park_timeout(Duration::from_millis(delay));
            }
        }
    }

    pub(super) fn start() {
        let mut h = THREAD.lock().unwrap_or_else(|e| e.into_inner());
        if h.is_none() {
            RUN.store(true, Ordering::Release);
            *h = thread::Builder::new().name("sixm-pad".into()).spawn(poll).ok();
            if h.is_none() { RUN.store(false, Ordering::Release); }
        }
    }
    pub(super) fn stop() {
        RUN.store(false, Ordering::Release);
        if let Some(h) = THREAD.lock().unwrap_or_else(|e| e.into_inner()).take() {
            h.thread().unpark();
            let _ = h.join();
        }
        *LATEST.lock().unwrap_or_else(|e| e.into_inner()) = Frame::default();
        *FRAME.lock().unwrap_or_else(|e| e.into_inner()) = Frame::default();
    }
    pub(super) fn begin_frame() {
        let mut q = LATEST.lock().unwrap_or_else(|e| e.into_inner());
        *FRAME.lock().unwrap_or_else(|e| e.into_inner()) = *q;
        q.edges = 0;
    }
    pub(super) fn frame() -> Frame {
        *FRAME.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub fn start() {
    #[cfg(windows)]
    physical::start();
}
pub fn stop() {
    #[cfg(windows)]
    physical::stop();
}
pub fn begin_frame() {
    #[cfg(windows)]
    physical::begin_frame();
}
pub fn sample(m: &Mod) -> Option<RawPad> {
    #[cfg(windows)]
    if let Some(p) = physical::frame().raw { return Some(p); }
    m.pad()
}
pub fn pressed(m: &Mod, mask: u32) -> bool {
    #[cfg(windows)]
    {
        let frame = physical::frame();
        if frame.raw.is_some() { return frame.edges & mask != 0; }
    }
    m.pad_pressed(mask)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{controller::Navigation, keys::pad_edge_matches};
    use std::time::Instant;

    #[test]
    fn physical_dpad_and_face_buttons_never_alias_in_the_menu() {
        let empty = RawPad { connected: 1, ..RawPad::default() };
        let mapping = [pad::UP,pad::DOWN,pad::LEFT,pad::RIGHT,pad::A,pad::B,pad::X,pad::Y,0,0];
        let mut n = Navigation::default();
        let t = Instant::now();
        n.tick_sample(Some(1), Some(empty), t, mapping, 0);
        let expected = [(0x1, "up"), (0x2, "down"), (0x4, "left"), (0x8, "right"),
                        (0x1000, "accept"), (0x2000, "back"), (0x4000, "secondary"), (0x8000, "tertiary")];
        for (raw, action) in expected {
            // Reproduce a whole physical tap between two SixM frames.
            assert_eq!(n.tick_sample(Some(1), Some(empty), t, mapping, xinput_buttons(raw)),Some(action));
        }
        assert!(!pad_edge_matches(0,pad::A,xinput_buttons(0x4)));
        assert!(!pad_edge_matches(0,pad::B,xinput_buttons(0x8)));
        assert_eq!(xinput_buttons(0x100 | 0x4), pad::LEFT_SHOULDER | pad::LEFT);
        assert_eq!(xinput_buttons(0x200 | 0x8), pad::RIGHT_SHOULDER | pad::RIGHT);
    }
}
