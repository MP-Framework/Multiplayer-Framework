//! The server browser: a panel on the left listing the servers, with their
//! names in large text. It opens by itself once the world is up and the game
//! is in no server, and **F7** (pad: RB + d-pad up) opens or closes it.
//! **Up/Down** choose, **Enter** (A) joins, **M** (Y) switches mode when asked, **R** (X) reads the list again,
//! **Esc** (B) closes it. While it is open the game gets no keys.
//! `no-browser.txt` in the mod's data folder keeps it from opening by itself.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use larp_mod_api::{Band, Mod, Panel, Surface, Tone, pad, vk};
use larp_net::list::Listed;

use crate::{browse, console, keys, net, story, world};

const COLUMNS: u16 = 52;
/// Servers on a page.
const PAGE: usize = 5;
/// Characters of a name in large text (twice the width).
const NAME: usize = 26;
const REFRESH: Duration = Duration::from_secs(15);
/// How long a join may take before it is given up.
const JOIN_WAIT: Duration = Duration::from_secs(15);

const PINK: Tone = Tone::Rgb(255, 105, 180);
const STORY: Tone = Tone::Rgb(190, 140, 255);

#[derive(Default)]
struct State {
    open: bool,
    /// It has opened by itself, or must not (a server was joined first).
    offered: bool,
    /// The chosen server's key, so a new read keeps the choice.
    chosen: Option<String>,
    at: usize,
    read: Option<Instant>,
    joining: Option<(String, Instant)>,
    /// A line about the last thing done.
    note: Option<(String, Tone)>,
    /// A mode switch asked for once: the server's key.
    confirm: Option<String>,
    shown: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(STATE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(State::default))
}

pub fn is_open() -> bool {
    with(|s| s.open)
}

/// `menu [open|close|enter]` (`enter`: as Enter in the browser).
pub fn command(m: &Mod, arg: Option<&str>) -> String {
    let open = match arg {
        Some("enter") => {
            let servers = sorted(browse::now().0, story::active(m));
            return match servers.get(with(|s| s.at)) {
                Some(server) => {
                    choose(m, server);
                    let note = with(|s| s.note.as_ref().map(|n| n.0.clone()));
                    format!("chose {}: {}", server.listing.name, note.unwrap_or_else(|| "joining".into()))
                }
                None => "no server to choose".into(),
            };
        }
        Some("open") => true,
        Some("close") => false,
        _ => !is_open(),
    };
    set_open(m, open);
    format!("server browser {}", if open { "open" } else { "closed" })
}

fn set_open(m: &Mod, open: bool) {
    with(|s| {
        s.open = open;
        s.offered = true;
        s.confirm = None;
        if open {
            s.read = None;
            s.note = None;
        }
    });
    if !open {
        hide(m);
    }
}

pub fn hide(m: &Mod) {
    if with(|s| std::mem::replace(&mut s.shown, false)) {
        m.hide_panel(Surface::Menu);
    }
}

/// The mode a split server's entry is for (`true`: story), and its name
/// without that.
fn mode(name: &str) -> (Option<bool>, &str) {
    if let Some(n) = name.strip_suffix(" (story mode)") {
        (Some(true), n)
    } else if let Some(n) = name.strip_suffix(" (free roam)") {
        (Some(false), n)
    } else {
        (None, name)
    }
}

/// Servers that can be joined first, those for the mode we are in before
/// the others (so the one highlighted at first is not a switch), then the
/// fullest.
fn sorted(mut servers: Vec<Listed>, story: bool) -> Vec<Listed> {
    servers.sort_by(|a, b| {
        let old = |s: &Listed| s.listing.version != larp_net::proto::VERSION;
        let other = |s: &Listed| mode(&s.listing.name).0.is_some_and(|wants| wants != story);
        old(a).cmp(&old(b)).then(other(a).cmp(&other(b))).then(b.listing.players.len().cmp(&a.listing.players.len())).then(a.listing.name.cmp(&b.listing.name))
    });
    servers
}

fn cut(text: &str, most: usize) -> String {
    let ascii: String = text.chars().map(|c| if c.is_ascii() && !c.is_ascii_control() { c } else { '?' }).collect();
    if ascii.len() <= most { ascii } else { format!("{}..", &ascii[..most - 2]) }
}

pub fn tick(m: &Mod) {
    let connected = net::view().is_some();
    // Offered once: when the world is first seen and no server is joined.
    if !with(|s| s.offered) {
        if connected || m.data_dir().join("no-browser.txt").exists() {
            with(|s| s.offered = true);
        } else if m.seconds() > 5.0 && world::screen_faded_in(m) && larp_mod_api::game::player_ped(m).is_some() {
            set_open(m, true);
        }
    }
    let chord = m.pad_down(pad::RIGHT_SHOULDER) && m.pad_pressed(pad::UP);
    if (m.key_pressed(keys::of(m, keys::Action::Menu)) || chord) && !console::is_open() {
        set_open(m, !is_open());
    }
    if !is_open() {
        return;
    }
    if console::is_open() {
        return hide(m);
    }

    let (servers, reading, error) = browse::now();
    let servers = sorted(servers, story::active(m));
    if with(|s| s.read.is_none_or(|at| at.elapsed() >= REFRESH)) {
        browse::refresh(m);
        with(|s| s.read = Some(Instant::now()));
    }

    // A join under way: closed once in, given up after a while.
    if let Some((name, since)) = with(|s| s.joining.clone()) {
        if net::view().is_some_and(|v| v.id.is_some()) {
            with(|s| s.joining = None);
            m.notify(&format!("sixm: you are in {name}  ({}: servers)", keys::name(m, keys::Action::Menu)), 5000);
            return set_open(m, false);
        }
        if since.elapsed() >= JOIN_WAIT {
            net::disconnect_and_clear(m);
            with(|s| {
                s.joining = None;
                s.note = Some((format!("Could not reach {}", cut(&name, 30)), Tone::RED));
            });
        }
    }

    // The keys.
    with(|s| {
        if let Some(i) = s.chosen.as_ref().and_then(|k| servers.iter().position(|v| &v.key == k)) {
            s.at = i;
        }
        s.at = s.at.min(servers.len().saturating_sub(1));
        let step = if m.key_pressed(vk::DOWN) || m.pad_pressed(pad::DOWN) {
            1
        } else if (m.key_pressed(vk::UP) || m.pad_pressed(pad::UP)) && !chord {
            servers.len().saturating_sub(1)
        } else {
            0
        };
        if step != 0 && !servers.is_empty() {
            s.at = (s.at + step) % servers.len();
            s.confirm = None;
            s.note = None;
        }
        s.chosen = servers.get(s.at).map(|v| v.key.clone());
    });
    if m.key_pressed(vk::ESCAPE) || m.pad_pressed(pad::B) {
        return set_open(m, false);
    }
    if m.key_pressed(vk::key('R')) || m.pad_pressed(pad::X) {
        browse::refresh(m);
        with(|s| s.read = Some(Instant::now()));
    }
    if (m.key_pressed(vk::ENTER) || m.pad_pressed(pad::A))
        && let Some(server) = servers.get(with(|s| s.at))
    {
        choose(m, server);
    }
    // Switching mode has a key of its own: pressing join twice (A is also
    // sprint, and the list opens by itself) changed it unasked.
    if (m.key_pressed(vk::key('M')) || m.pad_pressed(pad::Y))
        && let Some(server) = servers.get(with(|s| s.at))
        && with(|s| s.confirm.as_ref() == Some(&server.key))
    {
        switch(m, server);
    }
    draw(m, &servers, reading, error);
}

fn choose(m: &Mod, server: &Listed) {
    let l = &server.listing;
    let (wants, name) = mode(&l.name);
    if l.version != larp_net::proto::VERSION {
        return with(|s| s.note = Some(("That server runs another version of sixm".into(), Tone::Warn)));
    }
    // A story entry needs a story game, and the other way round: the
    // mode only changes at the next start.
    if let Some(wants) = wants
        && wants != story::active(m)
    {
        let to = if wants { "story mode" } else { "free roam" };
        return with(|s| {
            s.confirm = Some(server.key.clone());
            s.note = Some((format!("Needs {to}. Press M (pad Y) to switch."), Tone::Warn));
        });
    }
    match net::connect_pinned(m, &server.join, Some(&l.fingerprint)) {
        Ok(_) => with(|s| {
            s.joining = Some((name.to_owned(), Instant::now()));
            s.note = None;
        }),
        Err(e) => with(|s| s.note = Some((cut(&e, 50), Tone::RED))),
    }
}

/// Makes the next start the mode `server`'s entry is for.
fn switch(m: &Mod, server: &Listed) {
    let Some(wants) = mode(&server.listing.name).0 else { return };
    let to = if wants { "story mode" } else { "free roam" };
    let note = match story::command(m, Some(if wants { "on" } else { "off" })) {
        Ok(done) => {
            m.log(&format!("menu: mode set: {done}"));
            (format!("Set. Restart the game to play {to}."), Tone::Good)
        }
        Err(e) => (cut(&e, 50), Tone::RED),
    };
    with(|s| {
        s.confirm = None;
        s.note = Some(note);
    });
}

fn draw(m: &Mod, servers: &[Listed], reading: bool, error: Option<String>) {
    let (at, joining, note) = with(|s| (s.at, s.joining.clone(), s.note.clone()));
    let mut p = Panel::new(COLUMNS);
    let online: usize = servers.iter().map(|s| s.listing.players.len()).sum();
    let count = format!("{} servers  {online} playing", servers.len());
    p.row(Band::Title, [(1, "SIXM  SERVER BROWSER".into(), Tone::Heading), (COLUMNS - 1 - count.len() as u16, count, PINK)]);
    p.row(Band::Meter { fill: 1.0, colour: (255, 105, 180), thick: 3 }, []);
    if servers.is_empty() {
        let text = match &error {
            Some(e) => cut(&format!("The list can't be read: {e}"), 50),
            None if reading => "Looking for servers...".into(),
            None => "No servers are online right now.".into(),
        };
        p.text("", Tone::Text).row(Band::Plain, [(1, text, Tone::Text)]).text("", Tone::Text);
    }
    let first = at / PAGE * PAGE;
    for (i, s) in servers.iter().enumerate().skip(first).take(PAGE) {
        let l = &s.listing;
        let (wants, name) = mode(&l.name);
        let here = i == at;
        let old = l.version != larp_net::proto::VERSION;
        let tone = if old { Tone::Dim } else if here { PINK } else { Tone::Heading };
        p.row(Band::Head, [(0, format!("{}{}", if here { ">" } else { " " }, cut(name, NAME - 1)), tone)]);
        let (badge, colour) = match wants {
            Some(true) => ("STORY MODE", STORY),
            Some(false) => ("FREE ROAM", Tone::Value),
            None => ("ANY MODE", Tone::Dim),
        };
        let players = format!("{} / {} players", l.players.len(), l.max_players);
        let busy = if l.players.is_empty() { Tone::Dim } else { Tone::Good };
        let band = if here { Band::Selected } else { Band::Plain };
        let end = if old { "OTHER VERSION".to_owned() } else if here { "ENTER to join".to_owned() } else { String::new() };
        p.row(band, [(2, badge.into(), colour), (16, players, busy), (COLUMNS - 1 - end.len() as u16, end, Tone::Heading)]);
        let fill = l.players.len() as f32 / l.max_players.max(1) as f32;
        p.row(Band::Meter { fill, colour: (96, 220, 130), thick: 3 }, []);
    }
    if servers.len() > PAGE {
        p.row(Band::Plain, [(1, format!("page {} of {}", at / PAGE + 1, servers.len().div_ceil(PAGE)), Tone::Dim)]);
    }
    if let Some(s) = servers.get(at) {
        let l = &s.listing;
        p.rule();
        if !l.description.is_empty() {
            p.row(Band::Plain, [(1, cut(&l.description, 50), Tone::Text)]);
        }
        let who = if l.players.is_empty() { "Nobody is in. Be the first.".to_owned() } else { format!("In now: {}", l.players.join(", ")) };
        p.row(Band::Plain, [(1, cut(&who, 50), Tone::Dim)]);
    }
    if let Some((name, _)) = &joining {
        let dots = ".".repeat(1 + (m.seconds() * 3.0) as usize % 3);
        p.row(Band::Plain, [(1, format!("Joining {}{dots}", cut(name, 36)), Tone::Good)]);
    } else if let Some((text, tone)) = note {
        p.row(Band::Plain, [(1, text, tone)]);
    }
    p.rule();
    p.row(Band::Plain, [(1, "UP/DOWN choose   ENTER join".into(), Tone::Dim), (32, "R refresh  ESC close".into(), Tone::Dim)]);
    p.row(Band::Plain, [(1, format!("{} opens this again    You are in {}", keys::name(m, keys::Action::Menu), if story::active(m) { "story mode" } else { "free roam" }), Tone::Dim)]);
    if m.show_panel(Surface::Menu, &p) {
        with(|s| s.shown = true);
    }
}
