//! Focused SixM controller navigation; no synthetic OS input.
use larp_mod_api::{Mod, RawPad, pad};
use std::time::{Duration, Instant};

pub fn foreground() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GA_ROOT, GetAncestor, GetForegroundWindow, GetWindowThreadProcessId,
        };
        let hwnd = GetAncestor(GetForegroundWindow(), GA_ROOT);
        let mut pid = 0;
        if !hwnd.is_null() {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        pid == std::process::id()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

pub fn pressed(m: &Mod, name: &str) -> bool {
    let button = match name {
        "a" => pad::A,
        "b" => pad::B,
        "x" => pad::X,
        "y" => pad::Y,
        "up" | "rb+up" => pad::UP,
        "down" | "rb+down" => pad::DOWN,
        "left" | "lb+left" => pad::LEFT,
        "right" | "lb+right" => pad::RIGHT,
        "lb" => pad::LEFT_SHOULDER,
        "rb" => pad::RIGHT_SHOULDER,
        _ => return false,
    };
    let modifier = match name {
        "lb+left" | "lb+right" => pad::LEFT_SHOULDER,
        "rb+up" | "rb+down" => pad::RIGHT_SHOULDER,
        _ => 0,
    };
    m.pad_pressed(button) && (modifier == 0 || m.pad_down(modifier)) && foreground()
}

const NAV_BITS: [u32; 10] = [
    pad::UP,
    pad::DOWN,
    pad::LEFT,
    pad::RIGHT,
    pad::A,
    pad::B,
    pad::X,
    pad::Y,
    0,
    0,
];
const NAV_ACTIONS: [&str; 10] = [
    "up",
    "down",
    "left",
    "right",
    "accept",
    "back",
    "secondary",
    "tertiary",
    "page_up",
    "page_down",
];

pub fn stick_bits(p: RawPad, threshold: f32) -> u32 {
    if p.left_x.abs() > p.left_y.abs() && p.left_x.abs() >= threshold {
        if p.left_x > 0.0 {
            pad::RIGHT
        } else {
            pad::LEFT
        }
    } else if p.left_y.abs() >= threshold {
        if p.left_y > 0.0 { pad::UP } else { pad::DOWN }
    } else {
        0
    }
}

#[derive(Default)]
pub struct Navigation {
    owner: Option<u64>,
    held: u32,
    raw_previous: u32,
    stick: u32,
    repeat: Option<(u32, Instant)>,
    blocked: u32,
}

impl Navigation {
    #[cfg(test)]
    pub fn tick(
        &mut self,
        owner: Option<u64>,
        raw: Option<RawPad>,
        now: Instant,
    ) -> Option<&'static str> {
        self.tick_with(owner, raw, now, NAV_BITS)
    }

    pub fn tick_with(
        &mut self,
        owner: Option<u64>,
        raw: Option<RawPad>,
        now: Instant,
        mapping: [u32; 10],
    ) -> Option<&'static str> {
        let Some(raw) = raw.filter(|p| p.connected != 0).filter(|_| owner.is_some()) else {
            *self = Self::default();
            return None;
        };
        let stick = stick_bits(raw, if self.stick == 0 { 0.60 } else { 0.40 });
        self.stick = stick;
        let physical = raw.buttons | stick;
        if self.owner != owner {
            self.owner = owner;
            self.held = 0;
            self.raw_previous = physical;
            self.repeat = None;
            self.blocked = physical;
            return None;
        }
        self.blocked &= physical;
        let edges = physical & !self.raw_previous;
        self.raw_previous = physical;
        let mut held = 0u32;
        let mut new = 0u32;
        for (i, b) in mapping.into_iter().enumerate() {
            let primary = crate::keys::pad_primary(b);
            let fixed_stick = i < 4 && stick == NAV_BITS[i];
            let active = (fixed_stick || crate::keys::pad_matches(raw.buttons, b))
                && self.blocked & (if fixed_stick { NAV_BITS[i] } else { primary }) == 0;
            if active {
                let bit = 1 << i;
                held |= bit;
                // Releasing a shoulder while the D-pad is still held cannot
                // turn the opening chord into a navigation press.
                if self.held & bit == 0
                    && (edges & (if fixed_stick { NAV_BITS[i] } else { primary })) != 0
                {
                    new |= bit;
                }
            }
        }
        self.held = held;
        let direction = (held & 0b1111).trailing_zeros();
        let mut step = None;
        if direction < 4 {
            let bit = 1 << direction;
            if new & bit != 0 {
                self.repeat = Some((bit, now + Duration::from_millis(350)));
                step = Some(NAV_ACTIONS[direction as usize]);
            } else if self.repeat.is_some_and(|(b, t)| b == bit && now >= t) {
                self.repeat = Some((bit, now + Duration::from_millis(105)));
                step = Some(NAV_ACTIONS[direction as usize]);
            }
        } else {
            self.repeat = None;
        }
        [5usize, 4, 6, 7, 8, 9]
            .into_iter()
            .find(|i| new & (1 << i) != 0)
            .map(|i| NAV_ACTIONS[i])
            .or(step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(buttons: u32) -> Option<RawPad> {
        Some(RawPad {
            connected: 1,
            buttons,
            ..RawPad::default()
        })
    }
    #[test]
    fn focus_changes_never_click_held_buttons() {
        let mut nav = Navigation::default();
        let t = Instant::now();
        assert_eq!(nav.tick(Some(1), p(pad::A), t), None);
        assert_eq!(nav.tick(Some(1), p(pad::A), t), None);
        nav.tick(Some(1), p(0), t);
        assert_eq!(nav.tick(Some(1), p(pad::A), t), Some("accept"));
        assert_eq!(nav.tick(Some(2), p(pad::A), t), None);
        assert_eq!(nav.tick(None, p(pad::B), t), None);
        assert_eq!(nav.tick(Some(2), p(pad::B), t), None);
    }
    #[test]
    fn navigation_repeats_but_accept_does_not() {
        let mut nav = Navigation::default();
        let t = Instant::now();
        nav.tick(Some(1), p(0), t);
        assert_eq!(nav.tick(Some(1), p(pad::DOWN), t), Some("down"));
        assert_eq!(
            nav.tick(Some(1), p(pad::DOWN), t + Duration::from_millis(200)),
            None
        );
        assert_eq!(
            nav.tick(Some(1), p(pad::DOWN), t + Duration::from_millis(350)),
            Some("down")
        );
        assert_eq!(nav.tick(Some(1), p(pad::A), t), Some("accept"));
        assert_eq!(
            nav.tick(Some(1), p(pad::A), t + Duration::from_secs(1)),
            None
        );
    }
    #[test]
    fn stick_deadzone_and_chords() {
        let mut nav = Navigation::default();
        let t = Instant::now();
        nav.tick(Some(1), p(0), t);
        let mut raw = p(0).unwrap();
        raw.left_x = 0.25;
        assert_eq!(nav.tick(Some(1), Some(raw), t), None);
        raw.left_x = 0.8;
        assert_eq!(nav.tick(Some(1), Some(raw), t), Some("right"));
        assert_eq!(nav.tick(Some(1), p(pad::UP | pad::RIGHT_SHOULDER), t), None);
        assert_eq!(nav.tick(Some(1), p(pad::UP), t), None);
        assert_eq!(
            nav.tick(Some(1), p(pad::DOWN | pad::RIGHT_SHOULDER), t),
            None
        );
        assert_eq!(nav.tick(Some(1), p(pad::DOWN), t), None);
    }
}
