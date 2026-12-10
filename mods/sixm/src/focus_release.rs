use std::time::{Duration, Instant};

pub(crate) const ALL_ACTIONS_MASK: i32 = u8::MAX as i32;

// Reserve high bits for analog controls; preserve the axes held on close,
// including look and triggers, until release without extending on new input.
pub(crate) fn held_pad(p: larp_mod_api::RawPad) -> u64 {
    if p.connected == 0 { return 0; }
    let mut bits = u64::from(p.buttons);
    for (i, v) in [p.left_x, p.left_y, p.right_x, p.right_y].into_iter().enumerate() {
        if v.abs() >= 0.40 { bits |= 1u64 << (32 + i * 2 + usize::from(v > 0.0)); }
    }
    for (i, v) in [p.left_trigger, p.right_trigger].into_iter().enumerate() {
        if v >= 0.15 { bits |= 1u64 << (40 + i); }
    }
    bits
}

#[derive(Default)]
pub(crate) struct Release(Option<(Instant, [u64;5])>);
impl Release {
    pub(crate) fn reset(&mut self) { self.0 = None; }
    pub(crate) fn hold(&mut self, now: Instant, held: [u64;5]) -> bool {
        let (since, mask) = self.0.get_or_insert((now, held));
        for (m,h) in mask.iter_mut().zip(held) { *m &= h; }
        now.duration_since(*since) < Duration::from_secs(2) && mask.iter().any(|m| *m != 0)
    }
}
#[cfg(test)]
mod tests {
 use super::*;
 #[test] fn americas_capture_clears_every_action_bit() {
   for prev in 0..=255 { assert_eq!(prev & (255 ^ ALL_ACTIONS_MASK), 0); }
 }
 #[test] fn held_look_movement_and_triggers_drain_after_close() {
   let pad=|x:f32, y:f32, lt:f32, rt:f32| held_pad(larp_mod_api::RawPad {
      connected:1, left_x:x, right_y:y, left_trigger:lt,right_trigger:rt,..Default::default()
   });
   let t=Instant::now();let mut r=Release::default();
   assert!(r.hold(t,[0,0,0,0,pad(1.,-1.,1.,1.)]));
   assert!(r.hold(t,[0,0,0,0,pad(0.,0.,0.,1.)]));
   assert!(!r.hold(t,[0,0,0,0,pad(-1.,1.,0.,0.)]));
 }
 #[test] fn keyboard_mouse_and_pad_release_without_new_press_extension() {
   let t=Instant::now(); let mut r=Release::default();
   assert!(r.hold(t,[2,1,0,0,8])); assert!(r.hold(t,[0,0,0,0,8]));
   assert!(!r.hold(t,[2,1,0,0,4]));
 }
 #[test] fn timeout_and_new_focus() {
   let t=Instant::now(); let mut r=Release::default();
   assert!(r.hold(t,[1;5])); assert!(!r.hold(t+Duration::from_secs(2),[1;5]));
   r.reset(); assert!(!r.hold(t,[0;5]));
 }
}
