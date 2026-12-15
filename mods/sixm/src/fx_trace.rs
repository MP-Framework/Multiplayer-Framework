//! `fxtrace`: records which natives the game calls, and with what, for a
//! while, to learn what the title's own scripts do (as its character switch:
//! which screen effect and which sounds). A developer's tool, off unless
//! asked for.
//!
//! Each handler's first instructions go to a trampoline, and the handler's
//! entry jumps to a thunk that names the native and calls [`logged`], which
//! notes the call and runs the trampoline. Only handlers whose entry is one
//! of the few plain shapes [`movable`] knows are hooked. Every native call
//! made in the time is kept once per native and arguments, with when it was
//! first made and how often; a string an argument points at is kept too. On
//! `fxtrace stop` (or after [`LIMIT`]) the handlers are put back as they were
//! and the record is written to sixm's folder.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use larp_mod_api::{Mod, catalog};

/// Recording stops by itself after this long.
const LIMIT: Duration = Duration::from_secs(180);
/// Argument slots kept per call.
const SLOTS: usize = 8;
/// Distinct calls kept, at most.
const MOST: usize = 400_000;
/// The entry's bytes the jump to a thunk takes: `mov rax, imm64; jmp rax`.
const JUMP: usize = 12;

struct Hooked {
    at: usize,
    was: Vec<u8>,
}

struct Seen {
    first: u32,
    count: u32,
    strings: Vec<(usize, String)>,
}

struct Record {
    since: Instant,
    seen: HashMap<(u32, [u64; SLOTS]), Seen>,
    full: bool,
}

static HOOKED: Mutex<Vec<Hooked>> = Mutex::new(Vec::new());
static RECORD: Mutex<Option<Record>> = Mutex::new(None);
static ON: AtomicBool = AtomicBool::new(false);
/// Each catalog entry's trampoline, or 0.
static TRAMPOLINES: OnceLock<Box<[AtomicUsize]>> = OnceLock::new();

fn record() -> MutexGuard<'static, Option<Record>> {
    RECORD.lock().unwrap_or_else(PoisonError::into_inner)
}

fn trampolines() -> &'static [AtomicUsize] {
    TRAMPOLINES.get_or_init(|| {
        (0..catalog::CATALOG.len())
            .map(|_| AtomicUsize::new(0))
            .collect()
    })
}

/// How many of a handler's first bytes can be moved, at least [`JUMP`], if
/// they are only the plain instructions a handler starts with: pushes, a
/// `sub rsp`, the `cmp dword [rcx+10h], 0` of the argument count and a
/// `mov r64, rcx`. None of them is relative, so they run anywhere.
pub(crate) fn movable(code: &[u8]) -> Option<usize> {
    let mut n = 0;
    while n < JUMP {
        let rest = code.get(n..)?;
        n += match rest {
            [0x50..=0x57, ..] => 1,
            [0x41, 0x50..=0x57, ..] => 2,
            [0x48, 0x83, 0xEC, _, ..] => 4,
            [0x48, 0x81, 0xEC, _, _, _, _, ..] => 7,
            [0x83, 0x79, 0x10, 0x00, ..] => 4,
            [0x48 | 0x49, 0x89, 0xC8..=0xCF, ..] => 3,
            _ => return None,
        };
    }
    Some(n)
}

fn abs_jump(to: usize) -> [u8; 14] {
    let mut j = [0xFF, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    j[6..].copy_from_slice(&to.to_le_bytes());
    j
}

fn rax_jump(to: usize) -> [u8; JUMP] {
    let mut j = [0x48, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xE0];
    j[2..10].copy_from_slice(&to.to_le_bytes());
    j
}

/// Where each native call goes while hooked: `index` is the catalog entry's.
extern "system" fn logged(context: *mut usize, index: usize) {
    if ON.load(Ordering::Relaxed) {
        note(context, index);
    }
    let to = trampolines()[index].load(Ordering::Acquire);
    // SAFETY: the handler's moved entry, then the rest of it, set before its
    // entry jumped here.
    let handler: extern "system" fn(*mut usize) = unsafe { std::mem::transmute(to) };
    handler(context);
}

fn note(context: *mut usize, index: usize) {
    // SAFETY: the title's call context: the arguments' pointer at +0, their
    // count at +10h (below zero: asked for the hash only).
    let (args, count) = unsafe {
        (
            *context as *const u64,
            (context as *const u8).add(0x10).cast::<i32>().read(),
        )
    };
    if count < 0 || args.is_null() {
        return;
    }
    let mut slots = [0u64; SLOTS];
    for (i, slot) in slots
        .iter_mut()
        .enumerate()
        .take((count as usize).min(SLOTS))
    {
        // SAFETY: within the `count` arguments the title passes.
        *slot = unsafe { args.add(i).read() };
    }
    let mut guard = record();
    let Some(r) = guard.as_mut() else { return };
    let ms = r.since.elapsed().as_millis() as u32;
    if let Some(seen) = r.seen.get_mut(&(index as u32, slots)) {
        seen.count += 1;
        return;
    }
    if r.seen.len() >= MOST {
        r.full = true;
        return;
    }
    let strings = slots
        .iter()
        .enumerate()
        .take((count as usize).min(SLOTS))
        .filter_map(|(i, &v)| text_at(v as usize).map(|t| (i, t)))
        .collect();
    r.seen.insert(
        (index as u32, slots),
        Seen {
            first: ms,
            count: 1,
            strings,
        },
    );
}

/// The printable text a pointer argument points at, if it is one.
fn text_at(at: usize) -> Option<String> {
    if !(0x1_0000..0x7FFF_FFFF_0000).contains(&at) {
        return None;
    }
    let mut buf = [0u8; 64];
    let got = crate::pool::copy(at, &mut buf) || crate::pool::copy(at, &mut buf[..16]);
    if !got {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0)?;
    (end >= 3 && buf[..end].iter().all(|b| (0x20..0x7F).contains(b)))
        .then(|| String::from_utf8_lossy(&buf[..end]).into_owned())
}

/// Hooks every handler it can; how many.
fn hook(m: &Mod) -> Result<usize, String> {
    let base = crate::pool::title().ok_or("no title")?;
    let mut hooked = HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
    if !hooked.is_empty() {
        return Ok(hooked.len());
    }
    let mut seen_rva = std::collections::HashSet::new();
    let mut plan = Vec::new();
    for (index, info) in catalog::CATALOG.iter().enumerate() {
        if info.stub || !seen_rva.insert(info.rva) {
            continue;
        }
        let at = base + info.rva as usize;
        let mut code = [0u8; 24];
        if !crate::pool::copy(at, &mut code) {
            continue;
        }
        if let Some(n) = movable(&code) {
            plan.push((index, at, code[..n].to_vec()));
        }
    }
    // Per native: a thunk of 17 bytes and a trampoline of up to 30.
    const EACH: usize = 64;
    // SAFETY: memory of our own, never freed: a call may still be in a thunk
    // or trampoline after the hooks are taken back.
    let page =
        unsafe { crate::pool::VirtualAlloc(std::ptr::null(), plan.len() * EACH, 0x3000, 0x40) };
    if page.is_null() {
        return Err("no memory for the hooks".into());
    }
    let mut patches = Vec::with_capacity(plan.len());
    for (i, (index, at, moved)) in plan.iter().enumerate() {
        let thunk = page as usize + i * EACH;
        let trampoline = thunk + 24;
        let mut t = Vec::with_capacity(EACH);
        // mov edx, index; mov rax, logged; jmp rax
        t.push(0xBA);
        t.extend_from_slice(&(*index as u32).to_le_bytes());
        t.extend_from_slice(&rax_jump(logged as *const () as usize));
        t.resize(24, 0xCC);
        t.extend_from_slice(moved);
        t.extend_from_slice(&abs_jump(at + moved.len()));
        // SAFETY: within this native's EACH bytes of our page.
        unsafe { std::ptr::copy_nonoverlapping(t.as_ptr(), thunk as *mut u8, t.len()) };
        trampolines()[*index].store(trampoline, Ordering::Release);
        let mut entry = rax_jump(thunk).to_vec();
        entry.resize(moved.len(), 0x90);
        patches.push((*at, entry));
        hooked.push(Hooked {
            at: *at,
            was: moved.clone(),
        });
    }
    let edits: Vec<(usize, &[u8])> = patches.iter().map(|(at, e)| (*at, e.as_slice())).collect();
    crate::pool::patch_many(&edits);
    m.log(&format!(
        "fxtrace: {} of {} handlers hooked",
        hooked.len(),
        catalog::CATALOG.len()
    ));
    Ok(hooked.len())
}

fn unhook() {
    ON.store(false, Ordering::Release);
    let mut hooked = HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
    let edits: Vec<(usize, &[u8])> = hooked.iter().map(|h| (h.at, h.was.as_slice())).collect();
    if !edits.is_empty() {
        crate::pool::patch_many(&edits);
    }
    hooked.clear();
}

/// Ends a recording: the handlers back as they were, the record written.
fn finish(m: &Mod) -> Result<String, String> {
    unhook();
    let Some(r) = record().take() else {
        return Err("fxtrace is not recording".into());
    };
    let mut rows: Vec<_> = r.seen.iter().collect();
    rows.sort_by_key(|((index, _), s)| (s.first, *index));
    let mut out = String::from("# first_ms\tcount\thash\targs\tstrings\n");
    for ((index, slots), s) in &rows {
        let info = &catalog::CATALOG[*index as usize];
        let n = info.args.split_whitespace().count().clamp(1, SLOTS);
        let args: Vec<String> = slots[..n].iter().map(|v| format!("{v:x}")).collect();
        let strings: Vec<String> = s
            .strings
            .iter()
            .map(|(i, t)| format!("{i}={t:?}"))
            .collect();
        out.push_str(&format!(
            "{}\t{}\t{:016x}\t{}\t{}\n",
            s.first,
            s.count,
            info.hash,
            args.join(" "),
            strings.join(" ")
        ));
    }
    let name = format!("fxtrace-{}.tsv", r.since.elapsed().as_secs());
    let path = m.data_dir().join(&name);
    std::fs::write(&path, out).map_err(|e| e.to_string())?;
    Ok(format!(
        "fxtrace: {} distinct calls over {} s written to {}{}",
        rows.len(),
        r.since.elapsed().as_secs(),
        path.display(),
        if r.full {
            " (full: later new calls were not kept)"
        } else {
            ""
        }
    ))
}

/// F9's `fxtrace start|stop`.
pub fn command(m: &Mod, args: &[&str]) -> Result<String, String> {
    match args.first().copied() {
        Some("start") => {
            if record().is_some() {
                return Err("fxtrace is recording already".into());
            }
            *record() = Some(Record {
                since: Instant::now(),
                seen: HashMap::new(),
                full: false,
            });
            let n = hook(m).inspect_err(|_| *record() = None)?;
            ON.store(true, Ordering::Release);
            Ok(format!(
                "fxtrace: recording the calls of {n} natives (stops by itself after {} s)",
                LIMIT.as_secs()
            ))
        }
        Some("stop") => finish(m),
        _ => Err("fxtrace start|stop".into()),
    }
}

pub fn tick(m: &Mod) {
    let over = record()
        .as_ref()
        .is_some_and(|r| r.since.elapsed() >= LIMIT);
    if over {
        match finish(m) {
            Ok(s) => {
                m.log(&s);
                crate::ui::notify(m, "fxtrace stopped and written (see the log)", 5000);
            }
            Err(e) => m.log(&format!("fxtrace: {e}")),
        }
    }
}

/// Before sixm unloads: nothing may still jump into it.
pub fn stop(m: &Mod) {
    if record().is_some() {
        let _ = finish(m);
    }
    unhook();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_entries_are_moved_and_whole() {
        // push rsi; push rdi; sub rsp, 28h; cmp dword [rcx+10h], 0; mov rsi, rcx; js
        let a = [
            0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89, 0xCE, 0x78,
            0x21,
        ];
        assert_eq!(movable(&a), Some(13));
        // push rsi; sub rsp, 30h; cmp ...; mov rsi, rcx
        let b = [
            0x56, 0x48, 0x83, 0xEC, 0x30, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89, 0xCE, 0x78,
        ];
        assert_eq!(movable(&b), Some(12));
        // A relative jump within the first 12 bytes: not moved.
        let c = [
            0x56, 0x48, 0x83, 0xEC, 0x20, 0x83, 0x79, 0x10, 0x00, 0x78, 0x21, 0x48, 0x8D,
        ];
        assert_eq!(movable(&c), None);
    }
}
