//! What one player may send to the server's scripts: an allowance
//! ([`Limit`]) for each resource rather than one for everything.
//!
//! One allowance used to cover every event and command a player sent. The
//! flight recorder (`sixm:flight`) sends a report of 450 lines at once, and
//! past the 60 the allowance held, everything else that player sent was
//! dropped too ("you are sending too much: wait a moment"): the save
//! resource's events, the game's own `sixm:` events, chat.
//!
//! Now an event goes against the allowance of its resource: the part of its
//! name before the first `:` (`save:ped` is `save`'s). What a person types
//! (commands and `chat:` events) has one allowance of its own, the same
//! size as before, so spam is held back as it was. The game's reports
//! (`sixm:flight`, `sixm:stats`) have a bigger one ([`REPORT_LIMIT`]) that
//! holds a whole flight report. Names without a resource share one, and so
//! do resources past the first [`MOST_RESOURCES`], so made-up names can't
//! add up to more than that.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::{Allowance, Limit};

/// The game's reports a player may send at once, and how fast more come
/// back: a whole flight report (450 lines, `mods/sixm` recorder.rs), then
/// 10 lines a second.
pub const REPORT_LIMIT: Limit = Limit { burst: 480.0, every: Duration::from_millis(100) };
/// Resources with an allowance of their own, for one player; the rest
/// share one.
pub const MOST_RESOURCES: usize = 32;
/// The events that are reports (numbers for the server's log), not play.
const REPORTS: [&str; 2] = ["sixm:flight", "sixm:stats"];
/// What a person types: commands, and the chat resource's events.
const TYPED: &str = "chat";

/// The allowances of one player.
pub(super) struct Allowances {
    limit: Option<Limit>,
    typed: Allowance,
    reports: Allowance,
    each: HashMap<String, Allowance>,
    rest: Allowance,
    /// When the player was last told they are over one.
    told: Option<Instant>,
}

impl Allowances {
    /// Each resource's allowance is `limit` (`None`: no limits at all).
    pub(super) fn new(limit: Option<Limit>) -> Self {
        Allowances {
            limit,
            typed: Allowance::new(limit),
            reports: Allowance::new(limit.map(|_| REPORT_LIMIT)),
            each: HashMap::new(),
            rest: Allowance::new(limit),
            told: None,
        }
    }

    /// Takes one for event `name`: `Err` names the allowance that is used up.
    pub(super) fn event(&mut self, name: &str) -> Result<(), String> {
        if REPORTS.contains(&name) {
            return if self.reports.take() { Ok(()) } else { Err("reports".into()) };
        }
        let Some((resource, _)) = name.split_once(':').filter(|(r, _)| !r.is_empty()) else {
            return if self.rest.take() { Ok(()) } else { Err("events without a resource".into()) };
        };
        if resource == TYPED {
            return self.command().then_some(()).ok_or_else(|| "chat and commands".into());
        }
        if !self.each.contains_key(resource) && self.each.len() < MOST_RESOURCES {
            self.each.insert(resource.to_owned(), Allowance::new(self.limit));
        }
        // For the server's log: a player's own text, so short and plain.
        let shown: String = resource.chars().take(32).map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '?' }).collect();
        match self.each.get_mut(resource) {
            Some(a) => if a.take() { Ok(()) } else { Err(shown) },
            None => if self.rest.take() { Ok(()) } else { Err(format!("{shown} (past {MOST_RESOURCES} resources)")) },
        }
    }

    /// Takes one for a command line.
    pub(super) fn command(&mut self) -> bool {
        self.typed.take()
    }

    /// Whether to tell the player again that they are over (once in 5 s,
    /// whichever allowance it is).
    pub(super) fn tell(&mut self) -> bool {
        let tell = self.told.is_none_or(|t| t.elapsed() > Duration::from_secs(5));
        if tell {
            self.told = Some(Instant::now());
        }
        tell
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passed(a: &mut Allowances, name: &str, times: usize) -> usize {
        (0..times).filter(|_| a.event(name).is_ok()).count()
    }

    /// A whole flight report goes through, and leaves the rest alone.
    #[test]
    fn a_report_takes_nothing_from_play() {
        let mut a = Allowances::new(Some(Limit::default()));
        assert_eq!(passed(&mut a, "sixm:flight", 450), 450);
        assert!(a.event("save:ped").is_ok());
        assert!(a.event("sixm:mode").is_ok());
        assert!(a.event("chat:message").is_ok());
        assert!(a.command());
    }

    /// Chat and commands share one allowance; spam of them is held back
    /// and costs no other resource anything.
    #[test]
    fn typed_spam_is_held_back_alone() {
        let mut a = Allowances::new(Some(Limit::default()));
        let chat = passed(&mut a, "chat:message", 100);
        assert!((60..=62).contains(&chat), "{chat}");
        assert!(!a.command());
        assert_eq!(a.event("chat:message"), Err("chat and commands".into()));
        assert!(a.event("save:ped").is_ok());
        assert!(a.event("sixm:stats").is_ok());
    }

    /// Made-up resource names don't add up to more than [`MOST_RESOURCES`]
    /// allowances and one shared.
    #[test]
    fn made_up_resources_share_one() {
        let mut a = Allowances::new(Some(Limit { burst: 2.0, every: Duration::from_secs(60) }));
        let through: usize = (0..200).map(|i| passed(&mut a, &format!("r{i}:x"), 3)).sum();
        assert_eq!(through, (MOST_RESOURCES + 1) * 2);
        assert_eq!(passed(&mut a, "noresource", 5), 0, "the shared one is used up");
        assert!(a.event("r0:x").is_err());
    }

    #[test]
    fn no_limit_is_no_limit() {
        let mut a = Allowances::new(None);
        assert_eq!(passed(&mut a, "sixm:flight", 5000), 5000);
        assert_eq!(passed(&mut a, "chat:message", 5000), 5000);
    }
}
