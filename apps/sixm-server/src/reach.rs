//! Who can join, and what is done so they can: `who = "home"`, `"friends"` or
//! `"everyone"`, asked at the first start and changed with `who <one of them>`
//! in the running server's console.
//!
//! - home: this PC and this home. Games there find it by themselves
//!   ([`larp_net::nearby`]); nothing is opened.
//! - friends (or `private`, the same): whoever is given the invite code
//!   (`invite` shows it); never on the public list. The router
//!   is asked to let them in ([`larp_net::portmap`]), and whether it does or
//!   not, games are led here by an introducer ([`larp_net::meet`]).
//! - everyone: the same, and it is on the public server list.
//!
//! With a `public` address (a tunnel, a VPS) the router is left alone and no
//! introducer is needed. No address is ever shown, but by `invite address`:
//! hosts stream their screens.

use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

use larp_net::meet::{self, Host, Signed, Standing};
use larp_net::portmap::{self, Mapping, Problem};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    /// People on this PC and in this home.
    Home,
    /// People given the invite code: private, not on the public list.
    #[serde(alias = "private")]
    #[value(alias = "private")]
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

    /// Its name, as the host is told it.
    fn shown(self) -> &'static str {
        match self {
            Who::Friends => "friends (private: not on the public server list)",
            w => w.name(),
        }
    }

    /// `1`, `2`, `3` or its name (`private` is friends).
    pub fn parse(s: &str) -> Option<Who> {
        match s.trim().to_lowercase().as_str() {
            "1" | "home" => Some(Who::Home),
            "2" | "friends" | "private" => Some(Who::Friends),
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
    /// The invite code ([`meet::code`]).
    code: String,
    /// Signed in at the introducer, for this port of the router's.
    signed: Option<(Signed, Option<u16>)>,
    standing: Standing,
    /// Since when it has been another than `standing`.
    other: Option<Instant>,
}

impl Reach {
    pub fn new(who: Option<Who>, public: Option<String>, open_port: bool, port: u16, fingerprint: &str) -> Reach {
        let code = meet::code(fingerprint);
        Reach { who, public, open_port, port, opened: None, listed_at: None, due: Instant::now(), busy: false, said: String::new(), code, signed: None, standing: Standing::Trying, other: None }
    }

    /// Open to people outside, with no address of its own for them.
    fn wants_outside(&self) -> bool {
        self.public.is_none() && matches!(self.who, Some(Who::Friends | Who::Everyone))
    }

    /// Looked at often: signs in at the introducer when wanted, and gives what
    /// to tell the host when how people get in has changed.
    pub fn look(&mut self, host: &Host) -> Option<String> {
        if !self.wants_outside() {
            self.signed = None;
            self.standing = Standing::Trying;
            return None;
        }
        if self.waiting() {
            return None;
        }
        let mapped = self.outside_port();
        if self.signed.as_ref().is_none_or(|(_, m)| *m != mapped) {
            self.signed = Some((host.sign_in(meet::Ways::usual(), mapped), mapped));
        }
        let now = self.signed.as_ref().map_or(Standing::Trying, |(s, _)| s.standing());
        if now == self.standing || now == Standing::Trying {
            self.other = None;
            return None;
        }
        // The introducer restarting is no news: a minute's loss is.
        let since = *self.other.get_or_insert_with(Instant::now);
        if now == Standing::Down && self.standing != Standing::Trying && since.elapsed() < Duration::from_secs(60) {
            return None;
        }
        self.other = None;
        self.standing = now;
        self.news()
    }

    fn wants_port(&self) -> bool {
        self.open_port && self.wants_outside()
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
        // Not before both ways in have been tried.
        let early = !self.mapped() && self.standing == Standing::Trying;
        (!early && now != self.said).then(|| {
            self.said = now.clone();
            now
        })
    }

    /// The router let players in.
    fn mapped(&self) -> bool {
        matches!(&self.opened, Some(Ok(m)) if m.is_outside() != Some(false))
    }

    /// Who can join now, in words.
    pub fn about(&self) -> String {
        let port = self.port;
        let Some(who) = self.who else {
            return "who can join: not set (`who home`, `who friends` or `who everyone`)".into();
        };
        let found = match who {
            Who::Home => {
                return "who can join: people on this PC and in your home. The server shows up by itself under F8 in their game. \
                        For others, type `who friends` or `who everyone`."
                    .into();
            }
            Who::Friends => "Type `invite` for the code to send your friends.",
            Who::Everyone => "It is on the server list: players find it under F8.",
        };
        if self.public.is_some() {
            return format!("who can join: {}, at your `public` address. {found}", who.shown());
        }
        match self.standing {
            _ if self.mapped() => {}
            Standing::Trying => return format!("who can join: {}; opening the way for them...", who.shown()),
            Standing::Open => {
                return format!(
                    "who can join: {}. Players are led to you directly; no tunnel is needed. {found} \
                     (A few people on strict networks may still not get in: UPnP on your router, or UDP port {port} forwarded to this PC, lets them in too.)",
                    who.shown()
                );
            }
            Standing::Strict | Standing::Down => {}
        }
        let trouble = match &self.opened {
            None => format!("forward UDP port {port} to this PC on your router (open_port is off)."),
            Some(Ok(m)) if m.is_outside() != Some(false) => {
                return format!("who can join: {}. Your router lets them in (UDP port {}). {found}", who.shown(), m.port);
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
        let led = match self.standing {
            Standing::Strict => "your network is a strict one, so only some players can be led to you",
            _ => "players can't be led to you right now (the introducer or your internet doesn't answer; it is tried again)",
        };
        format!("PEOPLE OUTSIDE YOUR HOME MAY NOT BE ABLE TO JOIN: {led}, and {trouble} You and people in your home can join either way, under F8.")
    }

    /// `who` typed in: what is so now, or the change.
    pub fn set(&mut self, who: Who) -> String {
        self.who = Some(who);
        self.due = Instant::now();
        if !self.wants_port() {
            self.take_back();
        }
        if !self.wants_outside() {
            self.signed = None;
            self.standing = Standing::Trying;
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

    /// What to send a friend. `address`: the internet address too.
    pub fn invite(&self, address: bool) -> String {
        let inside = "people in your home just find it under F8";
        if !matches!(self.who, Some(Who::Friends | Who::Everyone)) {
            return format!("{inside}. For friends elsewhere, type `who friends` first");
        }
        if let Some(p) = &self.public {
            return format!("send friends this; they type it into the F9 console in the game:\n    connect {p}\n{inside}");
        }
        let mut said = format!("send friends this; they type it into the F9 console in the game:\n    connect {}\nIt stays the same, and it holds no internet address. {inside}", self.code);
        if address {
            match self.known().first() {
                Some(a) => said += &format!("\nby address (don't show it on a stream): connect {a}"),
                None => said += "\nyour address outside is not known",
            }
        }
        said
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
         2  friends   - private: people you send an invite code to, not on the public list\n  \
         3  everyone  - anyone: it goes on the public server list\n\n\
         No tunnel is needed for any of them.\n"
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

    const FP: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn the_questions_take_answers_and_defaults() {
        let run = |typed: &str| ask(&mut typed.as_bytes(), &mut Vec::new(), "mine");
        assert_eq!(run("3\nBeach\n"), Some((Who::Everyone, "Beach".into())));
        assert_eq!(run("\n\n"), Some((Who::Home, "mine".into())));
        assert_eq!(run("what\n9\nfriends\n\n"), Some((Who::Friends, "mine".into())));
        assert_eq!(run("private\n\n"), Some((Who::Friends, "mine".into())));
        assert_eq!(run("2\n"), None, "closed before the end");
    }

    #[test]
    fn the_router_is_asked_only_when_it_has_to_be() {
        let mut r = Reach::new(Some(Who::Home), None, true, 30120, FP);
        assert!(r.ask_now().is_none() && !r.waiting() && !r.on_list());
        r.set(Who::Everyone);
        assert!(r.on_list() && r.waiting());
        assert_eq!(r.ask_now(), Some(30120));
        assert!(r.ask_now().is_none(), "one at a time");
        assert!(r.answered(Err(Problem::NoRouter)).is_none(), "the other way in is not known yet");
        assert!(r.about().contains("opening the way"));
        r.standing = Standing::Open;
        let said = r.news().unwrap();
        assert!(said.contains("no tunnel") && !said.contains("MAY NOT"), "{said}");
        r.standing = Standing::Strict;
        let said = r.news().unwrap();
        assert!(said.contains("MAY NOT") && said.contains("UDP port 30120"), "{said}");
        assert!(!r.waiting() && r.ask_now().is_none(), "a minute later, not at once");
        r.due = Instant::now();
        assert!(r.ask_now().is_some());
        assert!(r.answered(Err(Problem::NoRouter)).is_none(), "said once");
        for mut off in [Reach::new(Some(Who::Friends), Some("t.example:1".into()), true, 1, FP), Reach::new(Some(Who::Friends), None, false, 1, FP), Reach::new(None, None, true, 1, FP)] {
            assert!(off.ask_now().is_none());
        }
    }

    #[test]
    fn a_private_server_stays_off_the_list_and_says_so() {
        let mut r = Reach::new(Some(Who::Everyone), None, false, 30120, FP);
        r.standing = Standing::Open;
        assert!(r.on_list());
        let said = r.set(Who::parse("private").unwrap());
        assert!(!r.on_list() && r.wants_outside(), "still open to whoever has the code");
        assert!(said.contains("not on the public server list"), "{said}");
        r.standing = Standing::Trying;
        assert!(r.about().contains("not on the public server list"), "also before the way is open");
        assert!(r.invite(false).contains(&meet::code(FP)));
    }

    #[test]
    fn an_invite_names_the_way_in() {
        let tunnel = Reach::new(Some(Who::Friends), Some("t.example:5".into()), true, 30120, FP);
        assert!(tunnel.invite(false).contains("connect t.example:5"));
        let home = Reach::new(Some(Who::Home), None, true, 30120, FP);
        assert!(home.invite(false).contains("who friends"));
        let mut listed = Reach::new(Some(Who::Everyone), None, false, 30120, FP);
        listed.listed("203.0.113.5:30120");
        assert!(listed.invite(false).contains(&format!("connect {}", meet::code(FP))) && !listed.invite(false).contains("203."));
        assert!(listed.invite(true).contains("connect 203.0.113.5:30120"));
        assert!(!listed.about().contains("203."), "only `invite address` shows it");
    }
}
