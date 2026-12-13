use crate::{scale::MenuScale, wire};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    num::NonZeroIsize,
    ptr::{null, null_mut},
    sync::mpsc::{self, SyncSender},
    thread,
    time::{Duration, Instant},
};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, Microsoft::Web::WebView2::Win32::*,
    PermissionRequestedEventHandler, ProcessFailedEventHandler, WebResourceRequestedEventHandler,
    take_pwstr,
};
use windows::core::{Interface, PCWSTR, PWSTR, w};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::{
            EnableWindow, GetKeyState, SetFocus, VK_CONTROL, VK_F8, VK_SHIFT,
        },
        WindowsAndMessaging::*,
    },
};
use wry::{
    PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows,
    WebViewExtWindows,
    dpi::{PhysicalPosition, PhysicalSize},
    http::{Request, Response},
};
const CSP: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; media-src 'self'; connect-src 'self'; object-src 'none'; frame-src 'none'; worker-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; sandbox allow-scripts allow-same-origin";
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
struct Window(HWND);
impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let h = NonZeroIsize::new(self.0 as isize).ok_or(HandleError::Unavailable)?;
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(h))) })
    }
}
struct Owned(Window);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0.0);
        }
    }
}
fn register_class() -> Result<Vec<u16>, String> {
    let c = wide("SixM.NUI.Pane");
    let cls = WNDCLASSW {
        lpfnWndProc: Some(DefWindowProcW),
        hInstance: unsafe { GetModuleHandleW(null()) },
        lpszClassName: c.as_ptr(),
        ..Default::default()
    };
    if unsafe { RegisterClassW(&cls) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(c)
}
fn window(parent: HWND, class: &[u16]) -> Result<Owned, String> {
    let h = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_NOPARENTNOTIFY,
            class.as_ptr(),
            null(),
            // Not WS_CLIPSIBLINGS: every pane covers the game, and Windows
            // would draw only the top one's page, the others clipped away.
            WS_CHILD | WS_CLIPCHILDREN,
            0,
            0,
            1,
            1,
            parent,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        )
    };
    if h.is_null() {
        Err(std::io::Error::last_os_error().to_string())
    } else {
        Ok(Owned(Window(h)))
    }
}
fn game_window_class(class: &[u16]) -> bool {
    // The desktop title owns this window; LARP does not create a "larp"
    // class for it. Keep the legacy class for standalone development hosts.
    const TITLE: &[u16] = &[
        115, 103, 97, 87, 105, 110, 100, 111, 119, 67, 108, 97, 115, 115,
    ];
    const LEGACY: &[u16] = &[108, 97, 114, 112];
    class == TITLE || class == LEGACY
}

unsafe extern "system" fn find_game(h: HWND, arg: LPARAM) -> i32 {
    let state = unsafe { &mut *(arg as *mut (u32, HWND)) };
    let mut pid = 0;
    let mut class = [0u16; 48];
    unsafe {
        GetWindowThreadProcessId(h, &mut pid);
    }
    if pid != state.0 || unsafe { GetAncestor(h, GA_ROOT) } != h {
        return 1;
    }
    let n = unsafe { GetClassNameW(h, class.as_mut_ptr(), class.len() as i32) };
    if n > 0 && game_window_class(&class[..n as usize]) {
        state.1 = h;
        return 0;
    }
    1
}
fn game(pid: u32) -> Result<HWND, String> {
    let mut p: (u32, HWND) = (pid, null_mut());
    unsafe { EnumWindows(Some(find_game), &mut p as *mut _ as isize) };
    if p.1.is_null() {
        Err("No supported SixM game window in the parent process".into())
    } else {
        Ok(p.1)
    }
}
fn mime(path: &str) -> &'static str {
    match path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript",
        "css" => "text/css",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "txt" => "text/plain; charset=utf-8",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}
fn asset(
    req: Request<Vec<u8>>,
    host: &str,
    files: &BTreeMap<String, Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    let p = req.uri().path().strip_prefix('/').unwrap_or("");
    let mine = req.method() == "GET" && req.uri().host() == Some(host) && wire::path_ok(p);
    let data = match p {
        _ if !mine => None,
        wire::JQUERY => Some(include_bytes!("jquery-3.6.0.min.js").as_slice()),
        _ => files.get(p).map(Vec::as_slice),
    };
    Response::builder().status(if data.is_some(){200}else{404}).header("content-type",mime(p)).header("content-security-policy",CSP).header("cache-control","no-store").header("x-content-type-options","nosniff").header("referrer-policy","no-referrer").header("permissions-policy","camera=(), microphone=(), geolocation=(), display-capture=(), clipboard-read=(), clipboard-write=(), usb=(), serial=()").body(Cow::Owned(data.unwrap_or_default().to_vec())).unwrap()
}
type Emitter = SyncSender<Value>;
// Native-owned passive F8 console. No server resource can claim this name.
const CONSOLE_PANE: &str = "sixm-system-console";
const DIRECTORY_PANE: &str = "sixm-system-browser";
// Same stock resource names as the SixM controller keymap. Other pages
// keep their own layout and WebView2's normal monitor-relative scaling.
fn menu_page(name: &str) -> bool {
    matches!(name, DIRECTORY_PANE | CONSOLE_PANE | "peds" | "chat" | "roster")
}
fn pane_height(game_height: i32, top_console: bool) -> i32 {
    if top_console {(game_height / 4).max(1)} else {game_height.max(1)}
}
struct Page {
    scale: Option<MenuScale>,
    view: WebView,
    container: Owned,
    _context: WebContext,
    generation: u64,
    keyboard: bool,
    cursor: bool,
    visible: bool,
    shown: bool,
    top_console: bool,
    position: crate::scale::ParentPosition,
    screen: Option<[i32; 4]>,
    sz: Option<[i32; 4]>,
}
fn harden(
    view: &WebView,
    host: &str,
    ev: &Emitter,
    resource: &str,
    generation: u64,
) -> Result<(), String> {
    let guard = || -> windows::core::Result<()> {
        unsafe {
            let core = view.controller().CoreWebView2()?;
            let settings = core.Settings()?;
            settings.SetAreHostObjectsAllowed(false)?;
            settings.SetAreDefaultScriptDialogsEnabled(false)?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            settings.SetAreDevToolsEnabled(false)?;
            if let Ok(s) = settings.cast::<ICoreWebView2Settings3>() {
                s.SetAreBrowserAcceleratorKeysEnabled(false)?;
            }
            if let Ok(c) = view.controller().cast::<ICoreWebView2Controller4>() {
                c.SetAllowExternalDrop(false)?;
            }
            let mut token = Default::default();
            let sender = ev.clone();
            let owner = resource.to_owned();
            core.add_ProcessFailed(&ProcessFailedEventHandler::create(Box::new(move |_,_| {
                let _=sender.try_send(json!({"op":"error","name":owner,"gen":generation,"message":"NUI renderer failed; input released"}));
                Ok(())
            })), &mut token)?;
            let events = ev.clone();
            view.controller().add_AcceleratorKeyPressed(
                &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, a| {
                    if let Some(a) = a {
                        let mut key = 0;
                        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                        a.VirtualKey(&mut key)?;
                        a.KeyEventKind(&mut kind)?;
                        if key == u32::from(VK_F8)
                            && (kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                                || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN)
                            && GetKeyState(i32::from(VK_CONTROL)) < 0
                            && GetKeyState(i32::from(VK_SHIFT)) < 0
                        {
                            a.SetHandled(true)?;
                            let _ = events.try_send(json!({"op":"release_focus"}));
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            core.add_PermissionRequested(
                &PermissionRequestedEventHandler::create(Box::new(|_, a| {
                    if let Some(a) = a {
                        a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let env = core.cast::<ICoreWebView2_2>()?.Environment()?;
            let origin = format!("https://{host}/");
            core.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
            core.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |_, a| {
                    if let Some(a) = a {
                        let req = a.Request()?;
                        let mut u = PWSTR::null();
                        req.Uri(&mut u)?;
                        let uri = take_pwstr(u);
                        if !uri.starts_with(&origin) && !uri.starts_with("data:") {
                            let no = env.CreateWebResourceResponse(
                                None,
                                403,
                                w!("Blocked"),
                                PCWSTR::null(),
                            )?;
                            a.SetResponse(&no)?;
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            Ok(())
        }
    };
    guard().map_err(|e| e.to_string())
}
// Apply to the WebView itself, before the first possible autoplay.
fn set_muted(view: &WebView, value: bool) -> Result<(), String> {
    let apply = || -> windows::core::Result<bool> {
        unsafe {
            let audio = view.controller().CoreWebView2()?.cast::<ICoreWebView2_8>()?;
            audio.SetIsMuted(value)?;
            let mut actual = Default::default();
            audio.IsMuted(&mut actual)?;
            Ok(actual.as_bool() == value)
        }
    };
    if matches!(apply(), Ok(true)) {
        Ok(())
    } else {
        Err("Page audio control unsupported; page blocked.".into())
    }
}

fn make_page(
    parent: HWND,
    class: &[u16],
    v: &Value,
    ev: &Emitter,
    epoch: u64,
    muted: bool,
) -> Result<Page, String> {
    let name = v["name"].as_str().ok_or("name")?.to_owned();
    let generation = v["gen"].as_u64().ok_or("gen")?;
    let entry = v["entry"].as_str().ok_or("entry")?;
    let map = v["files"].as_object().ok_or("missing files")?;
    if !wire::name_ok(&name) || !wire::path_ok(entry) || !map.contains_key(entry) || map.len() > 512
    {
        return Err("invalid or missing NUI page".into());
    }
    let mut size = 0;
    let mut files = BTreeMap::new();
    for (k, b) in map {
        if !wire::path_ok(k) {
            return Err("invalid asset path".into());
        }
        let bytes = STANDARD
            .decode(b.as_str().ok_or("invalid file")?)
            .map_err(|_| "invalid base64")?;
        size += bytes.len();
        if size > 8 * 1024 * 1024 {
            return Err("assets too large".into());
        }
        files.insert(k.clone(), wire::local_addresses(&name, k, bytes));
    }
    // Every mount uses a fresh inaccessible-to-other-views origin. No disk URLs or filesystem mapping.
    let domain = format!("r{}-{epoch}.localhost", std::process::id());
    let host = format!("sixmnui.{domain}");
    let origin = format!("https://{host}");
    let url = format!("{origin}/{entry}");
    let bootstrap = include_str!("bridge.js")
        .replace("__RESOURCE_NAME__", &json!(name).to_string())
        .replace("__RESOURCE_ORIGIN__", &json!(origin).to_string());
    let nav = url.clone();
    let ipcname = name.clone();
    let ipchost = host.clone();
    let sender = ev.clone();
    let readyname = name.clone();
    let ready = ev.clone();
    let readyurl = url.clone();
    let container = window(parent, class)?;
    let context_dir = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .parent()
        .ok_or("helper parent missing")?
        .join("browser-profile")
        .join(format!("r-{epoch}"));
    let mut context = WebContext::new(Some(context_dir));
    let view=WebViewBuilder::with_web_context(&mut context).with_incognito(true).with_transparent(true).with_background_color((0,0,0,0)).with_visible(false).with_focused(false).with_autoplay(true).with_devtools(false).with_clipboard(false).with_hotkeys_zoom(false).with_https_scheme(true).with_additional_browser_args("--disable-features=msWebOOUI,msPdfOOUI --disable-background-networking --autoplay-policy=no-user-gesture-required --force-webrtc-ip-handling-policy=disable_non_proxied_udp")
 .with_drag_drop_handler(|_|true).with_new_window_req_handler(|_|false).with_download_started_handler(|_,_|false)
 .with_navigation_handler(move|u|u==nav).with_custom_protocol("sixmnui".into(),move|_,req|asset(req,&domain,&files))
 .with_initialization_script_for_main_only(&bootstrap,true).with_ipc_handler(move|req|{
 if req.uri().scheme_str()!=Some("https")||req.uri().authority().map(|a|a.as_str())!=Some(&ipchost)||req.body().len()>36*1024{return}
 let Ok(v)=serde_json::from_str::<Value>(req.body())else{return};let (Some(id),Some(route))=(v["id"].as_u64(),v["route"].as_str())else{return};
 if id==0||id>9_007_199_254_740_991||!wire::route_ok(route)||v["data"].to_string().len()>32768{return}
 let _=sender.try_send(json!({"op":"call","name":ipcname,"gen":generation,"id":id,"route":route,"data":v["data"]}));
 }).with_on_page_load_handler(move|e,url|{if matches!(e,PageLoadEvent::Finished)&&url==readyurl {let _=ready.try_send(json!({"op":"ready","name":readyname,"gen":generation}));}})
 .build_as_child(&container.0).map_err(|e|e.to_string())?;
    harden(&view, &host, ev, &name, generation)?;
    if muted {
        set_muted(&view, true)?;
    }
    view.load_url(&url).map_err(|e| e.to_string())?;
    Ok(Page {
        scale: if menu_page(&name) {
            MenuScale::new(&view.controller(), name != DIRECTORY_PANE)
        } else {
            None
        },
        view,
        container,
        _context: context,
        generation,
        keyboard: false,
        cursor: false,
        visible: v["hidden"] != true,
        shown: false,
        top_console: name == CONSOLE_PANE,
        position: Default::default(),
        screen: None,
        sz: None,
    })
}
fn select_screen(screen: &mut Option<[i32; 4]>, cached: &mut Option<[i32; 4]>, rect: [i32; 4]) {
    // Ordinary layouts never verified either native or browser bounds.
    if screen.replace(rect).is_none() {
        *cached = None;
    }
}

fn screen_request(v: &Value, name: &str, generation: u64) -> Option<[i32; 4]> {
    if menu_page(name) || v["gen"].as_u64()? != generation {
        return None;
    }
    let rect = serde_json::from_value::<[i32; 4]>(v["rect"].clone()).ok()?;
    wire::screen_ok(rect).then_some(rect)
}

// Keep requested coordinates through resizes. The parent clips oversized children.
fn layout([x, y, w, h]: [i32; 4], width: i32, height: i32) -> [i32; 4] {
    [x.min((width - w).max(0)), y.min((height - h).max(0)), w, h]
}

fn resize_if_needed<T: Copy + Eq>(
    cached: &mut Option<T>,
    dims: T,
    place: impl FnOnce() -> bool,
) {
    if *cached != Some(dims) {
        // The native pane can move even when the browser resize fails.
        // Returning to the previous dimensions must retry both operations.
        *cached = None;
        if place() {
            *cached = Some(dims);
        }
    }
}

fn verified(request: [i32; 4], native: [i32; 4], browser: [i32; 4]) -> bool {
    native == request && browser == [0, 0, request[2], request[3]]
}

fn check_bounds(game: HWND, child: HWND, view: &WebView, request: [i32; 4]) -> bool {
    use windows_sys::Win32::{Foundation::POINT, Graphics::Gdi::ClientToScreen};
    let Some((w, h)) = crate::scale::surface_size(child) else { return false };
    let mut origin = POINT::default();
    let mut actual = POINT::default();
    let mut bounds = windows::Win32::Foundation::RECT::default();
    unsafe {
        if ClientToScreen(game, &mut origin) == 0 || ClientToScreen(child, &mut actual) == 0
            || view.controller().Bounds(&mut bounds).is_err()
        {
            return false;
        }
    }
    verified(request, [actual.x - origin.x, actual.y - origin.y, w, h],
        [bounds.left, bounds.top, bounds.right, bounds.bottom])
}

fn resize(p: &mut Page, game: HWND, visible: bool) -> bool {
    let Some((width, height)) = crate::scale::surface_size(game) else {
        return p.screen.is_none();
    };
    let [x, y, w, h] = p.screen.map(|rect| layout(rect, width, height))
        .unwrap_or([0, 0, width.max(1), pane_height(height, p.top_console)]);
    let dims = [x, y, w, h];
    if p.screen.is_some() && p.sz != Some(dims) && p.shown {
        unsafe { ShowWindow(p.container.0.0, SW_HIDE); }
        p.shown = false;
    }
    resize_if_needed(&mut p.sz, dims, || {
        let placed = unsafe {
            SetWindowPos(
                p.container.0.0,
                null_mut(),
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        };
        placed != 0 && p.view.set_bounds(Rect {
            position: PhysicalPosition::new(0, 0).into(),
            size: PhysicalSize::new(w as u32, h as u32).into(),
        }).is_ok() && (p.screen.is_none() || check_bounds(game, p.container.0.0, &p.view, dims))
    });
    // A partial placement cannot promote a hidden page to visible.
    if p.screen.is_some() && p.sz != Some(dims) {
        return false;
    }
    // WebView handles pointer translation in its actual child client area.
    let parent = if p.screen.is_some() { p.container.0.0 } else { game };
    p.position.update(parent, &p.view.controller());
    if visible && let Some(scale) = &mut p.scale {
        // Even the quarter-height console uses the full game's text scale.
        scale.update((width, height));
    }
    if visible != p.shown {
        // Remove the native pane from the compositor before asking WebView
        // to stop drawing. A slow renderer must not delay removing stale pixels.
        if !visible {
            unsafe { ShowWindow(p.container.0.0, SW_HIDE); }
        }
        if p.view.set_visible(visible).is_err() && p.screen.is_some() {
            return false;
        }
        if visible {
            unsafe { ShowWindow(p.container.0.0, SW_SHOWNA); }
        }
        p.shown = visible;
    }
    true
}
fn apply_focus(p: &Page, game: HWND, active: bool) {
    unsafe {
        EnableWindow(p.container.0.0, active.into());
        if active {
            SetWindowPos(
                p.container.0.0,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
            if p.keyboard && GetForegroundWindow() == game {
                let _ = p.view.focus();
            }
        }
    }
}
fn pump() {
    unsafe {
        let mut msg = MSG::default();
        for _ in 0..256 {
            if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
pub fn run() -> Result<(), String> {
    let args = std::env::args().collect::<Vec<_>>();
    let probe = args.len() == 4 && args[3] == "--probe";
    if (args.len() != 3 && !probe) || args[1] != "--game-pid" {
        return Err("expected --game-pid".into());
    }
    let pid = args[2].parse().map_err(|_| "bad PID")?;
    let parent = game(pid)?;
    if probe {
        let report = json!({ "op": "probe", "window": parent as usize });
        wire::write_frame(&mut std::io::stdout().lock(), &report, wire::MAX_EVENT)
            .map_err(|error| error.to_string())?;
        return Ok(());
    }
    crate::scale::bind_surface_thread(parent)?;
    let class = register_class()?;
    let (tx, rx) = mpsc::sync_channel::<Value>(8);
    thread::spawn(move || {
        let mut r = std::io::stdin().lock();
        while let Ok(v) = wire::read_frame(&mut r, wire::MAX_FRAME) {
            if tx.send(v).is_err() {
                break;
            }
        }
    });
    let (ev, out) = mpsc::sync_channel::<Value>(128);
    thread::spawn(move || {
        let mut w = std::io::stdout().lock();
        while let Ok(v) = out.recv() {
            if wire::write_frame(&mut w, &v, wire::MAX_EVENT).is_err() {
                break;
            }
        }
    });
    let mut pages: BTreeMap<String, Page> = BTreeMap::new();
    let mut focus = String::new();
    let mut suspended = false;
    let mut muted = false;
    let mut epoch = 0;
    let mut last = Instant::now();
    let mut previously_active = false;
    let mut had_browser_focus = false;
    loop {
        pump();
        if unsafe { IsWindow(parent) } == 0 {
            break;
        }
        let mut current = 0;
        unsafe {
            GetWindowThreadProcessId(parent, &mut current);
        }
        if current != pid {
            break;
        }
        let mut update = false;
        for _ in 0..16 {
            let v = match rx.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => return Ok(()),
            };
            let n = v["name"].as_str().unwrap_or("");
            match v["op"].as_str().unwrap_or("") {
                "audio" => {
                    let next = v["muted"].as_bool().ok_or("missing mute selection")?;
                    if muted == next {
                        continue;
                    }
                    muted = next;
                    // Do not continue playing if an existing view cannot change state.
                    for p in pages.values() {
                        set_muted(&p.view, muted)?;
                    }
                }
                "mount" => {
                    if pages.len() >= 8 && !pages.contains_key(n) {
                        let _=ev.try_send(json!({"op":"error","name":n,"gen":v["gen"],"message":"maximum eight NUI pages"}));
                        continue;
                    }
                    pages.remove(n);
                    if focus == n {
                        focus.clear();
                    }
                    epoch += 1;
                    match make_page(parent, &class, &v, &ev, epoch, muted) {
                        Ok(p) => {
                            pages.insert(n.into(), p);
                        }
                        Err(e) => {
                            let _ = ev.try_send(
                                json!({"op":"error","name":n,"gen":v["gen"],"message":e}),
                            );
                        }
                    }
                    update = true;
                }
                "remove" => {
                    pages.remove(n);
                    if focus == n {
                        focus.clear();
                        update = true;
                    }
                }
                "msg" => {
                    if let Some(p) = pages.get(n) {
                        let _ = p.view.evaluate_script(&format!(
                            "window.dispatchEvent(new MessageEvent('message',{{data:{}}}));",
                            v["data"]
                        ));
                    }
                }
                "reply" => {
                    if let Some(p) = pages.get(n) {
                        if v["gen"].as_u64() == Some(p.generation) {
                            if let Some(id) = v["id"].as_u64() {
                                let _ = p.view.evaluate_script(&format!(
                                    "window.__sixmReply?.({id},{});",
                                    v["data"]
                                ));
                            }
                        }
                    }
                }
                "screen" => {
                    if let Some(p) = pages.get_mut(n)
                        && let Some(rect) = screen_request(&v, n, p.generation)
                    {
                        select_screen(&mut p.screen, &mut p.sz, rect);
                        update = true;
                    }
                }
                "focus" => {
                    if let Some(p) = pages.get_mut(n) {
                        p.keyboard = v["key"] == true;
                        p.cursor = v["cursor"] == true;
                        if p.keyboard || p.cursor {
                            focus = n.to_owned()
                        } else if focus == n {
                            focus.clear();
                        }
                        update = true;
                    }
                }
                "visibility" => {
                    if let Some(p) = pages.get_mut(n) {
                        p.visible = v["value"] == true;
                        update = true;
                    }
                }
                "suspend" => {
                    suspended = v["value"] == true;
                    update = true;
                }
                _ => {}
            }
        }
        let restored = unsafe { IsIconic(parent) == 0 };
        let present = !suspended && restored;
        // Losing foreground disables browser input, but the pane remains
        // part of the game window and follows its z-order during Alt-Tab.
        let active = present && unsafe { GetForegroundWindow() == parent };
        if last.elapsed() >= Duration::from_millis(50) || update || previously_active != active {
            let mut lost_error = false;
            pages.retain(|n, p| {
                let show = (present || (restored && p.top_console)) && p.visible;
                if !resize(p, parent, show) {
                    if *n == focus {
                        focus.clear();
                    }
                    lost_error |= ev.try_send(json!({"op":"error","name":n,
                        "gen":p.generation,"message":"Page rectangle placement failed."})).is_err();
                    return false;
                }
                if update || active != previously_active {
                    apply_focus(p, parent, !p.top_console && active && p.visible && *n == focus);
                }
                true
            });
            if lost_error {
                return Err("Page placement failure could not be reported.".into());
            }
            let browser_focused = active && pages.get(&focus).is_some_and(|p| p.visible);
            if had_browser_focus && !browser_focused && unsafe { GetForegroundWindow() == parent } {
                unsafe {
                    SetFocus(parent);
                }
            }
            had_browser_focus = browser_focused;
            previously_active = active;
            last = Instant::now();
        }
        thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}

#[cfg(test)]
mod game_window_tests {
    use super::*;
    #[test]
    fn stale_unknown_and_system_screen_requests_are_ignored() {
        let req = json!({"gen":5,"rect":[10,20,640,480]});
        assert!(screen_request(&req, "radio", 5).is_some());
        assert!(screen_request(&req, "radio", 6).is_none());
        assert!(screen_request(&req, DIRECTORY_PANE, 5).is_none());
        assert!(screen_request(&req, CONSOLE_PANE, 5).is_none());
        assert!(screen_request(&json!({"gen":5}), "radio", 5).is_none());
    }

    #[test]
    fn screen_moves_without_resizing_and_recovers_from_clipping() {
        let desired = [100, 200, 600, 480];
        assert_eq!(layout(desired, 320, 240), [0, 0, 600, 480]);
        assert_eq!(layout(desired, 640, 500), [40, 20, 600, 480]);
        assert_eq!(layout(desired, 1920, 1080), desired);
        let mut cached = Some(desired);
        let moved = [20, 30, 600, 480];
        resize_if_needed(&mut cached, moved, || true);
        assert_eq!(cached, Some(moved));
    }

    #[test]
    fn same_size_first_screen_still_requires_readback() {
        let rect = [0, 0, 640, 360];
        let mut cached = Some(rect);
        let mut screen = None;
        select_screen(&mut screen, &mut cached, rect);
        assert_eq!(screen, Some(rect));
        resize_if_needed(&mut cached, rect, || false);
        assert_eq!(cached, None, "failed readback must block presentation");
        resize_if_needed(&mut cached, rect, || true);
        select_screen(&mut screen, &mut cached, rect);
        resize_if_needed(&mut cached, rect, || panic!("already verified"));
    }

    #[test]
    fn failed_screen_resize_does_not_retain_fullscreen() {
        let mut cached = Some([0, 0, 1920, 1080]);
        let screen = [80, 40, 640, 360];
        assert!(!verified(screen, cached.unwrap(), [0, 0, 640, 360]));
        assert!(!verified(screen, screen, cached.unwrap()));
        assert!(verified(screen, screen, [0, 0, 640, 360]));
        resize_if_needed(&mut cached, screen, || false);
        assert_eq!(cached, None);
    }

    #[test]
    fn returning_to_old_size_retries_after_partial_resize() {
        let a = (1920, 1080);
        let b = (1536, 864);
        let mut cached = Some(a);
        let mut pane = a;
        resize_if_needed(&mut cached, b, || {
            pane = b;
            false // native placement succeeded, browser bounds failed
        });
        assert_eq!(pane, b);
        assert_eq!(cached, None);
        resize_if_needed(&mut cached, a, || {
            pane = a;
            true
        });
        assert_eq!(pane, a);
        assert_eq!(cached, Some(a));
        resize_if_needed(&mut cached, a, || panic!("redundant placement"));
    }

    #[test]
    fn only_the_stock_menus_follow_the_game_and_only_console_is_short() {
        for page in ["sixm-system-browser", CONSOLE_PANE, "peds", "chat", "roster"] {
            assert!(menu_page(page));
        }
        assert!(!menu_page("nui_demo"));
        assert!(!menu_page("chat-custom"));
        assert_eq!(pane_height(2160, true), 540);
        assert_eq!(pane_height(2160, false), 2160);
    }

    #[test]
    fn accepts_the_game_class_without_matching_foreign_window_classes() {
        for name in ["sgaWindowClass", "larp"] {
            assert!(game_window_class(&name.encode_utf16().collect::<Vec<_>>()));
        }
        for name in [
            "larp-unrelated",
            "Chrome_WidgetWin_1",
            "",
            "sgaWindowClass2",
        ] {
            assert!(!game_window_class(&name.encode_utf16().collect::<Vec<_>>()));
        }
    }
}
