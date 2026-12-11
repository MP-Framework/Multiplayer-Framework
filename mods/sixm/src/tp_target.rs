//! Resolve only against the visibility-filtered roster the server supplied.
use std::time::Duration;

pub(super) fn resolve<'a>(
    input: &str,
    me: Option<u32>,
    peers: impl IntoIterator<Item = (u32, &'a str)>,
) -> Result<u32, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Usage: /tp #ID or /tp name".into());
    }
    // Also accept the displayed prose form "player #5"; leave genuine
    // multiword names alone unless the second part is explicitly an ID.
    let prefixed = input
        .split_once(char::is_whitespace)
        .and_then(|(label, rest)| {
            (label.eq_ignore_ascii_case("player") && rest.trim_start().starts_with('#'))
                .then(|| rest.trim_start())
        });
    let query = prefixed.unwrap_or(input);
    if query.starts_with('#') || query.bytes().all(|b| b.is_ascii_digit()) {
        let digits = query.strip_prefix('#').unwrap_or(query);
        let id = digits
            .parse::<u32>()
            .ok()
            .filter(|_| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
            .ok_or_else(|| "Invalid player ID. Use /tp #5, for example.".to_owned())?;
        if Some(id) == me {
            return Err(format!("#{id} is your own ID."));
        }
        return peers.into_iter().any(|(other,_)|other==id).then_some(id).ok_or_else(||
            format!("#{id} isn't in your visible player list for this session. Check F8: mod sixm players. Do not use an old ID."));
    }
    let query = query.to_lowercase();
    let mut matches = peers
        .into_iter()
        .filter(|(_, name)| name.to_lowercase().starts_with(&query));
    let first = matches
        .next()
        .ok_or_else(|| format!("No visible player matches {input}. Check F8: mod sixm players."))?;
    if matches.next().is_some() {
        return Err("More than one visible player matches; use their #ID.".into());
    }
    Ok(first.0)
}

/// How far beside a player (m) we arrive: on foot, by a car, or clear of an
/// aircraft. 2 m from a helicopter's pilot was inside its turning rotor,
/// which killed the arrival at once (2026-12-12).
pub(super) const ON_FOOT: f32 = 2.0;
pub(super) const BY_CAR: f32 = 4.0;
pub(super) const BY_AIRCRAFT: f32 = 14.0;

pub(super) fn destination(pos: [f32; 3], age: Duration, clearance: f32) -> Result<[f32; 3], String> {
    if age > Duration::from_secs(3) {
        return Err("Their position is stale. Wait for a fresh update or meet closer.".into());
    }
    let offset = [pos[0] + clearance, pos[1], pos[2] + 0.5];
    if !pos
        .iter()
        .chain(offset.iter())
        .all(|n| n.is_finite() && n.abs() < 100_000.0)
    {
        return Err("No usable destination yet; wait for their next position.".into());
    }
    Ok(offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    const PEERS: [(u32, &str); 4] = [(5, "June"), (9, "Junior"), (11, "#7"), (12, "Player One")];
    #[test]
    fn current_visible_id_forms() {
        for q in ["#5", "5", " player   #5 "] {
            assert_eq!(resolve(q, Some(2), PEERS), Ok(5));
        }
    }
    #[test]
    fn missing_id_cannot_fall_back_to_name() {
        assert!(
            resolve("#7", Some(2), PEERS)
                .unwrap_err()
                .contains("visible")
        );
    }
    #[test]
    fn own_id_is_not_a_missing_peer() {
        assert!(resolve("#5", Some(5), PEERS).unwrap_err().contains("own"));
    }
    #[test]
    fn invalid_id_is_not_a_name() {
        for q in ["##5", "#", "#-5", "#+5", "#4294967296"] {
            assert!(resolve(q, None, PEERS).unwrap_err().contains("Invalid"));
        }
    }
    #[test]
    fn name_prefix_remains_scoped() {
        assert_eq!(resolve("player one", None, PEERS), Ok(12));
        assert_eq!(resolve("JUNe", None, PEERS), Ok(5));
        assert!(
            resolve("ju", None, PEERS)
                .unwrap_err()
                .contains("More than one")
        );
    }
    #[test]
    fn departed_id_must_not_resolve() {
        assert!(resolve("#5", Some(2), []).is_err());
    }
    #[test]
    fn stale_invalid_or_out_of_bounds_position_refused() {
        assert!(destination([0.; 3], Duration::from_secs(4), ON_FOOT).is_err());
        for z in [f32::NAN, f32::INFINITY, 100_001.0] {
            assert!(destination([0., 0., z], Duration::ZERO, ON_FOOT).is_err());
        }
        assert!(destination([99_999., 0., 0.], Duration::ZERO, ON_FOOT).is_err());
        assert_eq!(destination([0.; 3], Duration::ZERO, BY_AIRCRAFT).unwrap()[0], BY_AIRCRAFT);
        assert_eq!(
            destination([0.; 3], Duration::from_secs(3), ON_FOOT).unwrap(),
            [2., 0., 0.5]
        );
    }
}
