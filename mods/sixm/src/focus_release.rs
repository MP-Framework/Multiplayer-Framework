use std::time::{Duration, Instant};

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
