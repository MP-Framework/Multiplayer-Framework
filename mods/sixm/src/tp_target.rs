//! Resolve only against the visibility-filtered roster the server supplied.
use std::time::Duration;

pub(crate) const STORY_HINT: &str = "Story Mode: to meet Online players, join an Online server and confirm the switch.";

pub(super) fn resolve(input: &str, v: &larp_net::View) -> Result<(u32, String), String> {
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
        if Some(id) == v.id {
            return Err(format!("#{id} is your own ID."));
        }
        if v.players.contains_key(&id) {
            return Ok((id, String::new()));
        }
        let Some((old, _)) = v.departed.iter().find(|(p, _)| p.id == id) else {
            return Err(format!("Nobody here has the number #{id}. Open the player list to see who's here."));
        };
        let mut same = v.players.values().filter(|p| !old.key.is_empty() && p.key == old.key);
        if let Some(now) = same.next() {
            if same.next().is_some() {
                return Err("More than one player uses that key. Pick a current number from the player list.".into());
            }
            return Ok((now.id, format!("#{id} is now #{}. ", now.id)));
        }
        return Err(format!("#{id} is no longer visible. Check their mode and zone."));
    }
    let query = query.to_lowercase();
    let mut matches = v.players.values().filter(|p| p.name.to_lowercase().starts_with(&query));
    let first = matches
        .next()
        .ok_or_else(|| format!("Nobody here matches {input}. Open the player list to see who's here."))?;
    if matches.next().is_some() {
        return Err("More than one player matches. Use their number instead.".into());
    }
    Ok((first.id, String::new()))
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

/// The states of the player to go to that the server named: their latest, and
/// the last two that everyone in the zone was sent.
pub(super) type Anchors = [Option<(u32, u32)>; 3];

/// The newest of `anchors` this game has. From far away that is hardly ever
/// the latest: a far player's state comes once a second only.
pub(super) fn known_anchor<T>(anchors: Anchors, find: impl FnMut((u32, u32)) -> Option<T>) -> Option<T> {
    anchors.into_iter().flatten().find_map(find)
}

pub(super) fn anchored_slot(anchor: [f32; 3], age: Duration, current: [f32; 3],
                            current_age: Duration, slot: u8) -> Result<[f32; 3], String> {
    destination(current, current_age, 0.0)?;
    if anchor.iter().zip(current).any(|(a, b)| (*a - b).abs() > 2.0) {
        return Err("Group destination has moved.".into());
    }
    group_destination(anchor, age, slot)
}

/// How many slots each ring has, and how far (m) it is from the target. Nobody
/// lands nearer than [`BY_AIRCRAFT`], and cars have over 12 m between them.
const RINGS: [(u8, f32); 4] = [(6, 16.0), (12, 29.0), (18, 42.0), (28, 55.0)];

/// The slot's place around the locally seen target, the nearest ring first.
pub(super) fn group_destination(pos: [f32; 3], age: Duration, slot: u8) -> Result<[f32; 3], String> {
    let mut at = slot;
    let (count, radius) = RINGS
        .into_iter()
        .find(|(count, _)| {
            let here = at < *count;
            if !here { at -= count; }
            here
        })
        .ok_or("Invalid group landing slot.")?;
    let [x, y, z] = destination(pos, age, 0.0)?;
    let angle = f32::from(at) * std::f32::consts::TAU / f32::from(count);
    let (dy, dx) = angle.sin_cos();
    let offset = [x + radius * dx, y + radius * dy, z];
    if !offset.iter().all(|n| n.is_finite() && n.abs() < 100_000.0) {
        return Err("No usable group landing slot.".into());
    }
    Ok(offset)
}

#[cfg(test)]
mod tests {
    use super::{destination, BY_AIRCRAFT, ON_FOOT, Duration};
    use larp_net::{PlayerInfo, View};

    fn resolve<'a>(q: &str, id: Option<u32>, peers: impl IntoIterator<Item=(u32, &'a str)>) -> Result<u32, String> {
        let mut v = View::default();
        v.id = id;
        for (id, name) in peers {
            v.players.insert(id, PlayerInfo { id, name: name.into(), key: String::new(), fluxer: None });
        }
        super::resolve(q, &v).map(|r| r.0)
    }

    #[test]
    fn only_a_unique_current_key_can_redirect_an_old_number() {
        let mut v = View::default();
        let peer = |id, key: &str| PlayerInfo { id, name: "Sam".into(), key: key.into(), fluxer: None };
        std::sync::Arc::make_mut(&mut v.departed).push_back((peer(163, "a"), std::time::Instant::now()));
        v.players.insert(170, peer(170, "b"));
        let msg = super::resolve("#163", &v).unwrap_err();
        assert!(msg.contains("#163") && !msg.contains("Sam"));
        assert!(!super::resolve("Unknown", &v).unwrap_err().contains(super::STORY_HINT));
        v.players.insert(171, peer(171, "a"));
        assert!(super::resolve("Sa", &v).is_err());
        assert_eq!(super::resolve("#163", &v), Ok((171, "#163 is now #171. ".into())));
        v.players.insert(172, peer(172, "a"));
        assert!(super::resolve("#163", &v).is_err());
        v.players.insert(163, peer(163, "c"));
        assert_eq!(super::resolve("#163", &v), Ok((163, String::new())));
    }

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
                .contains("Nobody here has the number #7")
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

#[test]
fn group_slots_fit_cars_and_reject_unusable_targets() {
    use std::time::Duration;
    let at = |slot| group_destination([0.; 3], Duration::ZERO, slot).unwrap();
    for i in 0..64 {
        for j in i+1..64 {
            let [x,y,_] = at(i);
            let [a,b,_] = at(j);
            assert!((x-a).hypot(y-b) > 12.0);
        }
        let [x,y,_] = at(i);
        assert!(x.hypot(y) >= BY_AIRCRAFT);
    }
    assert!(group_destination([0.; 3], Duration::ZERO, 64).is_err());
    assert!(group_destination([0.; 3], Duration::from_secs(4), 0).is_err());
    assert!(group_destination([99_999., 0., 0.], Duration::ZERO, 0).is_err());
}

#[test]
fn a_newer_position_cannot_shift_a_group_slot() {
    let fresh = Duration::ZERO;
    let old = Duration::from_secs(4);
    let slot = |age, x, current_age| anchored_slot([0.; 3], age, [x, 0., 0.], current_age, 0);
    assert_eq!(slot(fresh, 1., fresh).unwrap(), [16., 0., 0.5]);
    assert!(slot(fresh, 3., fresh).is_err());
    assert!(slot(old, 0., fresh).is_err());
    assert!(slot(fresh, 0., old).is_err());
}

#[test]
fn a_far_player_finds_the_group_target_by_a_state_everyone_was_sent() {
    // The latest is 25; everyone in the zone was sent 20 and 5.
    let anchors = [Some((1250, 25)), Some((1000, 20)), Some((250, 5))];
    let has = |known: &'static [u32]| known_anchor(anchors, |a| known.contains(&a.1).then_some(a.1));
    assert_eq!(has(&[24, 25]), Some(25), "near: the latest");
    assert_eq!(has(&[5, 20]), Some(20), "far: the newest of those");
    assert_eq!(has(&[5]), Some(5), "far, with the last one still on its way");
    assert_eq!(has(&[19, 21]), None, "never one the server didn't name");
}
