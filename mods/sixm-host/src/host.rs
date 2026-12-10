//! Finds the title larp mapped, and what `mods` needs of it.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery};

pub(crate) fn run(module: usize) {
    let mut name = [0u16; 1024];
    // SAFETY: our own module and a buffer of the length given.
    let len = unsafe { GetModuleFileNameW(module as _, name.as_mut_ptr(), name.len() as u32) } as usize;
    let here = PathBuf::from(String::from_utf16_lossy(&name[..len]));
    let Some(dir) = here.parent() else { return };
    if let Ok(log) = std::fs::File::create(dir.join("sixm-host.log")) {
        let _ = tracing_subscriber::fmt().with_ansi(false).with_writer(std::sync::Mutex::new(log)).try_init();
    }
    tracing::info!(version=crate::sixm_host_abi_version(), size=crate::sixm_host_api_size(),
        "host: SixM mod API bridge (Neo/stock DLL loaders)");
    tracing::info!(module=%here.display(), "host: DLL loaded; locating SixM client");
    let mods = match client_folder(dir) {
        Ok(folder) => folder,
        Err(e) => {
            tracing::error!("host: not installed: {e}");
            return;
        }
    };
    tracing::info!(folder=%mods.display(), "host: client found; waiting for the title and TLS patches");
    // Before larp makes its swap chain.
    larp_gpu::frame::hook();
    match start(mods) {
        Ok(()) => tracing::info!("host: installed"),
        Err(e) => tracing::error!("host: not installed: {e}"),
    }
}

/// Prefer the packaged layout, while accepting both DLLs in Neo's mods folder.
fn client_folder(dir: &Path) -> Result<PathBuf, String> {
    let nested = dir.join("sixm");
    if nested.join("sixm.dll").is_file() {
        return Ok(nested);
    }
    if dir.join("sixm.dll").is_file() {
        return Ok(dir.to_owned());
    }
    Err(format!("SixM client missing: expected {} or {}", nested.join("sixm.dll").display(), dir.join("sixm.dll").display()))
}

/// The title's file: larp's launchers name it, as does larp's command line.
fn title_exe() -> Option<PathBuf> {
    std::env::var_os("LARP_GAME_EXE")
        .map(PathBuf::from)
        .or_else(|| std::env::args_os().map(PathBuf::from).find(|a| a.file_name().is_some_and(|n| n.eq_ignore_ascii_case("game_scarlett_master.exe"))))
}

fn start(mods: PathBuf) -> Result<(), String> {
    let exe = title_exe().ok_or("the title's file is named neither by LARP_GAME_EXE nor the command line")?;
    let file = std::fs::read(&exe).map_err(|e| format!("the title's file is not read: {e}"))?;
    let hash = blake3::hash(&file).to_hex().to_string();
    let u32_at = |o: usize| file.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let pe = u32_at(0x3C).ok_or("not a PE file")? as usize;
    let stamp = u32_at(pe + 8).ok_or("not a PE file")?;
    let size = u32_at(pe + 24 + 56).ok_or("not a PE file")?;

    let since = Instant::now();
    let (base, index) = loop {
        if let Some(base) = find_image(stamp, size)
            && let Some(index) = tls_index(base)
        {
            break (base, index);
        }
        if since.elapsed() > Duration::from_secs(300) {
            return Err("the title was not mapped within five minutes".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    tracing::info!("host: the title is at {base:#x}");
    crate::hooks::TLS_INDEX.store(index, Ordering::Relaxed);
    // SAFETY: set before `mods` reads it, on the only thread of ours.
    unsafe { std::env::set_var("LARP_MODS", &mods) };
    crate::world::install(&hash, base);
    crate::mods::install(&hash, base, &exe)?;
    if crate::mods::api().version != 4 {
        return Err("the bridge was built without the complete SixM API v4".into());
    }
    larp_hle::start();
    larp_gpu::overlay::start();
    // Seen at once if panels can be drawn at all; gone at the first F8.
    use larp_gpu::overlay::{Band, ModSurface, Panel, Row, Span, Tone};
    let line = |text: &str| Row { band: Band::Plain, spans: vec![Span { column: 0, text: text.into(), tone: Tone::Heading }] };
    larp_gpu::overlay::show_mod(ModSurface::Menu, Panel { columns: 34, rows: vec![line("sixm is loaded - press F8"), line("(on a laptop it may be Fn+F8)")] });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_layouts_and_missing_client_are_distinguished() {
        let dir = std::env::temp_dir().join(format!("sixm-layout-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sixm")).unwrap();
        assert!(client_folder(&dir).unwrap_err().contains("SixM client missing"));
        std::fs::write(dir.join("sixm.dll"), []).unwrap();
        assert_eq!(client_folder(&dir).unwrap(), dir);
        std::fs::write(dir.join("sixm/sixm.dll"), []).unwrap();
        assert_eq!(client_folder(&dir).unwrap(), dir.join("sixm"));
        std::fs::remove_file(dir.join("sixm/sixm.dll")).unwrap();
        std::fs::remove_file(dir.join("sixm.dll")).unwrap();
        std::fs::remove_dir(dir.join("sixm")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}

/// Whether `len` bytes at `at` can be read.
fn readable(at: usize, len: usize) -> bool {
    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: only asks about the address.
    let n = unsafe { VirtualQuery(at as _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) };
    n != 0
        && info.State == MEM_COMMIT
        && info.Protect & (PAGE_GUARD | PAGE_NOACCESS) == 0
        && at + len <= info.BaseAddress as usize + info.RegionSize
}

fn word(at: usize) -> u32 {
    // SAFETY: callers check `readable` first.
    unsafe { (at as *const u32).read_unaligned() }
}

/// The allocation that starts with the title's headers.
fn find_image(stamp: u32, size: u32) -> Option<usize> {
    let mut at = 0x10000usize;
    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: walks the address space by asking about it.
    while unsafe { VirtualQuery(at as _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } != 0 {
        let base = info.BaseAddress as usize;
        if base == info.AllocationBase as usize && readable(base, 0x400) && word(base) & 0xFFFF == 0x5A4D {
            let pe = base + (word(base + 0x3C) as usize).min(0x300);
            if word(pe) == 0x4550 && word(pe + 8) == stamp && word(pe + 24 + 56) == size {
                return Some(base);
            }
        }
        at = base.checked_add(info.RegionSize)?;
    }
    None
}

/// larp gives the title a TLS slot other than 0 and turns its TLS loads into
/// calls to thunks (`larp-loader` `tls.rs`): the slot is read from one.
fn tls_index(base: usize) -> Option<u32> {
    let pe = base + word(base + 0x3C) as usize;
    let sections = word(pe + 6) & 0xFFFF;
    let table = pe + 24 + (word(pe + 20) & 0xFFFF) as usize;
    for i in 0..sections as usize {
        let s = table + i * 40;
        if word(s + 36) & 0x2000_0000 == 0 {
            continue;
        }
        let (start, len) = (base + word(s + 12) as usize, word(s + 8) as usize);
        if !readable(start, 16) {
            continue;
        }
        let mut info = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: asks about the section's first page.
        unsafe { VirtualQuery(start as _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) };
        let len = len.min(info.BaseAddress as usize + info.RegionSize - start);
        // SAFETY: within one committed, readable region.
        let code = unsafe { std::slice::from_raw_parts(start as *const u8, len) };
        for (at, w) in code.windows(9).enumerate() {
            if w[0] != 0xE8 || w[5..9] != [0x0F, 0x1F, 0x40, 0x00] {
                continue;
            }
            let rel = i32::from_le_bytes(w[1..5].try_into().unwrap());
            let thunk = (start + at + 5).wrapping_add_signed(rel as isize);
            // `mov r64, gs:[58h]; lea r64, [r64 + index * 8]`.
            if readable(thunk, 17) && word(thunk) & 0x00FF_FBFF == 0x008B_4865 && word(thunk + 5) == 0x58 {
                let sib = usize::from(word(thunk + 11) as u8 & 7 == 4);
                return Some(word(thunk + 12 + sib) / 8);
            }
        }
    }
    None
}
