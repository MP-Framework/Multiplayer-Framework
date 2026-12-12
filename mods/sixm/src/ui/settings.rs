//! The settings: what each key and pad button does, and the interface's
//! size. A key is chosen by clicking its binding and pressing the key; a
//! pad button from a list. Changes are saved at once (`keys`).

use std::path::Path;

use larp_mod_api::Mod;
use sixm_egui::egui::{self, RichText};

use super::browser::{self, DIM, GOOD, PINK, RED, WARN, panel, region};
use super::store;
use crate::keys::Setting;

/// What `menu` knows this frame.
pub struct View<'a> {
    pub rows: &'a [Setting],
    pub pads: &'a [(u32, String)],
    /// The last change's answer: what moved, or why it could not be made.
    pub note: Option<(&'a str, bool)>,
    /// The pad this frame: back.
    pub back: bool,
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
    /// Back to the server browser.
    Back,
}

#[derive(Default)]
pub struct State {
    /// The action waiting for a key, and when the wait began.
    waiting: Option<(&'static str, f64)>,
    /// Asked to be sure before resetting everything.
    confirm_reset: bool,
}

/// Mouse buttons and Escape never become a binding from a press here:
/// Escape stops the choice, and the mouse is what clicked.
const NOT_CHOSEN: [u32; 3] = [0x01, 0x02, 0x1B];

/// The first key pressed since the last frame, for the action waiting.
pub fn pressed_key(m: &Mod) -> Option<u32> {
    if m.key_pressed(0x1B) {
        return Some(0x1B);
    }
    (0x03..=0xFE)
        .filter(|k| !NOT_CHOSEN.contains(k))
        .find(|&k| m.key_pressed(k))
}

impl State {
    /// The action waiting for a key.
    pub fn waiting(&self) -> Option<&'static str> {
        self.waiting.map(|(id, _)| id)
    }

    pub fn cancel(&mut self) {
        self.waiting = None;
        self.confirm_reset = false;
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
            self.waiting = None;
            if key != 0x1B {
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
                    if self.waiting.is_some() {
                        ui.colored_label(
                            PINK,
                            "Press the key to use, or Escape to keep the one it has.",
                        );
                    } else if let Some((note, ok)) = view.note {
                        ui.colored_label(if ok { GOOD } else { RED }, note);
                    } else {
                        ui.label(
                            RichText::new("Click a key to change it. Changes are saved at once.")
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
        let text = if waiting {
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
