//! How fast a connection may send, for games on long lines.
//!
//! QUIC's usual control (CUBIC) takes every lost packet for a full line and
//! slows down by a third; on a line 325 ms long that loses 0.7 % for no
//! reason of ours (Wi-Fi, an ocean) it ended at ~0.17 Mbit/s of 10, and the
//! players on it saw each other 11 s late (2026-12-12; `tests/long_line.rs`).
//!
//! A line that is really full shows it: packets queue, so they take longer,
//! or many are lost. Only then does [`Line`] let CUBIC slow down.
use std::any::Any;
use std::sync::Arc;
use std::time::{Duration, Instant};

use quinn::congestion::{Controller, ControllerFactory, ControllerMetrics, Cubic, CubicConfig};
use quinn_proto::RttEstimator;

/// More lost than this part of what was sent is a full line ...
const MUCH: f64 = 0.05;
/// ... as is taking this much longer than the line ever did (or a quarter
/// more, on a long one).
const SLOWER: Duration = Duration::from_millis(50);
/// Losses are counted over about this long.
const OVER: Duration = Duration::from_secs(2);
/// A few packets lost together are no measure of anything.
const FEW: f64 = 4.0 * 1200.0;

#[derive(Debug, Default)]
pub struct Lines(Arc<CubicConfig>);

impl ControllerFactory for Lines {
    fn build(self: Arc<Self>, now: Instant, mtu: u16) -> Box<dyn Controller> {
        Box::new(Line { cubic: Cubic::new(self.0.clone(), now, mtu), config: self.0.clone(), mtu, slower: false, used: false, since: now, sent: 0.0, lost: 0.0 })
    }
}

#[derive(Debug, Clone)]
struct Line {
    cubic: Cubic,
    config: Arc<CubicConfig>,
    mtu: u16,
    /// Packets take longer than the line needs: they queue somewhere.
    slower: bool,
    /// At least half of what may be under way was. We send a steady amount
    /// below the most we may (`outbox`), which QUIC takes for having nothing
    /// to send, and then never allows more.
    used: bool,
    since: Instant,
    sent: f64,
    lost: f64,
}

impl Line {
    fn full(&self) -> bool {
        self.slower || self.lost > (self.sent * MUCH).max(FEW)
    }
}

impl Controller for Line {
    fn on_sent(&mut self, now: Instant, bytes: u64, last: u64) {
        if now.saturating_duration_since(self.since) >= OVER {
            (self.since, self.sent, self.lost) = (now, self.sent / 2.0, self.lost / 2.0);
        }
        self.sent += bytes as f64;
        self.cubic.on_sent(now, bytes, last);
    }

    fn on_ack(&mut self, now: Instant, sent: Instant, bytes: u64, app_limited: bool, rtt: &RttEstimator) {
        self.slower = rtt.get() > rtt.min() + SLOWER.max(rtt.min() / 4);
        self.cubic.on_ack(now, sent, bytes, app_limited && !self.used, rtt);
    }

    fn on_end_acks(&mut self, now: Instant, in_flight: u64, app_limited: bool, largest: Option<u64>) {
        self.used = in_flight >= self.cubic.window() / 2;
        self.cubic.on_end_acks(now, in_flight, app_limited, largest);
    }

    fn on_congestion_event(&mut self, now: Instant, sent: Instant, persistent: bool, lost: u64) {
        self.lost += lost as f64;
        if persistent {
            // Nothing at all came through for seconds (a break in someone's
            // Wi-Fi): what was known of the line is void, start as at first.
            self.cubic = Cubic::new(self.config.clone(), now, self.mtu);
            (self.sent, self.lost, self.slower) = (0.0, 0.0, false);
        } else if self.full() {
            self.cubic.on_congestion_event(now, sent, false, lost);
        }
    }

    fn on_mtu_update(&mut self, mtu: u16) {
        self.mtu = mtu;
        self.cubic.on_mtu_update(mtu);
    }

    fn window(&self) -> u64 {
        self.cubic.window()
    }

    fn metrics(&self) -> ControllerMetrics {
        self.cubic.metrics()
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        self.cubic.initial_window()
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(now: Instant) -> Box<dyn Controller> {
        Arc::new(Lines::default()).build(now, 1200)
    }

    #[test]
    fn a_few_losses_do_not_slow_it_but_many_do() {
        let now = Instant::now();
        let mut l = line(now);
        let first = l.window();
        for i in 0..1000 {
            l.on_sent(now, 1200, i);
        }
        l.on_congestion_event(now, now, false, 7 * 1200);
        assert_eq!(l.window(), first);
        l.on_congestion_event(now, now, false, 60 * 1200);
        assert!(l.window() < first);
    }

    #[test]
    fn after_a_break_it_starts_as_at_first() {
        let now = Instant::now();
        let mut l = line(now);
        let first = l.window();
        for i in 0..100 {
            l.on_sent(now, 1200, i);
        }
        l.on_congestion_event(now, now, false, 60 * 1200);
        assert!(l.window() < first);
        l.on_congestion_event(now, now, true, 40 * 1200);
        assert_eq!(l.window(), first);
    }
}
