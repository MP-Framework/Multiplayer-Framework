//! The server's resources in the game: the client scripts a server sends
//! (its chat box and whatever else it makes), run here in `sixm-script`'s
//! sandbox, one VM each.
//!
//! At the welcome the server names its resources with their hashes; a
//! resource cached here (`resources/<hash>.json` in the mod's data folder,
//! checked against its hash) runs from the cache, else it is fetched. A
//! restart on the server sends new files at once; leaving the server stops
//! them all.
//!
//! Client scripts have the common functions (`sixm_script`) and these
//! (`docs/resources.md` in sixm-server has them all):
//! - `net.emit(name, ...)`: to the server's scripts;
//! - `execute(line)`: a command line: a client command (`register_command`
//!   in a client script) runs here, any other goes to the server;
//! - `ui.show(surface, columns, rows)`, `ui.hide(surface)`,
//!   `ui.notify(text, ms)`: panels on "left" (a fifth of the way down) or
//!   "hud" (top right); a row is `{band = "plain"|"title"|"selected"|
//!   "rule"|"head", spans = {{col, text, color}}}`, a colour `{r, g, b}`
//!   or "text", "heading", "dim", "value", "good", "warn", "accent"; a
//!   panel shown under another resource's that holds the keys (the chat's
//!   lines under the spawn menu) waits until that one hides;
//! - `input.capture(on)` (the game gets no keys), `input.text(on)` (keys
//!   type), `input.typed()` (what was typed since: text, "\r" Enter, "\b"
//!   Backspace, "\27" Escape), `input.pressed(key)`, `input.down(key)`
//!   (keys: a letter or digit, "enter", "escape", "tab", "space",
//!   "backspace", "up", "down", "left", "right", "pageup", "pagedown",
//!   "home", "end", "slash", "f1".."f12");
//! - `me()` (`{id, name}`), `players()`, `player(id)` (`{id, name, pos}`);
//! - `skin.set(hex)`, `skin.reset()`, `skin.current()`, `teleport.to(x, y, z)`: play as another ped, and be yourself
//!   again;
//! - `files.read(path)`: a file the resource sent;
//! - events `tick` (each frame), `player_joined(p)`, `player_left(p)`,
//!   `server_notice(text)`, `resource_started(name)`.
//!
//! What scripts can't do: run sixm's own commands (join, name, spawn...),
//! touch files, the network or the game beyond this. While sixm's console
//! (F9) is open, they get no keys.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use larp_mod_api::{Band, Mod, Panel, Surface, Tone, game, vk};
use larp_net::{Bundle, Client, Event, ResourceRef, View};
use mlua::{Lua, Table, Value, Variadic};
use sixm_script::{Json, Limits, Vm, to_json, to_lua};

use crate::console;

/// Whether a box, a menu or a script has the keys or the typing now.
static HOLDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Whether a resource's box (a chat box) takes the typing now.
static TYPING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a resource's box (a chat box) takes what is typed: sixm's own
/// keys (the browser, the console) do nothing meanwhile.
pub fn resource_typing() -> bool {
    TYPING.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn holding_input() -> bool {
    HOLDING.load(std::sync::atomic::Ordering::Relaxed)
}

/// What a resource's functions share with the runtime (not the VMs).
#[derive(Default)]
struct Shared {
    /// This tick's typed text, for the resource that wants text.
    typed: String,
    /// Resources holding the keys, the one that took them last at the end
    /// (on top), and wanting text.
    capture: Vec<String>,
    text: BTreeSet<String>,
    /// Which resource each surface shows.
    surfaces: BTreeMap<u32, String>,
    /// Each surface's panels, shown and not hidden since, by resource: the
    /// one shown last at the end.
    panels: BTreeMap<u32, Vec<(String, Panel)>>,
    /// Surfaces the runner shows as text (egui was not drawing yet).
    native: BTreeSet<u32>,
    /// Wheel notches turned this tick while a resource takes the typing,
    /// up positive: that resource reads them as Page Up and Page Down.
    wheel: i32,
    /// What to send once the calls are done (the network's lock is not to be
    /// taken inside them).
    out: Vec<Out>,
    view: Option<View>,
    me: Option<(u32, String)>,
    player_blips: bool,
}

/// What a surface is to do: show a resource's panel, or nothing.
#[derive(Debug, PartialEq)]
enum Change {
    Show(Panel),
    Hide,
}

/// Which resource has the keys and the screen when two want them, as the
/// chat (its lines, or its box) and the spawn menu on the left: the one that
/// took the keys last is on top until it lets go. Lines that hold no keys
/// never cover a menu that does, and a box under a menu gets no keys.
impl Shared {
    /// `owner` takes the keys (`on`) or lets them go.
    fn hold(&mut self, owner: &str, on: bool) {
        if !on {
            self.capture.retain(|o| o != owner);
        } else if !self.capture.iter().any(|o| o == owner) {
            self.capture.push(owner.to_owned());
        }
    }

    /// Whether `owner` holds the keys under a resource that took them since
    /// (the chat box under the spawn menu): it gets no keys meanwhile.
    fn covered(&self, owner: &str) -> bool {
        self.capture
            .iter()
            .position(|o| o == owner)
            .is_some_and(|i| i + 1 < self.capture.len())
    }

    /// Whether a resource other than `me`, not covered, takes the typing.
    fn others_typing(&self, me: &str) -> bool {
        self.text.iter().any(|o| o != me && !self.covered(o))
    }

    /// Whether a resource, not covered, takes the typing.
    fn typing(&self) -> bool {
        self.text.iter().any(|o| !self.covered(o))
    }

    /// The panel surface `k` is to show: of the resources with one there,
    /// the one holding the keys on top, else the one shown last.
    fn top(&self, k: u32) -> Option<&(String, Panel)> {
        let list = self.panels.get(&k)?;
        let holding = |(o, _): &&(String, Panel)| self.capture.iter().position(|c| c == o);
        list.iter()
            .filter(|e| holding(e).is_some())
            .max_by_key(holding)
            .or(list.last())
    }

    /// `owner`'s new rows on surface `k`.
    fn put(&mut self, k: u32, owner: &str, p: Panel) {
        let list = self.panels.entry(k).or_default();
        list.retain(|(o, _)| o != owner);
        list.push((owner.to_owned(), p));
    }

    /// `owner`'s panel off surface `k`; whether it had one there.
    fn take(&mut self, k: u32, owner: &str) -> bool {
        let Some(list) = self.panels.get_mut(&k) else {
            return false;
        };
        let had = list.len();
        list.retain(|(o, _)| o != owner);
        let taken = list.len() != had;
        if list.is_empty() {
            self.panels.remove(&k);
        }
        taken
    }

    /// What surface `k` is to do now: show the panel on top when it shows
    /// another resource's (or `again`, that one's new rows), hide when none
    /// is left; nothing when it already shows the right one.
    fn settle(&mut self, k: u32, again: bool) -> Option<Change> {
        match self.top(k).cloned() {
            Some((owner, p)) => {
                if !again && self.surfaces.get(&k) == Some(&owner) {
                    return None;
                }
                self.surfaces.insert(k, owner);
                Some(Change::Show(p))
            }
            None => self.surfaces.remove(&k).map(|_| Change::Hide),
        }
    }

    /// Every surface's [`settle`](Self::settle), once the keys changed hands.
    fn settle_all(&mut self) -> Vec<(u32, Change)> {
        let ks: BTreeSet<u32> = self
            .panels
            .keys()
            .chain(self.surfaces.keys())
            .copied()
            .collect();
        ks.into_iter()
            .filter_map(|k| self.settle(k, false).map(|c| (k, c)))
            .collect()
    }
}

/// Puts surface `k`'s [`Change`] on screen: drawn with egui where it draws,
/// the runner's text otherwise. Whether a panel shows.
fn apply(m: &Mod, sh: &mut Shared, k: u32, change: Change) -> bool {
    let s = if k == 0 { Surface::Menu } else { Surface::Hud };
    match change {
        Change::Show(p) => {
            // The console has the top right while it is open.
            if s == Surface::Hud && console::is_open() {
                sh.surfaces.remove(&k);
                return false;
            }
            if crate::ui::show_panel(m, s, &p) {
                if sh.native.remove(&k) {
                    m.hide_panel(s);
                }
                return true;
            }
            sh.native.insert(k);
            m.show_panel(s, &p)
        }
        Change::Hide => {
            sh.native.remove(&k);
            crate::ui::hide_panel(s);
            if !(s == Surface::Hud && console::is_open()) {
                m.hide_panel(s);
            }
            false
        }
    }
}

fn apply_all(m: &Mod, sh: &mut Shared) {
    for (k, change) in sh.settle_all() {
        apply(m, sh, k, change);
    }
}

enum Out {
    Emit(String, Vec<Json>),
    /// A command line no client resource took.
    Command(String),
    /// A command line, to run once the calls are done.
    Execute(String),
    /// A script's event for the other resources: whose, its name, its values.
    Others(String, String, Vec<Json>),
}

struct Running {
    vm: Vm,
    hash: String,
}

#[derive(Default)]
struct Runtime {
    running: BTreeMap<String, Running>,
    /// Resources asked for: name -> the hash expected.
    wanted: BTreeMap<String, String>,
    /// The network's events for resources, until the next tick.
    queue: Vec<Event>,
    shared: Rc<RefCell<Shared>>,
    /// Whether sixm holds the keys / wants text (for the console or a resource).
    capturing: bool,
    texting: bool,
    engine_gate: Option<bool>,
    player_blips: crate::playerblips::PlayerBlips,
    /// Frames the keys have waited to go back to the game for a key to be up.
    releasing: crate::focus_release::Release,
}

/// The runtime, behind a lock: larp calls a mod's ticks from whichever
/// thread runs the title's script update, and its commands from another, so
/// a thread's own copy would be a different, empty runtime each time.
static RT: std::sync::LazyLock<std::sync::Mutex<Held>> = std::sync::LazyLock::new(|| std::sync::Mutex::new(Held(Runtime::default())));

/// The runtime as kept in [`RT`].
struct Held(Runtime);

// SAFETY: the Lua states and the `Rc`s shared with their functions are only
// ever touched with RT's lock held (every way in is `with_rt`), so no two
// threads touch them at once; Luau has no tie to the thread that made it.
unsafe impl Send for Held {}

fn with_rt<R>(f: impl FnOnce(&mut Runtime) -> R) -> R {
    f(&mut RT.lock().unwrap_or_else(|e| e.into_inner()).0)
}

/// A network event for the resources (from `net`'s tick, which holds the
/// connection's lock: they run at [`tick`]).
static VOICE_WIDEBAND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn wideband_voice() -> bool { VOICE_WIDEBAND.load(std::sync::atomic::Ordering::Acquire) }

static VOICE_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn voice_running() -> bool {
    VOICE_RUNNING.load(std::sync::atomic::Ordering::Acquire)
}

pub fn queue(e: &Event) {
    if matches!(
        e,
        Event::Connected { .. }
            | Event::Disconnected(_)
            | Event::Refused(_)
            | Event::Resources(_)
            | Event::Started(_)
            | Event::Stopped(_)
            | Event::Bundle(_)
            | Event::Script { .. }
            | Event::Notice(_)
            | Event::Joined(_)
            | Event::Left(_)
    ) {
        with_rt(|rt| rt.queue.push(e.clone()));
    }
}

fn cache_path(m: &Mod, hash: &str) -> std::path::PathBuf {
    m.data_dir().join("resources").join(format!("{hash}.json"))
}

fn cached(m: &Mod, r: &ResourceRef) -> Option<Bundle> {
    if r.hash.len() != 64 || !r.hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let text = std::fs::read_to_string(cache_path(m, &r.hash)).ok()?;
    let b: Bundle = serde_json::from_str(&text).ok()?;
    (b.name == r.name && b.hash == r.hash && b.is_whole()).then_some(b)
}

fn keep(m: &Mod, b: &Bundle) {
    let path = cache_path(m, &b.hash);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string(b) {
        let _ = std::fs::write(path, text);
    }
}

fn say(m: &Mod, text: &str, tone: Tone) {
    m.log(&format!("resources: {text}"));
    console::line_from(m, "resources", text, tone);
}

/// Once a tick, after the network's: takes the queued events, the keys and
/// the typed text, runs the scripts, sends what they asked to.
pub fn tick(m: &Mod, client: Option<&Client>, view: Option<View>) {
    with_rt(|rt| {
        {
            let mut s = rt.shared.borrow_mut();
            s.me = view.as_ref().and_then(|v| v.id).map(|id| (id, crate::net::name(m)));
            s.view = view;
        }
        for e in std::mem::take(&mut rt.queue) {
            rt.event(m, client, e);
        }
        // No connection (disconnected, joining another): nothing of the last
        // server's runs.
        if client.is_none() && !rt.running.is_empty() {
            let names: Vec<String> = rt.running.keys().cloned().collect();
            for n in names {
                rt.stop(m, &n);
            }
            rt.wanted.clear();
        }
        // Never call a resource VM from the browser callback thread. Keep total
        // work bounded and let the browser expire unanswered requests.
        let start = std::time::Instant::now();
        for _ in 0..4 {
            let Some((owner, route, id, data)) = crate::nui::pop_callback() else {
                break;
            };
            if owner == crate::directory::OWNER {
                crate::directory::enqueue(route, id, data);
            } else if let Some(r) = rt.running.get(&owner) {
                let target = owner.clone();
                if r.vm
                    .dispatch_nui(&route, &data, move |answer| {
                        crate::nui::reply(&target, id, answer)
                    })
                    .is_err()
                {
                    crate::nui::reply(&owner, id, Err("NUI callback unavailable".into()));
                }
            } else {
                crate::nui::reply(&owner, id, Err("resource stopped".into()));
            }
            if start.elapsed() >= std::time::Duration::from_millis(2) {
                break;
            }
        }

        crate::fivem::new_frame();
        rt.input(m);
        crate::nui::controller_tick(m);
        let names: Vec<String> = rt.running.keys().cloned().collect();
        for name in names {
            let Some(r) = rt.running.get(&name) else { continue };
            let mut errors = r.vm.fire("tick", &[]);
            errors.extend(r.vm.tick());
            for e in errors {
                say(m, &format!("[{name}] {e}"), Tone::Warn);
            }
        }
        rt.flush(m, client);
        // The keys changed hands: the left shows the panel of the one on top.
        apply_all(m, &mut rt.shared.borrow_mut());
        {
            let s = rt.shared.borrow();
            let enabled = s.player_blips && rt.running.contains_key(crate::playerblips::RESOURCE);
            rt.player_blips.tick(m, enabled, s.view.as_ref());
        }
        // A script may have opened its panel while handling this tick's input.
        // Acquire immediately rather than exposing the opening press for a frame.
        if !rt.capturing && rt.capture_requested() {
            rt.capture(m, true);
            HOLDING.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    });
}

/// Runs a command line as a resource's `execute` would (`mod sixm execute`).
pub fn execute_line(line: &str) {
    with_rt(|rt| rt.shared.borrow_mut().out.push(Out::Execute(line.to_owned())));
}

/// Answers as `resource`'s page would (`mod sixm nui press`): tries a page's
/// buttons without a mouse.
pub fn press(resource: &str, route: &str, data: &str) -> Result<String, String> {
    let data = if data.is_empty() { Json::Object(Default::default()) } else { serde_json::from_str(data).map_err(|e| e.to_string())? };
    let answer: Rc<RefCell<Option<Result<Json, String>>>> = Rc::default();
    let a = answer.clone();
    let mut sent = Err(format!("{resource} isn't running"));
    with_rt(|rt| {
        if let Some(r) = rt.running.get(resource) {
            sent = r.vm.dispatch_nui(route, &data, move |v| *a.borrow_mut() = Some(v)).map_err(|e| format!("{e:?}"));
        }
    });
    sent?;
    let said = answer.borrow().as_ref().map_or("no answer yet".into(), |v| format!("{v:?}"));
    Ok(said)
}

/// What `code` gives in `resource`'s scripts (`mod sixm eval`), to see why
/// one doesn't do what it should. Only this PC's own control file can ask.
pub fn eval(resource: &str, code: &str) -> Result<String, String> {
    with_rt(|rt| rt.running.get(resource).ok_or_else(|| format!("{resource} isn't running"))?.vm.eval(code).map(|v| v.to_string()))
}

/// Stops every resource (leaving a server, sixm unloading).
pub fn stop_all(m: &Mod) {
    with_rt(|rt| {
        let names: Vec<String> = rt.running.keys().cloned().collect();
        for n in names {
            rt.stop(m, &n);
        }
        rt.player_blips.clear(m);
        rt.wanted.clear();
        rt.queue.clear();
        crate::fivem::new_frame();
        rt.input(m);
        crate::nui::controller_tick(m);
        // Nothing is left to hand the keys back later: now, held or not.
        if rt.capturing {
            m.capture_input(false);
            rt.capturing = false;
        }
    });
}

/// What runs, for `mod sixm resources`.
pub fn player_blips_report(m: &Mod) -> String {
    with_rt(|rt| rt.player_blips.report(m, rt.shared.borrow().player_blips))
}

pub fn report() -> String {
    with_rt(|rt| {
        let mut lines: Vec<String> =
            rt.running.iter().map(|(n, r)| format!("  {n} ({}): running, {} KiB", &r.hash[..8], r.vm.memory() / 1024)).collect();
        lines.extend(rt.wanted.keys().map(|n| format!("  {n}: coming")));
        format!("{} resources from the server\n{}", rt.running.len(), lines.join("\n"))
    })
}

/// Whether any key of the keyboard is down (mouse buttons aside).
fn held_controls(m: &Mod) -> [u64;5] {
    let mut bits = [0;5];
    for k in (1u32..=6).filter(|k| *k != 3).chain(8..=254) {
        if m.key_down(k) { bits[(k/64) as usize] |= 1 << (k%64); }
    }
    if let Some(p) = crate::pad_source::sample(m) {
        bits[4] = crate::focus_release::held_pad(p);
    }
    bits
}

/// A key's name as its virtual key.
fn key(name: &str) -> Option<u32> {
    let n = name.to_ascii_lowercase();
    Some(match n.as_str() {
        "enter" | "return" => vk::ENTER,
        "escape" | "esc" => vk::ESCAPE,
        "tab" => vk::TAB,
        "space" => vk::SPACE,
        "backspace" => vk::BACK,
        "up" => vk::UP,
        "down" => vk::DOWN,
        "left" => vk::LEFT,
        "right" => vk::RIGHT,
        "pageup" => vk::PAGE_UP,
        "pagedown" => vk::PAGE_DOWN,
        "home" => vk::HOME,
        "end" => vk::END,
        "shift" => vk::SHIFT,
        "ctrl" => vk::CTRL,
        "insert" => vk::INSERT,
        "delete" => vk::DELETE,
        "capital" | "capslock" => 0x14,
        "lalt" | "alt" => 0xA4,
        "rshift" => 0xA1,
        "rcontrol" => 0xA3,
        "minus" => 0xBD,
        "equals" => 0xBB,
        "lbracket" => 0xDB,
        "rbracket" => 0xDD,
        "backslash" => 0xDC,
        "semicolon" => 0xBA,
        "apostrophe" => 0xDE,
        "comma" => 0xBC,
        "period" => 0xBE,
        "numpadmultiply" => 0x6A,
        "numpadadd" => 0x6B,
        "numpadsubtract" => 0x6D,
        "numpaddecimal" => 0x6E,
        "numpaddivide" => 0x6F,
        _ if n.len() == 7 && n.starts_with("numpad") && n.as_bytes()[6].is_ascii_digit() => 0x60 + u32::from(n.as_bytes()[6] - b'0'),
        "slash" | "/" => 0xBF,
        "grave" | "backquote" | "`" => 0xC0,
        _ if n.len() == 1 && n.chars().all(|c| c.is_ascii_alphanumeric()) => vk::key(n.chars().next()?),
        _ if n.starts_with('f') => {
            let f: u32 = n[1..].parse().ok()?;
            if (1..=12).contains(&f) { vk::F1 + f - 1 } else { return None }
        }
        _ => return None,
    })
}

fn tone(v: &Value) -> Tone {
    match v {
        Value::String(s) => match s.to_str().map(|s| s.to_owned()).unwrap_or_default().as_str() {
            "heading" => Tone::Heading,
            "dim" => Tone::Dim,
            "value" => Tone::Value,
            "good" => Tone::Good,
            "warn" => Tone::Warn,
            "accent" => Tone::Accent,
            "red" => Tone::RED,
            _ => Tone::Text,
        },
        Value::Table(t) => {
            let c = |i: usize| t.raw_get::<f64>(i).unwrap_or(255.0).clamp(0.0, 255.0) as u8;
            Tone::Rgb(c(1), c(2), c(3))
        }
        _ => Tone::Text,
    }
}

fn surface(name: &str) -> mlua::Result<Surface> {
    match name {
        "left" | "menu" => Ok(Surface::Menu),
        "hud" | "right" => Ok(Surface::Hud),
        _ => Err(mlua::Error::runtime(format!("no surface `{name}` (left or hud)"))),
    }
}

/// A script's rows as a panel.
fn panel(columns: u16, rows: Table) -> mlua::Result<Panel> {
    let mut p = Panel::new(columns.clamp(4, 120));
    for row in rows.sequence_values::<Table>().take(40) {
        let row = row?;
        let band = match row.raw_get::<Option<String>>("band")?.as_deref() {
            Some("title") => Band::Title,
            Some("selected") => Band::Selected,
            Some("rule") => Band::Rule,
            Some("head") => Band::Head,
            _ => Band::Plain,
        };
        let mut spans = Vec::new();
        if let Some(list) = row.raw_get::<Option<Table>>("spans")? {
            for span in list.sequence_values::<Table>().take(32) {
                let span = span?;
                let col: u16 = span.raw_get::<Option<f64>>(1)?.unwrap_or(0.0).clamp(0.0, 200.0) as u16;
                let text: String = span.raw_get::<Option<String>>(2)?.unwrap_or_default().chars().take(200).collect();
                spans.push((col, text, tone(&span.raw_get::<Value>(3)?)));
            }
        }
        p.row(band, spans);
    }
    Ok(p)
}

impl Runtime {
    fn event(&mut self, m: &Mod, client: Option<&Client>, e: Event) {
        match e {
            Event::Disconnected(_) | Event::Refused(_) => {
                // An ended connection ends its resources.
                let names: Vec<String> = self.running.keys().cloned().collect();
                for n in names {
                    self.stop(m, &n);
                }
                self.wanted.clear();
            }
            // A welcome names every resource that runs; it comes before the
            // client's Connected, so that one changes nothing here.
            Event::Resources(list) => {
                let names: Vec<String> =
                    self.running.keys().filter(|n| !list.iter().any(|r| &r.name == *n)).cloned().collect();
                for n in names {
                    self.stop(m, &n);
                }
                self.wanted.clear();
                for r in list {
                    self.want(m, client, r);
                }
            }
            Event::Started(r) => self.want(m, client, r),
            Event::Stopped(name) => {
                self.wanted.remove(&name);
                self.stop(m, &name);
            }
            Event::Bundle(b) => {
                if self.wanted.get(&b.name) != Some(&b.hash) {
                    m.log(&format!("resources: {} came unasked (or changed since); dropped", b.name));
                    return;
                }
                if !b.is_whole() {
                    say(m, &format!("resource {}: its files don't match their hash; not run", b.name), Tone::Warn);
                    return;
                }
                self.wanted.remove(&b.name);
                keep(m, &b);
                self.start(m, b);
            }
            Event::Script { name, args } => {
                for (rname, r) in &self.running {
                    if r.vm.listens(&name) {
                        for e in r.vm.fire_net(&name, None, &args) {
                            say(m, &format!("[{rname}] {e}"), Tone::Warn);
                        }
                    }
                }
            }
            Event::Notice(text) => {
                say(m, &format!("server: {text}"), Tone::Warn);
                self.fire_all(m, "server_notice", &[Json::from(text)]);
            }
            Event::Joined(p) => self.fire_all(m, "player_joined", &[serde_json::json!({"id": p.id, "name": p.name})]),
            Event::Left(id) => {
                let name = self.shared.borrow().view.as_ref().and_then(|v| v.players.get(&id).map(|p| p.name.clone()));
                self.fire_all(m, "player_left", &[serde_json::json!({"id": id, "name": name})]);
            }
            _ => {}
        }
    }

    fn fire_all(&self, m: &Mod, event: &str, args: &[Json]) {
        for (name, r) in &self.running {
            for e in r.vm.fire(event, args) {
                say(m, &format!("[{name}] {e}"), Tone::Warn);
            }
        }
    }

    /// Runs resource `r` from the cache, or asks for it.
    fn want(&mut self, m: &Mod, client: Option<&Client>, r: ResourceRef) {
        if self.running.get(&r.name).is_some_and(|x| x.hash == r.hash) {
            return;
        }
        match cached(m, &r) {
            Some(b) => self.start(m, b),
            None => {
                self.wanted.insert(r.name.clone(), r.hash.clone());
                if let Some(c) = client {
                    c.fetch(&r.name);
                }
            }
        }
    }

    fn stop(&mut self, m: &Mod, name: &str) {
        let Some(r) = self.running.remove(name) else { return };
        if name == larp_net::server::VOICE_RESOURCE {
            VOICE_RUNNING.store(false, std::sync::atomic::Ordering::Release);
            VOICE_WIDEBAND.store(false, std::sync::atomic::Ordering::Release);
        }
        for e in r.vm.fire("resource_stopping", &[]) {
            say(m, &format!("[{name}] {e}"), Tone::Warn);
        }
        let mut s = self.shared.borrow_mut();
        if !(name.eq_ignore_ascii_case(crate::directory::OWNER) || name.eq_ignore_ascii_case(crate::console_ui::OWNER)) {
            crate::nui::unmount(name);
        }
        if name == crate::playerblips::RESOURCE {
            s.player_blips = false;
            self.player_blips.retire(m);
        }
        s.hold(name, false);
        s.text.remove(name);
        let ks: Vec<u32> = s.panels.keys().copied().collect();
        for k in ks {
            s.take(k, name);
        }
        // What it showed goes; another resource's panel there comes back.
        apply_all(m, &mut s);
        drop(s);
        say(m, &format!("resource {name} stopped"), Tone::Dim);
    }

    fn start(&mut self, m: &Mod, b: Bundle) {
        let name = b.name.clone();
        self.stop(m, &name);
        let made = (|| -> Result<Vm, String> {
            let log_m = m.clone();
            let channel = name.clone();
            let vm = Vm::new(&name, Limits::CLIENT, move |l| {
                log_m.log(&l);
                console::line_from(&log_m, &channel, &l, Tone::Text);
            })?;
            self.api(m, &vm, &b)?;
            if name.eq_ignore_ascii_case(crate::directory::OWNER) || name.eq_ignore_ascii_case(crate::console_ui::OWNER) {
                return Err("Reserved SixM system UI resource name".into());
            }
            if let Some((page, assets)) = sixm_script::nui::unpack(&b.files, &b.scripts)? {
                if let Err(e) = crate::nui::mount(&name, &page, assets) {
                    m.log(&format!("resources: [{name}] NUI unavailable: {e}"));
                }
                vm.enable_nui_callbacks()?;
                let owner = name.clone();
                vm.function("", "IsNuiReady", move |_, ()| {
                    Ok(crate::nui::page_ready(&owner))
                })?;
                let owner = name.clone();
                vm.function("", "IsNuiFocused", move |_, ()| {
                    Ok(crate::nui::owns_focus(&owner))
                })?;
                let owner = name.clone();
                vm.function("", "SendNUIMessage", move |_, v: Value| {
                    let data = sixm_script::nui::message(v)?;
                    Ok(match crate::nui::send(&owner, data) {
                        Ok(()) => (true, None),
                        Err(e) => (false, Some(e)),
                    })
                })?;
                let owner = name.clone();
                vm.function(
                    "",
                    "SetNuiFocus",
                    move |_, (keyboard, cursor): (bool, bool)| {
                        Ok(match crate::nui::focus(&owner, keyboard, cursor) {
                            Ok(()) => (true, None),
                            Err(e) => (false, Some(e)),
                        })
                    },
                )?;
                let owner = name.clone();
                vm.function("", "SetNuiFocusKeepInput", move |_, keep: bool| {
                    Ok(match crate::nui::keep_input(&owner, keep) {
                        Ok(()) => (true, None),
                        Err(e) => (false, Some(e)),
                    })
                })?;
            }

            let fivem = self.fivem(m, &vm, &b)?;
            for path in &b.scripts {
                let source = b.files.get(path).ok_or_else(|| format!("{path}: not sent"))?;
                if fivem { vm.load_fivem(path, source) } else { vm.load(path, source) }.map_err(|e| format!("{path}: {e}"))?;
            }
            if fivem {
                let missing = vm.fivem_missing(b.scripts.iter().filter_map(|p| b.files.get(p)).map(String::as_str));
                if !missing.is_empty() {
                    m.log(&format!("resources: [{name}] uses what sixm doesn't have: {}", missing.join(", ")));
                }
            }
            Ok(vm)
        })();
        match made {
            Ok(vm) => {
                for e in vm.fire("resource_started", &[Json::from(name.clone())]) {
                    say(m, &format!("[{name}] {e}"), Tone::Warn);
                }
                say(m, &format!("resource {name} running ({} scripts)", b.scripts.len()), Tone::Dim);
                let voice = name == larp_net::server::VOICE_RESOURCE;
                self.running.insert(name, Running { vm, hash: b.hash });
                if voice { VOICE_RUNNING.store(true, std::sync::atomic::Ordering::Release); }
            }
            Err(e) => {
                if !(name.eq_ignore_ascii_case(crate::directory::OWNER) || name.eq_ignore_ascii_case(crate::console_ui::OWNER)) {
                    crate::nui::unmount(&name);
                }
                say(m, &format!("resource {name} not run: {e}"), Tone::Warn);
            }
        }
    }

    fn capture_requested(&self) -> bool {
        console::is_open() || crate::menu::is_open() || crate::nui::captures_game_input()
            || !self.shared.borrow().capture.is_empty()
    }

    fn capture(&mut self, m: &Mod, keep: bool) {
        if keep != self.capturing {
            m.capture_input(keep);
            // Where the runner's capture does not keep the input from the
            // game (the stock runner with sixm_host), this does.
            crate::game_input::set_blocked(keep);
            self.capturing = keep;
        }
        if keep {
            // Americas DISABLE_ALL_CONTROL_ACTIONS (EF835089D65467A5):
            // title+4BC9550 -> +4BED200 -> +37CF030 clears a byte mask
            // (enabled &= 0xff ^ mask). Zero is a no-op, not PLAYER_CONTROL.
            // Do not enable all on exit: other game systems own their controls.
            let gated = m.call(larp_mod_api::natives::DISABLE_ALL_CONTROL_ACTIONS,
                &larp_mod_api::Args::new().int(crate::focus_release::ALL_ACTIONS_MASK)).is_some();
            if self.engine_gate != Some(gated) {
                m.log(if gated { "input: modal engine gate accepted (mask=ff)" } else { "input: modal engine gate UNAVAILABLE; host-only capture may not isolate gameplay" });
                self.engine_gate = Some(gated);
            }
        } else {
            self.engine_gate = None;
        }
    }

    /// Sets sixm's hold on the keys and typed text from the console and the
    /// resources; hands the typed text out.
    fn input(&mut self, m: &Mod) {
        let console_open = console::is_open();
        let menu_open = crate::menu::is_open();
        // Drawn with egui, the menu takes the typed text itself.
        let directory_ready = crate::directory::ready() && !crate::menu::drawn_with_egui();
        let menu_text = crate::menu::wants_text() && !directory_ready;
        crate::nui::set_suspended(console_open || (menu_open && !directory_ready));
        let nui_capture = crate::nui::captures_game_input();
        let (capture, text) = {
            let s = self.shared.borrow();
            // The browser accepts typing only in its first-join name field.
            // A box under a menu (`Shared::covered`) types nothing meanwhile.
            (console_open || menu_open || nui_capture || !s.capture.is_empty(), console_open || menu_text || (!menu_open && !nui_capture && s.typing()))
        };
        // The hold ends only once every key is up: the Enter or Esc that
        // closed a box is still down that frame, and the title would take
        // it as a press of its own (Esc opens the pause menu).
        // (At most about two seconds, should a key read as stuck down.)
        let keep = if capture || !self.capturing {
            self.releasing.reset();
            capture
        } else {
            self.releasing.hold(std::time::Instant::now(), held_controls(m))
        };
        self.capture(m, keep);
        HOLDING.store(self.capturing || text, std::sync::atomic::Ordering::Relaxed);
        TYPING.store(
            text && !console_open && !menu_text,
            std::sync::atomic::Ordering::Relaxed,
        );
        if text != self.texting {
            m.want_text(text);
            self.texting = text;
        }
        let typed: String = if text { m.typed().into_iter().collect() } else { String::new() };
        let wheel = crate::ui::take_wheel_notches();
        self.shared.borrow_mut().wheel = if resource_typing() { wheel } else { 0 };
        if console_open {
            console::typed(m, &typed);
            self.shared.borrow_mut().typed.clear();
        } else if menu_text {
            crate::menu::typed(&typed);
            self.shared.borrow_mut().typed.clear();
        } else if text {
            self.shared.borrow_mut().typed.push_str(&typed);
        } else {
            // Nobody to type to (a box under a menu): it is not kept for later.
            self.shared.borrow_mut().typed.clear();
        }
    }

    /// Sends what the scripts asked to, and runs their command lines.
    fn flush(&mut self, m: &Mod, client: Option<&Client>) {
        for _ in 0..4 {
            let out: Vec<Out> = std::mem::take(&mut self.shared.borrow_mut().out);
            if out.is_empty() {
                break;
            }
            for o in out {
                match o {
                    Out::Emit(name, args) => {
                        if let Some(c) = client {
                            c.emit(&name, args);
                        }
                    }
                    Out::Command(line) => match client {
                        Some(c) => c.command(&line),
                        None => say(m, "not connected", Tone::Warn),
                    },
                    Out::Execute(line) => self.execute(m, &line),
                    Out::Others(from, event, args) => {
                        for (name, r) in self.running.iter().filter(|(n, _)| **n != from) {
                            for e in r.vm.fire(&event, &args) {
                                say(m, &format!("[{name}] {e}"), Tone::Warn);
                            }
                        }
                    }
                }
            }
        }
    }

    /// A command line: a client resource's command, else the server's.
    fn execute(&self, m: &Mod, line: &str) {
        let line = line.trim().trim_start_matches('/');
        let mut words = line.split_whitespace();
        let Some(name) = words.next() else { return };
        let args: Vec<String> = words.map(str::to_owned).collect();
        // sixm's own: client scripts cannot move the player.
        if name.eq_ignore_ascii_case("rebinds") || name.eq_ignore_ascii_case("settings") {
            crate::menu::open_rebinds(m,name.eq_ignore_ascii_case("rebinds"));
            return;
        }
        if name.eq_ignore_ascii_case("tp") {
            // Not now: the connection is locked while resources run.
            crate::tp::ask(&args.join(" "));
            return;
        }
        let me = self.shared.borrow().me.as_ref().map_or(0, |(id, _)| *id);
        for (rname, r) in &self.running {
            match r.vm.command(name, me, &args, line) {
                None => continue,
                Some(Err(e)) => say(m, &format!("[{rname}] /{name}: {e}"), Tone::Warn),
                Some(Ok(())) => {}
            }
            return;
        }
        self.shared.borrow_mut().out.push(Out::Command(line.to_owned()));
    }

    /// Gives a FiveM resource (the server says it is one) what its scripts
    /// expect. Whether it is one.
    fn fivem(&self, m: &Mod, vm: &Vm, b: &Bundle) -> Result<bool, String> {
        let Some(info) = b.files.get(sixm_script::fivem::INDEX) else { return Ok(false) };
        let info = serde_json::from_str(info).map_err(|_| "its FiveM manifest can't be read")?;
        let (shared, owner) = (self.shared.clone(), b.name.clone());
        vm.function("__fivem", "others", move |lua, (event, args): (String, Variadic<Value>)| {
            shared.borrow_mut().out.push(Out::Others(owner.clone(), event, to_json(lua, args)?));
            Ok(())
        })?;
        // The name is the server's: only a plain one names a file.
        if b.name.is_empty() || b.name.len() > 64 || !b.name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') {
            return Err("its name is no plain word".into());
        }
        vm.fivem_kvp(m.data_dir().join("resources").join("kept").join(format!("{}.json", b.name.to_ascii_lowercase())))?;
        let shared = self.shared.clone();
        crate::fivem::enable(m, vm, &info, move || shared.borrow().me.as_ref().map(|(id, _)| *id))?;
        Ok(true)
    }

    /// The game's functions for a resource's scripts.
    fn api(&self, m: &Mod, vm: &Vm, b: &Bundle) -> Result<(), String> {
        let name = b.name.clone();
        vm.function("", "IsTitleOverlayOpen", |_, ()| Ok(crate::map_visibility::open()))?;
        #[cfg(windows)]
        if name == larp_net::server::VOICE_RESOURCE {
            vm.function("voice", "wideband", move |_, ()| {
                VOICE_WIDEBAND.store(true, std::sync::atomic::Ordering::Release);
                Ok(())
            })?;
            let settings = m.clone();
            vm.function("voice", "settings", move |_, ()| {
                crate::menu::open_rebinds(&settings, false);
                Ok(())
            })?;
        }
        if name == crate::playerblips::RESOURCE {
            let shared = self.shared.clone();
            let supported = crate::playerblips::supported(m);
            vm.function("playerblips", "enable", move |_, enabled: bool| {
                if !supported { return Ok(false); }
                shared.borrow_mut().player_blips = enabled;
                Ok(true)
            })?;
        }
        let shared = self.shared.clone();
        vm.function("net", "emit", move |lua, (event, args): (String, Variadic<Value>)| {
            shared.borrow_mut().out.push(Out::Emit(event, to_json(lua, args)?));
            Ok(())
        })?;
        let shared = self.shared.clone();
        vm.function("", "execute", move |_, line: String| {
            shared.borrow_mut().out.push(Out::Execute(line));
            Ok(())
        })?;

        let (shared, mm, owner) = (self.shared.clone(), m.clone(), name.clone());
        vm.function("ui", "show", move |_, (surf, columns, rows): (String, u16, Table)| {
            let s = surface(&surf)?;
            let k = s as u32;
            // The console has the top right while it is open.
            if s == Surface::Hud && console::is_open() {
                return Ok(false);
            }
            let p = panel(columns, rows)?;
            let mut sh = shared.borrow_mut();
            sh.put(k, &owner, p);
            // Under another resource's open menu (the chat's lines under the
            // spawn menu) it waits there, and shows once that one closes.
            let mine = sh.top(k).is_some_and(|(o, _)| *o == owner);
            Ok(match sh.settle(k, mine) {
                Some(change) => apply(&mm, &mut sh, k, change) && mine,
                None => false,
            })
        })?;
        let (shared, mm, owner) = (self.shared.clone(), m.clone(), name.clone());
        vm.function("ui", "hide", move |_, surf: String| {
            let k = surface(&surf)? as u32;
            let mut sh = shared.borrow_mut();
            // Only its own: what was under it comes back.
            if sh.take(k, &owner)
                && let Some(change) = sh.settle(k, false)
            {
                apply(&mm, &mut sh, k, change);
            }
            Ok(())
        })?;
        let mm = m.clone();
        vm.function("ui", "notify", move |_, (text, ms): (String, Option<u32>)| {
            crate::ui::notify(&mm, &text.chars().take(300).collect::<String>(), ms.unwrap_or(4000).clamp(500, 15_000));
            Ok(())
        })?;

        let (shared, owner) = (self.shared.clone(), name.clone());
        vm.function("input", "capture", move |_, on: bool| {
            shared.borrow_mut().hold(&owner, on);
            Ok(())
        })?;
        let (shared, owner) = (self.shared.clone(), name.clone());
        vm.function("input", "text", move |_, on: bool| {
            let mut s = shared.borrow_mut();
            if on {
                s.text.insert(owner.clone());
            } else {
                s.text.remove(&owner);
            }
            Ok(())
        })?;
        let (shared, owner) = (self.shared.clone(), name.clone());
        vm.function("input", "typed", move |_, ()| {
            let mut s = shared.borrow_mut();
            // The text goes to a resource that asked for it, once.
            if crate::nui::captures_game_input() || !s.text.contains(&owner) || s.covered(&owner) {
                return Ok(String::new());
            }
            Ok(std::mem::take(&mut s.typed))
        })?;
        // While another resource takes the typing (a chat box), what is typed
        // is not this one's keys; nor are any while this one's box or menu is
        // under another's (the spawn menu opened over the chat box).
        let others_typing = {
            let (shared, me) = (self.shared.clone(), name.clone());
            Rc::new(move || shared.borrow().others_typing(&me))
        };
        let covered = {
            let (shared, me) = (self.shared.clone(), name.clone());
            Rc::new(move || shared.borrow().covered(&me))
        };
        // The wheel, for the resource taking the typing (a chat box): up is
        // Page Up, down Page Down, so its history scrolls.
        let wheel = {
            let (shared, me) = (self.shared.clone(), name.clone());
            Rc::new(move |id: &str| {
                let s = shared.borrow();
                s.text.contains(&me)
                    && match id {
                        "page_up" | "pageup" => s.wheel > 0,
                        "page_down" | "pagedown" => s.wheel < 0,
                        _ => false,
                    }
            })
        };
        let (mm, busy, under) = (m.clone(), others_typing.clone(), covered.clone());
        vm.function("input", "pad_pressed", move |_, name: String| {
            Ok(!console::is_open() && !crate::menu::is_open() && !busy() && !under()
                && !crate::nui::captures_game_input() && crate::controller::pressed(&mm, &name))
        })?;
        let mm = m.clone();
        vm.function("input", "has_key", |_, key_name: String| Ok(key(&key_name).is_some()))?;
        // A shortcut on a key that types nothing (F3) still works while a
        // chat box takes the typing: the box steps aside for it.
        let (actions, busy, turned, under) = (m.clone(), others_typing.clone(), wheel.clone(), covered.clone());
        vm.function("input", "action_pressed", move |_, id: String| {
            Ok(!console::is_open() && !crate::menu::is_open() && !crate::nui::captures_game_input() && !under()
                && (!busy() || crate::keys::types_nothing(&actions, &id, false))
                && (crate::keys::resource_pressed(&actions,&id,false) || turned(&id)))
        })?;
        let (buttons, busy, under) = (m.clone(), others_typing.clone(), covered.clone());
        vm.function("input", "action_pad_pressed", move |_, id: String| {
            Ok(!console::is_open() && !crate::menu::is_open() && !crate::nui::captures_game_input() && !under()
                && (!busy() || crate::keys::types_nothing(&buttons, &id, true))
                && crate::keys::resource_pressed(&buttons,&id,true))
        })?;
        let names = m.clone();
        vm.function("input", "action_key", move |_, id: String| {
            Ok(crate::keys::resource_key(&names,&id))
        })?;
        vm.function("input", "overlay_busy", |_, ()| {
            Ok(holding_input() || console::is_open() || crate::menu::is_open()
                || crate::nui::captures_game_input())
        })?;
        let (busy, turned, under) = (others_typing.clone(), wheel, covered.clone());
        vm.function("input", "pressed", move |_, k: String| {
            let vk = key(&k).ok_or_else(|| mlua::Error::runtime(format!("no key `{k}`")))?;
            Ok(!console::is_open() && !crate::menu::is_open() && !crate::nui::captures_game_input() && !busy() && !under()
                && (mm.key_pressed(vk) || turned(&k)))
        })?;
        let (mm, busy, under) = (m.clone(), others_typing, covered);
        vm.function("input", "down", move |_, k: String| {
            let vk = key(&k).ok_or_else(|| mlua::Error::runtime(format!("no key `{k}`")))?;
            Ok(!console::is_open() && !crate::menu::is_open() && !crate::nui::captures_game_input() && !busy() && !under()
                && mm.key_down(vk))
        })?;

        let shared = self.shared.clone();
        let session = self.shared.clone();
        let mode = if crate::story::active(m) { "story" } else { "free" };
        vm.function("", "roster_session", move |lua, ()| {
            let s = session.borrow();
            let latency = s.view.as_ref().and_then(|v| v.server_rtt)
                .map(|r| r.as_millis().min(99_999) as u32);
            to_lua(lua, &serde_json::json!({ "mode": mode, "latency": latency }))
        })?;
        vm.function("", "me", move |lua, ()| match &shared.borrow().me {
            Some((id, name)) => to_lua(lua, &serde_json::json!({"id": id, "name": name})),
            None => Ok(Value::Nil),
        })?;
        let shared = self.shared.clone();
        vm.function("", "players", move |lua, ()| {
            let s = shared.borrow();
            let mut list: Vec<Json> = Vec::new();
            if let Some((id, name)) = &s.me {
                list.push(serde_json::json!({"id": id, "name": name}));
            }
            if let Some(v) = &s.view {
                list.extend(v.players.values().map(|p| serde_json::json!({"id": p.id, "name": p.name})));
            }
            to_lua(lua, &Json::Array(list))
        })?;
        let (shared, mm) = (self.shared.clone(), m.clone());
        vm.function("", "player", move |lua: &Lua, id: u32| {
            let s = shared.borrow();
            let pos = |p: [f32; 3]| serde_json::json!({"x": p[0], "y": p[1], "z": p[2]});
            let j = match &s.me {
                Some((me, name)) if *me == id => {
                    let at = game::player_ped(&mm).and_then(|ped| game::coords(&mm, ped)).map(|v| pos([v.x, v.y, v.z]));
                    Some(serde_json::json!({"id": id, "name": name, "pos": at}))
                }
                _ => s.view.as_ref().and_then(|v| {
                    v.players.get(&id).map(|p| serde_json::json!({"id": id, "name": p.name, "pos": v.states.get(&id).map(|(st, _)| pos(st.pos))}))
                }),
            };
            match j {
                Some(j) => to_lua(lua, &j),
                None => Ok(Value::Nil),
            }
        })?;
        // Playing as another ped (`crate::skin`): the model as hex.
        vm.function("skin", "set", move |_, model: String| {
            let model = u64::from_str_radix(model.trim_start_matches("0x"), 16).map_err(|_| mlua::Error::runtime("not a model hash"))?;
            crate::skin::become_model(model);
            Ok(())
        })?;
        vm.function("skin", "reset", move |_, ()| {
            crate::skin::back();
            Ok(())
        })?;
        vm.function("skin", "current", move |_, ()| Ok(crate::skin::current().map(|model| format!("{model:016x}"))))?;
        // Going to a place (`crate::tp`, in stages when it is far).
        vm.function("teleport", "to", move |_, (x, y, z): (f32, f32, f32)| {
            if ![x, y, z].iter().all(|v| v.is_finite() && v.abs() < 100_000.0) {
                return Err(mlua::Error::runtime("not a place"));
            }
            crate::tp::ask_at(x, y, z);
            Ok(())
        })?;
        vm.function("teleport", "busy", move |_, ()| Ok(crate::tp::pending()))?;
        let files = b.files.clone();
        vm.function("files", "read", move |_, path: String| Ok(files.get(&path).cloned()))?;
        vm.set("CLIENT", true)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A panel of `text`, as the chat (its lines or box) or the spawn menu
    /// draws on the left.
    fn panel_of(text: &str) -> Panel {
        let mut p = Panel::new(44);
        p.text(text, Tone::Text);
        p
    }

    const LEFT: u32 = Surface::Menu as u32;

    #[test]
    fn the_spawn_menu_opens_over_the_chats_lines() {
        // The chat's lines are up (a message came in): no keys held, drawn
        // each frame.
        let mut s = Shared::default();
        s.put(LEFT, "chat", panel_of("Ann: hi"));
        assert_eq!(
            s.settle(LEFT, true),
            Some(Change::Show(panel_of("Ann: hi")))
        );
        // F3: the spawn menu takes the keys and shows (after the chat, as
        // "peds" ticks after "chat").
        s.hold("peds", true);
        s.put(LEFT, "peds", panel_of("Spawn"));
        assert_eq!(s.settle(LEFT, true), Some(Change::Show(panel_of("Spawn"))));
        // The next frame the chat draws its lines again. They used to cover
        // the menu at once, which stayed open unseen and holding the keys
        // (F3 then closed it) until the lines faded: now they wait under it.
        s.put(LEFT, "chat", panel_of("Ann: hi"));
        assert_eq!(s.top(LEFT).map(|(o, _)| o.as_str()), Some("peds"));
        assert_eq!(s.settle(LEFT, false), None);
        assert_eq!(s.settle_all(), vec![]);
        // The menu has its keys: nobody types, nothing is over it.
        assert!(!s.covered("peds") && !s.others_typing("peds") && !s.typing());
        // Lines fading leave the menu there.
        assert!(s.take(LEFT, "chat"));
        assert_eq!(s.settle(LEFT, false), None);
        // The menu closes: the left empties.
        s.hold("peds", false);
        assert!(s.take(LEFT, "peds"));
        assert_eq!(s.settle(LEFT, false), Some(Change::Hide));
        assert_eq!(s.settle_all(), vec![]);
    }

    #[test]
    fn the_chats_lines_come_back_once_the_spawn_menu_closes() {
        let mut s = Shared::default();
        s.hold("peds", true);
        s.put(LEFT, "peds", panel_of("Spawn"));
        s.put(LEFT, "chat", panel_of("Ann: hi"));
        assert_eq!(s.settle(LEFT, false), Some(Change::Show(panel_of("Spawn"))));
        s.hold("peds", false);
        assert!(s.take(LEFT, "peds"));
        assert_eq!(
            s.settle(LEFT, false),
            Some(Change::Show(panel_of("Ann: hi")))
        );
        // A resource hiding what it never showed changes nothing.
        assert!(!s.take(LEFT, "roster"));
    }

    #[test]
    fn the_spawn_menu_opened_over_the_chat_box_has_the_keys_until_it_closes() {
        // The chat box is open: it holds the keys and takes the typing.
        let mut s = Shared::default();
        s.hold("chat", true);
        s.text.insert("chat".into());
        s.put(LEFT, "chat", panel_of("> hel"));
        assert_eq!(s.settle(LEFT, true), Some(Change::Show(panel_of("> hel"))));
        assert!(s.others_typing("peds") && s.typing());
        // F3 (it types nothing, so it reaches the spawn menu): the menu takes
        // the keys over the box, and the box gets none meanwhile.
        s.hold("peds", true);
        s.put(LEFT, "peds", panel_of("Spawn"));
        assert_eq!(s.settle(LEFT, true), Some(Change::Show(panel_of("Spawn"))));
        assert!(s.covered("chat") && !s.covered("peds"));
        assert!(!s.others_typing("peds") && !s.typing());
        // The box, drawn again, stays under the menu.
        s.put(LEFT, "chat", panel_of("> hel"));
        assert_eq!(s.settle(LEFT, false), None);
        // The menu closes: the box comes back with its keys and its typing.
        s.hold("peds", false);
        assert!(s.take(LEFT, "peds"));
        assert_eq!(s.settle(LEFT, false), Some(Change::Show(panel_of("> hel"))));
        assert!(!s.covered("chat") && s.others_typing("peds") && s.typing());
    }

    #[test]
    fn the_chat_box_opened_over_the_spawn_menu_gives_it_back() {
        // The spawn menu is open; T opens the chat box over it.
        let mut s = Shared::default();
        s.hold("peds", true);
        s.put(LEFT, "peds", panel_of("Spawn"));
        assert_eq!(s.settle(LEFT, true), Some(Change::Show(panel_of("Spawn"))));
        s.hold("chat", true);
        s.text.insert("chat".into());
        s.put(LEFT, "chat", panel_of("> "));
        assert_eq!(s.settle(LEFT, true), Some(Change::Show(panel_of("> "))));
        assert!(s.covered("peds") && !s.covered("chat") && s.typing());
        // Enter sends and closes the box; its lines stay up a while, under
        // the menu, which shows again with its keys.
        s.hold("chat", false);
        s.text.remove("chat");
        s.put(LEFT, "chat", panel_of("Me: hello"));
        assert_eq!(s.settle(LEFT, false), Some(Change::Show(panel_of("Spawn"))));
        assert!(!s.covered("peds") && !s.typing());
        // Holding the keys again is no new turn on top: the order stays.
        s.hold("peds", true);
        assert_eq!(s.capture, vec!["peds".to_owned()]);
    }
}
