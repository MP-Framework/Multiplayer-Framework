//! Live animation policy. The native puppet tasks own the rig; packet-indexed
//! bone transforms are not safe to render (or send to an older client).
//! No access to a network client, game natives, or skeleton pointers here.
const STATUS: &str = "using engine-native animations; raw bone sharing off (protocol 11 has no rig identity)";

pub(super) fn command(arg: Option<&str>) -> &'static str {
    match arg {
        Some("on") => "raw bone sharing unavailable: protocol 11 has no rig identity; engine-native animations remain on",
        _ => STATUS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_enable_cannot_override_safe_animation_policy() {
        assert!(command(Some("on")).contains("unavailable"));
        assert_eq!(command(None), STATUS);
        assert_eq!(command(Some("off")), STATUS);
        assert_eq!(command(Some("status")), STATUS);
    }
}
