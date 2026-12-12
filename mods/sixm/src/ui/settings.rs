//! The settings: what each key and pad button does, voice chat, and the
//! interface's size. A key is chosen by clicking its binding and pressing
//! the key; a pad button from a list. Changes are saved at once (`keys`,
//! `voice`).

use std::ops::RangeInclusive;
use std::path::Path;

use larp_mod_api::Mod;
use sixm_egui::egui::{self, RichText};

use super::browser::{self, DIM, GOOD, PINK, RED, WARN, panel, region};
use super::store;
use crate::keys::Setting;
use crate::voice::{LEVEL_STEP, MIC_LEVELS, OUTPUT_LEVELS, Preferences};

/// What `menu` knows this frame.
pub struct View<'a> {
    pub rows: &'a [Setting],
    pub pads: &'a [(u32, String)],
    /// The last change's answer: what moved, or why it could not be made.
    pub note: Option<(&'a str, bool)>,
    /// The pad this frame: back.
    pub back: bool,
    pub voice: Voice,
}

/// Voice chat's settings as they are now.
pub struct Voice {
    pub now: Preferences,
    pub defaults: Preferences,
    /// Whether the server joined runs voice chat.
    pub running: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Bind the action with this id to the key or button `value`.
    Set {
        id: &'static str,
        pad: bool,
        value: u32,
    },
    /// Every binding back to its default.
    Reset,
    /// Voice chat's settings changed to these.
    Voice(Preferences),
    /// Back to the server browser.
    Back,
}

#[derive(Default)]
pub struct State {
    /// The action waiting for a key, and when the wait began.
    waiting: Option<(&'static str, f64)>,
    /// The last key pressed for it cannot be used: it waits for another.
    refused: bool,
    /// Asked to be sure before resetting everything.
    confirm_reset: bool,
    /// Voice levels while a slider is being dragged: saved once let go.
    voice: Option<Preferences>,
}

/// A level slider; whether it moved, and whether the change is done (let
/// go, or made with a click or a key).
fn level(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut u16,
    levels: RangeInclusive<u16>,
    on: bool,
) -> (bool, bool) {
    ui.horizontal(|ui| {
        ui.add_sized([110.0, 18.0], egui::Label::new(label));
        let slider = egui::Slider::new(value, levels)
            .step_by(f64::from(LEVEL_STEP))
            .suffix("%");
        let r = ui.add_enabled(on, slider);
        (r.changed(), r.drag_stopped() || r.changed() && !r.dragged())
    })
    .inner
}

/// Mouse buttons and Escape never become a binding from a press here:
/// Escape stops the choice, and the mouse is what clicked.
const NOT_CHOSEN: [u32; 3] = [0x01, 0x02, 0x1B];

/// The first key pressed since the last frame, for the action waiting
/// (`id`), or the mouse button held where it can have one.
pub fn pressed_key(m: &Mod, id: &str) -> Option<u32> {
    if m.key_pressed(0x1B) {
        return Some(0x1B);
    }
    if let Some(button) = crate::keys::mouse_held(id) {
        return Some(button);
    }
    (0x03..=0xFE)
        .filter(|k| !NOT_CHOSEN.contains(k))
        // Shift, Ctrl and Alt of either side, as some runners report them
        // beside the left or right one: that one is meant.
        .filter(|k| !(0x10..=0x12).contains(k))
        .find(|&k| m.key_pressed(k))
}

impl State {
    /// The action waiting for a key.
    pub fn waiting(&self) -> Option<&'static str> {
        self.waiting.map(|(id, _)| id)
    }

    pub fn cancel(&mut self) {
        self.waiting = None;
        self.refused = false;
        self.confirm_reset = false;
        self.voice = None;
    }

    /// Voice chat: on or off, noise suppression, and the microphone's and
    /// headphones' levels.
    fn voice(
        &mut self,
        ui: &mut egui::Ui,
        voice: &Voice,
        talk: Option<&str>,
        actions: &mut Vec<Action>,
    ) {
        ui.label(RichText::new("Voice chat").strong().color(PINK));
        let mut p = self.voice.unwrap_or(voice.now);
        let (mut moved, mut done) = (false, false);
        ui.horizontal(|ui| {
            done |= ui.checkbox(&mut p.enabled, "Voice chat on").changed();
            done |= ui
                .add_enabled(
                    p.enabled,
                    egui::Checkbox::new(&mut p.noise_suppression, "Noise suppression"),
                )
                .on_hover_text("Quietens fans, keyboards and other noise around you")
                .changed();
            if p != voice.defaults && ui.small_button("Defaults").clicked() {
                p = voice.defaults;
                done = true;
            }
        });
        for (label, value, levels) in [
            ("Microphone", &mut p.mic, MIC_LEVELS),
            ("Headphones", &mut p.output, OUTPUT_LEVELS),
        ] {
            let (m, d) = level(ui, label, value, levels, p.enabled);
            (moved, done) = (moved || m, done || d);
        }
        let said = match (voice.running, talk) {
            (false, _) => {
                "This server has no voice chat. These settings are kept for servers that do."
                    .to_owned()
            }
            (true, Some(key)) if !key.is_empty() => {
                format!("Hold {key} to talk. Its key is under Shortcuts.")
            }
            (true, _) => "Push to talk has no key: give it one under Shortcuts.".to_owned(),
        };
        ui.label(RichText::new(said).small().color(DIM));
        if done {
            self.voice = None;
            if p != voice.now {
                actions.push(Action::Voice(p));
            }
        } else if moved {
            self.voice = Some(p);
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        view: &View,
        sizes: &mut browser::State,
        dir: &Path,
        pressed: Option<u32>,
        actions: &mut Vec<Action>,
    ) {
        let now = ui.input(|i| i.time);
        // The key pressed goes to the action waiting; Escape stops waiting.
        if let Some((id, since)) = self.waiting
            && let Some(key) = pressed
            && now - since > 0.15
        {
            // One it cannot have is said so, and the wait goes on: ending
            // it there looked as if the key was not heard.
            self.refused = key != 0x1B && !crate::keys::takes(id, key);
            if !self.refused {
                self.waiting = None;
            }
            if key != 0x1B && !self.refused {
                actions.push(Action::Set {
                    id,
                    pad: false,
                    value: key,
                });
            }
        } else if self.waiting.is_none()
            && (view.back || ui.input(|i| i.key_pressed(egui::Key::Escape)))
        {
            actions.push(Action::Back);
        }

        let panel = panel(ui);
        region(ui, panel.shrink(20.0), |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("SixM").heading().color(PINK));
                ui.label(RichText::new("settings").heading());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Back").clicked() {
                        actions.push(Action::Back);
                    }
                });
            });
            ui.separator();

            // The interface's size.
            ui.horizontal(|ui| {
                ui.label(RichText::new("Interface size").strong());
                let mut size = sizes.size();
                for choice in store::SIZES {
                    ui.selectable_value(&mut size, choice, format!("{choice}%"));
                }
                if size != sizes.size() {
                    sizes.set_size(dir, size);
                }
                ui.label(RichText::new("(also Ctrl and + or -)").color(DIM));
            });
            ui.add_space(6.0);
            let talk = view
                .rows
                .iter()
                .find(|r| r.id == "talk")
                .map(|r| r.key.as_str());
            self.voice(ui, &view.voice, talk, actions);
            ui.add_space(6.0);

            let foot = 44.0;
            let height = ui.available_height() - foot;
            egui::ScrollArea::vertical()
                .id_salt("bindings")
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (title, menu_control) in [("Shortcuts", false), ("Menu controls", true)] {
                        ui.add_space(6.0);
                        ui.label(RichText::new(title).strong().color(PINK));
                        if menu_control {
                            ui.label(
                                RichText::new(
                                    "Used inside SixM's menus. They may share a key with a shortcut.",
                                )
                                .small()
                                .color(DIM),
                            );
                        }
                        ui.add_space(2.0);
                        egui::Grid::new(title)
                            .num_columns(4)
                            .spacing([18.0, 6.0])
                            .min_col_width(80.0)
                            .striped(true)
                            .show(ui, |ui| {
                                ui.label(RichText::new("Action").color(DIM));
                                ui.label(RichText::new("Keyboard").color(DIM));
                                ui.label(RichText::new("Controller").color(DIM));
                                ui.label("");
                                ui.end_row();
                                for row in view.rows.iter().filter(|r| r.menu_control == menu_control) {
                                    self.row(ui, row, view.pads, now, actions);
                                    ui.end_row();
                                }
                            });
                    }
                });

            ui.separator();
            ui.horizontal(|ui| {
                if self.confirm_reset {
                    ui.colored_label(WARN, "Put every key and button back as it was at first?");
                    if ui.button("Yes, reset").clicked() {
                        self.confirm_reset = false;
                        actions.push(Action::Reset);
                    }
                    if ui.button("No").clicked() {
                        self.confirm_reset = false;
                    }
                } else {
                    if ui.button("Reset all to defaults").clicked() {
                        self.confirm_reset = true;
                    }
                    if self.waiting.is_some() && self.refused {
                        ui.colored_label(
                            RED,
                            "That key can't be used for this. Press another, or Escape to keep the one it has.",
                        );
                    } else if self.waiting.is_some() {
                        ui.colored_label(
                            PINK,
                            "Press the key to use, or Escape to keep the one it has.",
                        );
                    } else if let Some((note, ok)) = view.note {
                        ui.colored_label(if ok { GOOD } else { RED }, note);
                    } else {
                        ui.label(
                            RichText::new("Click a key or a setting to change it. Changes are saved at once.")
                                .color(DIM),
                        );
                    }
                }
            });
        });
    }

    fn row(
        &mut self,
        ui: &mut egui::Ui,
        row: &Setting,
        pads: &[(u32, String)],
        now: f64,
        actions: &mut Vec<Action>,
    ) {
        ui.label(&row.label.to_string());
        let waiting = self.waiting() == Some(row.id);
        let text = if waiting && self.refused {
            RichText::new("Not that key...").color(RED)
        } else if waiting {
            RichText::new("Press a key...").color(PINK)
        } else {
            RichText::new(&row.key)
        };
        let button = ui.add(
            egui::Button::new(text)
                .min_size(egui::vec2(150.0, 0.0))
                .selected(waiting),
        );
        if button.clicked() {
            self.waiting = if waiting { None } else { Some((row.id, now)) };
            self.refused = false;
        }
        let mut pad = row.pad;
        egui::ComboBox::from_id_salt(("pad", row.id))
            .width(150.0)
            .selected_text(&row.pad_name)
            .show_ui(ui, |ui| {
                for (bits, name) in pads {
                    ui.selectable_value(&mut pad, *bits, name);
                }
            });
        if pad != row.pad {
            actions.push(Action::Set {
                id: row.id,
                pad: true,
                value: pad,
            });
        }
        ui.horizontal(|ui| {
            if !row.default {
                ui.label(RichText::new("changed").small().color(DIM));
            }
            if ui
                .small_button("Unbind")
                .on_hover_text("No key for this (some actions need one)")
                .clicked()
            {
                self.waiting = None;
                actions.push(Action::Set {
                    id: row.id,
                    pad: false,
                    value: 0,
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &'static str, key: &str) -> Setting {
        Setting { id, label: "An action", menu_control: false, key: key.into(), pad: 0, pad_name: "Unbound".into(), default: true }
    }

    /// The page as `ui::settings` runs it: frame by frame, with a click at
    /// `click` or a key pressed.
    struct Page {
        context: egui::Context,
        state: State,
        sizes: browser::State,
        time: f64,
        /// The voice settings saved, as `menu` hands them back.
        voice: Option<Preferences>,
    }

    impl Page {
        fn new() -> Page {
            let context = egui::Context::default();
            Page { context, state: State::default(), sizes: browser::State::default(), time: 1.0, voice: None }
        }

        /// A click on the text `text`; what the page asked for.
        fn click(&mut self, text: &str) -> Vec<Action> {
            let (_, out) = self.frame(vec![], None, 0.02);
            let at = out.shapes.iter().find_map(|s| find_text(&s.shape, text)).expect(text);
            let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![egui::Event::PointerMoved(at)], None, 0.02);
            self.frame(vec![press(true)], None, 0.02);
            self.frame(vec![press(false)], None, 0.06).0
        }

        fn frame(&mut self, events: Vec<egui::Event>, pressed: Option<u32>, step: f64) -> (Vec<Action>, egui::FullOutput) {
            self.time += step;
            let rows: Vec<Setting> = ["menu", "console", "ride", "spawn", "chat", "command_chat", "roster", "talk", "up", "down", "left", "right", "accept", "back", "secondary", "tertiary", "page_up", "page_down"]
                .into_iter().enumerate().map(|(i, id)| { let mut r = row(id, if id == "chat" { "T" } else { "Some key" }); r.menu_control = i > 7; r }).collect();
            let pads = crate::keys::pad_choices();
            let on = Preferences { enabled: true, noise_suppression: true, mic: 250, output: 150 };
            let voice = Voice { now: self.voice.unwrap_or(on), defaults: on, running: true };
            let view = View { rows: &rows, pads: &pads, note: None, back: false, voice };
            let mut actions = Vec::new();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0))),
                time: Some(self.time),
                events,
                focused: true,
                ..Default::default()
            };
            let (state, sizes) = (&mut self.state, &mut self.sizes);
            let mut output = self.context.clone().run_ui(raw, |ui| {
                actions.clear();
                state.show(ui, &view, sizes, Path::new("."), pressed, &mut actions);
            });
            // Nothing is painted here, and egui minds textures dropped unseen.
            output.textures_delta.clear();
            (actions, output)
        }
    }

    fn find_text(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos + t.galley.size() / 2.0),
            egui::Shape::Vec(v) => v.iter().find_map(|s| find_text(s, text)),
            _ => None,
        }
    }

    #[test]
    fn a_key_pressed_after_clicking_its_button_is_bound() {
        let mut page = Page::new();
        for _ in 0..3 {
            page.frame(vec![], None, 0.02);
        }
        let (_, out) = page.frame(vec![], None, 0.02);
        let at = out.shapes.iter().find_map(|s| find_text(&s.shape, "T")).expect("the chat key's button");
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        page.frame(vec![egui::Event::PointerMoved(at)], None, 0.02);
        page.frame(vec![press(true)], None, 0.02);
        page.frame(vec![press(false)], None, 0.06);
        assert_eq!(page.state.waiting(), Some("chat"));
        page.frame(vec![], None, 0.5);
        // Shift is none of chat's: said so, and still waiting.
        let (actions, out) = page.frame(vec![], Some(0xA0), 0.02);
        assert_eq!((actions.as_slice(), page.state.waiting()), (&[][..], Some("chat")));
        assert!(out.shapes.iter().any(|s| find_text(&s.shape, "Not that key...").is_some()));
        let (actions, _) = page.frame(vec![], Some(0x59), 0.02);
        assert_eq!(actions, [Action::Set { id: "chat", pad: false, value: 0x59 }]);
    }

    #[test]
    fn voice_chat_is_turned_off_and_back_to_its_defaults_from_the_page() {
        let mut page = Page::new();
        for _ in 0..3 {
            page.frame(vec![], None, 0.02);
        }
        let on = Preferences { enabled: true, noise_suppression: true, mic: 250, output: 150 };
        let off = Preferences { enabled: false, ..on };
        assert_eq!(page.click("Voice chat on"), [Action::Voice(off)]);
        page.voice = Some(off);
        // Off is not the default: the page offers it back.
        assert_eq!(page.click("Defaults"), [Action::Voice(on)]);
    }
}
