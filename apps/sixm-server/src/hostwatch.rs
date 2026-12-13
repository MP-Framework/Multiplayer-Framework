//! No raw lines or player data enter this history.
use std::{collections::VecDeque, time::{Duration, Instant}};

#[derive(Clone, Copy, Debug)]
pub enum Phase { Nearby, Weather, Listing, Console }

const PHASES: [Phase; 4] = [Phase::Nearby, Phase::Weather, Phase::Listing, Phase::Console];
const PAGE: usize = 8;
const KEEP: usize = PAGE * 8;
const SLOW: Duration = Duration::from_millis(100);

#[derive(Default)]
pub struct Watch {
    enabled: bool,
    last: [Option<Duration>; PHASES.len()],
    seq: u64,
    events: VecDeque<(u64, Phase, Duration)>,
}

impl Watch {
    pub fn begin(&self) -> Option<Instant> {
        self.enabled.then(Instant::now)
    }

    pub fn finish(&mut self, phase: Phase, started: Option<Instant>) {
        if let Some(start) = started {
            let elapsed = start.elapsed();
            if self.sample(phase, elapsed) {
                println!("hostwatch: {phase:?} slow ({} ms)", elapsed.as_millis());
            }
        }
    }

    fn sample(&mut self, phase: Phase, elapsed: Duration) -> bool {
        let old = self.last[phase as usize].replace(elapsed);
        self.seq = self.seq.saturating_add(1);
        if self.events.len() == KEEP {
            self.events.pop_back();
        }
        self.events.push_front((self.seq, phase, elapsed));
        elapsed >= SLOW && old.is_none_or(|d| d < SLOW)
    }

    pub fn command(&mut self, line: &str, occupied: usize, limit: usize) -> String {
        let words: Vec<_> = line.split_whitespace().take(4).collect();
        let usage = "hostwatch [on|off|log <page from 1>]";
        match words.as_slice() {
            ["hostwatch", "off"] => {
                *self = Self::default();
                "hostwatch off; history cleared".into()
            }
            ["hostwatch", "on"] => {
                self.enabled = true;
                "hostwatch on".into()
            }
            ["hostwatch"] => {
                let state = if self.enabled { "on" } else { "off" };
                let mut out = format!("hostwatch {state}: {occupied}/{limit} occupied including pending joins; {} free", limit.saturating_sub(occupied));
                for phase in PHASES {
                    if let Some(d) = self.last[phase as usize] {
                        out.push_str(&format!("\n{phase:?} last: {} ms", d.as_millis()));
                    }
                }
                out
            }
            ["hostwatch", "log", n] => {
                let Ok(page @ 1..) = n.parse::<usize>() else { return usage.into() };
                let skip = (page - 1).saturating_mul(PAGE);
                let rows: Vec<_> = self.events.iter().skip(skip.min(KEEP)).take(PAGE)
                    .map(|(i, p, d)| format!("{i} {p:?} {} ms", d.as_millis())).collect();
                if rows.is_empty() { "No samples here.".into() } else { rows.join("\n") }
            }
            _ => usage.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_periods_are_independent() {
        let mut w = Watch::default();
        assert!(w.begin().is_none());
        w.command("hostwatch on", 0, 1);
        assert!(w.begin().is_some());
        assert!(w.sample(Phase::Nearby, SLOW));
        assert!(!w.sample(Phase::Nearby, SLOW));
        assert!(w.sample(Phase::Weather, SLOW));
        assert!(!w.sample(Phase::Nearby, Duration::ZERO));
        assert!(w.sample(Phase::Nearby, SLOW));
        assert!(!w.sample(Phase::Weather, SLOW));
    }

    #[test]
    fn history_is_bounded_newest_first_and_ephemeral() {
        let mut w = Watch::default();
        w.command("hostwatch on", 0, 1);
        for _ in 0..65 { w.sample(Phase::Listing, SLOW); }
        assert_eq!(w.events.len(), KEEP);
        assert!(w.command("hostwatch log 1", 0, 1).starts_with("65 Listing 100 ms"));
        assert!(w.command("hostwatch log 8", 0, 1).ends_with("2 Listing 100 ms"));
        assert_eq!(w.command(&format!("hostwatch log {}", usize::MAX), 0, 1), "No samples here.");
        assert!(!w.command("hostwatch log private", 0, 1).contains("private"));
        assert!(w.command("hostwatch", 1, 1).contains("0 free"));
        assert!(w.command("hostwatch", 2, 3).contains("2/3 occupied including pending joins; 1 free"));
        assert!(w.command("hostwatch", 4, 3).contains("0 free"));
        w.command("hostwatch off", 0, 1);
        assert_eq!(w.command("hostwatch log 1", 0, 1), "No samples here.");
        assert!(w.begin().is_none());
        assert!(!w.command("hostwatch", 0, 1).contains("Listing"));
    }
}
