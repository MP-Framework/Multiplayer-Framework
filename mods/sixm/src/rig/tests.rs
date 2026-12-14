use super::*;

fn device(local: &str, axis: f32) -> Device {
    Device {
        id: Id {
            local: local.into(),
            layout: vec![],
            vendor: 1,
            product: 2,
            axes: 1,
            hats: 0,
            buttons: 1,
        },
        epoch: 0,
        counts: vec![0],
        slots: vec![0],
        omitted: vec![],
        name: "Twin".into(),
        axes: vec![axis],
        buttons: vec![false],
    }
}
fn fixture() -> Frame {
    Frame {
        at: Instant::now(),
        generation: 1,
        skipped: vec![],
        devices: vec![
            device("wheel", 0.5),
            device("pedals", 1.),
            device("box", 0.),
        ],
    }
}
fn pedal() -> Binding {
    Binding {
        id: device("pedals", 1.).id,
        index: 0,
        button: false,
        curve: Curve {
            rest: Some(1.),
            full: Some(0.),
            dead: 0.,
            ..Default::default()
        },
    }
}

#[test]
fn separate_pedals_and_shifter_follow_id_not_order() {
    let base = fixture();
    let mut f = base.clone();
    f.devices.reverse();
    f.devices[1].axes[0] = 0.;
    f.devices[0].buttons[0] = true;
    let b = f.capture(&base, false).unwrap().unwrap();
    assert_eq!(b.id.local, "pedals");
    assert_eq!(b.raw(&base), Some(1.));
    let button = f.capture(&base, true).unwrap().unwrap();
    assert_eq!(button.id.local, "box");
    assert_eq!(Preview::default().read(f.at, &f, &button, 7), Some(1.));
    f.devices[2].axes[0] = 0.;
    assert!(f.capture(&base, false).is_err());
    f.generation += 1;
    assert!(f.capture(&base, true).is_err());
}

#[test]
fn duplicate_missing_or_invalid_id_never_resolves() {
    let mut f = fixture();
    f.devices.push(device("pedals", 0.));
    assert_eq!(pedal().raw(&f), None);
    assert_eq!(
        f.capture(&fixture(), false).unwrap_err(),
        "Device change. Start again."
    );
    f.devices.clear();
    assert_eq!(pedal().raw(&f), None);
    assert!(!device(" ", 0.).valid());
    assert!(!device("bad", f32::NAN).valid());
}

#[test]
fn missing_calibration_invalid_spans_and_bad_numbers() {
    let mut c = Curve::default();
    assert!(c.map(1., false).is_none());
    c.rest = Some(1.);
    for v in [1., 0.99, f32::NAN, f32::INFINITY, -1.] {
        c.full = Some(v);
        assert!(c.map(1., false).is_none());
    }
    c.full = Some(0.);
    assert!(c.map(f32::NAN, false).is_none());
    c.dead = f32::NAN;
    assert!(c.map(0., false).is_none());
}

#[test]
fn combined_axis_and_asymmetric_wheel() {
    let mut c = Curve {
        rest: Some(0.5),
        full: Some(1.),
        left: Some(0.25),
        rotation: 900,
        used: 450,
        dead: 0.,
        ..Default::default()
    };
    assert_eq!(c.map(0.375, true), Some(-1.));
    assert_eq!(c.map(0.625, true), Some(0.5));
    assert_eq!(c.map(0.25, false), Some(0.));
    assert_eq!(c.map(1., false), Some(1.));
    c.full = Some(0.);
    assert_eq!(c.map(0.25, false), Some(0.5));
    assert_eq!(c.map(1., false), Some(0.));
    assert_eq!(c.map(0.5, true), None);
    c.dead = 0.25;
    c.exponent = 2.;
    assert_eq!(c.map(0.4, false), Some(0.));
    assert_eq!(c.map(0.1875, false), Some(0.25));
}

#[test]
fn a_pedal_must_rest_move_and_return_after_every_loss() {
    for fault in 0..7 {
        let mut f = fixture();
        let mut p = Preview::default();
        let mut b = pedal();
        for (x, y) in [(0., 0.), (1., 0.), (0., 0.), (1., 0.), (0., 1.)] {
            f.devices[1].axes[0] = x;
            f.at += Duration::from_millis(10);
            assert_eq!(p.read(f.at, &f, &b, 1), Some(y));
        }
        let mut bad = f.clone();
        let mut now = f.at;
        match fault {
            0 => now += AGE,
            1 => bad.devices.clear(),
            2 => bad.devices.push(device("pedals", 1.)),
            3 => bad.generation += 1,
            4 => b.curve.exponent = 2.,
            5 => bad.devices[1].axes[0] = f32::NAN,
            _ => {
                bad.at += AGE;
                now = bad.at;
            }
        }
        assert_eq!(p.read(now, &bad, &b, 1).unwrap_or_default(), 0.);
        f.at = now + Duration::from_millis(10);
        assert_eq!(p.read(f.at, &f, &b, 1), Some(0.));
    }
}

#[test]
fn saved_profiles_keep_binding_not_arming_state() {
    let mut profile = Profile::default();
    profile.bindings[1] = Some(pedal());
    let json = serde_json::to_vec(&profile).unwrap();
    let loaded: Profile = serde_json::from_slice(&json).unwrap();
    assert_eq!(profile, loaded);
}

use polling::{Backend, Lease, Pace, Poller, Timing, hat};
struct Fake(Vec<Result<(u8, Device), String>>);
impl Backend for Fake {
    type Token = u8;
    fn read(&mut self) -> Option<Vec<Result<(u8, Device), String>>> {
        Some(self.0.clone())
    }
}
#[test]
fn held_controls_survive_ten_seconds_and_a_failed_third_device() {
    for mode in 0..3 {
        let t = Instant::now();
        let mut poller = Poller::new();
        let mut preview = Preview::default();
        let b = pedal();
        let mut epochs = vec![];
        for n in 0..=503 {
            let moving = if n % 2 == 0 { 0.25 } else { 0.75 };
            let wheel = if mode == 0 { moving } else { 0.5 };
            let gas = match n {
                0 | 2 => 1.,
                1 => 0.,
                _ if mode == 1 => moving,
                _ => 0.3,
            };
            let mut invalid = device("strange", 0.);
            invalid.id.axes = 65;
            let third = match n % 3 {
                0 => Ok((3, device("box", 1.))),
                1 => Err("unreadable".into()),
                _ => Ok((3, invalid)),
            };
            let mut fake = Fake(vec![
                Ok((1, device("wheel", wheel))),
                third,
                Ok((2, device("pedals", gas))),
            ]);
            let now = t + Duration::from_millis(n * 20);
            let f = poller.poll(&mut fake, now, 0).unwrap();
            assert_eq!(f.skipped.is_empty(), n % 3 == 0);
            assert_eq!(f.devices[0].axes[0], wheel);
            let ids = vec![f.devices[0].epoch, f.device(&b.id).unwrap().epoch];
            if n == 0 {
                epochs = ids.clone();
            }
            assert_eq!(epochs, ids);
            let y = preview.read(now, &f, &b, 1).unwrap();
            if n >= 3 {
                assert!((y - (1. - gas)).abs() < 0.0001);
            }
        }
    }
}

#[test]
fn unplug_between_frames_and_long_hitch_rearm_without_ending_reader() {
    let mut p = Poller::new();
    let mut fake = Fake(vec![Ok((1, device("pedals", 1.)))]);
    let mut lease = Lease::default();
    let now = Instant::now();
    let before = p.poll(&mut fake, now, lease.beat(now)).unwrap();
    p.poll(&mut Fake(vec![]), now, 0).unwrap();
    let after = p.poll(&mut fake, now, lease.beat(now)).unwrap();
    assert_ne!(before.devices[0].epoch, after.devices[0].epoch);
    let resumed = now + AGE;
    let generation = lease.beat(resumed);
    assert_ne!(generation, after.generation);
    let fresh = p.poll(&mut fake, resumed, generation).unwrap();
    assert!(fresh.fresh(resumed));
    assert_eq!(
        lease.beat(resumed + Duration::from_millis(20)),
        fresh.generation
    );
}

#[test]
fn hats_have_eight_distinct_buttons_and_neutral() {
    let mut base = fixture();
    base.devices[0].id.hats = 1;
    hat(&mut base.devices[0].buttons, 0);
    assert!(!base.devices[0].buttons.iter().any(|v| *v));
    for direction in 1..=8 {
        let mut f = base.clone();
        f.devices[0].buttons.truncate(1);
        hat(&mut f.devices[0].buttons, direction);
        assert_eq!(
            f.capture(&base, true).unwrap().unwrap().index,
            direction as usize
        );
    }
}

#[test]
fn tiny_jitter_cannot_arm_even_with_a_steep_curve() {
    let mut p = Preview::default();
    let mut f = fixture();
    let mut b = pedal();
    b.curve.exponent = 0.25;
    for x in [1., 0.998, 1., 0.] {
        f.devices[1].axes[0] = x;
        assert_eq!(p.read(f.at, &f, &b, 1), Some(0.));
    }
    assert_eq!(p.stage, Stage::Return);
}

#[test]
fn requested_period_is_not_an_observed_rate() {
    assert_eq!(Pace::Setup.period(), Duration::from_millis(20));
    assert_eq!(Pace::Driving.period(), Duration::from_millis(4));
    let mut t = Timing::default();
    t.record(
        Duration::from_millis(2),
        Duration::from_millis(13),
        Pace::Driving,
    );
    assert_eq!(t.missed, 2);
    assert_eq!(t.max_cost, Duration::from_millis(2));
}

#[test]
fn fake_poll_timing() {
    // Observational, not an assertion about scheduler precision or USB cost.
    let mut p = Poller::new();
    let mut source = Fake(vec![
        Ok((1, device("wheel", 0.5))),
        Ok((2, device("pedals", 0.3))),
    ]);
    let pace = Pace::Driving;
    let mut t = Timing::default();
    let mut last = Instant::now();
    for _ in 0..100 {
        let now = Instant::now();
        let frame = p.poll(&mut source, now, 0).unwrap();
        assert_eq!(frame.devices.len(), 2);
        t.record(now.elapsed(), now.duration_since(last), pace);
        last = now;
        std::thread::sleep(pace.period().saturating_sub(now.elapsed()));
    }
    eprintln!(
        "fake requested 250 Hz, observed {:.1} Hz, maximum poll {:?}, missed {} periods",
        (t.polls - 1) as f64 / t.elapsed.as_secs_f64(),
        t.max_cost,
        t.missed
    );
}

#[test]
fn overflow_cannot_hide_an_identical_id() {
    let mut list = vec![Ok((1, device("pedals", 0.)))];
    for i in 0..LIMIT {
        list.push(Ok((i as u8 + 2, device(&format!("other{i}"), 0.5))));
    }
    list.push(Ok((88, device("pedals", 1.))));
    let f = Poller::new()
        .poll(&mut Fake(list), Instant::now(), 0)
        .unwrap();
    assert_eq!(f.devices.len(), LIMIT);
    assert_eq!(pedal().raw(&f), None);
    assert_eq!(f.skipped.len(), 2);
}

#[test]
fn turned_wheel_is_unchanged_through_separate_pedal_replug() {
    let mut p = Poller::new();
    let t = Instant::now();
    let wheel = device("wheel", 0.75);
    let steer = Binding {
        id: wheel.id.clone(),
        index: 0,
        button: false,
        curve: Curve {
            left: Some(0.),
            rest: Some(0.5),
            full: Some(1.),
            dead: 0.,
            rotation: 900,
            used: 900,
            ..Default::default()
        },
    };
    let b = pedal();
    let mut steering = Preview::default();
    let mut gas = Preview::default();
    let mut epoch = None;
    for (n, x) in [Some(1.), Some(0.), Some(1.), Some(0.3), None, Some(0.3)]
        .into_iter()
        .enumerate()
    {
        let now = t + Duration::from_millis(n as u64 * 20);
        let mut fake = Fake(vec![Ok((1, wheel.clone()))]);
        if let Some(v) = x {
            fake.0.push(Ok((2, device("pedals", v))));
        }
        let f = p.poll(&mut fake, now, 0).unwrap();
        assert_eq!(*epoch.get_or_insert(f.devices[0].epoch), f.devices[0].epoch);
        assert_eq!(steering.read(now, &f, &steer, 0), Some(0.5));
        let y = gas.read(now, &f, &b, 1);
        match n {
            3 => assert_eq!(y, Some(0.7)),
            4 => assert!(y.is_none()),
            _ => assert_eq!(y, Some(0.)),
        }
    }
}

#[cfg(windows)]
pub(super) fn held_fixture() -> impl polling::Backend<Token = u8> {
    Fake(vec![Ok((1, device("held", 0.7)))])
}
