// Interpolate modest changes on the same visual aim arc. For sharp turns,
// use the nearest authored sample: opposite endpoints have no unique arc.
pub(super) fn between(
    ap: [f32; 3],
    a: [f32; 3],
    bp: [f32; 3],
    b: [f32; 3],
    k: f32,
) -> Option<[f32; 3]> {
    if !(0.0..1.0).contains(&k) || a == [0.; 3] || b == [0.; 3] {
        return None;
    }
    let sub = |x: [f32; 3], y: [f32; 3]| [x[0] - y[0], x[1] - y[1], x[2] - y[2]];
    let dot = |x: [f32; 3], y: [f32; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
    let (u, v) = (sub(a, ap), sub(b, bp));
    let lengths = dot(u, u).sqrt() * dot(v, v).sqrt();
    if !lengths.is_finite() || lengths <= 0.01 || dot(u, v) <= lengths * 0.5 {
        return None;
    }
    Some(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k))
}

#[cfg(test)]
mod tests {
    use super::between;
    #[test]
    fn samples_pan_instead_of_holding_endpoint() {
        assert_eq!(
            between([0.; 3], [0., 60., 0.], [4., 0., 0.], [14., 58., 2.], 0.25),
            Some([3.5, 59.5, 0.5])
        );
    }
    #[test]
    fn never_blends_through_ped_or_predicts_missing_samples() {
        let p = [5., 5., 0.];
        let a = [5., 65., 0.];
        let b = [5., -55., 0.];
        assert!(between(p, a, p, b, 0.5).is_none());
        assert!(between(p, a, p, a, 1.5).is_none());
        assert!(between(p, a, p, [0.; 3], 0.25).is_none());
        assert!(between(p, a, p, [f32::NAN; 3], 0.5).is_none());
    }
}
