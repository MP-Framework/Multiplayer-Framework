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

const DIRS: u32 = pad::UP | pad::DOWN | pad::LEFT | pad::RIGHT;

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
    stick: u32,
    repeat: Option<(u32, Instant)>,
    blocked: u32,
}

impl Navigation {
    pub fn tick(
        &mut self,
        owner: Option<u64>,
        raw: Option<RawPad>,
        now: Instant,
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
            self.repeat = None;
            self.blocked = physical;
            return None;
        }
        // An opening chord or a button held while switching panes must not
        // also activate a widget. Re-arm it only after release.
        self.blocked &= physical;
        let mut active = physical & !self.blocked;
        if raw.buttons & pad::LEFT_SHOULDER != 0 {
            self.blocked |= physical & (pad::LEFT | pad::RIGHT);
            active &= !(pad::LEFT | pad::RIGHT);
        }
        if raw.buttons & pad::RIGHT_SHOULDER != 0 {
            self.blocked |= physical & (pad::UP | pad::DOWN);
            active &= !(pad::UP | pad::DOWN);
        }
        let new = active & !self.held;
        self.held = active;
        let dir = (active & DIRS).trailing_zeros();
        let dir = (dir < 32).then(|| 1u32 << dir);
        let mut step = 0;
        match dir {
            Some(d) if new & d != 0 => {
                self.repeat = Some((d, now + Duration::from_millis(350)));
                step = d;
            }
            Some(d) => {
                if let Some((last, next)) = self.repeat
                    && last == d
                    && now >= next
                {
                    self.repeat = Some((d, now + Duration::from_millis(105)));
                    step = d;
                }
            }
            None => self.repeat = None,
        }
        [
            (pad::B, "back"),
            (pad::A, "accept"),
            (pad::X, "secondary"),
            (pad::Y, "tertiary"),
        ]
        .into_iter()
        .find_map(|(b, action)| (new & b != 0).then_some(action))
        .or(match step {
            pad::UP => Some("up"),
            pad::DOWN => Some("down"),
            pad::LEFT => Some("left"),
            pad::RIGHT => Some("right"),
            _ => None,
        })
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
        assert_eq!(nav.tick(Some(1), p(pad::DOWN | pad::RIGHT_SHOULDER), t), None);
        assert_eq!(nav.tick(Some(1), p(pad::DOWN), t), None);
    }
}
