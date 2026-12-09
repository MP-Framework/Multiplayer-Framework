//! A ped share tag belongs only to its creator; object identity survives transfer.
pub(super) fn observed_tag(
    ped: bool,
    previous: Option<(u32, u32)>,
    owner: u32,
    incoming: u32,
) -> u32 {
    if ped && previous.is_some_and(|(old, tag)| old != owner || tag == 0) {
        0
    } else {
        incoming
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_share_keeps_tag_but_transferred_id_cannot_claim_a_pending_share() {
        assert_eq!(observed_tag(true, None, 1, 9), 9);
        assert_eq!(observed_tag(true, Some((1, 9)), 2, 9), 0);
        assert_eq!(observed_tag(true, Some((2, 0)), 2, 9), 0);
        assert_eq!(observed_tag(false, Some((1, 9)), 2, 9), 9);
    }
}
