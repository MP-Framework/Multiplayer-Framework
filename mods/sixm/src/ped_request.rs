//! One physical ped request is valid only for the model that was requested.
pub(super) fn stale(requested: u64, wanted: u64) -> bool { requested != wanted }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changed_high_model_bits_cancel_before_discovery() {
        let requested = 0x1_12345678;
        let wanted = 0x2_12345678;
        assert!(stale(requested, wanted));
        assert!(!stale(wanted, wanted));
    }
}
