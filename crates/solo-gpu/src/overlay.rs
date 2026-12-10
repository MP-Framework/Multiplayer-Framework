//! Mods' panels, drawn into the game's own frames (`frame`).

use std::sync::{Mutex, Once};
use std::sync::atomic::{AtomicU64, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Heading,
    Text,
    Dim,
    Value,
    Fixed,
    Now,
    Later,
    Rgb([u8; 3]),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Band {
    Plain,
    Title,
    Selected,
    Rule,
    Bars(Vec<(u8, Tone)>),
    Head,
    Meter { parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub column: u16,
    pub text: String,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub band: Band,
    pub spans: Vec<Span>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub columns: u16,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModSurface {
    Menu,
    Hud,
    Notice,
}

static PANELS: Mutex<[Option<Panel>; 3]> = Mutex::new([None, None, None]);
/// One more at each change, so a frame knows when to paint again.
static CHANGE: AtomicU64 = AtomicU64::new(1);
static WINDOW: Once = Once::new();

pub fn show_mod(surface: ModSurface, panel: Panel) {
    let mut all = PANELS.lock().unwrap_or_else(|e| e.into_inner());
    if all[surface as usize].is_none() {
        tracing::info!("overlay: {surface:?} shown, {} rows", panel.rows.len());
    }
    if all[surface as usize].as_ref() != Some(&panel) {
        all[surface as usize] = Some(panel);
        CHANGE.fetch_add(1, Ordering::Release);
    }
}

pub fn hide_mod(surface: ModSurface) {
    if PANELS.lock().unwrap_or_else(|e| e.into_inner())[surface as usize].take().is_some() {
        CHANGE.fetch_add(1, Ordering::Release);
    }
}

pub(crate) fn change() -> u64 {
    CHANGE.load(Ordering::Acquire)
}

/// A panel painted for a frame: where it goes, and its pixels (BGRX).
pub(crate) struct Picture {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

/// The panels shown, painted for a frame of `width` x `height`.
pub(crate) fn pictures(width: i32, height: i32) -> Vec<Picture> {
    let panels = PANELS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // Text a sixtieth of the frame high, so it reads at any size.
    let tall = (height / 60).max(14);
    let cell = (tall / 2, tall + 2);
    let mut out = Vec::new();
    for (i, panel) in panels.iter().enumerate() {
        let Some(panel) = panel else { continue };
        let w = (i32::from(panel.columns) * cell.0 + 16).min(width);
        let h = (panel.rows.len() as i32 * cell.1 + 12).min(height);
        let (x, y) = match i {
            0 => (24, height / 5),
            1 => (width - w - 24, 24),
            _ => ((width - w) / 2, height - height / 8 - h),
        };
        // SAFETY: a memory context, bitmap and font made, used and deleted here.
        let pixels = unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                continue;
            }
            let old = SelectObject(dc, bitmap);
            let face: Vec<u16> = "Consolas\0".encode_utf16().collect();
            let font = CreateFontW(tall, tall / 2, 0, 0, 400, 0, 0, 0, 0, 0, 0, NONANTIALIASED_QUALITY as _, 0, face.as_ptr());
            let old_font = SelectObject(dc, font);
            SetBkMode(dc, TRANSPARENT as _);
            fill(dc, 0, 0, w, h, rgb([18, 18, 22]));
            for (n, row) in panel.rows.iter().enumerate() {
                let top = 6 + n as i32 * cell.1;
                match &row.band {
                    Band::Selected => fill(dc, 0, top, w, top + cell.1, rgb([60, 80, 120])),
                    Band::Title => fill(dc, 0, top, w, top + cell.1, rgb([40, 40, 52])),
                    Band::Rule => fill(dc, 8, top + cell.1 / 2, w - 8, top + cell.1 / 2 + 1, rgb([90, 90, 90])),
                    _ => {}
                }
                for span in &row.spans {
                    let text: Vec<u16> = span.text.encode_utf16().collect();
                    SetTextColor(dc, colour(span.tone));
                    TextOutW(dc, 8 + i32::from(span.column) * cell.0, top + 2, text.as_ptr(), text.len() as i32);
                }
            }
            GdiFlush();
            let pixels = std::slice::from_raw_parts(bits as *const u32, (w * h) as usize).to_vec();
            SelectObject(dc, old_font);
            SelectObject(dc, old);
            DeleteObject(font);
            DeleteObject(bitmap);
            DeleteDC(dc);
            pixels
        };
        out.push(Picture { x: x.max(0) as u32, y: y.max(0) as u32, width: w as u32, height: h as u32, pixels });
    }
    out
}

fn rgb([r, g, b]: [u8; 3]) -> u32 {
    u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16
}

fn colour(tone: Tone) -> u32 {
    rgb(match tone {
        Tone::Heading => [255, 210, 90],
        Tone::Text => [235, 235, 235],
        Tone::Dim => [150, 150, 150],
        Tone::Value => [130, 200, 255],
        Tone::Fixed => [200, 160, 255],
        Tone::Now => [130, 230, 130],
        Tone::Later => [255, 170, 100],
        Tone::Rgb(c) => c,
    })
}

unsafe fn fill(dc: HDC, left: i32, top: i32, right: i32, bottom: i32, colour: u32) {
    // SAFETY: a brush made, used and deleted here.
    unsafe {
        let brush = CreateSolidBrush(colour);
        FillRect(dc, &RECT { left, top, right, bottom }, brush);
        DeleteObject(brush);
    }
}

/// The game window's own procedure, once ours stands before it.
static GAMES: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

unsafe extern "system" fn typed(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    crate::typing::window_message(message, w, l);
    // SAFETY: the procedure that was the window's, with its own message.
    unsafe { CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(GAMES.load(std::sync::atomic::Ordering::Acquire)), window, message, w, l) }
}

unsafe extern "system" fn find(window: HWND, found: LPARAM) -> i32 {
    let mut owner = 0;
    // SAFETY: an enumerated window; `found` is `game`'s local.
    unsafe {
        GetWindowThreadProcessId(window, &mut owner);
        let mut area = RECT::default();
        GetClientRect(window, &mut area);
        if owner == std::process::id() && IsWindowVisible(window) != 0 && area.right >= 640 {
            *(found as *mut HWND) = window;
            return 0;
        }
    }
    1
}

/// Starts taking the text typed into the game's window.
pub fn start() {
    WINDOW.call_once(|| {
        std::thread::spawn(|| loop {
            let mut game: HWND = std::ptr::null_mut();
            // SAFETY: enumerates windows into a local, then stands our procedure before one of ours.
            unsafe {
                EnumWindows(Some(find), (&raw mut game) as LPARAM);
                if !game.is_null() && GAMES.load(std::sync::atomic::Ordering::Acquire) == 0 {
                    GAMES.store(GetWindowLongPtrW(game, GWLP_WNDPROC), std::sync::atomic::Ordering::Release);
                    SetWindowLongPtrW(game, GWLP_WNDPROC, typed as *const () as isize);
                    tracing::info!("overlay: typing taken from the game's window");
                    return;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        });
    });
}
