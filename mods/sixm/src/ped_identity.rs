//! Ped identity decisions: never substitute the observer's avatar.
pub(super) fn avatar(
    announced: u64,
    known: Option<u64>,
    valid: impl FnOnce(u64) -> bool,
) -> Option<u64> {
    if announced == 0 {
        return known.filter(|v| *v != 0);
    }
    valid(announced).then_some(announced)
}
pub(crate) fn original_share(
    tag: u32,
    known_replica: bool,
    pending_model: u64,
    pending_pos: [f32; 3],
    model: u64,
    pos: [f32; 3],
) -> bool {
    // Reliable Share/announcement uses the same finite f32 coordinates.
    // Incoming datagram movement is stored separately and cannot redefine a pending share.
    !known_replica && tag != 0 && pending_model != 0 && pending_model == model && pending_pos == pos
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_appearance_waits_and_retries() {
        assert_eq!(avatar(0, None, |_| false), None);
        assert_eq!(avatar(0, Some(77), |_| false), Some(77));
        assert_eq!(avatar(901, Some(77), |_| false), None);
        assert_eq!(avatar(901, Some(77), |_| true), Some(901));
    }
    #[test]
    fn colliding_creation_tags_do_not_replace_known_peds() {
        let p = [1., 2., 3.];
        assert!(!original_share(1, true, 7, p, 7, p));
        assert!(!original_share(1, false, 8, p, 7, p));
        assert!(!original_share(1, false, 7, [1., 3., 2.], 7, p));
        assert!(!original_share(0, false, 7, p, 7, p));
        assert!(original_share(1, false, 7, p, 7, p));
    }
}
