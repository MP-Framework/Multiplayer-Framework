//! Pure receiver-side orientation helpers. GTA headings and world velocity are
//! different quantities: an aiming avatar can travel opposite its body yaw.
pub(super) fn travel_lead(v: [f32; 3], lead: f32) -> [f32; 2] {
    let speed = v[0].hypot(v[1]);
    if speed.is_finite() && speed > 0.1 && lead.is_finite() && lead > 0.0 {
        [lead * (v[0] / speed), lead * (v[1] / speed)]
    } else {
        [0.0, 0.0]
    }
}

pub(super) fn idle_turn_needed(local: f32, remote: f32) -> bool {
    ((remote - local + 180.0).rem_euclid(360.0) - 180.0).abs() > 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_half_turn_and_north_seam() {
        assert!(idle_turn_needed(27.0, 207.0));
        assert!(!idle_turn_needed(359.5, 0.5));
        assert!(idle_turn_needed(359.0, 5.0));
        assert!(!idle_turn_needed(0.0, f32::NAN));
    }

    #[test]
    fn strafing_backpedalling_and_no_motion() {
        assert_eq!(travel_lead([2.0, 0.0, 0.0], 3.0), [3.0, 0.0]);
        assert_eq!(travel_lead([0.0, -4.0, 0.0], 3.0), [0.0, -3.0]);
        assert_eq!(travel_lead([0.0, 0.0, 3.0], 3.0), [0.0; 2]);
        assert_eq!(travel_lead([f32::NAN, 0.0, 0.0], 3.0), [0.0; 2]);
    }
}
