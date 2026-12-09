//! Frame-local in-game nameplates. No host ABI changes or desktop overlay.
use larp_mod_api::{Args, Mod, Vector3, game, natives as n, script};
use larp_net::View;
use std::time::{Duration, Instant};

const MAX_TAGS: usize = 4;
const MAX_CANDIDATES: usize = 8;
const RANGE: f32 = 24.0;
const MAX_NAME_CHARS: usize = 16;
const MAX_DRAW_RECTS: usize = 320;

fn remote(local: Option<u32>, id: u32, loopback: bool) -> bool {
    local.is_some_and(|me| me != id) && id != 0 && !loopback
}
fn projected(x: f32, y: f32) -> bool {
    (0.04..=0.96).contains(&x) && (0.08..=0.96).contains(&y)
}

// Small bitmap font for nameplates. Each number is one 3-bit row.
fn glyph(c: u8) -> [u8; 5] {
    match c {
        b'P' => [6, 5, 6, 4, 4],
        b'l' => [4, 4, 4, 4, 3],
        b'a' => [0, 6, 1, 7, 7],
        b'y' => [0, 5, 7, 1, 6],
        b'e' => [0, 2, 7, 4, 3],
        b'r' => [0, 0, 6, 5, 4],
        b'[' => [6, 4, 4, 4, 6],
        b']' => [3, 1, 1, 1, 3],
        b'0' => [7, 5, 5, 5, 7],
        b'1' => [2, 6, 2, 2, 7],
        b'2' => [7, 1, 7, 4, 7],
        b'3' => [7, 1, 3, 1, 7],
        b'4' => [5, 5, 7, 1, 1],
        b'5' => [7, 4, 7, 1, 7],
        b'6' => [7, 4, 7, 5, 7],
        b'7' => [7, 1, 1, 1, 1],
        b'8' => [7, 5, 7, 5, 7],
        b'9' => [7, 5, 7, 1, 7],
        b'A' => [2, 5, 7, 5, 5],
        b'B' => [6, 5, 6, 5, 6],
        b'C' => [3, 4, 4, 4, 3],
        b'D' => [6, 5, 5, 5, 6],
        b'E' => [7, 4, 6, 4, 7],
        b'F' => [7, 4, 6, 4, 4],
        b'G' => [3, 4, 5, 5, 3],
        b'H' => [5, 5, 7, 5, 5],
        b'I' => [7, 2, 2, 2, 7],
        b'J' => [1, 1, 1, 5, 2],
        b'K' => [5, 5, 6, 5, 5],
        b'L' => [4, 4, 4, 4, 7],
        b'M' => [5, 7, 7, 5, 5],
        b'N' => [5, 7, 7, 7, 5],
        b'O' => [2, 5, 5, 5, 2],
        b'Q' => [2, 5, 5, 3, 1],
        b'R' => [6, 5, 6, 5, 5],
        b'S' => [3, 4, 2, 1, 6],
        b'T' => [7, 2, 2, 2, 2],
        b'U' => [5, 5, 5, 5, 7],
        b'V' => [5, 5, 5, 5, 2],
        b'W' => [5, 5, 7, 7, 5],
        b'X' => [5, 5, 2, 5, 5],
        b'Y' => [5, 5, 2, 2, 2],
        b'Z' => [7, 1, 2, 4, 7],
        b'b' => [4, 4, 6, 5, 6],
        b'c' => [0, 0, 3, 4, 3],
        b'd' => [1, 1, 3, 5, 3],
        b'f' => [3, 2, 7, 2, 2],
        b'g' => [0, 3, 5, 3, 6],
        b'h' => [4, 4, 6, 5, 5],
        b'i' => [2, 0, 2, 2, 2],
        b'j' => [1, 0, 1, 5, 2],
        b'k' => [4, 4, 5, 6, 5],
        b'm' => [0, 0, 7, 7, 5],
        b'n' => [0, 0, 6, 5, 5],
        b'o' => [0, 0, 2, 5, 2],
        b'p' => [0, 0, 6, 5, 6],
        b'q' => [0, 0, 3, 5, 3],
        b's' => [0, 0, 3, 2, 6],
        b't' => [2, 7, 2, 2, 1],
        b'u' => [0, 0, 5, 5, 3],
        b'v' => [0, 0, 5, 5, 2],
        b'w' => [0, 0, 5, 7, 7],
        b'x' => [0, 0, 5, 2, 5],
        b'z' => [0, 0, 7, 2, 7],
        b'-' => [0, 0, 7, 0, 0],
        b'_' => [0, 0, 0, 0, 7],
        b'.' => [0, 0, 0, 0, 2],
        b'?' => [6, 1, 2, 0, 2],
        b' ' => [0, 0, 0, 0, 0],
        _ => [6, 1, 2, 0, 2],
    }
}

// Merge adjacent pixels into a single horizontal or vertical stroke.
fn strokes(mut rows: [u8; 5], mut rect: impl FnMut(usize, usize, usize, usize)) {
    for y in 0..5 {
        for x in 0..3 {
            let bit = 4 >> x;
            if rows[y] & bit == 0 {
                continue;
            }
            let w = (x..3).take_while(|c| rows[y] & (4 >> c) != 0).count();
            let h = (y..5).take_while(|r| rows[*r] & bit != 0).count();
            let (w, h) = if w >= h { (w, 1) } else { (1, h) };
            for row in &mut rows[y..y + h] {
                for c in x..x + w {
                    *row &= !(4 >> c);
                }
            }
            rect(x, y, w, h);
        }
    }
}

fn plate_label(name: &str, id: u32) -> String {
    use std::fmt::Write;
    let mut label: String = name
        .trim()
        .chars()
        .take(MAX_NAME_CHARS)
        .map(|c| match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | ' ' | '_' | '-' | '.' => c,
            _ if c.is_whitespace() => ' ',
            _ => '?',
        })
        .collect();
    while label.ends_with(' ') {
        label.pop();
    }
    if label.is_empty() {
        label.push_str("Player");
    }
    let _ = write!(label, "[{id}]");
    label
}

fn rect_count(label: &str) -> usize {
    let mut count = 1;
    for c in label.bytes() {
        strokes(glyph(c), |_, _, _, _| count += 1);
    }
    count
}

fn layout(
    label: &str,
    x: f32,
    y: f32,
    aspect: f32,
    mut draw: impl FnMut(f32, f32, f32, f32, bool),
) {
    let dy = 0.0034;
    let dx = dy / aspect;
    let width = (label.len() * 4 - 1) as f32;
    let center = x.clamp((width + 4.0) * dx / 2.0, 1.0 - (width + 4.0) * dx / 2.0);
    let left = center - width * dx / 2.0;
    let top = y - 7.0 * dy;
    draw(center, top + 2.5 * dy, (width + 3.0) * dx, 7.0 * dy, true);
    for (i, c) in label.bytes().enumerate() {
        strokes(glyph(c), |col, row, w, h| {
            let xx = left + (i * 4 + col) as f32 * dx;
            let yy = top + row as f32 * dy;
            draw(
                xx + w as f32 * dx / 2.0,
                yy + h as f32 * dy / 2.0,
                w as f32 * dx,
                h as f32 * dy,
                false,
            );
        });
    }
}

pub(crate) fn draw(m: &Mod, view: &View) {
    let Some(me) = game::player_ped(m) else {
        return;
    };
    let Some(here) = game::coords(m, me) else {
        return;
    };
    if view.id.is_none() || !crate::world::screen_faded_in(m) {
        return;
    }
    let now = Instant::now();
    let mut nearby: Vec<_> = crate::puppets::plate_guids()
        .into_iter()
        .filter_map(|(id, guid)| {
            let peer = view.players.get(&id)?;
            if guid == me || !remote(view.id, id, id == 99 && peer.key == "00000000") {
                return None;
            }
            let (state, at) = view.states.get(&id)?;
            let [x, y, z] = state.pos;
            let distance = here.distance(Vector3::new(x, y, z));
            (distance <= RANGE && now.saturating_duration_since(*at) <= Duration::from_secs(2))
                .then_some((distance, id, guid, &peer.name))
        })
        .collect();
    nearby.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut tags = Vec::with_capacity(MAX_TAGS);
    // Bound the native budget, including when all nearby players are off screen.
    for (_, id, guid, name) in nearby.into_iter().take(MAX_CANDIDATES) {
        if !m
            .call(n::IS_ENTITY_ON_SCREEN, &Args::new().guid(guid))
            .is_some_and(|r| r.bool())
            || !m
                .call(n::IS_ENTITY_OCCLUDED, &Args::new().guid(guid))
                .is_some_and(|r| !r.bool())
        {
            continue;
        }
        let Some(at) = game::coords(m, guid) else {
            continue;
        };
        let head = Vector3::new(at.x, at.y, at.z + 1.12);
        let (mut x, mut y) = (f32::NAN, f32::NAN);
        let visible = m
            .call(
                n::GET_SCREEN_COORD_FROM_WORLD_COORD,
                &Args::new().vector(head).ptr(&mut x).ptr(&mut y),
            )
            .is_some_and(|r| r.bool());
        if visible && projected(x, y) {
            tags.push((id, x, y, name));
            if tags.len() == MAX_TAGS {
                break;
            }
        }
    }
    if tags.is_empty() {
        return;
    }
    let aspect = m
        .call(n::GET_ASPECT_RATIO, &Args::new())
        .map(|r| r.float())
        .filter(|a| (1.0..=5.0).contains(a))
        .unwrap_or(16.0 / 9.0);
    let mut rects_left = MAX_DRAW_RECTS;
    for (id, x, y, name) in tags {
        let label = plate_label(name, id);
        let needed = rect_count(&label);
        if needed > rects_left {
            continue;
        }
        rects_left -= needed;
        let mut available = true;
        layout(&label, x, y, aspect, |x, y, w, h, background| {
            if available {
                let [r, g, b, a] = if background {
                    [12, 15, 19, 210]
                } else {
                    [250, 251, 255, 255]
                };
                // The build's DRAW_RECT wrapper delegates to DRAW_RECT_RT
                // with slot -1 (default game screen) and heading 0.
                available =
                    script::draw::draw_rect_rt(m, -1, x, y, w, h, 0.0, r, g, b, a).is_some();
            }
        });
        if !available {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_connected_remote_players() {
        assert!(remote(Some(2), 3, false));
        assert!(!remote(Some(2), 2, false));
        assert!(!remote(Some(2), 99, true));
        assert!(!remote(None, 3, false));
        assert!(!remote(Some(2), 0, false));
    }
    #[test]
    fn projection_rejects_edges_and_invalid_returns() {
        assert!(projected(0.5, 0.5));
        assert!(!projected(f32::NAN, 0.5));
        assert!(!projected(0.5, f32::INFINITY));
        assert!(!projected(1.1, 0.5));
        assert!(!projected(0.5, 0.02));
    }
    #[test]
    fn strokes_reproduce_every_supported_glyph_without_overlap() {
        for c in b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz[]0123456789_-.?" {
            let mut actual = [0; 5];
            let bitmap = glyph(*c);
            assert_ne!(bitmap, [0; 5]);
            strokes(bitmap, |x, y, w, h| {
                for row in &mut actual[y..y + h] {
                    for col in x..x + w {
                        let bit = 4 >> col;
                        assert_eq!(*row & bit, 0);
                        *row |= bit;
                    }
                }
            });
            assert_eq!(actual, bitmap);
        }
    }
    #[test]
    fn names_keep_case_and_id_with_safe_fallbacks() {
        assert_eq!(plate_label("troid", 2), "troid[2]");
        assert_eq!(plate_label("  Bobby_Boi-2.  ", 17), "Bobby_Boi-2.[17]");
        assert_eq!(plate_label("  ", 2), "Player[2]");
        assert_eq!(plate_label("a\u{202e}b", 7), "a?b[7]");
        assert_eq!(
            plate_label("abcdefghijklmnopq", 123),
            "abcdefghijklmnop[123]"
        );
    }
    #[test]
    fn labels_fit_and_have_a_bounded_draw_budget() {
        let widest = plate_label("m".repeat(MAX_NAME_CHARS).as_str(), u32::MAX);
        assert!(rect_count(&widest) <= MAX_DRAW_RECTS);
        assert!(4 * rect_count("troid[2]") <= MAX_DRAW_RECTS);
        let mut drawn = 0;
        layout(&widest, 0.5, 0.5, 1.0, |_, _, _, _, _| drawn += 1);
        assert_eq!(drawn, rect_count(&widest));
        for (x, y) in [(0.04, 0.08), (0.5, 0.5), (0.96, 0.96)] {
            layout(&widest, x, y, 1.0, |cx, cy, w, h, _| {
                assert!(cx - w / 2.0 > 0.0 && cx + w / 2.0 < 1.0);
                assert!(cy - h / 2.0 > 0.0 && cy + h / 2.0 < y);
            });
        }
    }
}
