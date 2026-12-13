//! Other players' nameplates, drawn with egui in the browser's look: a
//! soft dark card with the pink bar down its left, the name, and the
//! player's number in a pink badge. Farther plates are smaller and fainter,
//! and never cover a nearer one.

use sixm_egui::egui::{self, Color32, FontId, Rect, Stroke, vec2};

use super::browser::PINK;

/// A nameplate to draw this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Plate {
    /// Above the player's head, as a share of the screen across and down.
    pub x: f32,
    pub y: f32,
    pub name: String,
    pub id: u32,
    /// 1 near, smaller farther away; and how opaque, from 1 to 0.
    pub scale: f32,
    pub opacity: f32,
}

/// The name's size, in points, at scale 1.
const NAME: f32 = 15.0;
/// The badge's number, in points, at scale 1.
const BADGE: f32 = 12.0;

/// Where each plate goes on `screen`, nearest first as given, with its
/// name's and badge's widths measured by `width`: `None` for one that would
/// cover a nearer one.
fn layout(
    screen: Rect,
    plates: &[Plate],
    mut width: impl FnMut(&str, f32) -> f32,
) -> Vec<Option<(Rect, Rect)>> {
    let mut placed: Vec<Rect> = Vec::new();
    plates
        .iter()
        .map(|p| {
            let s = p.scale.clamp(0.5, 1.5);
            let pad = 8.0 * s;
            let badge_w = width(&format!("{:02}", p.id), BADGE * s) + 2.0 * 6.0 * s;
            let size = vec2(
                4.0 * s + pad + width(&p.name, NAME * s) + pad + badge_w + 4.0 * s,
                NAME * s + 2.0 * 6.0 * s,
            );
            let at = egui::pos2(
                screen.left() + p.x * screen.width(),
                screen.top() + p.y * screen.height(),
            );
            // Just above the head, kept on the screen.
            let mut card = Rect::from_min_size(at - vec2(size.x / 2.0, size.y + 4.0 * s), size);
            let margin = 8.0;
            let shift = (screen.left() + margin - card.left()).max(0.0)
                - (card.right() - (screen.right() - margin)).max(0.0);
            card = card.translate(vec2(shift, 0.0)).round();
            if placed.iter().any(|r| r.expand(3.0).intersects(card)) {
                return None;
            }
            placed.push(card);
            let badge = Rect::from_min_max(
                egui::pos2(card.right() - 4.0 * s - badge_w, card.top() + 4.0 * s),
                egui::pos2(card.right() - 4.0 * s, card.bottom() - 4.0 * s),
            );
            Some((card, badge))
        })
        .collect()
}

/// Draws `plates` (nearest first) under everything else on the screen.
pub fn paint(ui: &egui::Ui, plates: &[Plate]) {
    if plates.is_empty() {
        return;
    }
    let screen = ui.max_rect();
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("sixm-nameplates"),
    ));
    let width = |text: &str, size: f32| {
        painter
            .layout_no_wrap(text.to_owned(), FontId::proportional(size), Color32::WHITE)
            .size()
            .x
    };
    let places = layout(screen, plates, width);
    // Farthest first, so a nearer plate is drawn over it.
    for (p, place) in plates.iter().zip(places).rev() {
        let Some((card, badge)) = place else { continue };
        let s = p.scale.clamp(0.5, 1.5);
        let fade = |c: Color32| c.gamma_multiply(p.opacity.clamp(0.0, 1.0));
        painter.rect_filled(
            card.translate(vec2(0.0, 2.0)),
            6.0 * s,
            fade(Color32::from_black_alpha(90)),
        );
        painter.rect_filled(
            card,
            6.0 * s,
            fade(Color32::from_rgba_unmultiplied(18, 18, 24, 225)),
        );
        painter.rect_stroke(
            card,
            6.0 * s,
            Stroke::new(1.0, fade(Color32::from_white_alpha(28))),
            egui::StrokeKind::Inside,
        );
        let bar = Rect::from_min_size(
            card.min + vec2(0.0, 5.0 * s),
            vec2(3.0 * s, card.height() - 10.0 * s),
        );
        painter.rect_filled(bar, 1.5 * s, fade(PINK));
        let text_left = card.left() + 4.0 * s + 8.0 * s;
        painter.text(
            egui::pos2(text_left + 1.0, card.center().y + 1.0),
            egui::Align2::LEFT_CENTER,
            &p.name,
            FontId::proportional(NAME * s),
            fade(Color32::from_black_alpha(200)),
        );
        painter.text(
            egui::pos2(text_left, card.center().y),
            egui::Align2::LEFT_CENTER,
            &p.name,
            FontId::proportional(NAME * s),
            fade(Color32::from_gray(240)),
        );
        painter.rect_filled(badge, 4.0 * s, fade(PINK.gamma_multiply(0.22)));
        painter.text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            format!("{:02}", p.id),
            FontId::proportional(BADGE * s),
            fade(PINK),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plate(x: f32, y: f32, name: &str, id: u32, scale: f32) -> Plate {
        Plate {
            x,
            y,
            name: name.into(),
            id,
            scale,
            opacity: 1.0,
        }
    }

    /// Text as wide as 0.6 of its size a letter, as egui's font about is.
    fn width(text: &str, size: f32) -> f32 {
        text.chars().count() as f32 * size * 0.6
    }

    const SCREEN: Rect = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1920.0, 1080.0));

    #[test]
    fn a_plate_sits_above_the_head_with_its_badge_inside() {
        let places = layout(SCREEN, &[plate(0.5, 0.5, "Ann", 24, 1.0)], width);
        let (card, badge) = places[0].unwrap();
        assert!(card.bottom() <= 540.0 && card.bottom() > 520.0, "{card:?}");
        assert!((card.center().x - 960.0).abs() <= 1.0);
        assert!(card.contains_rect(badge) && badge.left() > card.center().x);
    }

    #[test]
    fn a_farther_plate_is_smaller_and_never_covers_a_nearer_one() {
        let near = plate(0.5, 0.5, "Ann", 7, 1.0);
        let far = plate(0.5, 0.5, "Bo", 9, 0.72);
        assert_eq!(layout(SCREEN, &[near.clone(), far.clone()], width)[1], None);
        let apart = plate(0.8, 0.5, "Bo", 9, 0.72);
        let places = layout(SCREEN, &[near, apart], width);
        let (a, b) = (places[0].unwrap().0, places[1].unwrap().0);
        assert!(b.height() < a.height());
    }

    #[test]
    fn plates_at_the_edge_stay_on_the_screen() {
        for x in [0.0, 1.0] {
            let (card, _) =
                layout(SCREEN, &[plate(x, 0.5, "A long name here", 3, 1.0)], width)[0].unwrap();
            assert!(card.left() >= 8.0 && card.right() <= 1912.0, "{card:?}");
        }
    }
}
