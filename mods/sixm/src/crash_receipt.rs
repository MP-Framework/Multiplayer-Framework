//! Next-join crash receipt. Only validated metadata crosses the network, never raw log lines.
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Report {
    pub name: String,
    pub id: String,
    pub code: String,
    pub fatal: Option<super::fatal::Fatal>,
}

impl Report {
    pub fn from_summary(name: String, text: &str) -> Option<Self> {
        let stamp = name.strip_prefix("crash-")?.strip_suffix(".txt")?;
        let (date, clock) = stamp.split_once('-')?;
        if date.len() != 8
            || clock.len() != 6
            || !date
                .bytes()
                .chain(clock.bytes())
                .all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let id = format!("{date}{clock}");
        // No guessing from first-chance exceptions, WARN/ERROR lines or raw addresses.
        let code = text
            .lines()
            .find_map(|line| {
                let (_, rest) = line.split_once("larp: unhandled exception 0x")?;
                let (hex, _) = rest.split_once(" at ")?;
                (hex.len() == 8 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                    .then(|| hex.to_ascii_lowercase())
            })
            .unwrap_or_else(|| "unknown".into());
        Some(Self { name, id, code, fatal: None })
    }
}

#[derive(Default)]
pub struct Delivery {
    pending: Option<Report>,
    attempts: u8,
    last: Option<Instant>,
}

impl Delivery {
    pub fn start(&mut self, report: Option<Report>) {
        *self = Self {
            pending: report,
            attempts: 0,
            last: None,
        };
    }
    pub fn due(&mut self, now: Instant) -> Option<&Report> {
        if self.attempts >= 3
            || self
                .last
                .is_some_and(|t| now.duration_since(t) < Duration::from_secs(15))
        {
            return None;
        }
        let p = self.pending.as_ref()?;
        self.attempts += 1;
        self.last = Some(now);
        Some(p)
    }
    pub fn accept(&mut self, id: &str, code: &str, fatal: bool) -> Option<Report> {
        (self.attempts > 0
            && self
                .pending
                .as_ref()
                .is_some_and(|p| p.id == id && p.code == code && p.fatal.is_some() == fatal))
        .then(|| self.pending.take())
        .flatten()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn report() -> Report {
        Report::from_summary("crash-20261208-120000.txt".into(),"larp: first-chance exception 0x80000003 at ignored\nlarp: unhandled exception 0xC0000005 at C:\\Users\\fixture\\private.exe+0x24 (read private)").unwrap()
    }
    #[test]
    fn metadata_only() {
        let p = report();
        assert_eq!(p.id, "20261208120000");
        assert_eq!(p.code, "c0000005");
        assert!(Report::from_summary("crash-arbitrary.txt".into(), "ignored").is_none());
        assert_eq!(
            Report::from_summary(p.name, "larp: first-chance exception 0xc0000005 at thing")
                .unwrap()
                .code,
            "unknown"
        );
    }
    #[test]
    fn receipt_only_after_submit() {
        let mut d = Delivery::default();
        d.start(Some(report()));
        assert!(d.accept("20261208120000", "c0000005", false).is_none());
        let now = Instant::now();
        let _ = d.due(now).unwrap();
        assert!(d.accept("wrong", "c0000005", false).is_none());
        assert!(d.accept("20261208120000", "bad", false).is_none());
        assert!(d.accept("20261208120000", "c0000005", false).is_some());
        assert!(d.accept("20261208120000", "c0000005", false).is_none());
    }
    #[test]
    fn lossy_or_absent_server_is_bounded() {
        let now = Instant::now();
        let mut d = Delivery::default();
        d.start(Some(report()));
        for n in 0..91 {
            assert_eq!(
                d.due(now + Duration::from_secs(n)).is_some(),
                [0, 15, 30].contains(&n)
            );
        }
        d.start(None);
        assert!(d.accept("20261208120000", "c0000005", false).is_none());
    }
}
