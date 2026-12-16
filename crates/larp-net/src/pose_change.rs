//! How much of a player's body pose changes from one to the next, counted
//! on the server for the log. It decides whether poses sent as changes
//! (only the bones that moved since a full one) would be worth a new wire
//! format: plan part 6 of the traffic work. Nothing here changes what is sent.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Tolerances (in the compact format's steps, 1/511 of a component's range)
/// a bone counts as moved beyond.
const TOLERANCE: [u32; 3] = [0, 2, 8];

static POSES: AtomicU64 = AtomicU64::new(0);
static POSE_BYTES: AtomicU64 = AtomicU64::new(0);
static BONE_BYTES: AtomicU64 = AtomicU64::new(0);
static BONES: AtomicU64 = AtomicU64::new(0);
static MOVED: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];

/// The bone words of a compact pose: 4 bytes each.
fn bones(compact: &[u8]) -> Option<&[u8]> {
    let (start, count) = crate::compact_pose::layout(compact, true)?;
    compact.get(start + 5..start + 5 + 4 * count)
}

/// Whether bone word `a` differs from `b` by more than `tol` steps.
fn moved(a: u32, b: u32, tol: u32) -> bool {
    if a & 3 != b & 3 {
        return true;
    }
    (0..3).any(|k| {
        let (x, y) = ((a >> (2 + 10 * k)) & 1023, (b >> (2 + 10 * k)) & 1023);
        x.abs_diff(y) > tol
    })
}

/// A sender's compact pose `now`, after its last one `last`.
pub(crate) fn note(last: Option<&[u8]>, now: &[u8]) {
    let Some(new) = bones(now) else { return };
    POSES.fetch_add(1, Relaxed);
    POSE_BYTES.fetch_add(now.len() as u64, Relaxed);
    BONE_BYTES.fetch_add(new.len() as u64, Relaxed);
    let Some(old) = last.and_then(bones).filter(|o| o.len() == new.len()) else { return };
    let word = |c: &[u8]| u32::from_le_bytes(c.try_into().unwrap_or_default());
    BONES.fetch_add((new.len() / 4) as u64, Relaxed);
    for (a, b) in new.chunks_exact(4).zip(old.chunks_exact(4)) {
        for (i, tol) in TOLERANCE.iter().enumerate() {
            if moved(word(a), word(b), *tol) {
                MOVED[i].fetch_add(1, Relaxed);
            }
        }
    }
}

/// The counts since the last call, as a log line; `None` with no poses.
pub(crate) fn take() -> Option<String> {
    let poses = POSES.swap(0, Relaxed);
    let (bytes, bone_bytes, bones) = (POSE_BYTES.swap(0, Relaxed), BONE_BYTES.swap(0, Relaxed), BONES.swap(0, Relaxed));
    let moved = MOVED.each_ref().map(|m| m.swap(0, Relaxed));
    if poses == 0 {
        return None;
    }
    let pct = |n: u64| 100.0 * n as f64 / bones.max(1) as f64;
    Some(format!(
        "pose change: poses={poses} avg_B={} bone_B_pct={:.0} compared_bones={bones} moved_pct[>0,>2,>8 steps]=[{:.0}, {:.0}, {:.0}]",
        bytes / poses, 100.0 * bone_bytes as f64 / bytes.max(1) as f64, pct(moved[0]), pct(moved[1]), pct(moved[2])
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bone_moved_only_past_the_tolerance_or_when_its_largest_component_changes() {
        let w = |l: u32, a: u32, b: u32, c: u32| l | a << 2 | b << 12 | c << 22;
        assert!(!moved(w(1, 500, 600, 700), w(1, 500, 600, 700), 0));
        assert!(moved(w(1, 500, 600, 700), w(1, 501, 600, 700), 0));
        assert!(!moved(w(1, 500, 600, 700), w(1, 502, 598, 700), 2));
        assert!(moved(w(1, 500, 600, 700), w(1, 500, 600, 703), 2));
        assert!(moved(w(1, 500, 600, 700), w(2, 500, 600, 700), 8));
    }

    #[test]
    fn the_same_pose_twice_moves_nothing_and_counts_every_bone() {
        use crate::{compact_pose::pack, proto::encode_pose, server::crowd_meter::pose};
        let p = pack(&encode_pose(1, 2, &pose(10, true, false))).unwrap();
        let _ = take();
        note(None, &p);
        note(Some(&p), &p);
        let line = take().unwrap();
        assert!(line.contains("poses=2"), "{line}");
        assert!(line.contains("[0, 0, 0]"), "{line}");
        assert!(!line.contains("compared_bones=0"), "{line}");
        assert!(take().is_none());
    }
}
