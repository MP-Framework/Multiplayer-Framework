//! Who can join, and what is done so they can: `who = "home"`, `"friends"` or
//! `"everyone"`, asked at the first start and changed with `who <one of them>`
//! in the running server's console.
//!
//! - home: this PC and this home. Games there find it by themselves
//!   ([`larp_net::nearby`]); nothing is opened.
//! - friends: whoever is given the address (`invite` shows it). The router is
//!   asked to let them in ([`larp_net::portmap`]).
//! - everyone: the same, and it is on the public server list.
//!
//! With a `public` address (a tunnel, a VPS) the router is left alone.
//! Addresses are only ever shown by `invite`: hosts stream their screens.

use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

use larp_net::portmap::{self, Mapping, Problem};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    /// People on this PC and in this home.
    Home,
    /// People given the address.
    Friends,
    /// Anyone: on the public server list.
    Everyone,
}

impl Who {
    pub fn name(self) -> &'static str {
        match self {
            Who::Home => "home",
            Who::Friends => "friends",
            Who::Everyone => "everyone",
        }
    }

    /// `1`, `2`, `3` or its name.
    pub fn parse(s: &str) -> Option<Who> {
        match s.trim().to_lowercase().as_str() {
            "1" | "home" => Some(Who::Home),
            "2" | "friends" => Some(Who::Friends),
            "3" | "everyone" => Some(Who::Everyone),
            _ => None,
        }
    }
}

/// What opening the port came to.
pub type Opened = Result<Mapping, Problem>;

pub struct Reach {
    /// None: an older setup that never said. Nothing is opened or claimed.
    pub who: Option<Who>,
    public: Option<String>,
    open_port: bool,
    port: u16,
    opened: Option<Opened>,
    /// Where the list says players join.
    listed_at: Option<String>,
    due: Instant,
    busy: bool,
    said: String,
}

impl Reach {
    pub fn new(who: Option<Who>, public: Option<String>, open_port: bool, port: u16) -> Reach {
        Reach { who, public, open_port, port, opened: None, listed_at: None, due: Instant::now(), busy: false, said: String::new() }
    }

    fn wants_port(&self) -> bool {
        self.open_port && self.public.is_none() && matches!(self.who, Some(Who::Friends | Who::Everyone))
    }

    pub fn on_list(&self) -> bool {
        self.who == Some(Who::Everyone)
    }

    /// The router has not answered yet: what to list is not known.
    pub fn waiting(&self) -> bool {
        self.wants_port() && self.opened.is_none()
    }

    /// The port to ask the router for, when it is time to (again).
    pub fn ask_now(&mut self) -> Option<u16> {
        let now = self.wants_port() && !self.busy && Instant::now() >= self.due;
        self.busy |= now;
        now.then_some(self.port)
    }

    /// The router's answer: what to tell the host, if that is news.
    pub fn answered(&mut self, r: Opened) -> Option<String> {
        self.busy = false;
        // An hour is asked for at a time; a router that would not is asked
        // again soon (it may have been restarted, or its settings changed).
        self.due = Instant::now() + if r.is_ok() { Duration::from_secs(20 * 60) } else { Duration::from_secs(60) };
        if !self.wants_port() {
            // Changed our mind meanwhile.
            if let Ok(m) = r {
                std::thread::spawn(move || m.close());
            }
            return None;
        }
        self.opened = Some(r);
        self.news()
    }

    fn news(&mut self) -> Option<String> {
        let now = self.about();
        (now != self.said).then(|| {
            self.said = now.clone();
            now
        })
    }

    /// Who can join now, in words.
    pub fn about(&self) -> String {
        let port = self.port;
        let Some(who) = self.who else {
            return "who can join: not set (`who home`, `who friends` or `who everyone`)".into();
        };
        let found = match who {
            Who::Home => {
                return "who can join: people on this PC and in your home. The server shows up by itself under F7 in their game. \
                        For others, type `who friends` or `who everyone`."
                    .into();
            }
            Who::Friends => "Type `invite` for the line to send your friends.",
            Who::Everyone => "It is on the server list: players find it under F7.",
        };
        if self.public.is_some() {
            return format!("who can join: {}, at your `public` address. {found}", who.name());
        }
        if !self.open_port {
            return format!("who can join: {}, once UDP port {port} is forwarded to this PC on your router (open_port is off). {found}", who.name());
        }
        let trouble = match &self.opened {
            None => return format!("who can join: {}; asking your router to let them in...", who.name()),
            Some(Ok(m)) if m.is_outside() != Some(false) => {
                return format!("who can join: {}. Your router lets them in (UDP port {}). {found}", who.name(), m.port);
            }
            Some(Ok(_)) => {
                "your router did its part, but your internet provider has you behind a router of its own (a shared address), which lets no one in. \
                 Ask them for a public IPv4 address, or use a tunnel (HOSTING.md, part 3)."
                    .to_owned()
            }
            Some(Err(Problem::NoRouter)) => format!(
                "your router doesn't open ports by itself. Turn on UPnP in its settings, or forward UDP port {port} to this PC there. \
                 Already forwarded it? Then all is well."
            ),
            Some(Err(Problem::Refused(why))) => format!("your router would not open the port ({}). Forward UDP port {port} to this PC in its settings.", why.trim()),
        };
        format!("PEOPLE OUTSIDE YOUR HOME MAY NOT BE ABLE TO JOIN: {trouble} You and people in your home can join either way, under F7.")
    }

    /// `who` typed in: what is so now, or the change.
    pub fn set(&mut self, who: Who) -> String {
        self.who = Some(who);
        self.due = Instant::now();
        if !self.wants_port() {
            self.take_back();
        }
        self.said = self.about();
        self.said.clone()
    }

    /// Takes back what the router opened, off this thread.
    fn take_back(&mut self) -> Option<std::thread::JoinHandle<()>> {
        let Some(Ok(m)) = self.opened.take() else { return None };
        Some(std::thread::spawn(move || m.close()))
    }

    /// The server stops: the router's port is closed again (waited for).
    pub fn close(&mut self) {
        if let Some(t) = self.take_back() {
            let _ = t.join();
        }
    }

    /// The port players outside use, for the list.
    pub fn outside_port(&self) -> Option<u16> {
        match &self.opened {
            Some(Ok(m)) => Some(m.port),
            _ => None,
        }
    }

    /// The list took us in, at `join`.
    pub fn listed(&mut self, join: &str) {
        self.listed_at = Some(join.to_owned());
    }

    /// The addresses it is known by outside.
    pub fn known(&self) -> Vec<String> {
        let mapped = match &self.opened {
            Some(Ok(m)) if m.is_outside() == Some(true) => m.outside.map(|a| format!("{a}:{}", m.port)),
            _ => None,
        };
        mapped.into_iter().chain(self.listed_at.clone()).chain(self.public.clone()).collect()
    }

    /// What to send a friend.
    pub fn invite(&self) -> String {
        let home = larp_net::nearby::own_addresses().first().map(|a| format!("{a}:{}", self.port));
        let inside = match &home {
            Some(a) => format!("in your home: F7 lists it, or `connect {a}`"),
            None => format!("on this PC: F7 lists it, or `connect 127.0.0.1:{}`", self.port),
        };
        if !matches!(self.who, Some(Who::Friends | Who::Everyone)) {
            return format!("{inside}\nfor friends elsewhere, type `who friends` first");
        }
        match self.public.clone().or_else(|| self.known().first().cloned()) {
            Some(a) => format!("send friends this; they type it into the F8 console in the game:\n    connect {a}\n{inside}"),
            None => format!("your address outside is not known: {}\n{inside}", self.about()),
        }
    }
}

/// Asks the router, off the server's threads.
pub async fn open(port: u16) -> Opened {
    tokio::task::spawn_blocking(move || portmap::open(port)).await.unwrap_or_else(|e| Err(Problem::Refused(e.to_string())))
}

/// The first start's questions: who, and the name. `None`: no answer came.
pub fn ask(input: &mut dyn BufRead, out: &mut dyn Write, name: &str) -> Option<(Who, String)> {
    let mut line = |out: &mut dyn Write, prompt: &str| -> Option<String> {
        let _ = write!(out, "{prompt}");
        let _ = out.flush();
        let mut l = String::new();
        (input.read_line(&mut l).ok()? > 0).then(|| l.trim().to_owned())
    };
    let _ = writeln!(
        out,
        "\nWho should be able to join your server?\n\n  \
         1  home      - you, and people in your home\n  \
         2  friends   - people you send the address to\n  \
         3  everyone  - anyone: it goes on the public server list\n\n\
         For 2 and 3 your router is asked to let players in: if it does, no tunnel is needed.\n"
    );
    let who = loop {
        let l = line(out, "1, 2 or 3 [1]: ")?;
        if l.is_empty() {
            break Who::Home;
        }
        if let Some(w) = Who::parse(&l) {
            break w;
        }
    };
    let given = line(out, &format!("Its name [{name}]: "))?;
    let given: String = given.chars().filter(|c| !c.is_control()).take(48).collect();
    let _ = writeln!(out, "\nSaved in server.toml. Type `who` in the server to change it.\n");
    Some((who, if given.is_empty() { name.to_owned() } else { given }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_questions_take_answers_and_defaults() {
        let run = |typed: &str| ask(&mut typed.as_bytes(), &mut Vec::new(), "mine");
        assert_eq!(run("3\nBeach\n"), Some((Who::Everyone, "Beach".into())));
        assert_eq!(run("\n\n"), Some((Who::Home, "mine".into())));
        assert_eq!(run("what\n9\nfriends\n\n"), Some((Who::Friends, "mine".into())));
        assert_eq!(run("2\n"), None, "closed before the end");
    }

    #[test]
    fn the_router_is_asked_only_when_it_has_to_be() {
        let mut r = Reach::new(Some(Who::Home), None, true, 30120);
        assert!(r.ask_now().is_none() && !r.waiting() && !r.on_list());
        r.set(Who::Everyone);
        assert!(r.on_list() && r.waiting());
        assert_eq!(r.ask_now(), Some(30120));
        assert!(r.ask_now().is_none(), "one at a time");
        let said = r.answered(Err(Problem::NoRouter)).unwrap();
        assert!(said.contains("MAY NOT") && said.contains("UDP port 30120"), "{said}");
        assert!(!r.waiting() && r.ask_now().is_none(), "a minute later, not at once");
        r.due = Instant::now();
        assert!(r.ask_now().is_some());
        assert!(r.answered(Err(Problem::NoRouter)).is_none(), "said once");
        for mut off in [Reach::new(Some(Who::Friends), Some("t.example:1".into()), true, 1), Reach::new(Some(Who::Friends), None, false, 1), Reach::new(None, None, true, 1)] {
            assert!(off.ask_now().is_none());
        }
    }

    #[test]
    fn an_invite_names_the_way_in() {
        let tunnel = Reach::new(Some(Who::Friends), Some("t.example:5".into()), true, 30120);
        assert!(tunnel.invite().contains("connect t.example:5"));
        let home = Reach::new(Some(Who::Home), None, true, 30120);
        assert!(home.invite().contains("who friends"));
        let mut listed = Reach::new(Some(Who::Everyone), None, false, 30120);
        listed.listed("203.0.113.5:30120");
        assert!(listed.invite().contains("connect 203.0.113.5:30120"));
        assert!(!listed.about().contains("203."), "only `invite` shows it");
    }
}
