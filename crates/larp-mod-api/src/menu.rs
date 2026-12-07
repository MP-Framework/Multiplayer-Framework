//! A ready menu for mods: built anew each tick from code (immediate mode),
//! drawn on the menu surface, driven by the keyboard or the first pad.
//!
//! ```ignore
//! let mut menu = Menu::new("Trainer");
//! let mut god = false;
//! let mut hour = 12;
//! m.on_tick(move || {
//!     menu.tick(&m, |ui| {
//!         if ui.button("Heal") { /* ... */ }
//!         ui.toggle("Invincible", &mut god);
//!         ui.number("Hour", &mut hour, 0, 23, 1);
//!         ui.submenu("World", |ui| {
//!             ui.info("Tick", ui.tick().to_string());
//!         });
//!     });
//! });
//! ```
//!
//! Keys: the menu's key (F6 unless [`Menu::key`] says) opens and closes it,
//! Up/Down move, Left/Right change a value, Enter acts, Backspace goes back
//! (and closes it at the top). Pad: right shoulder with d-pad left opens and
//! closes it, the d-pad moves and changes, A acts, B goes back. While it is
//! open the title gets no input ([`crate::Mod::capture_input`]).

use crate::panel::{Band, Panel, Surface, Tone};
use crate::{Mod, pad, vk};

/// Rows of items shown at once; more scroll.
const VISIBLE: usize = 14;
/// Ticks a direction is held before it repeats, and between repeats.
const REPEAT_AFTER: u32 = 18;
const REPEAT_EVERY: u32 = 4;

/// The menu's state between ticks.
pub struct Menu {
    title: String,
    columns: u16,
    key: u32,
    open: bool,
    /// The submenus open, by label, outermost first.
    path: Vec<String>,
    /// The cursor at each depth (`path.len() + 1` of them).
    cursor: Vec<usize>,
    held: (Option<Nav>, u32),
    captured: bool,
    /// A line under the items for a moment (the last action's result).
    status: Option<(String, Tone, u64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Nav {
    Up,
    Down,
    Left,
    Right,
}

/// This tick's input.
#[derive(Default, Clone, Copy)]
struct Input {
    up: bool,
    down: bool,
    left: bool,
    right: bool,
    confirm: bool,
    back: bool,
}

impl Menu {
    pub fn new(title: impl Into<String>) -> Self {
        Menu {
            title: title.into(),
            columns: 36,
            key: vk::F6,
            open: false,
            path: Vec::new(),
            cursor: vec![0],
            held: (None, 0),
            captured: false,
            status: None,
        }
    }

    /// The key that opens and closes the menu (a virtual-key code).
    pub fn key(mut self, virtual_key: u32) -> Self {
        self.key = virtual_key;
        self
    }

    /// The panel's width in characters (24 to 64).
    pub fn width(mut self, columns: u16) -> Self {
        self.columns = columns.clamp(24, 64);
        self
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set_open(&mut self, m: &Mod, open: bool) {
        if self.open == open {
            return;
        }
        self.open = open;
        if open {
            self.path.clear();
            self.cursor = vec![0];
        } else {
            m.hide_panel(Surface::Menu);
        }
        if self.captured != open {
            m.capture_input(open);
            self.captured = open;
        }
    }

    /// A line under the items for three seconds.
    pub fn status(&mut self, m: &Mod, text: impl Into<String>, tone: Tone) {
        self.status = Some((text.into(), tone, m.tick_count() + 180));
    }

    /// Reads the input, runs `build` (which declares the items), and shows
    /// the menu. Call once a tick; `build` runs only while it is open, and a
    /// second time (with no input) on a tick that enters or leaves a
    /// submenu, so the new level shows at once.
    pub fn tick(&mut self, m: &Mod, mut build: impl FnMut(&mut Ui)) {
        let toggle = m.key_pressed(self.key) || (m.pad_down(pad::RIGHT_SHOULDER) && m.pad_pressed(pad::LEFT));
        if toggle {
            let open = !self.open;
            self.set_open(m, open);
            if open {
                // The press that opened it moves nothing.
                self.held = (None, 0);
            }
        }
        if !self.open {
            return;
        }
        let input = if toggle { Input::default() } else { self.input(m) };
        let depth = self.path.len();
        let cursor = self.cursor.get(depth).copied().unwrap_or(0);
        let mut ui = Ui { m, input, path: &self.path, level: 0, cursor, index: 0, rows: Vec::new(), enter: None, close: false, status: None };
        build(&mut ui);
        let Ui { index: count, rows, enter, close, status, .. } = ui;
        if let Some(s) = status {
            self.status = Some((s.0, s.1, m.tick_count() + 180));
        }
        if close {
            self.set_open(m, false);
            return;
        }
        // Move the cursor, go into a submenu, or back out of one.
        let (mut cursor, mut rows) = (cursor, rows);
        if count > 0 {
            if input.up {
                cursor = (cursor + count - 1) % count;
            }
            if input.down {
                cursor = (cursor + 1) % count;
            }
            cursor = cursor.min(count - 1);
        }
        self.cursor.resize(depth + 1, 0);
        self.cursor[depth] = cursor;
        let moved = if let Some(label) = enter {
            self.path.push(label);
            self.cursor.push(0);
            true
        } else if input.back {
            if self.path.pop().is_some() {
                self.cursor.pop();
                true
            } else {
                self.set_open(m, false);
                return;
            }
        } else {
            false
        };
        if moved {
            let depth = self.path.len();
            let at = self.cursor.get(depth).copied().unwrap_or(0);
            let mut ui = Ui { m, input: Input::default(), path: &self.path, level: 0, cursor: at, index: 0, rows: Vec::new(), enter: None, close: false, status: None };
            build(&mut ui);
            let count = ui.index;
            rows = ui.rows;
            cursor = at.min(count.saturating_sub(1));
        }
        m.show_panel(Surface::Menu, &self.panel(m, rows, cursor));
    }

    fn input(&mut self, m: &Mod) -> Input {
        let p = m.pad().unwrap_or_default();
        let held_now = |k: u32, b: u32, stick: bool| m.key_down(k) || p.buttons & b != 0 || stick;
        let directions = [
            (Nav::Up, held_now(vk::UP, pad::UP, p.left_y > 0.6)),
            (Nav::Down, held_now(vk::DOWN, pad::DOWN, p.left_y < -0.6)),
            (Nav::Left, held_now(vk::LEFT, pad::LEFT, p.left_x < -0.6)),
            (Nav::Right, held_now(vk::RIGHT, pad::RIGHT, p.left_x > 0.6)),
        ];
        let now = directions.iter().find(|(_, on)| *on).map(|(d, _)| *d);
        // A direction acts when it goes down, then repeats while held.
        let act = match (now, self.held.0) {
            (Some(d), Some(was)) if d == was => {
                self.held.1 += 1;
                let n = self.held.1;
                (n >= REPEAT_AFTER && (n - REPEAT_AFTER).is_multiple_of(REPEAT_EVERY)).then_some(d)
            }
            (Some(d), _) => {
                self.held = (Some(d), 0);
                Some(d)
            }
            (None, _) => {
                self.held = (None, 0);
                None
            }
        };
        Input {
            up: act == Some(Nav::Up),
            down: act == Some(Nav::Down),
            left: act == Some(Nav::Left),
            right: act == Some(Nav::Right),
            confirm: m.key_pressed(vk::ENTER) || m.pad_pressed(pad::A),
            back: m.key_pressed(vk::BACK) || m.pad_pressed(pad::B),
        }
    }

    fn panel(&mut self, m: &Mod, rows: Vec<ItemRow>, cursor: usize) -> Panel {
        let w = self.columns;
        let mut p = Panel::new(w);
        let crumbs = if self.path.is_empty() { self.title.clone() } else { format!("{} > {}", self.title, self.path.join(" > ")) };
        let crumbs: String = if crumbs.chars().count() > w as usize {
            let skip = crumbs.chars().count() - (w as usize - 3);
            format!("...{}", crumbs.chars().skip(skip).collect::<String>())
        } else {
            crumbs
        };
        p.title(crumbs);
        // The selectable rows, scrolled so the cursor shows.
        let selectable: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.selectable).map(|(i, _)| i).collect();
        let at = selectable.get(cursor).copied().unwrap_or(0);
        let first = if rows.len() <= VISIBLE { 0 } else { at.saturating_sub(VISIBLE / 2).min(rows.len() - VISIBLE) };
        let last = (first + VISIBLE).min(rows.len());
        if first > 0 {
            p.text(format!("  ^ {} more", first), Tone::Dim);
        }
        for (i, r) in rows.iter().enumerate().take(last).skip(first) {
            if r.rule {
                p.rule();
                continue;
            }
            let selected = r.selectable && i == at;
            let band = if selected { Band::Selected } else { Band::Plain };
            let label_tone = if !r.selectable { Tone::Dim } else if selected { Tone::Heading } else { Tone::Text };
            let mut spans = vec![(1, r.label.clone(), label_tone)];
            if !r.value.is_empty() {
                let at = w.saturating_sub(r.value.chars().count() as u16 + 1);
                spans.push((at, r.value.clone(), r.tone));
            }
            p.row(band, spans);
        }
        if last < rows.len() {
            p.text(format!("  v {} more", rows.len() - last), Tone::Dim);
        }
        if rows.is_empty() {
            p.text(" (empty)", Tone::Dim);
        }
        if let Some((text, tone, until)) = &self.status {
            if m.tick_count() < *until {
                p.rule();
                p.text(format!(" {text}"), *tone);
            } else {
                self.status = None;
            }
        }
        p.rule();
        p.text(" Enter ok  Bksp back  </> change", Tone::Dim);
        p
    }
}

struct ItemRow {
    label: String,
    value: String,
    tone: Tone,
    selectable: bool,
    rule: bool,
}

/// The items of the menu as `build` declares them, this tick.
pub struct Ui<'a> {
    m: &'a Mod,
    input: Input,
    path: &'a [String],
    /// The depth of the items being declared now.
    level: usize,
    /// The cursor at the depth shown.
    cursor: usize,
    /// Selectable items declared so far at the depth shown.
    index: usize,
    rows: Vec<ItemRow>,
    enter: Option<String>,
    close: bool,
    status: Option<(String, Tone)>,
}

impl Ui<'_> {
    /// The mod, to call natives from an item.
    pub fn m(&self) -> &Mod {
        self.m
    }

    pub fn tick(&self) -> u64 {
        self.m.tick_count()
    }

    /// Whether items declared now are the ones shown.
    fn shown(&self) -> bool {
        self.level == self.path.len()
    }

    /// Declares a selectable row; whether the cursor is on it.
    fn item(&mut self, label: &str, value: String, tone: Tone) -> bool {
        if !self.shown() {
            return false;
        }
        let on = self.index == self.cursor;
        self.index += 1;
        self.rows.push(ItemRow { label: label.to_owned(), value, tone, selectable: true, rule: false });
        on
    }

    /// The value shown on the row declared last (after it changed).
    fn revalue(&mut self, value: String, tone: Tone) {
        if let Some(r) = self.rows.last_mut() {
            r.value = value;
            r.tone = tone;
        }
    }

    /// An item that acts: true on the tick it is chosen.
    pub fn button(&mut self, label: &str) -> bool {
        self.item(label, String::new(), Tone::Text) && self.input.confirm
    }

    /// An item that acts, with a value shown beside it.
    pub fn button_with(&mut self, label: &str, value: impl Into<String>) -> bool {
        self.item(label, value.into(), Tone::Value) && self.input.confirm
    }

    /// An on/off item; true on the tick it changes.
    pub fn toggle(&mut self, label: &str, on: &mut bool) -> bool {
        let (text, tone) = if *on { ("ON", Tone::Good) } else { ("off", Tone::Dim) };
        let sel = self.item(label, text.to_owned(), tone);
        if sel && (self.input.confirm || self.input.left || self.input.right) {
            *on = !*on;
            let (text, tone) = if *on { ("ON", Tone::Good) } else { ("off", Tone::Dim) };
            self.revalue(text.to_owned(), tone);
            return true;
        }
        false
    }

    /// A whole number changed by Left/Right in `step`s within `min..=max`
    /// (wrapping); true on the tick it changes.
    pub fn number(&mut self, label: &str, value: &mut i32, min: i32, max: i32, step: i32) -> bool {
        let sel = self.item(label, format!("< {value} >"), Tone::Value);
        if !sel || !(self.input.left || self.input.right) {
            return false;
        }
        let step = step.max(1);
        let next = if self.input.right { value.saturating_add(step) } else { value.saturating_sub(step) };
        *value = if next > max { min } else if next < min { max } else { next };
        self.revalue(format!("< {value} >"), Tone::Value);
        true
    }

    /// A fractional number changed by Left/Right; true when it changes.
    pub fn float(&mut self, label: &str, value: &mut f32, min: f32, max: f32, step: f32) -> bool {
        let sel = self.item(label, format!("< {value:.2} >"), Tone::Value);
        if !sel || !(self.input.left || self.input.right) {
            return false;
        }
        *value = (if self.input.right { *value + step } else { *value - step }).clamp(min, max);
        self.revalue(format!("< {value:.2} >"), Tone::Value);
        true
    }

    /// One of `options`, changed by Left/Right; true when it changes.
    pub fn choice(&mut self, label: &str, index: &mut usize, options: &[&str]) -> bool {
        if options.is_empty() {
            return false;
        }
        *index = (*index).min(options.len() - 1);
        let sel = self.item(label, format!("< {} >", options[*index]), Tone::Value);
        if !sel || !(self.input.left || self.input.right) {
            return false;
        }
        *index = if self.input.right { (*index + 1) % options.len() } else { (*index + options.len() - 1) % options.len() };
        self.revalue(format!("< {} >", options[*index]), Tone::Value);
        true
    }

    /// A line that cannot be chosen: a label and its value.
    pub fn info(&mut self, label: &str, value: impl Into<String>) {
        if self.shown() {
            self.rows.push(ItemRow { label: label.to_owned(), value: value.into(), tone: Tone::Value, selectable: false, rule: false });
        }
    }

    /// A line across, between groups of items.
    pub fn separator(&mut self) {
        if self.shown() {
            self.rows.push(ItemRow { label: String::new(), value: String::new(), tone: Tone::Dim, selectable: false, rule: true });
        }
    }

    /// An item that opens a submenu, whose items `build` declares.
    pub fn submenu(&mut self, label: &str, build: impl FnOnce(&mut Ui)) {
        if self.shown() {
            if self.item(label, ">".to_owned(), Tone::Dim) && (self.input.confirm || self.input.right) {
                self.enter = Some(label.to_owned());
            }
            return;
        }
        if self.path.get(self.level).is_some_and(|p| p == label) {
            self.level += 1;
            build(self);
            self.level -= 1;
        }
    }

    /// Closes the menu after this tick.
    pub fn close(&mut self) {
        self.close = true;
    }

    /// A line under the items for three seconds (an action's result).
    pub fn status(&mut self, text: impl Into<String>, tone: Tone) {
        self.status = Some((text.into(), tone));
    }
}

#[cfg(test)]
mod tests {
    //! The menu against a fake larp: keys set per tick, panels recorded.
    use std::cell::RefCell;
    use std::ffi::{CStr, c_char, c_void};

    use super::*;
    use crate::{Api, CommandFn, RawPad, RawRow, TickFn, VERSION};

    #[derive(Default)]
    struct Fake {
        pressed: Vec<u32>,
        tick: u64,
        captured: bool,
        /// The menu surface's rows as text, or none when hidden.
        shown: Option<Vec<String>>,
    }

    thread_local! {
        static FAKE: RefCell<Fake> = RefCell::new(Fake::default());
    }

    extern "C" fn log(_: *const c_char, _: *const c_char) {}
    extern "C" fn on_tick(_: TickFn, _: *mut c_void) {}
    extern "C" fn invoke(_: u64, _: *const u64, _: u32, _: *mut u64) -> bool {
        false
    }
    extern "C" fn key_pressed(vk: u32) -> bool {
        FAKE.with(|f| f.borrow().pressed.contains(&vk))
    }
    /// Keys are down only on the tick they are pressed.
    extern "C" fn key_down(vk: u32) -> bool {
        key_pressed(vk)
    }
    extern "C" fn native_exists(_: u64) -> bool {
        true
    }
    extern "C" fn tick_count() -> u64 {
        FAKE.with(|f| f.borrow().tick)
    }
    extern "C" fn on_command(_: *const c_char, _: CommandFn, _: *mut c_void) {}
    extern "C" fn reply(_: *const c_char) {}
    extern "C" fn show_panel(surface: u32, _: u16, rows: *const RawRow, count: u32) -> bool {
        assert_eq!(surface, 0);
        // SAFETY: the menu's rows, as the ABI has them.
        let rows = unsafe { std::slice::from_raw_parts(rows, count as usize) };
        let text = rows
            .iter()
            .map(|r| {
                let spans = unsafe { std::slice::from_raw_parts(r.spans, r.span_count as usize) };
                let words: Vec<String> =
                    spans.iter().map(|s| unsafe { CStr::from_ptr(s.text) }.to_string_lossy().trim().to_owned()).collect();
                format!("{}{}", if r.band == 2 { "> " } else { "" }, words.join(" "))
            })
            .collect();
        FAKE.with(|f| f.borrow_mut().shown = Some(text));
        true
    }
    extern "C" fn hide_panel(_: u32) {
        FAKE.with(|f| f.borrow_mut().shown = None);
    }
    extern "C" fn notify(_: *const c_char, _: u32) {}
    extern "C" fn capture_input(on: bool) {
        FAKE.with(|f| f.borrow_mut().captured = on);
    }
    extern "C" fn pad(_: *mut RawPad) -> bool {
        false
    }
    extern "C" fn pad_pressed(_: u32) -> bool {
        false
    }
    extern "C" fn data_dir() -> *const c_char {
        c".".as_ptr()
    }
    extern "C" fn on_unload(_: TickFn, _: *mut c_void) {}
    extern "C" fn seconds() -> f64 {
        0.0
    }

    extern "C" fn on_script_start(_: crate::ScriptStartFn, _: *mut c_void) {}
    extern "C" fn bare_content(_: bool) {}
    extern "C" fn want_text(_: bool) {}
    extern "C" fn typed(_: *mut u32, _: u32) -> u32 {
        0
    }

    static API: Api = Api {
        size: std::mem::size_of::<Api>() as u32,
        version: VERSION,
        log,
        on_tick,
        invoke,
        key_pressed,
        key_down,
        native_exists,
        tick_count,
        on_command,
        reply,
        show_panel,
        hide_panel,
        notify,
        capture_input,
        pad,
        pad_pressed,
        data_dir,
        on_unload,
        seconds,
        on_script_start,
        bare_content,
        want_text,
        typed,
    };

    /// Runs one tick with `keys` pressed; returns the menu's rows.
    fn tick(m: &Mod, menu: &mut Menu, keys: &[u32], state: &mut (bool, i32, u32)) -> Option<Vec<String>> {
        FAKE.with(|f| {
            let mut f = f.borrow_mut();
            f.pressed = keys.to_vec();
            f.tick += 1;
        });
        menu.tick(m, |ui| {
            if ui.button("Heal") {
                state.2 += 1;
            }
            ui.toggle("God", &mut state.0);
            ui.submenu("World", |ui| {
                ui.info("Time", "12:00");
                ui.number("Hour", &mut state.1, 0, 23, 1);
            });
        });
        FAKE.with(|f| f.borrow().shown.clone())
    }

    fn selected(rows: &[String]) -> &str {
        rows.iter().find(|r| r.starts_with("> ")).map(String::as_str).unwrap_or("")
    }

    #[test]
    fn opens_moves_acts_and_nests() {
        let m = Mod::new(&API, "test").unwrap();
        let mut menu = Menu::new("Test");
        let mut s = (false, 12, 0);
        assert!(tick(&m, &mut menu, &[], &mut s).is_none(), "closed until its key");

        let rows = tick(&m, &mut menu, &[vk::F6], &mut s).unwrap();
        assert!(FAKE.with(|f| f.borrow().captured), "open: input held");
        assert_eq!(rows[0], "Test");
        assert_eq!(selected(&rows), "> Heal");

        tick(&m, &mut menu, &[vk::ENTER], &mut s);
        assert_eq!(s.2, 1, "Enter acts on the button");

        let rows = tick(&m, &mut menu, &[vk::DOWN], &mut s).unwrap();
        assert_eq!(selected(&rows), "> God off");
        let rows = tick(&m, &mut menu, &[vk::ENTER], &mut s).unwrap();
        assert!(s.0);
        assert_eq!(selected(&rows), "> God ON");

        tick(&m, &mut menu, &[vk::DOWN], &mut s);
        let rows = tick(&m, &mut menu, &[vk::ENTER], &mut s).unwrap();
        assert_eq!(rows[0], "Test > World");
        // The info line is not selectable: the cursor is on Hour.
        assert_eq!(selected(&rows), "> Hour < 12 >");
        tick(&m, &mut menu, &[vk::RIGHT], &mut s);
        assert_eq!(s.1, 13);
        tick(&m, &mut menu, &[vk::LEFT], &mut s);
        // Released, then tapped again (held, it would wait to repeat).
        tick(&m, &mut menu, &[], &mut s);
        tick(&m, &mut menu, &[vk::LEFT], &mut s);
        assert_eq!(s.1, 11);

        let rows = tick(&m, &mut menu, &[vk::BACK], &mut s).unwrap();
        assert_eq!(rows[0], "Test");
        assert_eq!(selected(&rows), "> World >", "the cursor kept its place");

        assert!(tick(&m, &mut menu, &[vk::BACK], &mut s).is_none(), "Back at the top closes");
        assert!(!FAKE.with(|f| f.borrow().captured), "closed: input given back");
    }

    #[test]
    fn up_wraps_to_the_last_item() {
        let m = Mod::new(&API, "test").unwrap();
        let mut menu = Menu::new("Test");
        let mut s = (false, 0, 0);
        tick(&m, &mut menu, &[vk::F6], &mut s);
        let rows = tick(&m, &mut menu, &[vk::UP], &mut s).unwrap();
        assert_eq!(selected(&rows), "> World >");
    }
}
