// No module ticks remain to honor retirement grace. Only a positively
// identified entity with acceptable occupancy may be returned to the engine.
pub(crate) fn allowed(model: u64, observed: Option<u64>, clear: bool) -> bool {
    observed == Some(model) && clear
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unload_only_releases_matching_models_with_clear_occupancy() {
        assert!(allowed(7, Some(7), true));
        assert!(!allowed(7, Some(7), false));
        assert!(!allowed(7, Some(8), true));
        assert!(!allowed(7, None, true));
    }
}
