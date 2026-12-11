use std::time::Duration;
pub const MANUAL_GAP: Duration = Duration::from_secs(15);
const TRANSIENT_MANUAL_GAP: Duration = Duration::from_secs(30);
pub fn delay(interval: Option<u64>, roll: u64, failures: u32, retry: Duration) -> Duration {
    let healthy = interval.unwrap_or(45 + roll % 31).max(1);
    let seconds = if failures == 0 {
        healthy
    } else {
        healthy
            .max(60)
            .saturating_mul(1u64 << failures.min(6))
            .min(3600)
            .max(healthy)
    };
    Duration::from_secs(seconds).max(retry)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn healthy_jitter_and_override() {
        for i in 0..256 {
            assert!((45..=75).contains(&delay(None, i, 0, Duration::ZERO).as_secs()));
        }
        assert_eq!(delay(Some(7), 10, 0, Duration::ZERO).as_secs(), 7);
    }
    #[test]
    fn failures_backoff_and_server_floor() {
        let mut prev = 0;
        for i in 1..12 {
            let n = delay(None, 0, i, Duration::ZERO).as_secs();
            assert!(n >= prev && n <= 3600);
            prev = n;
        }
        assert_eq!(delay(None, 0, 1, Duration::from_secs(9000)).as_secs(), 9000);
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Manual {
    Disabled,
    InFlight,
    Wait(Duration),
    Start,
}
pub fn manual(
    off: bool,
    busy: bool,
    elapsed: Option<Duration>,
    failures: u32,
    server_wait: Duration,
) -> Manual {
    if off {
        return Manual::Disabled;
    }
    if busy {
        return Manual::InFlight;
    }
    let local_floor = if failures > 0 { TRANSIENT_MANUAL_GAP } else { MANUAL_GAP };
    let floor = local_floor.max(server_wait);
    if let Some(t) = elapsed
        && t < floor
    {
        Manual::Wait(floor - t)
    } else {
        Manual::Start
    }
}
pub fn auto_install(waiting: bool, busy: bool, playing: bool) -> bool {
    waiting && !busy && !playing
}
#[cfg(test)]
mod gates {
    use super::*;
    #[test]
    fn checks_cannot_skip_opt_out_or_failure_deadline() {
        let t = Duration::from_secs(60);
        assert_eq!(manual(true, false, None, 0, t), Manual::Disabled);
        assert_eq!(manual(false, true, None, 0, t), Manual::InFlight);
        assert_eq!(manual(false, false, Some(t / 2), 1, t), Manual::Wait(t / 2));
        assert_eq!(manual(false, false, Some(t), 1, t), Manual::Start);
        assert_ne!(
            manual(false, false, Some(Duration::ZERO), 0, t),
            Manual::Start
        );
    }
    #[test]
    fn manual_retry_uses_short_transient_gap_but_respects_server() {
        let zero = Duration::ZERO;
        assert_eq!(manual(false, false, Some(Duration::from_secs(15)), 2, zero), Manual::Wait(Duration::from_secs(15)));
        assert_eq!(manual(false, false, Some(Duration::from_secs(30)), 5, zero), Manual::Start);
        assert_eq!(manual(false, false, Some(Duration::from_secs(30)), 5, Duration::from_secs(900)), Manual::Wait(Duration::from_secs(870)));
        assert!(delay(None, 0, 5, zero) > Duration::from_secs(30));
    }

    #[test]
    fn automatic_install_waits_during_play_or_another_check() {
        assert!(!auto_install(true, false, true));
        assert!(!auto_install(true, true, false));
        assert!(auto_install(true, false, false));
    }
}
