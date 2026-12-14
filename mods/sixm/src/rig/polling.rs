use super::*;

/// Backends supply current state, not "changes". A successful read with an
/// unchanged HID report timestamp is still a successful read.
pub(super) trait Backend {
    type Token: PartialEq;
    fn read(&mut self) -> Option<Vec<Result<(Self::Token, Device), String>>>;
}

pub(super) struct Poller<K> {
    live: Vec<(K, Id, u64)>,
    epoch: u64,
}
impl<K: PartialEq> Poller<K> {
    pub(super) fn new() -> Self {
        Self {
            live: vec![],
            epoch: 0,
        }
    }
    pub(super) fn poll(
        &mut self,
        source: &mut impl Backend<Token = K>,
        at: Instant,
        generation: u64,
    ) -> Option<Frame> {
        let last = std::mem::take(&mut self.live);
        let mut frame = Frame {
            at,
            generation,
            devices: vec![],
            skipped: vec![],
        };
        let reads = source.read()?;
        let mut counts = std::collections::HashMap::new();
        for (_, d) in reads.iter().flatten() {
            *counts.entry(d.id.local.clone()).or_insert(0usize) += 1;
        }
        for item in reads {
            let (token, mut d) = match item {
                Ok(v) => v,
                Err(e) => {
                    frame.skipped.push(e);
                    continue;
                }
            };
            if counts.get(&d.id.local) != Some(&1) {
                frame
                    .skipped
                    .push(format!("{}: ambiguous identity", d.name));
                continue;
            }
            if !d.valid() {
                frame
                    .skipped
                    .push(format!("{}: unsupported layout or identity", d.name));
                continue;
            }
            if frame.devices.len() >= LIMIT {
                frame.skipped.push(format!("{}: reader limit", d.name));
                continue;
            }
            // A disconnect seen even between UI frames must force rearming of
            // that control alone. Enumeration order does not matter.
            d.epoch = match last.iter().find(|(t, id, _)| t == &token && *id == d.id) {
                Some((_, _, e)) => *e,
                None => {
                    self.epoch += 1;
                    self.epoch
                }
            };
            self.live.push((token, d.id.clone(), d.epoch));
            frame.devices.push(d);
        }
        // If a twin disappears, the survivor must not inherit an armed pedal.
        self.live.retain(|(_, id, _)| frame.device(id).is_some());
        Some(frame)
    }
}

/// One virtual button per direction, clockwise from up. Neutral presses none.
pub(super) fn hat(buttons: &mut Vec<bool>, position: i32) {
    buttons.extend((1..=8).map(|dir| position == dir));
}

#[derive(Clone, Copy)]
pub(super) enum Pace {
    Setup,
    Driving,
}
impl Pace {
    pub(super) fn period(self) -> Duration {
        Duration::from_millis(match self {
            Self::Setup => 20,
            Self::Driving => 4,
        })
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Timing {
    pub(super) polls: u64,
    pub(super) missed: u64,
    pub(super) max_cost: Duration,
    pub(super) elapsed: Duration,
}
impl Timing {
    pub(super) fn record(&mut self, cost: Duration, interval: Duration, pace: Pace) {
        self.polls += 1;
        self.max_cost = self.max_cost.max(cost);
        self.elapsed += interval;
        // Count whole periods missed between adjacent poll starts, not jitter.
        self.missed += (interval.as_nanos() / pace.period().as_nanos()).saturating_sub(1) as u64;
    }
}

/// UI-side lease. A hitch invalidates the slot until the worker publishes
/// a sample for the new generation. No join, detach or restart in the tick.
#[derive(Default)]
pub(super) struct Lease {
    last: Option<Instant>,
    pub(super) generation: u64,
}
impl Lease {
    pub(super) fn beat(&mut self, now: Instant) -> u64 {
        if self
            .last
            .replace(now)
            .is_some_and(|t| now.duration_since(t) >= AGE)
        {
            self.generation += 1;
        }
        self.generation
    }
}
