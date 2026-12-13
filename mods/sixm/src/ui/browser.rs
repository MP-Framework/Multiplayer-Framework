//! The server browser and the name prompt, as egui draws them.
//!
//! `menu` owns what is true (the servers, the join under way, the name
//! being asked for); this shows it and reports what the player asked for.

use std::path::Path;

use larp_net::list::Listed;
use sixm_egui::egui::{self, Color32, RichText};

use super::list::{self, Filter, Mode, Sort};
use super::store::{self, Visit};

pub(super) const PINK: Color32 = Color32::from_rgb(255, 105, 180);
pub(super) const DIM: Color32 = Color32::from_rgb(150, 150, 160);
pub(super) const GOOD: Color32 = Color32::from_rgb(120, 210, 140);
pub(super) const WARN: Color32 = Color32::from_rgb(240, 190, 90);
pub(super) const RED: Color32 = Color32::from_rgb(236, 96, 96);

/// The name being asked for.
pub struct Naming<'a> {
    /// The server waiting for it, if one was chosen first.
    pub server: Option<&'a str>,
    /// Why it is asked again.
    pub note: Option<&'a str>,
    /// What to start the box with.
    pub saved: &'a str,
    /// No name is saved yet: the prompt stays until one is.
    pub required: bool,
    pub hint: &'a str,
    pub rules: &'a str,
    pub valid: fn(&str) -> bool,
}

/// What `menu` knows this frame.
pub struct View<'a> {
    pub servers: &'a [Listed],
    pub reading: bool,
    pub error: Option<&'a str>,
    /// A line for the player and its colour.
    pub note: Option<(&'a str, [u8; 3])>,
    /// The server that needs the other mode: its key.
    pub confirm: Option<&'a str>,
    /// The name of the server being joined.
    pub joining: Option<&'a str>,
    pub naming: Option<Naming<'a>>,
    pub name: &'a str,
    /// The protocol this game speaks.
    pub version: u32,
    /// Unix seconds now.
    pub now: u64,
    pub menu_key: &'a str,
    pub console_key: &'a str,
    /// The pad buttons that turn tabs, as shown; empty if none.
    pub tab_buttons: &'a str,
    /// The pad this frame: up or down the list, join, back, read again, switch mode.
    pub pad: Pad,
    /// The game is in story mode and on no server: none can be joined, and
    /// the list is not shown.
    pub story: bool,
    /// A switch between story mode and free roam is under way.
    pub switching: bool,
}

/// What the browser says in story mode, in place of the servers.
pub const STORY_LOCKED: &str = "Story Mode Active";
/// The button that leaves story mode for free roam, to go online.
pub const GO_ONLINE: &str = "Go online";
/// Asked before going online: the switch reloads the last save.
pub const GO_ONLINE_ASK: &str =
    "Going online reloads your last save and the story stops. Go online now?";

#[derive(Clone, Copy, Default)]
pub struct Pad {
    pub step: i32,
    pub accept: bool,
    pub back: bool,
    pub refresh: bool,
    pub switch: bool,
    /// Tabs to move: -1 back, 1 on.
    pub tab: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Close,
    Refresh,
    /// Join the listed server with this key.
    Join(String),
    /// Change mode for, then join, the listed server with this key.
    Switch(String),
    /// Join an address, with its fingerprint if known, under this name.
    Direct {
        name: String,
        address: String,
        fingerprint: Option<String>,
    },
    /// The name typed in.
    Name(String),
    /// Leave the name prompt.
    Back,
    /// Ask for a new name.
    Rename,
    Settings,
    /// Leave story mode for free roam, so servers can be joined.
    GoOnline,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Servers,
    Favourites,
    History,
    Direct,
}

#[derive(Default)]
pub struct State {
    tab: Tab,
    /// In story mode, asked to be sure before going online.
    online_asked: bool,
    /// Said yes, or Back left the question, this frame. egui can lay a
    /// frame out twice: a press is taken on the first pass and these keep
    /// what it did for the second.
    going_online: bool,
    left_question: bool,
    filter: Filter,
    /// The key of the server picked in the list.
    picked: Option<String>,
    favourites: Vec<String>,
    history: Vec<Visit>,
    address: String,
    fingerprint: String,
    direct_error: Option<&'static str>,
    name: String,
    /// The prompt the name box was last filled for.
    naming: bool,
    /// The interface's size, in percent.
    size: u32,
}

pub fn style(context: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.selection.bg_fill = Color32::from_rgb(120, 50, 90);
    visuals.selection.stroke = egui::Stroke::new(1.0, PINK);
    visuals.hyperlink_color = PINK;
    context.set_visuals(visuals);
    context.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        for (text, font) in style.text_styles.iter_mut() {
            font.size = match text {
                egui::TextStyle::Heading => 22.0,
                egui::TextStyle::Small => 12.0,
                _ => 15.0,
            };
        }
    });
}

/// The pointer, drawn by us while the system shows none (the game hides it).
pub fn cursor(ui: &egui::Ui) {
    let Some(at) = ui.ctx().pointer_latest_pos() else {
        return;
    };
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("sixm-cursor"),
    ));
    let shape =
        [(0.0, 0.0), (0.0, 16.0), (4.5, 12.0), (11.5, 12.0)].map(|(x, y)| at + egui::vec2(x, y));
    painter.add(egui::Shape::convex_polygon(
        shape.to_vec(),
        Color32::WHITE,
        egui::Stroke::new(1.5, Color32::BLACK),
    ));
}

fn ago(seconds: u64) -> String {
    match seconds {
        0..=89 => "just now".into(),
        90..=5399 => format!("{} min ago", (seconds + 30) / 60),
        5400..=129_599 => format!("{} h ago", (seconds + 1800) / 3600),
        _ => format!("{} days ago", (seconds + 43_200) / 86_400),
    }
}

fn players(server: &Listed) -> String {
    let l = &server.listing;
    if l.max_players > 0 {
        format!("{}/{}", l.players.len(), l.max_players)
    } else {
        l.players.len().to_string()
    }
}

/// The screen dimmed and the panel in its middle, a fixed size that what
/// is in it never makes grow; the panel's rectangle.
pub(super) fn panel(ui: &mut egui::Ui) -> egui::Rect {
    let screen = ui.max_rect();
    ui.painter()
        .rect_filled(screen, 0.0, Color32::from_black_alpha(150));
    let size = egui::vec2(
        (screen.width() - 60.0).min(1280.0),
        (screen.height() - 60.0).min(760.0),
    );
    let panel = egui::Rect::from_center_size(screen.center(), size).round();
    let painter = ui.painter();
    painter.rect_filled(
        panel,
        10.0,
        Color32::from_rgba_unmultiplied(22, 22, 28, 245),
    );
    painter.rect_stroke(
        panel,
        10.0,
        egui::Stroke::new(1.0, Color32::from_gray(70)),
        egui::StrokeKind::Inside,
    );
    panel
}

/// `add` laid out top to bottom in `rect`, and kept inside it.
pub(super) fn region<R>(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
        |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            add(ui)
        },
    )
    .inner
}

/// A five-pointed star: filled for a favourite, an outline otherwise.
fn paint_star(
    painter: &egui::Painter,
    centre: egui::Pos2,
    radius: f32,
    filled: bool,
    colour: Color32,
) {
    let points: Vec<egui::Pos2> = (0..10)
        .map(|i| {
            let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
            let r = if i % 2 == 0 { radius } else { radius * 0.45 };
            centre + egui::vec2(angle.cos() * r, angle.sin() * r)
        })
        .collect();
    if filled {
        // A star is not convex: its middle, then its five points.
        let inner: Vec<egui::Pos2> = points.iter().skip(1).step_by(2).copied().collect();
        painter.add(egui::Shape::convex_polygon(
            inner,
            colour,
            egui::Stroke::NONE,
        ));
        for k in 0..5 {
            let tip = [points[(2 * k + 9) % 10], points[2 * k], points[2 * k + 1]];
            painter.add(egui::Shape::convex_polygon(
                tip.to_vec(),
                colour,
                egui::Stroke::NONE,
            ));
        }
    }
    painter.add(egui::Shape::closed_line(
        points,
        egui::Stroke::new(1.3, colour),
    ));
}

/// One server in the list, drawn in fixed columns: the star, the name (cut
/// short to fit), the mode and the players. The row, and whether the star
/// was clicked.
fn server_row(
    ui: &mut egui::Ui,
    server: &Listed,
    chosen: bool,
    starred: bool,
    version: u32,
) -> (egui::Response, bool) {
    let height = 32.0;
    let (rect, row) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    let star_rect = egui::Rect::from_min_size(rect.min, egui::vec2(height, height));
    let star = ui
        .interact(star_rect, row.id.with("star"), egui::Sense::click())
        .on_hover_text(if starred {
            "Remove from favourites"
        } else {
            "Add to favourites"
        });
    let painter = ui.painter_at(rect);
    let text = ui.visuals().text_color();
    if chosen {
        painter.rect_filled(rect, 5.0, ui.visuals().selection.bg_fill);
    } else if row.hovered() || star.hovered() {
        painter.rect_filled(rect, 5.0, Color32::from_gray(38));
    }
    let star_colour = if starred {
        PINK
    } else if star.hovered() {
        text
    } else {
        DIM
    };
    paint_star(&painter, star_rect.center(), 7.5, starred, star_colour);

    let middle = rect.center().y;
    let body = egui::TextStyle::Body.resolve(ui.style());
    let small = egui::TextStyle::Small.resolve(ui.style());
    let right = rect.right() - 12.0;
    let count = painter.layout_no_wrap(
        players(server),
        body.clone(),
        if list::full(server) { WARN } else { GOOD },
    );
    painter.galley(
        egui::pos2(right - count.size().x, middle - count.size().y / 2.0),
        count,
        GOOD,
    );
    // The players column is 70 wide, the mode's 80 to its left.
    let mode_right = right - 70.0;
    let (story, name) = list::mode(&server.listing.name);
    if let Some(story) = story {
        let tag = painter.layout_no_wrap(
            (if story { "story" } else { "free roam" }).to_owned(),
            small,
            DIM,
        );
        painter.galley(
            egui::pos2(mode_right - tag.size().x, middle - tag.size().y / 2.0),
            tag,
            DIM,
        );
    }
    let name_left = star_rect.right() + 4.0;
    let colour = if server.listing.version != version {
        DIM
    } else {
        text
    };
    let mut job = egui::text::LayoutJob::simple_singleline(name.to_owned(), body, colour);
    job.wrap = egui::text::TextWrapping {
        max_width: (mode_right - 90.0 - name_left).max(24.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let title = painter.layout_job(job);
    painter.galley(
        egui::pos2(name_left, middle - title.size().y / 2.0),
        title,
        colour,
    );
    (row, star.clicked())
}

impl State {
    pub fn load(dir: &Path) -> Self {
        Self {
            favourites: store::favourites(dir),
            history: store::history(dir),
            size: store::size(dir),
            ..Self::default()
        }
    }

    pub fn joined(&mut self, dir: &Path, visit: Visit) {
        self.history = store::visited(std::mem::take(&mut self.history), visit);
        let _ = store::save_history(dir, &self.history);
    }

    /// The interface's size in percent.
    pub fn size(&self) -> u32 {
        self.size
    }

    pub fn set_size(&mut self, dir: &Path, percent: u32) {
        self.size = store::clamp_size(percent);
        let _ = store::save_size(dir, self.size);
    }

    fn star(&mut self, dir: &Path, key: &str) {
        match self.favourites.iter().position(|k| k == key) {
            Some(at) => {
                self.favourites.remove(at);
            }
            None => self.favourites.push(key.to_owned()),
        }
        let _ = store::save_favourites(dir, &self.favourites);
    }

    pub fn show(&mut self, ui: &mut egui::Ui, view: &View, dir: &Path, actions: &mut Vec<Action>) {
        let panel = panel(ui);
        region(ui, panel.shrink(20.0), |ui| match &view.naming {
            Some(naming) => self.name_prompt(ui, naming, actions),
            None => {
                self.naming = false;
                self.browser(ui, view, dir, actions);
            }
        });
    }

    fn name_prompt(&mut self, ui: &mut egui::Ui, naming: &Naming, actions: &mut Vec<Action>) {
        let first = !std::mem::replace(&mut self.naming, true);
        if first {
            self.name = naming.saved.to_owned();
        }
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            ui.label(
                RichText::new(if naming.required {
                    "Welcome to SixM"
                } else {
                    "Your name"
                })
                .heading()
                .color(PINK),
            );
            ui.add_space(6.0);
            ui.label(match naming.server {
                Some(server) => format!("{server} asks every player for a name."),
                None => "Choose the name other players will see.".to_owned(),
            });
            ui.add_space(18.0);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .char_limit(16)
                    .desired_width(300.0)
                    .margin(egui::Margin::symmetric(12, 9))
                    .align(egui::Align2::LEFT_CENTER)
                    .font(egui::TextStyle::Heading),
            );
            // The hint drawn by us, clear of the text cursor (egui draws its
            // own under the cursor), and gone once something is typed.
            if self.name.is_empty() {
                let font = egui::TextStyle::Heading.resolve(ui.style());
                ui.painter().text(
                    egui::pos2(edit.rect.left() + 12.0 + 8.0, edit.rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    "Type your name",
                    font,
                    DIM.gamma_multiply(0.8),
                );
            }
            // The box keeps the keys: nothing else on this screen types.
            if first || ui.ctx().memory(|memory| memory.focused().is_none()) {
                edit.request_focus();
            }
            let valid = (naming.valid)(self.name.trim());
            let shown = larp_net::names::softened(self.name.trim());
            ui.add_space(4.0);
            ui.label(RichText::new(naming.hint).color(DIM));
            if let Some(note) = naming.note {
                ui.colored_label(WARN, note);
            } else if shown.is_none() {
                ui.colored_label(RED, "That name is not allowed. Choose another.");
            } else if !self.name.is_empty() && !valid {
                ui.colored_label(WARN, "That name can't be used yet.");
            } else if let Some(shown) = shown.filter(|s| s != self.name.trim()) {
                ui.colored_label(WARN, format!("Players will see {shown}"));
            }
            ui.add_space(14.0);
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let go = ui
                .add_enabled(
                    valid,
                    egui::Button::new(if naming.server.is_some() {
                        "Save and join"
                    } else {
                        "Save"
                    }),
                )
                .clicked();
            if (go || enter) && valid {
                actions.push(Action::Name(self.name.trim().to_owned()));
            } else if enter {
                edit.request_focus();
            }
            if !naming.required || naming.server.is_some() {
                ui.add_space(4.0);
                if ui.button("Back").clicked() || escape {
                    actions.push(Action::Back);
                }
            }
            ui.add_space(22.0);
            for line in naming.rules.lines() {
                ui.label(RichText::new(line).small().color(DIM));
            }
        });
    }

    fn browser(&mut self, ui: &mut egui::Ui, view: &View, dir: &Path, actions: &mut Vec<Action>) {
        let first = ui.ctx().current_pass_index() == 0;
        if first {
            self.going_online = false;
            self.left_question = false;
        }
        if !view.story || view.switching {
            self.online_asked = false;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) || view.pad.back {
            // Back first leaves the question about going online.
            if first && self.online_asked {
                self.online_asked = false;
                self.left_question = true;
            }
            if !self.left_question {
                actions.push(Action::Close);
            }
        }
        if view.pad.refresh {
            actions.push(Action::Refresh);
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("SixM").heading().color(PINK));
            ui.label(RichText::new("servers").heading());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    actions.push(Action::Close);
                }
                let mut size = self.size;
                egui::ComboBox::from_id_salt("size")
                    .selected_text(format!("Size {size}%"))
                    .show_ui(ui, |ui| {
                        for choice in store::SIZES {
                            ui.selectable_value(&mut size, choice, format!("{choice}%"));
                        }
                    })
                    .response
                    .on_hover_text("Ctrl and + or - change it too");
                if size != self.size {
                    self.set_size(dir, size);
                }
                if ui.button("Settings").clicked() {
                    actions.push(Action::Settings);
                }
                if ui.button("Change name").clicked() {
                    actions.push(Action::Rename);
                }
                ui.label(RichText::new(format!("Playing as {}", view.name)).color(DIM));
            });
        });
        ui.add_enabled_ui(!view.story, |ui| {
            ui.horizontal(|ui| {
                for (tab, title) in [
                    (Tab::Servers, "Servers"),
                    (Tab::Favourites, "Favourites"),
                    (Tab::History, "History"),
                    (Tab::Direct, "Direct connect"),
                ] {
                    ui.selectable_value(&mut self.tab, tab, title);
                }
            });
        });
        if view.pad.tab != 0 && !view.story {
            const TABS: [Tab; 4] = [Tab::Servers, Tab::Favourites, Tab::History, Tab::Direct];
            let at = TABS.iter().position(|&t| t == self.tab).unwrap_or(0) as i32;
            self.tab = TABS[(at + view.pad.tab).rem_euclid(TABS.len() as i32) as usize];
        }
        ui.separator();
        let foot = 58.0;
        let body = ui.available_height() - foot;
        ui.allocate_ui(egui::vec2(ui.available_width(), body), |ui| {
            ui.set_min_height(body);
            if view.story {
                return self.story_locked(ui, view, actions);
            }
            match self.tab {
                Tab::Servers | Tab::Favourites => self.servers(ui, view, dir, actions),
                Tab::History => self.history(ui, view, actions),
                Tab::Direct => self.direct(ui, actions),
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            if let Some(joining) = view.joining {
                ui.spinner();
                ui.label(format!("Joining {joining}..."));
            } else if let Some((note, [r, g, b])) = view.note {
                ui.colored_label(Color32::from_rgb(r, g, b), note);
            } else if let Some(error) = view.error {
                ui.colored_label(RED, format!("The server list could not be read: {error}"));
            } else {
                ui.label(
                    RichText::new(format!(
                        "{}: open or close    Enter: {}    {}: console{}",
                        view.menu_key,
                        if view.story { "go online" } else { "join" },
                        view.console_key,
                        if view.tab_buttons.is_empty() || view.story {
                            String::new()
                        } else {
                            format!("    {}: tabs", view.tab_buttons)
                        }
                    ))
                    .color(DIM),
                );
            }
        });
    }

    /// Story mode: the servers' place says why there are none, with a button
    /// that goes online once asked to be sure.
    fn story_locked(&mut self, ui: &mut egui::Ui, view: &View, actions: &mut Vec<Action>) {
        let first = ui.ctx().current_pass_index() == 0;
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter)) || view.pad.accept;
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() / 3.0);
            ui.label(RichText::new(STORY_LOCKED).heading().color(PINK));
            ui.add_space(4.0);
            ui.label(RichText::new("Servers can't be joined from story mode.").color(DIM));
            ui.add_space(12.0);
            if view.switching {
                ui.spinner();
                ui.label("Going online...");
            } else if self.online_asked {
                ui.colored_label(WARN, GO_ONLINE_ASK);
                ui.add_space(8.0);
                // A row is laid out from the left: it is moved in by half
                // of what is left over, so the two buttons sit centred.
                let size = egui::vec2(150.0, 32.0);
                let row = size.x * 2.0 + ui.spacing().item_spacing.x;
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - row) / 2.0).max(0.0));
                    let yes = ui
                        .add_sized(size, egui::Button::new("Yes, go online"))
                        .clicked()
                        || enter;
                    let no = ui.add_sized(size, egui::Button::new("No")).clicked();
                    if first && (yes || no) {
                        self.online_asked = false;
                        self.going_online = yes;
                    }
                });
            } else {
                let go = ui
                    .add(
                        egui::Button::new(RichText::new(GO_ONLINE).size(18.0))
                            .min_size(egui::vec2(180.0, 36.0)),
                    )
                    .clicked();
                if first && (go || enter) {
                    self.online_asked = true;
                }
            }
        });
        if self.going_online {
            actions.push(Action::GoOnline);
        }
    }

    fn servers(&mut self, ui: &mut egui::Ui, view: &View, dir: &Path, actions: &mut Vec<Action>) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.filter.search)
                    .hint_text("Search name, description or tag")
                    .desired_width(260.0),
            );
            egui::ComboBox::from_id_salt("sort")
                .selected_text(match self.filter.sort {
                    Sort::Players => "Most players",
                    Sort::Name => "Name",
                    Sort::Seen => "Last seen",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.filter.sort, Sort::Players, "Most players");
                    ui.selectable_value(&mut self.filter.sort, Sort::Name, "Name");
                    ui.selectable_value(&mut self.filter.sort, Sort::Seen, "Last seen");
                });
            egui::ComboBox::from_id_salt("mode")
                .selected_text(match self.filter.mode {
                    Mode::Any => "Any mode",
                    Mode::Story => "Story",
                    Mode::Free => "Free roam",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.filter.mode, Mode::Any, "Any mode");
                    ui.selectable_value(&mut self.filter.mode, Mode::Story, "Story");
                    ui.selectable_value(&mut self.filter.mode, Mode::Free, "Free roam");
                });
            ui.checkbox(&mut self.filter.hide_empty, "Hide empty");
            ui.checkbox(&mut self.filter.hide_full, "Hide full");
            ui.checkbox(&mut self.filter.hide_other, "Hide other versions");
            if ui.button("Refresh").clicked() {
                actions.push(Action::Refresh);
            }
            if view.reading {
                ui.spinner();
            }
        });
        ui.add_space(4.0);
        let mut shown = list::shown(view.servers, &self.filter, view.version);
        if self.tab == Tab::Favourites {
            shown.retain(|&i| self.favourites.contains(&view.servers[i].key));
        }
        // The keys and the pad move the pick and join it.
        let at = self
            .picked
            .as_ref()
            .and_then(|k| shown.iter().position(|&i| &view.servers[i].key == k));
        let step = view.pad.step
            + ui.input(|i| {
                i32::from(i.key_pressed(egui::Key::ArrowDown))
                    - i32::from(i.key_pressed(egui::Key::ArrowUp))
            });
        let mut moved = false;
        if !shown.is_empty() && (step != 0 || at.is_none()) {
            let next = match at {
                Some(at) => (at as i32 + step).rem_euclid(shown.len() as i32) as usize,
                None => 0,
            };
            self.picked = Some(view.servers[shown[next]].key.clone());
            moved = step != 0;
        }
        let picked = self
            .picked
            .as_ref()
            .and_then(|k| view.servers.iter().find(|s| &s.key == k));
        let typing = ui.ctx().memory(|memory| memory.focused().is_some());
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter)) && !typing;
        if let Some(server) = picked
            && shown.iter().any(|&i| view.servers[i].key == server.key)
        {
            if view.pad.switch && view.confirm == Some(server.key.as_str()) {
                actions.push(Action::Switch(server.key.clone()));
            } else if enter || view.pad.accept {
                actions.push(Action::Join(server.key.clone()));
            }
        }

        // The list on the left, the server picked on the right.
        let body = ui.available_rect_before_wrap();
        let split = (body.left() + body.width() * 0.58).round();
        ui.painter().vline(
            split,
            body.y_range(),
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
        let list_rect = egui::Rect::from_min_max(body.min, egui::pos2(split - 10.0, body.max.y));
        let detail_rect = egui::Rect::from_min_max(egui::pos2(split + 12.0, body.min.y), body.max);
        region(ui, list_rect, |ui| {
            if shown.is_empty() {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(if view.reading {
                            "Reading the server list..."
                        } else if self.tab == Tab::Favourites {
                            "No favourites yet. Star a server to keep it here."
                        } else if view.servers.is_empty() {
                            "No servers are listed right now."
                        } else {
                            "No server matches the search and filters."
                        })
                        .color(DIM),
                    );
                });
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("servers")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for &i in &shown {
                        let server = &view.servers[i];
                        let chosen = self.picked.as_deref() == Some(server.key.as_str());
                        let starred = self.favourites.contains(&server.key);
                        let (row, star) = server_row(ui, server, chosen, starred, view.version);
                        if moved && chosen {
                            row.scroll_to_me(None);
                        }
                        if star {
                            self.star(dir, &server.key);
                        } else if row.double_clicked() {
                            actions.push(Action::Join(server.key.clone()));
                        } else if row.clicked() {
                            self.picked = Some(server.key.clone());
                        }
                    }
                });
        });
        region(ui, detail_rect, |ui| match picked {
            Some(server) => self.detail(ui, view, dir, server, actions),
            None => {
                ui.label(RichText::new("Pick a server to see who is on it.").color(DIM));
            }
        });
    }

    fn detail(
        &mut self,
        ui: &mut egui::Ui,
        view: &View,
        dir: &Path,
        server: &Listed,
        actions: &mut Vec<Action>,
    ) {
        let l = &server.listing;
        let (story, name) = list::mode(&l.name);
        ui.label(RichText::new(name).heading());
        ui.horizontal_wrapped(|ui| {
            if let Some(story) = story {
                ui.label(RichText::new(if story { "Story mode" } else { "Free roam" }).color(PINK));
            }
            for tag in l.tags.iter().take(8) {
                ui.label(RichText::new(tag).small().color(DIM));
            }
        });
        if !l.description.is_empty() {
            ui.add_space(4.0);
            ui.label(&l.description);
        }
        ui.add_space(8.0);
        if l.version == view.version {
            ui.colored_label(GOOD, "Compatible with your game");
        } else {
            ui.colored_label(
                WARN,
                format!("Runs protocol {} (yours is {})", l.version, view.version),
            );
        }
        ui.label(
            RichText::new(format!(
                "Last heard from {}",
                ago(view.now.saturating_sub(server.seen))
            ))
            .color(DIM),
        );
        if l.fingerprint.len() >= 16 {
            ui.label(
                RichText::new(format!("Fingerprint {}...", &l.fingerprint[..16]))
                    .small()
                    .color(DIM),
            );
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let switching = view.confirm == Some(server.key.as_str());
            let text = if switching {
                "Switch mode and join"
            } else {
                "Join"
            };
            if ui
                .add_enabled(
                    view.joining.is_none() && l.version == view.version,
                    egui::Button::new(RichText::new(text).strong()),
                )
                .clicked()
            {
                actions.push(if switching {
                    Action::Switch(server.key.clone())
                } else {
                    Action::Join(server.key.clone())
                });
            }
            let starred = self.favourites.contains(&server.key);
            if ui
                .button(if starred {
                    "Remove favourite"
                } else {
                    "Add favourite"
                })
                .clicked()
            {
                self.star(dir, &server.key);
            }
        });
        ui.add_space(8.0);
        ui.label(RichText::new(format!("Players ({})", players(server))).strong());
        egui::ScrollArea::vertical()
            .id_salt("players")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if l.players.is_empty() {
                    ui.label(RichText::new("Nobody is on right now.").color(DIM));
                }
                for player in &l.players {
                    ui.label(player);
                }
            });
    }

    fn history(&mut self, ui: &mut egui::Ui, view: &View, actions: &mut Vec<Action>) {
        if self.history.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Servers you join are kept here.").color(DIM))
            });
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("history")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for visit in &self.history {
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(view.joining.is_none(), egui::Button::new("Join"))
                            .clicked()
                        {
                            // A server still listed is joined as the list has it now.
                            match view
                                .servers
                                .iter()
                                .find(|s| !visit.key.is_empty() && s.key == visit.key)
                            {
                                Some(listed) => actions.push(Action::Join(listed.key.clone())),
                                None => actions.push(Action::Direct {
                                    name: visit.name.clone(),
                                    address: visit.join.clone(),
                                    fingerprint: (!visit.fingerprint.is_empty())
                                        .then(|| visit.fingerprint.clone()),
                                }),
                            }
                        }
                        ui.label(list::mode(&visit.name).1);
                        ui.label(RichText::new(&visit.join).color(DIM));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(ago(view.now.saturating_sub(visit.at))).color(DIM),
                            );
                        });
                    });
                }
            });
    }

    fn direct(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.add_space(10.0);
        ui.label("Join a server by its address.");
        ui.add_space(6.0);
        egui::Grid::new("direct")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label("Address");
                ui.add(
                    egui::TextEdit::singleline(&mut self.address)
                        .hint_text("host:port")
                        .desired_width(360.0),
                );
                ui.end_row();
                ui.label("Fingerprint");
                ui.add(
                    egui::TextEdit::singleline(&mut self.fingerprint)
                        .hint_text("optional, 64 letters and digits")
                        .desired_width(520.0),
                );
                ui.end_row();
            });
        ui.add_space(4.0);
        if self.fingerprint.trim().is_empty() {
            ui.colored_label(
                WARN,
                "Without a fingerprint the server can't be checked: only join addresses you trust.",
            );
        }
        ui.label(
            RichText::new("Ctrl+V pastes. A server's host can give you both from its console.")
                .color(DIM),
        );
        ui.add_space(8.0);
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui.button(RichText::new("Connect").strong()).clicked() || enter {
            match store::direct(&self.address, &self.fingerprint) {
                Ok((address, fingerprint)) => {
                    self.direct_error = None;
                    actions.push(Action::Direct {
                        name: address.clone(),
                        address,
                        fingerprint,
                    });
                }
                Err(why) => self.direct_error = Some(why),
            }
        }
        if let Some(why) = self.direct_error {
            ui.colored_label(RED, why);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame of the browser with `view`: what was asked for, and every
    /// piece of text drawn.
    fn frame(state: &mut State, view: &View, dir: &Path) -> (Vec<Action>, Vec<String>) {
        fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| texts(s, out)),
                _ => {}
            }
        }
        let context = egui::Context::default();
        let mut actions = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 900.0),
            )),
            focused: true,
            ..Default::default()
        };
        let mut output = context.run_ui(input, |ui| {
            actions.clear();
            state.show(ui, view, dir, &mut actions);
        });
        output.textures_delta.clear();
        let mut drawn = Vec::new();
        for clipped in &output.shapes {
            texts(&clipped.shape, &mut drawn);
        }
        (actions, drawn)
    }

    #[test]
    fn story_mode_shows_why_no_server_can_be_joined() {
        let dir = std::env::temp_dir().join(format!("sixm-browser-story-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let servers = [Listed {
            listing: larp_net::list::Listing {
                name: "Vice nights (free roam)".into(),
                port: 30120,
                max_players: 32,
                version: 7,
                ..Default::default()
            },
            key: "ab12".into(),
            join: "127.0.0.1:30120".into(),
            seen: 0,
        }];
        let view = |story| View {
            servers: &servers,
            reading: false,
            error: None,
            note: None,
            confirm: None,
            joining: None,
            naming: None,
            name: "andy",
            version: 7,
            now: 0,
            menu_key: "F8",
            console_key: "F9",
            tab_buttons: "",
            pad: Pad {
                accept: true,
                ..Pad::default()
            },
            story,
            switching: false,
        };
        let mut state = State::load(&dir);
        let (actions, drawn) = frame(&mut state, &view(true), &dir);
        assert!(drawn.iter().any(|t| t == STORY_LOCKED), "{drawn:?}");
        assert!(
            !drawn.iter().any(|t| t.contains("console for Online")),
            "{drawn:?}"
        );
        assert!(
            !drawn.iter().any(|t| t.contains("Vice nights")),
            "{drawn:?}"
        );
        assert!(
            !actions.iter().any(|a| matches!(a, Action::Join(_))),
            "joined in story mode"
        );
        // The pad's press asked about going online; out of story mode the
        // question is dropped.
        assert!(state.online_asked);
        // Out of story mode the same press joins it.
        let (actions, drawn) = frame(&mut state, &view(false), &dir);
        assert!(!drawn.iter().any(|t| t == STORY_LOCKED));
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, Action::Join(k) if k == "ab12")),
            "not joined out of story mode"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// One frame of the browser with `view`: where each piece of text was
    /// drawn, by the middle of its width.
    fn middles(state: &mut State, view: &View, dir: &Path) -> Vec<(String, f32)> {
        fn texts(shape: &egui::Shape, out: &mut Vec<(String, f32)>) {
            match shape {
                egui::Shape::Text(t) => out.push((
                    t.galley.text().to_owned(),
                    t.pos.x + t.galley.rect.center().x,
                )),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| texts(s, out)),
                _ => {}
            }
        }
        let context = egui::Context::default();
        let mut actions = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 900.0),
            )),
            focused: true,
            ..Default::default()
        };
        let mut output = context.run_ui(input, |ui| {
            actions.clear();
            state.show(ui, view, dir, &mut actions);
        });
        output.textures_delta.clear();
        let mut drawn = Vec::new();
        for clipped in &output.shapes {
            texts(&clipped.shape, &mut drawn);
        }
        drawn
    }

    /// One frame laid out twice, as egui does when a pass is discarded:
    /// what the second pass asked for.
    fn twice(state: &mut State, view: &View, dir: &Path) -> Vec<Action> {
        let context = egui::Context::default();
        let mut actions = Vec::new();
        let mut asked_discard = false;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 900.0),
            )),
            focused: true,
            ..Default::default()
        };
        let mut output = context.run_ui(input, |ui| {
            actions.clear();
            state.show(ui, view, dir, &mut actions);
            if !asked_discard {
                asked_discard = true;
                ui.ctx().request_discard("test: lay the frame out again");
            }
        });
        output.textures_delta.clear();
        assert!(asked_discard);
        actions
    }

    #[test]
    fn story_mode_goes_online_only_once_asked() {
        let dir = std::env::temp_dir().join(format!("sixm-browser-online-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let view = |accept, back, switching| View {
            servers: &[],
            reading: false,
            error: None,
            note: None,
            confirm: None,
            joining: None,
            naming: None,
            name: "andy",
            version: 7,
            now: 0,
            menu_key: "F8",
            console_key: "F9",
            tab_buttons: "",
            pad: Pad {
                accept,
                back,
                ..Pad::default()
            },
            story: true,
            switching,
        };
        let goes = |a: &[Action]| a.iter().any(|a| matches!(a, Action::GoOnline));
        let closes = |a: &[Action]| a.iter().any(|a| matches!(a, Action::Close));
        let mut state = State::load(&dir);
        let (_, drawn) = frame(&mut state, &view(false, false, false), &dir);
        assert!(drawn.iter().any(|t| t == GO_ONLINE), "{drawn:?}");
        // One press, laid out twice, only asks.
        let actions = twice(&mut state, &view(true, false, false), &dir);
        assert!(state.online_asked && !goes(&actions), "{actions:?}");
        let (_, drawn) = frame(&mut state, &view(false, false, false), &dir);
        assert!(drawn.iter().any(|t| t == GO_ONLINE_ASK), "{drawn:?}");
        // The two buttons sit centred under the heading, not at the left.
        let drawn = middles(&mut state, &view(false, false, false), &dir);
        let x = |text: &str| {
            drawn
                .iter()
                .find(|(t, _)| t == text)
                .map(|(_, x)| *x)
                .expect(text)
        };
        let (heading, yes, no) = (x(STORY_LOCKED), x("Yes, go online"), x("No"));
        assert!(
            ((yes + no) / 2.0 - heading).abs() < 12.0,
            "heading {heading}, yes {yes}, no {no}"
        );
        assert!(yes < heading && heading < no);
        // Back leaves the question, and only that: the browser stays.
        let actions = twice(&mut state, &view(false, true, false), &dir);
        assert!(!state.online_asked && !closes(&actions), "{actions:?}");
        // Asked again, the next press goes online, once laid out twice too.
        twice(&mut state, &view(true, false, false), &dir);
        let actions = twice(&mut state, &view(true, false, false), &dir);
        assert!(goes(&actions) && !state.online_asked, "{actions:?}");
        // While switching there is nothing to press.
        let (actions, drawn) = frame(&mut state, &view(true, false, true), &dir);
        assert!(!goes(&actions) && !state.online_asked, "{actions:?}");
        assert!(drawn.iter().any(|t| t == "Going online..."), "{drawn:?}");
        // Back with no question closes the browser as before.
        let (actions, _) = frame(&mut state, &view(false, true, false), &dir);
        assert!(closes(&actions));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn times_past_read_as_a_player_would_say_them() {
        assert_eq!(ago(0), "just now");
        assert_eq!(ago(89), "just now");
        assert_eq!(ago(120), "2 min ago");
        assert_eq!(ago(2 * 3600), "2 h ago");
        assert_eq!(ago(3 * 86_400), "3 days ago");
    }
}
