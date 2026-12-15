// Included inside puppets tests so the production sampler, clock and trim run unchanged.
// Fixed seed, 20 Hz owner, 100 Hz playback. CSV heading is a velocity proxy, not
// measured body orientation; omit heading below 1 m/s where it is ill-defined.
#[test]
fn net_sim_car_desync() {
    fn stats(mut values: Vec<f32>) -> (f64, f32, f32) {
        assert!(!values.is_empty() && values.iter().all(|v| v.is_finite()));
        values.sort_by(f32::total_cmp);
        (values.iter().map(|&x| f64::from(x)).sum::<f64>() / values.len() as f64,
         values[(values.len() * 95).div_ceil(100) - 1], *values.last().unwrap())
    }
    let city = recorded_points(include_str!("../../../../mods/sixm/src/testdata/city-drive.csv")).unwrap();
    for route in ["city", "corner"] {
        let path = |t: f32| {
            if route == "corner" {
                return [12.0 * (1.7 * t).sin(), 7.0 * (3.4 * t).sin()];
            }
            let n = city.partition_point(|p| p[0] <= t).clamp(1, city.len() - 1);
            let (a, b) = (city[n - 1], city[n]);
            let k = ((t - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0);
            [a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
        };
        let state = |ms: u32| {
            let t = ms as f32 / 1000.0;
            let (a, b, p) = (path((t - 0.025).max(0.0)), path(t + 0.025), path(t));
            let dt = t + 0.025 - (t - 0.025).max(0.0);
            let (x, y) = ((b[0]-a[0])/dt, (b[1]-a[1])/dt);
            PlayerState { time: ms, pos: [p[0], p[1], 0.0], velocity: [x,y,0.0],
                speed: x.hypot(y), heading: (-x).atan2(y).to_degrees().rem_euclid(360.0),
                vehicle: 1, ..Default::default() }
        };
        for (wan, variant) in [(false, "legacy"), (true, "legacy"),
                               (false, "curves"), (true, "curves"),
                               (false, "adaptive"), (true, "adaptive")] {
            // Profile::WAN: 77 +/-14 ms per leg, 12/1000 loss, 30/1000
            // delayed by 48 ms; replay a fixed 256-byte packet at 512 kB/s.
            let mut seed = 0x437193u64;
            let mut draw = || {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed
            };
            let base = Instant::now();
            let mut packets = Vec::new();
            let end = (city.last().unwrap()[0] * 1000.0) as u32 - 100;
            for ms in (0..end).step_by(50) {
                let mut us = u64::from(ms) * 1000;
                if wan {
                    if draw() % 1000 < 12 { continue; }
                    us += 500 + (63 + draw() % 29) * 1000;
                    if draw() % 1000 < 30 { us += 48000; }
                }
                let mut s = state(ms);
                if variant != "legacy" {
                    let a = state(ms.saturating_sub(10));
                    let b = state(ms + 10);
                    let span = (b.time - a.time) as f32 / 1000.0;
                    let turn = (b.heading - a.heading + 180.0).rem_euclid(360.0) - 180.0;
                    let w = if a.speed >= 1.0 && b.speed >= 1.0 {
                        turn.to_radians() / span
                    } else {
                        0.0
                    };
                    let motion = larp_net::proto::VehicleMotion { spin: [0.0, 0.0, w], steer_deg: None };
                    s.motion = Some(larp_net::proto::VehicleMotion::from_bytes(motion.to_bytes()));
                }
                packets.push((base + Duration::from_micros(us), s));
            }
            packets.sort_by_key(|p| p.0);
            let mut next = 0;
            let mut history: VecDeque<(PlayerState, Instant)> = VecDeque::new();
            let mut kept = None;
            let mut kept_delay = None;
            let mut meters = Vec::new();
            let mut degrees = Vec::new();
            let lead = lead(Some(Duration::from_millis(if wan {154} else {0})), true);
            for ms in (0..end).step_by(10) {
                let now = base + Duration::from_millis(u64::from(ms));
                while next < packets.len() && packets[next].0 <= now {
                    let (at, s) = packets[next];
                    next += 1;
                    if history.back().is_some_and(|p| p.0.time >= s.time) { continue; }
                    history.push_back((s, at));
                    if history.len() > 20 { history.pop_front(); }
                }
                if ms < 1000 { continue; }
                let trim = steady(&mut kept, &history, now);
                let delay = if variant == "adaptive" {
                    experimental_delay(&history, now, &mut kept_delay)
                } else { DELAY };
                let shown = sample_at_delay(&history, now, lead, trim, delay, true).unwrap();
                let owner = state(ms);
                meters.push((shown.pos[0]-owner.pos[0]).hypot(shown.pos[1]-owner.pos[1]));
                if owner.speed >= 1.0 {
                    degrees.push(((shown.heading-owner.heading+180.0).rem_euclid(360.0)-180.0).abs());
                }
            }
            assert!(meters.len() > 10000 && degrees.len() > 1000);
            println!("car_desync {route} wan={wan} {variant} n={} heading_n={} mean/p95/max m={:?} deg={:?}",
                     meters.len(), degrees.len(), stats(meters), stats(degrees));
        }
    }
}

// Test the proposed delay before wiring it into the live sampler. Use
// arrival offset relative to sender timestamps so packet loss isn't by
// itself interpreted as an increase in one-way delay.
fn experimental_delay(history: &VecDeque<(PlayerState, Instant)>, now: Instant,
                      kept: &mut Option<(Instant, Duration)>) -> Duration {
    let mut offsets: Vec<_> = history.iter().map(|(s, at)| {
        -now.saturating_duration_since(*at).as_secs_f64() - f64::from(s.time) / 1000.0
    }).collect();
    offsets.sort_by(f64::total_cmp);
    let n = offsets.len();
    let jitter = if n >= 5 { offsets[(95 * n).div_ceil(100) - 1] - offsets[n / 2] } else { 0.0 };
    let desired = Duration::from_secs_f64((0.1 + jitter).clamp(0.1, 0.2));
    let next = if let Some((at, old)) = *kept {
        let step = now.saturating_duration_since(at).min(Duration::from_millis(100)) / 10;
        desired.clamp(old.saturating_sub(step), old + step)
    } else { DELAY };
    *kept = Some((now, next));
    next
}

#[test]
fn vehicle_spin_short_arc_and_exact_boundary_pose() {
    use larp_net::proto::VehicleMotion;
    let a = PlayerState {
        heading: 359.0, vehicle: 1,
        motion: Some(VehicleMotion { spin: [0.0; 3], steer_deg: None }),
        ..Default::default()
    };
    let b = PlayerState { heading: 1.0, ..a };
    let away = |x: f32, y: f32| ((x - y + 180.0).rem_euclid(360.0) - 180.0).abs();
    assert!(away(spin_between(&a, &b, 0.05, 0.0).unwrap()[2], a.heading) < 0.01);
    assert!(away(spin_between(&a, &b, 0.05, 0.5).unwrap()[2], 0.0) < 0.01);
    assert!(away(spin_between(&a, &b, 0.05, 1.0).unwrap()[2], b.heading) < 0.01);
    let ax = PlayerState { heading: 0.0, ..a };
    let angles = finite_euler(spun(&ax, [1.0, 0.0, 0.0], 0.1).unwrap()).unwrap();
    assert!((angles[0] - 0.1_f32.to_degrees()).abs() < 0.01);
}

#[test]
fn unavailable_or_invalid_vehicle_spin_keeps_legacy_heading() {
    use larp_net::proto::VehicleMotion;
    let a = PlayerState {
        time: 0, heading: 350.0, vehicle: 1,
        motion: Some(VehicleMotion { spin: [0.0, 0.0, 1.0], steer_deg: None }),
        ..Default::default()
    };
    let b = PlayerState { time: 50, heading: 10.0, pos: [1.0, 0.0, 0.0], ..a };
    let now = Instant::now();
    let history = |x, y| VecDeque::from([(x, now), (y, now + Duration::from_millis(50))]);
    let midpoint = now + Duration::from_millis(125);
    let shown = |x, y, car_motion| sample_at_delay(
        &history(x, y), midpoint, Duration::ZERO, 0.0, DELAY, car_motion,
    ).unwrap();
    let legacy = shown(a, b, false);
    assert_eq!(legacy.pos[0], 0.5);
    // Classifier unavailable/non-car: packet extension alone cannot opt in.
    assert_eq!(legacy.heading, shown(PlayerState { motion: None, ..a }, b, true).heading);
    for bad in [
        PlayerState { motion: None, ..b },
        PlayerState { pitch: f32::NAN, ..b },
        PlayerState { roll: f32::INFINITY, ..b },
    ] {
        assert!(spin_between(&a, &bad, 0.05, 0.5).is_none());
        assert_eq!(shown(a, bad, true).heading, legacy.heading);
        assert_eq!(shown(a, bad, true).pos, legacy.pos);
        let late = now + Duration::from_millis(175);
        let h = history(a, bad);
        let fallback = sample_at_delay(&h, late, Duration::ZERO, 0.0, DELAY, false).unwrap();
        let modern = sample_at_delay(&h, late, Duration::ZERO, 0.0, DELAY, true).unwrap();
        assert_eq!(fallback.heading, modern.heading);
        assert_eq!(fallback.pos, modern.pos);
    }
}

#[test]
fn vehicle_spin_does_not_apply_a_new_models_classification_to_an_earlier_pair() {
    use larp_net::proto::VehicleMotion;
    let a = PlayerState {
        time: 0, heading: 350.0, vehicle: 1,
        motion: Some(VehicleMotion { spin: [2.0, 0.0, 0.0], steer_deg: None }),
        ..Default::default()
    };
    let b = PlayerState {
        time: 50, heading: 10.0, pos: [1.0, 0.0, 0.0], velocity: [22.0, 0.0, 0.0], ..a
    };
    let now = Instant::now();
    let ms = Duration::from_millis;
    let at = now + ms(125);
    let sample = |vehicle, enabled| {
        let c = PlayerState { vehicle, time: 100, ..b };
        let h = VecDeque::from([(a, now), (b, now + ms(50)), (c, now + ms(100))]);
        sample_at_delay(&h, at, Duration::ZERO, 0.0, DELAY, enabled).unwrap()
    };
    let legacy = sample(2, false);
    assert_eq!(sample(2, true), legacy);
    // Control: the same earlier pair does curve if its model was verified.
    assert_ne!(sample(1, true).pos, legacy.pos);
}
