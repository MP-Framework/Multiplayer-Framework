//! The layer's own breadcrumbs (`LARP_CRUMBS=1`): where the card stood in
//! the host lists when the device was removed, whatever the driver gives.
//!
//! Each host list gets a slot of two words in a buffer of the read-back
//! heap, mapped for the run: `started`, written when the card's command
//! processor reaches a crumb (`D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN`),
//! and `done`, written once the work before it has finished
//! (`MARKER_OUT`). Crumb 1 is the list's start; each pipeline the list
//! binds is the next crumb; the list's end writes `done` with the last.
//! The words are in the computer's memory, so they stay readable after a
//! removal, when the device answers nothing: a list with `done` short of
//! its last crumb was running, and the crumbs after `done` up to
//! `started` are the pipelines that were on the card.
//!
//! The device-removed data of D3D12 (`LARP_D3D12_DRED`) gave no
//! breadcrumbs on this host, and the removals came with no page fault:
//! these say whether the card was in the layer's work at all.
//! `LARP_CRUMBS=lists` writes only the starts and ends of lists.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

/// Slots: lists, a few dozen frames of them.
const SLOTS: u32 = 4096;

/// What `LARP_CRUMBS` asks for: 0 off, 1 lists, 2 lists and pipelines.
fn level() -> u8 {
    static LEVEL: OnceLock<u8> = OnceLock::new();
    *LEVEL.get_or_init(|| match std::env::var("LARP_CRUMBS").map(|v| v.trim().to_ascii_lowercase()) {
        Ok(v) if v == "lists" => 1,
        Ok(v) if v == "1" || v == "on" || v == "pipelines" => 2,
        _ => 0,
    })
}

struct Buffer {
    /// Kept alive (and mapped) for the run.
    _resource: ID3D12Resource,
    va: u64,
    words: *mut u32,
}

// SAFETY: the mapping is the run's; words are read and written as volatile
// single words.
unsafe impl Send for Buffer {}
unsafe impl Sync for Buffer {}

fn buffer() -> Option<&'static Buffer> {
    static BUF: OnceLock<Option<Buffer>> = OnceLock::new();
    BUF.get_or_init(|| {
        if level() == 0 {
            return None;
        }
        let buf = make_buffer(&crate::host::host()?.device)?;
        tracing::info!(
            "crumbs: on ({}), {SLOTS} lists' slots in memory the computer reads after a removal",
            if level() == 2 { "list starts and ends, and every pipeline bound" } else { "list starts and ends" }
        );
        Some(buf)
    })
    .as_ref()
}

/// The slots' buffer on `device`, mapped and zeroed; `None` where the
/// device cannot write words from a list.
fn make_buffer(device: &ID3D12Device) -> Option<Buffer> {
    {
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS3::default();
        // SAFETY: a plain query into a struct of its size.
        let asked = unsafe {
            device.CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS3,
                std::ptr::from_mut(&mut options).cast(),
                size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS3>() as u32,
            )
        };
        if asked.is_err() || (options.WriteBufferImmediateSupportFlags.0 & D3D12_COMMAND_LIST_SUPPORT_FLAG_DIRECT.0) == 0 {
            tracing::warn!("crumbs: this D3D12 cannot write words from a list (WriteBufferImmediate); no crumbs");
            return None;
        }
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: u64::from(SLOTS) * 8,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: plain object creation; a read-back buffer stays in the
        // copy-destination state, which the writes need.
        let made = unsafe {
            device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut resource,
            )
        };
        let resource = match (made, resource) {
            (Ok(()), Some(r)) => r,
            (e, _) => {
                tracing::warn!("crumbs: no read-back buffer ({e:?}); no crumbs");
                return None;
            }
        };
        let mut words = std::ptr::null_mut();
        // SAFETY: our buffer; mapped once for the run.
        if let Err(e) = unsafe { resource.Map(0, None, Some(&mut words)) } {
            tracing::warn!("crumbs: the buffer did not map ({e}); no crumbs");
            return None;
        }
        // SAFETY: as above.
        let va = unsafe { resource.GetGPUVirtualAddress() };
        // SAFETY: the mapping holds SLOTS * 2 words.
        unsafe { std::ptr::write_bytes(words.cast::<u32>(), 0, SLOTS as usize * 2) };
        Some(Buffer { _resource: resource, va, words: words.cast() })
    }
}

/// What a slot's list was, for the report.
#[derive(Default, Clone)]
struct Info {
    /// The order lists began in (0: the slot was never used).
    seq: u64,
    /// The host list's number (`HostList::id`).
    list: u64,
    /// When its recording began, UTC.
    began: Option<std::time::SystemTime>,
    /// Crumb k's text at k - 1 (crumb 1 the start).
    names: Vec<String>,
    /// The last crumb, once the list closed (0 while it records).
    last: u32,
}

fn infos() -> std::sync::MutexGuard<'static, Vec<Info>> {
    static INFOS: Mutex<Vec<Info>> = Mutex::new(Vec::new());
    let mut g = INFOS.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_empty() {
        g.resize(SLOTS as usize, Info::default());
    }
    g
}

static NEXT: AtomicU32 = AtomicU32::new(0);
static SEQ: AtomicU64 = AtomicU64::new(0);

/// A host list's crumbs while it records.
#[derive(Default)]
pub(crate) struct OnList {
    /// Slot + 1; 0 for none (crumbs off, or the list not begun).
    slot: AtomicU32,
    /// The crumb last written.
    k: AtomicU32,
    names: Mutex<Vec<String>>,
}

impl OnList {
    /// The list is open for recording: a slot of its own, and crumb 1.
    pub(crate) fn begin(&self, list: &ID3D12GraphicsCommandList7, id: u64) {
        let Some(buf) = buffer() else { return };
        let slot = NEXT.fetch_add(1, Ordering::Relaxed) % SLOTS;
        // SAFETY: inside the mapping; the slot's last list ran long ago.
        unsafe {
            buf.words.add(slot as usize * 2).write_volatile(0);
            buf.words.add(slot as usize * 2 + 1).write_volatile(0);
        }
        infos()[slot as usize] = Info {
            seq: SEQ.fetch_add(1, Ordering::Relaxed) + 1,
            list: id,
            began: Some(std::time::SystemTime::now()),
            names: Vec::new(),
            last: 0,
        };
        self.slot.store(slot + 1, Ordering::Relaxed);
        self.k.store(1, Ordering::Relaxed);
        let mut names = self.names.lock().unwrap_or_else(|e| e.into_inner());
        names.clear();
        names.push("(list start)".to_owned());
        write(list, buf, slot, &[(0, 1, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN)]);
    }

    /// The list binds the pipeline `name`: the work before it is crumb k,
    /// the pipeline's crumb k + 1.
    pub(crate) fn pipeline(&self, list: &ID3D12GraphicsCommandList7, name: &str) {
        if level() < 2 {
            return;
        }
        let slot = self.slot.load(Ordering::Relaxed);
        let Some(buf) = buffer().filter(|_| slot != 0) else { return };
        let k = self.k.fetch_add(1, Ordering::Relaxed);
        self.names.lock().unwrap_or_else(|e| e.into_inner()).push(name.to_owned());
        write(
            list,
            buf,
            slot - 1,
            &[(1, k, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT), (0, k + 1, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN)],
        );
    }

    /// The list closes: `done` reaches its last crumb when all its work has.
    pub(crate) fn end(&self, list: &ID3D12GraphicsCommandList7) {
        let slot = self.slot.swap(0, Ordering::Relaxed);
        let Some(buf) = buffer().filter(|_| slot != 0) else { return };
        let k = self.k.load(Ordering::Relaxed);
        write(list, buf, slot - 1, &[(1, k, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT)]);
        let names = std::mem::take(&mut *self.names.lock().unwrap_or_else(|e| e.into_inner()));
        let mut infos = infos();
        let info = &mut infos[slot as usize - 1];
        info.names = names;
        info.last = k;
    }
}

/// Writes (word of the slot, value, mode) from `list`.
fn write(list: &ID3D12GraphicsCommandList7, buf: &Buffer, slot: u32, what: &[(u32, u32, D3D12_WRITEBUFFERIMMEDIATE_MODE)]) {
    let params: Vec<D3D12_WRITEBUFFERIMMEDIATE_PARAMETER> = what
        .iter()
        .map(|&(word, value, _)| D3D12_WRITEBUFFERIMMEDIATE_PARAMETER {
            Dest: buf.va + u64::from(slot) * 8 + u64::from(word) * 4,
            Value: value,
        })
        .collect();
    let modes: Vec<D3D12_WRITEBUFFERIMMEDIATE_MODE> = what.iter().map(|w| w.2).collect();
    // SAFETY: an open list; the addresses lie in our buffer, which is in
    // the copy-destination state for good.
    unsafe { list.WriteBufferImmediate(params.len() as u32, params.as_ptr(), Some(modes.as_ptr())) };
}

fn utc(t: std::time::SystemTime) -> String {
    let us = t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros());
    let day = us % 86_400_000_000;
    format!(
        "{:02}:{:02}:{:02}.{:06}",
        day / 3_600_000_000,
        day / 60_000_000 % 60,
        day / 1_000_000 % 60,
        day % 1_000_000
    )
}

/// After a removal: where the card stood in the lists, as lines for the
/// log (empty with crumbs off).
pub(crate) fn report() -> Vec<String> {
    let Some(buf) = buffer() else { return Vec::new() };
    let infos = infos().clone();
    let mut lists: Vec<(u32, Info, u32, u32)> = infos
        .into_iter()
        .enumerate()
        .filter(|(_, i)| i.seq != 0)
        .map(|(slot, i)| {
            // SAFETY: inside the mapping.
            let (started, done) =
                unsafe { (buf.words.add(slot * 2).read_volatile(), buf.words.add(slot * 2 + 1).read_volatile()) };
            (slot as u32, i, started, done)
        })
        .collect();
    lists.sort_by_key(|l| l.1.seq);
    let name = |i: &Info, k: u32| i.names.get(k as usize - 1).cloned().unwrap_or_else(|| format!("crumb {k}"));
    let mut out = Vec::new();
    let recording = lists.iter().filter(|l| l.1.last == 0).count();
    let finished = lists.iter().filter(|l| l.1.last != 0 && l.3 >= l.1.last).count();
    let unstarted = lists.iter().filter(|l| l.1.last != 0 && l.2 == 0).count();
    let running: Vec<&(u32, Info, u32, u32)> =
        lists.iter().filter(|l| l.1.last != 0 && l.2 != 0 && l.3 < l.1.last).collect();
    out.push(format!(
        "removal crumbs: of the last {} host lists, {finished} finished on the card, {} were running, {unstarted} closed and \
         not begun (not sent yet, or queued behind), {recording} still recording",
        lists.len(),
        running.len()
    ));
    for (slot, i, started, done) in running.iter().rev().take(8).rev() {
        let flying: Vec<String> = (done + 1..=(*started).max(done + 1)).take(12).map(|k| name(i, k)).collect();
        out.push(format!(
            "removal crumbs: RUNNING list {} (slot {slot}, recorded from {} UTC): done to crumb {done} of {}, the command \
             processor at crumb {started}; on the card: {}",
            i.list,
            i.began.map_or_else(|| "?".to_owned(), utc),
            i.last,
            flying.join(" | ")
        ));
        if *done > 1 {
            out.push(format!("removal crumbs:   last finished there: {}", name(i, *done)));
        }
    }
    if running.is_empty() {
        out.push(
            "removal crumbs: no list of the layer's was running on the card: the removal came between lists, or from \
             a call (submission, pipeline, memory), not from work the card was doing"
                .to_owned(),
        );
    }
    if let Some((slot, i, _, _)) = lists.iter().rev().find(|l| l.1.last != 0 && l.3 >= l.1.last) {
        out.push(format!(
            "removal crumbs: the newest finished list: {} (slot {slot}, recorded from {} UTC, {} crumbs, last {})",
            i.list,
            i.began.map_or_else(|| "?".to_owned(), utc),
            i.last,
            name(i, i.last)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::Interface;

    /// On this computer's card, with a device of the test's own: a list
    /// writes the crumbs of a start, two pipelines and an end; once it has
    /// run they read as finished, the debug layer (where installed) finds
    /// nothing wrong, and they still read after the device is removed.
    #[test]
    fn crumbs_on_the_card() {
        // SAFETY: plain D3D12 creation and use, waited for before reading.
        unsafe {
            let mut debug: Option<ID3D12Debug> = None;
            let layer = D3D12GetDebugInterface(&mut debug).is_ok();
            if let Some(d) = &debug {
                d.EnableDebugLayer();
            }
            let mut device: Option<ID3D12Device> = None;
            if D3D12CreateDevice(None, windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0, &mut device).is_err() {
                eprintln!("no D3D12 device here: skipped");
                return;
            }
            let device = device.unwrap();
            let buf = make_buffer(&device).expect("WriteBufferImmediate on direct lists");
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .unwrap();
            let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).unwrap();
            let list7 = list.cast::<ID3D12GraphicsCommandList7>().unwrap();
            let (inn, out) = (D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT);
            // Slot 5: start (1), two pipelines (2, 3), end (done 3).
            write(&list7, &buf, 5, &[(0, 1, inn)]);
            write(&list7, &buf, 5, &[(1, 1, out), (0, 2, inn)]);
            write(&list7, &buf, 5, &[(1, 2, out), (0, 3, inn)]);
            write(&list7, &buf, 5, &[(1, 3, out)]);
            // Slot 6: started, never finished as far as the words go.
            write(&list7, &buf, 6, &[(0, 1, inn)]);
            list.Close().unwrap();
            queue.ExecuteCommandLists(&[Some(list.cast::<ID3D12CommandList>().unwrap())]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            queue.Signal(&fence, 1).unwrap();
            let start = std::time::Instant::now();
            while fence.GetCompletedValue() < 1 {
                assert!(start.elapsed().as_secs() < 10, "the list did not finish");
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let word = |i: usize| buf.words.add(i).read_volatile();
            assert_eq!((word(10), word(11)), (3, 3), "slot 5: started, done");
            assert_eq!((word(12), word(13)), (1, 0), "slot 6: started, done");
            if layer && let Ok(q) = device.cast::<ID3D12InfoQueue>() {
                let mut errors = Vec::new();
                for i in 0..q.GetNumStoredMessages() {
                    let mut len = 0usize;
                    if q.GetMessage(i, None, &mut len).is_err() {
                        continue;
                    }
                    let mut bytes = vec![0u64; len.div_ceil(8)];
                    let m = bytes.as_mut_ptr().cast::<D3D12_MESSAGE>();
                    if q.GetMessage(i, Some(m), &mut len).is_ok() && (*m).Severity.0 <= D3D12_MESSAGE_SEVERITY_ERROR.0 {
                        errors.push(std::ffi::CStr::from_ptr((*m).pDescription.cast()).to_string_lossy().into_owned());
                    }
                }
                assert!(errors.is_empty(), "debug layer: {errors:?}");
                eprintln!("debug layer on: no errors");
            } else {
                eprintln!("no debug layer here: usage not checked by it");
            }
            // A removal, as the driver's: the words are the computer's.
            if let Ok(d5) = device.cast::<ID3D12Device5>() {
                d5.RemoveDevice();
                assert!(device.GetDeviceRemovedReason().is_err());
                assert_eq!((word(10), word(11), word(12)), (3, 3, 1), "read after the removal");
                eprintln!("read after RemoveDevice: ok");
            }
        }
    }
}