//! Engine-owned markers for the race resource, at the checkpoints the race
//! script names (the next one, the one after, the finish, your grid spot).
//! Lua gets no handles and at most [`MAX_MARKS`] marks, each a position, a
//! kind and a short label; the host makes, moves and removes them and takes
//! them all away when the resource stops.
//!
//! Checkpoints are the game's own race checkpoints ([`crate::script_markers`]
//! kind [2]): the next one and the finish stand as the tall beam with its
//! distance, the one after is on the map only, and each brings its own map
//! blip ("Checkpoint", or the flag of "Finish Line"). The grid spot is a
//! blip. A build without those natives gets blips for all of them.
//!
//! The race itself (who is in it, the countdown, which checkpoints count,
//! the finish order) is the server's: see `docs/dev/races.md`.
use std::time::{Duration, Instant};

use larp_mod_api::{Args, Mod, Vector3, natives as n};
use mlua::Table;

pub(crate) const RESOURCE: &str = "race";
pub(crate) const MAX_MARKS: usize = 4;
/// How often live blips are checked against the game while nothing changes.
const RECHECK: Duration = Duration::from_millis(500);
/// `blip_style_objective`: the style the game's own missions give the place
/// to drive to next (read off mission blips; see the design note).
const STYLE_OBJECTIVE: u32 = 0x1857_A152;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The checkpoint to drive through now.
    Next,
    /// The one after it, so a driver can take the line.
    After,
    /// The last checkpoint.
    Finish,
    /// Where this racer lines up before the start.
    Grid,
}

impl Kind {
    pub(crate) fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "next" => Kind::Next,
            "after" => Kind::After,
            "finish" => Kind::Finish,
            "grid" => Kind::Grid,
            _ => return None,
        })
    }
    /// The blip style for each kind. One style until the game's own race
    /// styles are found; the label tells them apart on the map.
    fn style(self) -> u32 {
        match self {
            Kind::Next | Kind::After | Kind::Finish | Kind::Grid => STYLE_OBJECTIVE,
        }
    }
}

type Pos = [f32; 3];

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mark {
    pub(crate) pos: Pos,
    pub(crate) kind: Kind,
    pub(crate) label: String,
}

fn valid(pos: Pos) -> bool {
    pos.into_iter()
        .all(|c| c.is_finite() && c.abs() < 100_000.0)
}

/// Checks one mark as a script gave it.
pub(crate) fn mark(
    x: f32,
    y: f32,
    z: f32,
    kind: &str,
    label: Option<&str>,
) -> Result<Mark, String> {
    let pos = [x, y, z];
    if !valid(pos) {
        return Err("a race mark needs finite x, y and z below 100000".to_owned());
    }
    let kind = Kind::parse(kind).ok_or_else(|| {
        format!("unknown race mark kind {kind:?}: use next, after, finish or grid")
    })?;
    let label = crate::playerblips::label_text(label.unwrap_or(match kind {
        Kind::Next | Kind::After => "Checkpoint",
        Kind::Finish => "Finish",
        Kind::Grid => "Grid",
    }));
    Ok(Mark { pos, kind, label })
}

/// `race.marks(list)`: a list of `{x, y, z, kind, label?}` tables.
pub(crate) fn parse(list: &Table) -> mlua::Result<Vec<Mark>> {
    let mut out = Vec::new();
    for entry in list.sequence_values::<Table>() {
        let entry = entry?;
        if out.len() == MAX_MARKS {
            return Err(mlua::Error::runtime(format!(
                "at most {MAX_MARKS} race marks"
            )));
        }
        let label: Option<String> = entry.get("label")?;
        let kind: String = entry.get("kind")?;
        out.push(
            mark(
                entry.get("x")?,
                entry.get("y")?,
                entry.get("z")?,
                &kind,
                label.as_deref(),
            )
            .map_err(mlua::Error::runtime)?,
        );
    }
    Ok(out)
}

pub(crate) fn supported(m: &Mod) -> bool {
    crate::playerblips::supported(m)
}

/// The game's handles for marks: `kind` says which family a handle is in
/// (a race checkpoint's or a blip's).
trait Backend {
    fn add(&mut self, pos: Pos, kind: Kind) -> Option<i32>;
    fn exists(&self, handle: i32, kind: Kind) -> bool;
    fn label(&mut self, handle: i32, kind: Kind, text: &str) -> bool;
    /// False when it could not be moved in place (it is then remade).
    fn move_to(&mut self, handle: i32, kind: Kind, pos: Pos) -> bool;
    fn remove(&mut self, handle: i32, kind: Kind);
}

struct Native<'a> {
    m: &'a Mod,
    checkpoints: bool,
}
impl<'a> Native<'a> {
    fn new(m: &'a Mod) -> Self {
        Self { m, checkpoints: crate::script_markers::supported(m) }
    }
    /// Whether this kind is one of the game's race checkpoints here.
    fn checkpoint(&self, kind: Kind) -> bool {
        self.checkpoints && kind != Kind::Grid
    }
}
fn vec(pos: Pos) -> Vector3 {
    Vector3::new(pos[0], pos[1], pos[2])
}
impl Backend for Native<'_> {
    fn add(&mut self, pos: Pos, kind: Kind) -> Option<i32> {
        if self.checkpoint(kind) {
            let beam = kind != Kind::After;
            return crate::script_markers::checkpoint(self.m, vec(pos), beam, kind == Kind::Finish);
        }
        let h = self
            .m
            .call(
                n::BLIP_ADD_FOR_COORDS,
                &Args::new().int(kind.style() as i32).vector(vec(pos)),
            )?
            .int();
        (h != 0 && self.exists(h, kind)).then_some(h)
    }
    fn exists(&self, handle: i32, kind: Kind) -> bool {
        // A checkpoint made without its trigger stays until removed.
        self.checkpoint(kind)
            || self
                .m
                .call(n::DOES_BLIP_EXIST, &Args::new().int(handle))
                .is_some_and(|r| r.bool())
    }
    fn label(&mut self, handle: i32, kind: Kind, text: &str) -> bool {
        // A checkpoint's blip carries the game's own name.
        self.checkpoint(kind) || crate::playerblips::label(self.m, handle, text)
    }
    fn move_to(&mut self, handle: i32, kind: Kind, pos: Pos) -> bool {
        !self.checkpoint(kind)
            && self
                .m
                .call(
                    n::SET_BLIP_COORDS,
                    &Args::new().int(handle).vector(vec(pos)),
                )
                .is_some_and(|r| r.bool())
    }
    fn remove(&mut self, mut handle: i32, kind: Kind) {
        if self.checkpoint(kind) {
            crate::script_markers::remove(self.m, handle);
        } else if self.exists(handle, kind) {
            // The title dereferences and clears a writable 32-bit handle.
            let _ = self.m.call(n::REMOVE_BLIP, &Args::new().ptr(&mut handle));
        }
    }
}

struct Live {
    handle: i32,
    mark: Mark,
}

#[derive(Default)]
pub(crate) struct RaceMarks {
    /// One slot per mark, in the order the script listed them.
    live: Vec<Option<Live>>,
    /// The list last reconciled, to skip the work while it stays the same.
    applied: Vec<Mark>,
    last: Option<Instant>,
    add_failed: u32,
}

fn d2(a: Pos, b: Pos) -> f32 {
    a.into_iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum()
}

impl RaceMarks {
    fn reconcile(&mut self, want: &[Mark], engine: &mut impl Backend) {
        let want = &want[..want.len().min(MAX_MARKS)];
        self.live.resize_with(MAX_MARKS, || None);
        for (i, slot) in self.live.iter_mut().enumerate() {
            let target = want.get(i);
            // The same kind still in the game: move and relabel in place.
            if let (Some(live), Some(w)) = (slot.as_mut(), target) {
                let kind = w.kind;
                if live.mark.kind == kind && engine.exists(live.handle, kind) {
                    let stays = d2(live.mark.pos, w.pos) < 0.1225;
                    if stays || engine.move_to(live.handle, kind, w.pos) {
                        live.mark.pos = w.pos;
                        if live.mark.label != w.label && engine.label(live.handle, kind, &w.label) {
                            live.mark.label.clone_from(&w.label);
                        }
                        continue;
                    }
                }
            }
            if let Some(old) = slot.take() {
                engine.remove(old.handle, old.mark.kind);
            }
            if let Some(w) = target {
                match engine.add(w.pos, w.kind) {
                    Some(handle) => {
                        let mut mark = w.clone();
                        if !engine.label(handle, w.kind, &w.label) {
                            mark.label.clear();
                        }
                        *slot = Some(Live { handle, mark });
                    }
                    None => self.add_failed = self.add_failed.saturating_add(1),
                }
            }
        }
        self.applied = want.to_vec();
    }

    fn drop_all(&mut self, engine: &mut impl Backend) {
        for live in self.live.drain(..).flatten() {
            engine.remove(live.handle, live.mark.kind);
        }
        self.applied.clear();
        self.last = None;
    }

    /// Removes every race blip (the resource stopped, leaving a server).
    pub(crate) fn clear(&mut self, m: &Mod) {
        self.drop_all(&mut Native::new(m));
    }

    pub(crate) fn report(&self, m: &Mod) -> String {
        format!(
            "Race marks: natives {} | live {} | create failed {}",
            if supported(m) { "ready" } else { "missing" },
            self.live.iter().flatten().count(),
            self.add_failed
        )
    }

    /// Each frame: brings the game's blips in line with what the script
    /// asked for when it changed, and re-checks them twice a second.
    pub(crate) fn tick(&mut self, m: &Mod, enabled: bool, want: &[Mark]) {
        if !enabled {
            if !self.live.is_empty() {
                self.clear(m);
            }
            return;
        }
        let now = Instant::now();
        let due = self
            .last
            .is_none_or(|t| now.saturating_duration_since(t) >= RECHECK);
        if want == self.applied.as_slice() && !due {
            return;
        }
        self.last = Some(now);
        self.reconcile(want, &mut Native::new(m));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Mock {
        next: i32,
        handles: BTreeMap<i32, (Pos, Kind)>,
        labels: BTreeMap<i32, String>,
        moved: usize,
        removed: usize,
        /// Like the game's race checkpoints: they can't be moved.
        fixed: bool,
    }
    impl Backend for Mock {
        fn add(&mut self, pos: Pos, kind: Kind) -> Option<i32> {
            self.next += 1;
            self.handles.insert(self.next, (pos, kind));
            Some(self.next)
        }
        fn exists(&self, h: i32, _: Kind) -> bool {
            self.handles.contains_key(&h)
        }
        fn label(&mut self, h: i32, _: Kind, text: &str) -> bool {
            self.labels.insert(h, text.to_owned());
            true
        }
        fn move_to(&mut self, h: i32, _: Kind, pos: Pos) -> bool {
            let Some(e) = self.handles.get_mut(&h).filter(|_| !self.fixed) else {
                return false;
            };
            e.0 = pos;
            self.moved += 1;
            true
        }
        fn remove(&mut self, h: i32, _: Kind) {
            if self.handles.remove(&h).is_some() {
                self.removed += 1;
            }
        }
    }

    fn m(x: f32, kind: &str, label: &str) -> Mark {
        mark(x, 0.0, 0.0, kind, Some(label)).unwrap()
    }

    #[test]
    fn marks_are_checked() {
        assert!(mark(f32::NAN, 0.0, 0.0, "next", None).is_err());
        assert!(mark(0.0, 200_000.0, 0.0, "next", None).is_err());
        assert!(mark(0.0, 0.0, 0.0, "boost", None).is_err());
        assert_eq!(mark(1.0, 2.0, 3.0, "finish", None).unwrap().label, "Finish");
        assert_eq!(
            mark(1.0, 2.0, 3.0, "next", Some("~Check<point> 2~"))
                .unwrap()
                .label,
            "Checkpoint 2"
        );
    }

    #[test]
    fn a_passed_checkpoint_moves_the_marks_on_without_remaking_them() {
        let (mut e, mut t) = (Mock::default(), RaceMarks::default());
        t.reconcile(
            &[
                m(10.0, "next", "Checkpoint 1"),
                m(20.0, "after", "Checkpoint 2"),
            ],
            &mut e,
        );
        assert_eq!(e.next, 2);
        // Through checkpoint 1: the same two blips move up and are relabelled.
        t.reconcile(
            &[
                m(20.0, "next", "Checkpoint 2"),
                m(30.0, "after", "Checkpoint 3"),
            ],
            &mut e,
        );
        assert_eq!((e.next, e.moved, e.removed), (2, 2, 0));
        assert_eq!(e.labels[&1], "Checkpoint 2");
        // The last stretch: one mark, a different kind, so it is remade.
        t.reconcile(&[m(30.0, "finish", "Finish")], &mut e);
        assert_eq!((e.next, e.removed), (3, 2));
        assert_eq!(e.handles[&3], ([30.0, 0.0, 0.0], Kind::Finish));
        t.drop_all(&mut e);
        assert!(e.handles.is_empty());
    }

    #[test]
    fn a_checkpoint_that_cannot_move_is_remade_where_it_is_wanted() {
        let mut e = Mock { fixed: true, ..Mock::default() };
        let mut t = RaceMarks::default();
        t.reconcile(&[m(10.0, "next", "Checkpoint 1")], &mut e);
        t.reconcile(&[m(10.0, "next", "Checkpoint 1")], &mut e);
        assert_eq!((e.next, e.removed), (1, 0), "an unchanged mark is left alone");
        t.reconcile(&[m(20.0, "next", "Checkpoint 2")], &mut e);
        assert_eq!((e.next, e.removed), (2, 1));
        assert_eq!(e.handles[&2], ([20.0, 0.0, 0.0], Kind::Next));
    }

    #[test]
    fn a_blip_the_game_dropped_comes_back() {
        let (mut e, mut t) = (Mock::default(), RaceMarks::default());
        let want = [m(10.0, "next", "Checkpoint 1")];
        t.reconcile(&want, &mut e);
        e.handles.clear();
        t.reconcile(&want, &mut e);
        assert_eq!(e.next, 2);
        assert!(e.handles.contains_key(&2));
    }

    #[test]
    fn at_most_four_marks() {
        let (mut e, mut t) = (Mock::default(), RaceMarks::default());
        let want: Vec<Mark> = (0..6).map(|i| m(i as f32 * 10.0, "after", "x")).collect();
        t.reconcile(&want, &mut e);
        assert_eq!(e.handles.len(), MAX_MARKS);
    }
}
