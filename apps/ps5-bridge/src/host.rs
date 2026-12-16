// SPDX-License-Identifier: GPL-3.0-or-later
//! The server's client scripts, run on the laptop for the PS5 player.
//!
//! A SixM server sends every player its resources' client scripts (the chat
//! box, the player list, menus...). The PS5 can't run Luau, so the bridge
//! runs them here, in SixM's own sandbox (`sixm-script`: one VM per
//! resource, no files, no network, memory and time limits), with the same
//! rules as SixM's game client (`mods/sixm/src/resources.rs`):
//! - at the welcome the server names its resources with their hashes; one
//!   cached here (`resources-cache/<hash>.json`, checked against its hash)
//!   runs from the cache, else it is fetched;
//! - what the scripts ask for goes where the PS5 can show it: `ui.show` and
//!   `ui.notify` become SXB1 PANEL / NOTIFY messages the PS5 draws;
//!   `skin`/`teleport` become CMD messages;
//! - their keys come from the PS5's controller (PAD) and from typed text
//!   (TEXT: the companion page or the bridge's terminal).
//!
//! HTML pages (NUI) can't be drawn on the PS5: `SendNUIMessage` says no, and
//! SixM's resources then use their native panels (the chat box does). The
//! companion page (`companion.rs`) shows them on a phone or the laptop.
//! FiveM-style resources are not run yet (their natives need the game).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;

use larp_net::{Bundle, Client, Event, ResourceRef, View};
use mlua::{Table, Value, Variadic};
use sixm_script::{Json, Limits, Vm, to_json, to_lua};

/// A row of a panel: its band (0 plain, 1 title, 2 selected, 3 rule, 4 head)
/// and its spans (column, text, tone).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub band: u8,
    pub spans: Vec<(u16, String, Tone)>,
}

/// A colour: a named one, or RGB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    Named(u8), // 0 text, 1 heading, 2 dim, 3 value, 4 good, 5 warn, 6 accent, 7 red
    Rgb(u8, u8, u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub columns: u16,
    pub rows: Vec<Row>,
}

/// What the scripts asked of the PS5 this tick.
#[derive(Clone, Debug, PartialEq)]
pub enum ToPs5 {
    /// Surface 0 (left) or 1 (hud): the panel, or None to hide it.
    Panel(u8, Option<Panel>),
    Notify(String, u32),
    /// Play as another ped (model hash), or None: be yourself again.
    Skin(Option<u64>),
    Teleport([f32; 3]),
}

enum Out {
    Emit(String, Vec<Json>),
    Command(String),
    Execute(String),
}

#[derive(Default)]
struct Shared {
    me: Option<(u32, String)>,
    view: Option<View>,
    out: Vec<Out>,
    to_ps5: Vec<ToPs5>,
    /// Who shows on each surface.
    surfaces: [Option<String>; 2],
    /// Resources holding the keys (the game gets none while any does).
    capture: BTreeSet<String>,
    /// Resources asking for typed text, newest last: the newest gets it.
    text: Vec<String>,
    /// This tick's typed text (for the resource that has the typing).
    typed: String,
    /// Keys pressed this tick (names as `input.pressed` takes them), and held.
    pressed: BTreeSet<String>,
    down: BTreeSet<String>,
    /// PS5 pad buttons pressed this tick, and held (bits, PS layout).
    pad_pressed: u32,
    pad_down: u32,
    skin: Option<u64>,
}

impl Shared {
    fn typing(&self, who: &str) -> bool {
        self.text.last().is_some_and(|w| w == who)
    }
    fn others_typing(&self, who: &str) -> bool {
        !self.text.is_empty() && !self.typing(who)
    }
}

/// PS5 pad bits (the PS layout of the LDP1 packet / scePad): what the
/// SixM names mean. Xbox A = cross, B = circle, X = square, Y = triangle.
pub mod pad {
    pub const UP: u32 = 0x0010;
    pub const RIGHT: u32 = 0x0020;
    pub const DOWN: u32 = 0x0040;
    pub const LEFT: u32 = 0x0080;
    pub const L1: u32 = 0x0400;
    pub const R1: u32 = 0x0800;
    pub const TRIANGLE: u32 = 0x1000;
    pub const CIRCLE: u32 = 0x2000;
    pub const CROSS: u32 = 0x4000;
    pub const SQUARE: u32 = 0x8000;
    pub const OPTIONS: u32 = 0x0008;
    pub const TOUCHPAD: u32 = 0x100000;
}

fn pad_bits(name: &str) -> Option<(u32, u32)> {
    use pad::*;
    Some(match name {
        "a" => (CROSS, 0),
        "b" => (CIRCLE, 0),
        "x" => (SQUARE, 0),
        "y" => (TRIANGLE, 0),
        "up" => (UP, 0),
        "down" => (DOWN, 0),
        "left" => (LEFT, 0),
        "right" => (RIGHT, 0),
        "rb+up" => (UP, R1),
        "rb+down" => (DOWN, R1),
        "lb+left" => (LEFT, L1),
        "lb+right" => (RIGHT, L1),
        "lb" => (L1, 0),
        "rb" => (R1, 0),
        _ => return None,
    })
}

struct Running {
    vm: Vm,
    hash: String,
}

pub struct Host {
    running: BTreeMap<String, Running>,
    wanted: BTreeMap<String, String>,
    shared: Rc<RefCell<Shared>>,
    cache: PathBuf,
    /// Lines for the log / the companion page's console.
    pub lines: VecDeque<String>,
}

fn tone(v: &Value) -> Tone {
    match v {
        Value::String(s) => Tone::Named(match s.to_str().map(|s| s.to_owned()).unwrap_or_default().as_str() {
            "heading" => 1,
            "dim" => 2,
            "value" => 3,
            "good" => 4,
            "warn" => 5,
            "accent" => 6,
            "red" => 7,
            _ => 0,
        }),
        Value::Table(t) => {
            let c = |i: usize| t.raw_get::<f64>(i).unwrap_or(255.0).clamp(0.0, 255.0) as u8;
            Tone::Rgb(c(1), c(2), c(3))
        }
        _ => Tone::Named(0),
    }
}

fn surface(name: &str) -> mlua::Result<u8> {
    match name {
        "left" | "menu" => Ok(0),
        "hud" | "right" => Ok(1),
        _ => Err(mlua::Error::runtime(format!("no surface `{name}` (left or hud)"))),
    }
}

/// A script's rows as a panel (SixM's limits: 40 rows, 32 spans, 200 chars).
fn panel(columns: u16, rows: Table) -> mlua::Result<Panel> {
    let mut p = Panel { columns: columns.clamp(4, 120), rows: Vec::new() };
    for row in rows.sequence_values::<Table>().take(40) {
        let row = row?;
        let band = match row.raw_get::<Option<String>>("band")?.as_deref() {
            Some("title") => 1,
            Some("selected") => 2,
            Some("rule") => 3,
            Some("head") => 4,
            _ => 0,
        };
        let mut spans = Vec::new();
        if let Some(list) = row.raw_get::<Option<Table>>("spans")? {
            for span in list.sequence_values::<Table>().take(32) {
                let span = span?;
                let col = span.raw_get::<Option<f64>>(1)?.unwrap_or(0.0).clamp(0.0, 200.0) as u16;
                let text: String = span.raw_get::<Option<String>>(2)?.unwrap_or_default().chars().take(200).collect();
                spans.push((col, text, tone(&span.raw_get::<Value>(3)?)));
            }
        }
        p.rows.push(Row { band, spans });
    }
    Ok(p)
}

impl Host {
    pub fn new(cache: PathBuf) -> Host {
        Host { running: BTreeMap::new(), wanted: BTreeMap::new(), shared: Rc::default(), cache, lines: VecDeque::new() }
    }

    fn say(&mut self, text: String) {
        log!("resources: {text}");
        self.lines.push_back(text);
        while self.lines.len() > 200 {
            self.lines.pop_front();
        }
    }

    fn cache_path(&self, hash: &str) -> PathBuf {
        self.cache.join(format!("{hash}.json"))
    }

    fn cached(&self, r: &ResourceRef) -> Option<Bundle> {
        if r.hash.len() != 64 || !r.hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let b: Bundle = serde_json::from_str(&std::fs::read_to_string(self.cache_path(&r.hash)).ok()?).ok()?;
        (b.name == r.name && b.hash == r.hash && b.is_whole()).then_some(b)
    }

    fn keep(&self, b: &Bundle) {
        let _ = std::fs::create_dir_all(&self.cache);
        if let Ok(text) = serde_json::to_string(b) {
            let _ = std::fs::write(self.cache_path(&b.hash), text);
        }
    }

    /// Which resource shows on surface `k` now.
    pub fn owner(&self, k: u8) -> Option<String> {
        self.shared.borrow().surfaces[(k as usize).min(1)].clone()
    }

    pub fn running(&self) -> Vec<String> {
        self.running.keys().cloned().collect()
    }

    /// A network event (those for resources; the rest are ignored).
    pub fn event(&mut self, client: &Client, e: &Event) {
        match e {
            Event::Disconnected(_) | Event::Refused(_) => self.stop_all(),
            Event::Resources(list) => {
                let gone: Vec<String> = self.running.keys().filter(|n| !list.iter().any(|r| &r.name == *n)).cloned().collect();
                for n in gone {
                    self.stop(&n);
                }
                self.wanted.clear();
                for r in list {
                    self.want(client, r.clone());
                }
            }
            Event::Started(r) => self.want(client, r.clone()),
            Event::Stopped(name) => {
                self.wanted.remove(name);
                self.stop(name);
            }
            Event::Bundle(b) => {
                if self.wanted.get(&b.name) != Some(&b.hash) {
                    self.say(format!("{} came unasked (or changed since); dropped", b.name));
                    return;
                }
                if !b.is_whole() {
                    self.say(format!("resource {}: its files don't match their hash; not run", b.name));
                    return;
                }
                self.wanted.remove(&b.name);
                self.keep(b);
                self.start(b.clone());
            }
            Event::Script { name, args } => {
                let mut errs = Vec::new();
                for (rname, r) in &self.running {
                    if r.vm.listens(name) {
                        errs.extend(r.vm.fire_net(name, None, args).into_iter().map(|e| format!("[{rname}] {e}")));
                    }
                }
                for e in errs {
                    self.say(e);
                }
            }
            Event::Notice(text) => self.fire_all("server_notice", &[Json::from(text.clone())]),
            Event::Joined(p) => self.fire_all("player_joined", &[serde_json::json!({"id": p.id, "name": p.name})]),
            Event::Left(id) => {
                let name = self.shared.borrow().view.as_ref().and_then(|v| v.players.get(id).map(|p| p.name.clone()));
                self.fire_all("player_left", &[serde_json::json!({"id": id, "name": name})]);
            }
            _ => {}
        }
    }

    fn fire_all(&mut self, event: &str, args: &[Json]) {
        let mut errs = Vec::new();
        for (name, r) in &self.running {
            errs.extend(r.vm.fire(event, args).into_iter().map(|e| format!("[{name}] {e}")));
        }
        for e in errs {
            self.say(e);
        }
    }

    fn want(&mut self, client: &Client, r: ResourceRef) {
        if self.running.get(&r.name).is_some_and(|x| x.hash == r.hash) {
            return;
        }
        match self.cached(&r) {
            Some(b) => self.start(b),
            None => {
                self.wanted.insert(r.name.clone(), r.hash.clone());
                client.fetch(&r.name);
            }
        }
    }

    pub fn stop_all(&mut self) {
        for n in self.running() {
            self.stop(&n);
        }
        self.wanted.clear();
    }

    fn stop(&mut self, name: &str) {
        let Some(r) = self.running.remove(name) else { return };
        if name == "voice" {
            crate::voice::WIDEBAND.store(false, std::sync::atomic::Ordering::Release);
        }
        let errs = r.vm.fire("resource_stopping", &[]);
        for e in errs {
            self.say(format!("[{name}] {e}"));
        }
        {
            let mut s = self.shared.borrow_mut();
            s.capture.remove(name);
            s.text.retain(|w| w != name);
            for k in 0..2u8 {
                if s.surfaces[k as usize].as_deref() == Some(name) {
                    s.surfaces[k as usize] = None;
                    s.to_ps5.push(ToPs5::Panel(k, None));
                }
            }
        }
        self.say(format!("resource {name} stopped"));
    }

    fn start(&mut self, b: Bundle) {
        let name = b.name.clone();
        self.stop(&name);
        if b.files.contains_key(sixm_script::fivem::INDEX) {
            self.say(format!("resource {name}: a FiveM resource; not run on the PS5 yet (its natives need the game)"));
            return;
        }
        let made = (|| -> Result<Vm, String> {
            let channel = name.clone();
            let vm = Vm::new(&name, Limits::CLIENT, move |l| log!("[{channel}] {l}"))?;
            self.api(&vm, &b)?;
            for path in &b.scripts {
                let source = b.files.get(path).ok_or_else(|| format!("{path}: not sent"))?;
                vm.load(path, source).map_err(|e| format!("{path}: {e}"))?;
            }
            Ok(vm)
        })();
        match made {
            Ok(vm) => {
                let errs = vm.fire("resource_started", &[Json::from(name.clone())]);
                self.running.insert(name.clone(), Running { vm, hash: b.hash.clone() });
                for e in errs {
                    self.say(format!("[{name}] {e}"));
                }
                self.say(format!("resource {name} running ({})", &b.hash[..8.min(b.hash.len())]));
            }
            Err(e) => self.say(format!("resource {name} not run: {e}")),
        }
    }

    /// The functions SixM gives client scripts, aimed at the PS5.
    fn api(&self, vm: &Vm, b: &Bundle) -> Result<(), String> {
        let name = b.name.clone();
        vm.function("", "IsTitleOverlayOpen", |_, ()| Ok(false))?;
        if name == "voice" {
            vm.function("voice", "wideband", |_, ()| {
                crate::voice::WIDEBAND.store(true, std::sync::atomic::Ordering::Release);
                Ok(())
            })?;
        }
        // No HTML on the PS5: resources fall back to their native panels.
        vm.function("", "IsNuiReady", |_, ()| Ok(false))?;
        vm.function("", "IsNuiFocused", |_, ()| Ok(false))?;
        vm.function("", "SendNUIMessage", |_, _: Value| Ok((false, Some("no page on the PS5".to_string()))))?;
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

        let (shared, owner) = (self.shared.clone(), name.clone());
        vm.function("ui", "show", move |_, (surf, columns, rows): (String, u16, Table)| {
            let k = surface(&surf)?;
            let p = panel(columns, rows)?;
            let mut s = shared.borrow_mut();
            s.surfaces[k as usize] = Some(owner.clone());
            s.to_ps5.push(ToPs5::Panel(k, Some(p)));
            Ok(true)
        })?;
        let (shared, owner) = (self.shared.clone(), name.clone());
        vm.function("ui", "hide", move |_, surf: String| {
            let k = surface(&surf)?;
            let mut s = shared.borrow_mut();
            if s.surfaces[k as usize].as_deref() == Some(owner.as_str()) {
                s.surfaces[k as usize] = None;
                s.to_ps5.push(ToPs5::Panel(k, None));
            }
            Ok(())
        })?;
        let shared = self.shared.clone();
        vm.function("ui", "notify", move |_, (text, ms): (String, Option<u32>)| {
            shared.borrow_mut().to_ps5.push(ToPs5::Notify(text.chars().take(300).collect(), ms.unwrap_or(4000).clamp(500, 15_000)));
            Ok(())
        })?;

        let (shared, owner) = (self.shared.clone(), name.clone());
        vm.function("input", "capture", move |_, on: bool| {
            let mut s = shared.borrow_mut();
            if on { s.capture.insert(owner.clone()); } else { s.capture.remove(&owner); }
            Ok(())
        })?;
        let (shared, owner) = (self.shared.clone(), name.clone());
        vm.function("input", "text", move |_, on: bool| {
            let mut s = shared.borrow_mut();
            s.text.retain(|w| w != &owner);
            if on {
                s.text.push(owner.clone());
                s.capture.insert(owner.clone());
            }
            Ok(())
        })?;
        let (shared, owner) = (self.shared.clone(), name.clone());
        vm.function("input", "typed", move |_, ()| {
            let mut s = shared.borrow_mut();
            Ok(if s.typing(&owner) { std::mem::take(&mut s.typed) } else { String::new() })
        })?;
        let (shared, owner) = (self.shared.clone(), name.clone());
        vm.function("input", "pressed", move |_, k: String| {
            let s = shared.borrow();
            Ok(!s.others_typing(&owner) && s.pressed.contains(&k.to_ascii_lowercase()))
        })?;
        let (shared, owner) = (self.shared.clone(), name.clone());
        vm.function("input", "down", move |_, k: String| {
            let s = shared.borrow();
            Ok(!s.others_typing(&owner) && s.down.contains(&k.to_ascii_lowercase()))
        })?;
        let (shared, owner) = (self.shared.clone(), name.clone());
        vm.function("input", "pad_pressed", move |_, b: String| {
            let s = shared.borrow();
            Ok(!s.others_typing(&owner)
                && pad_bits(&b).is_some_and(|(bit, held)| s.pad_pressed & bit != 0 && s.pad_down & held == held))
        })?;
        vm.function("input", "has_key", |_, _: String| Ok(true))?;
        let shared = self.shared.clone();
        vm.function("input", "overlay_busy", move |_, ()| Ok(!shared.borrow().capture.is_empty()))?;

        let shared = self.shared.clone();
        vm.function("", "roster_session", move |lua, ()| {
            let s = shared.borrow();
            let latency = s.view.as_ref().and_then(|v| v.server_rtt).map(|r| r.as_millis().min(99_999) as u32);
            to_lua(lua, &serde_json::json!({ "mode": "free", "latency": latency }))
        })?;
        let shared = self.shared.clone();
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
        let shared = self.shared.clone();
        vm.function("", "player", move |lua, id: u32| {
            let s = shared.borrow();
            let pos = |p: [f32; 3]| serde_json::json!({"x": p[0], "y": p[1], "z": p[2]});
            let v = s.view.as_ref();
            let j = match &s.me {
                // our own place: the state the PS5 sent last
                Some((me, name)) if *me == id => Some(serde_json::json!({"id": id, "name": name,
                    "pos": v.and_then(|v| v.states.get(&id)).map(|(st, _)| pos(st.pos))})),
                _ => v.and_then(|v| v.players.get(&id).map(|p| serde_json::json!({"id": id, "name": p.name,
                    "pos": v.states.get(&id).map(|(st, _)| pos(st.pos))}))),
            };
            match j { Some(j) => to_lua(lua, &j), None => Ok(Value::Nil) }
        })?;
        let shared = self.shared.clone();
        vm.function("skin", "set", move |_, model: String| {
            let model = u64::from_str_radix(model.trim_start_matches("0x"), 16).map_err(|_| mlua::Error::runtime("not a model hash"))?;
            let mut s = shared.borrow_mut();
            s.skin = Some(model);
            s.to_ps5.push(ToPs5::Skin(Some(model)));
            Ok(())
        })?;
        let shared = self.shared.clone();
        vm.function("skin", "reset", move |_, ()| {
            let mut s = shared.borrow_mut();
            s.skin = None;
            s.to_ps5.push(ToPs5::Skin(None));
            Ok(())
        })?;
        let shared = self.shared.clone();
        vm.function("skin", "current", move |_, ()| Ok(shared.borrow().skin.map(|m| format!("{m:016x}"))))?;
        let shared = self.shared.clone();
        vm.function("teleport", "to", move |_, (x, y, z): (f32, f32, f32)| {
            if ![x, y, z].iter().all(|v| v.is_finite() && v.abs() < 100_000.0) {
                return Err(mlua::Error::runtime("not a place"));
            }
            shared.borrow_mut().to_ps5.push(ToPs5::Teleport([x, y, z]));
            Ok(())
        })?;
        vm.function("teleport", "busy", |_, ()| Ok(false))?;
        let files = b.files.clone();
        vm.function("files", "read", move |_, path: String| Ok(files.get(&path).cloned()))?;
        vm.set("CLIENT", true)?;
        Ok(())
    }

    /// Typed text for the resource with the typing ("\r" Enter, "\u{8}"
    /// Backspace, "\u{1b}" Escape), and named key presses.
    pub fn type_text(&mut self, text: &str) {
        self.shared.borrow_mut().typed.push_str(text);
    }
    pub fn press_key(&mut self, key: &str) {
        self.shared.borrow_mut().pressed.insert(key.to_ascii_lowercase());
    }
    /// Whether a resource holds the keys / wants typing (the PS5 then keeps its
    /// controller out of the game while a box is open).
    pub fn capturing(&self) -> bool {
        !self.shared.borrow().capture.is_empty()
    }
    pub fn texting(&self) -> bool {
        !self.shared.borrow().text.is_empty()
    }

    /// Once a tick: the scripts run with this tick's pad and view, then what
    /// they asked goes to the server; returns what goes to the PS5.
    pub fn tick(&mut self, client: &Client, view: &View, name: &str, pad_pressed: u32, pad_down: u32) -> Vec<ToPs5> {
        {
            let mut s = self.shared.borrow_mut();
            s.me = view.id.map(|id| (id, name.to_owned()));
            s.view = Some(view.clone());
            s.pad_pressed = pad_pressed;
            s.pad_down = pad_down;
        }
        let mut errs = Vec::new();
        for (rname, r) in &self.running {
            let mut e = r.vm.fire("tick", &[]);
            e.extend(r.vm.tick());
            errs.extend(e.into_iter().map(|e| format!("[{rname}] {e}")));
        }
        for e in errs {
            self.say(e);
        }
        self.flush(client);
        let mut s = self.shared.borrow_mut();
        s.pressed.clear();
        // Text no resource took this tick is dropped, as in SixM.
        s.typed.clear();
        std::mem::take(&mut s.to_ps5)
    }

    fn flush(&mut self, client: &Client) {
        for _ in 0..4 {
            let out = std::mem::take(&mut self.shared.borrow_mut().out);
            if out.is_empty() {
                break;
            }
            for o in out {
                match o {
                    Out::Emit(name, args) => client.emit(&name, args),
                    Out::Command(line) => client.command(&line),
                    Out::Execute(line) => self.execute(&line),
                }
            }
        }
    }

    /// A command line: a client resource's command, else the server's.
    pub fn execute(&mut self, line: &str) {
        let line = line.trim().trim_start_matches('/');
        let mut words = line.split_whitespace();
        let Some(cmd) = words.next() else { return };
        let args: Vec<String> = words.map(str::to_owned).collect();
        let me = self.shared.borrow().me.as_ref().map_or(0, |(id, _)| *id);
        let mut err = None;
        for (rname, r) in &self.running {
            match r.vm.command(cmd, me, &args, line) {
                None => continue,
                Some(Err(e)) => err = Some(format!("[{rname}] /{cmd}: {e}")),
                Some(Ok(())) => {}
            }
            if let Some(e) = err {
                self.say(e);
            }
            return;
        }
        self.shared.borrow_mut().out.push(Out::Command(line.to_owned()));
    }
}
