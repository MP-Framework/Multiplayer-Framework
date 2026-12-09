use super::Tag;
use std::{ptr::{null, null_mut}, sync::{Mutex, atomic::{AtomicBool, Ordering}}, thread::{self, JoinHandle}, time::{Duration,Instant}};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

static FRAME: Mutex<Option<(Instant, Vec<Tag>)>> = Mutex::new(None);
static WORKER: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static STOP: AtomicBool = AtomicBool::new(false);

pub(super) fn publish(tags: Vec<Tag>) {
    let active = !tags.is_empty();
    *FRAME.lock().unwrap_or_else(|e|e.into_inner()) = active.then(|| (Instant::now(), tags));
    if active {
        let mut worker = WORKER.lock().unwrap_or_else(|e|e.into_inner());
        if worker.is_none() {
            STOP.store(false,Ordering::Release);
            *worker = thread::Builder::new().name("sixm-id-plates".into()).spawn(run).ok();
        }
    }
}

pub(super) fn stop() {
    STOP.store(true,Ordering::Release);
    *FRAME.lock().unwrap_or_else(|e|e.into_inner()) = None;
    if let Some(worker) = WORKER.lock().unwrap_or_else(|e|e.into_inner()).take() {
        let _ = worker.join();
    }
}

fn live() -> Option<Vec<Tag>> {
    FRAME.lock().unwrap_or_else(|e|e.into_inner()).as_ref()
        .filter(|(at,_)| at.elapsed() <= Duration::from_millis(300))
        .map(|(_,tags)| tags.clone())
}

fn run() {
    // SAFETY: this thread creates and owns its window and its message pump.
    // It destroys the HWND and unregisters the DLL callback before unload joins it.
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(null());
        let class: Vec<u16> = format!("SixMPlayerIDPlate{}",std::process::id()).encode_utf16().chain([0]).collect();
        let wc = WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: instance,
            lpszClassName: class.as_ptr(), ..Default::default() };
        if RegisterClassW(&wc) == 0 {return}
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class.as_ptr(), class.as_ptr(), WS_POPUP, 0,0,1,1,null_mut(),null_mut(),instance,null());
        if !hwnd.is_null() {
            let ready = SetLayeredWindowAttributes(hwnd,0,255,LWA_COLORKEY) != 0;
            let mut shown = false;
            let mut previous: Option<(i32,i32,i32,i32,Vec<Tag>)> = None;
            let mut msg = MSG::default();
            while ready && !STOP.load(Ordering::Acquire) {
                while PeekMessageW(&mut msg,null_mut(),0,0,PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
                let target = GetForegroundWindow();
                let current = live().and_then(|tags|{
                    let mut pid=0;
                    let mut title=[0u16;16];
                    if target.is_null() || target==hwnd || IsIconic(target)!=0 {return None}
                    GetWindowThreadProcessId(target,&mut pid);
                    if pid!=std::process::id() {return None}
                    let len=GetWindowTextW(target,title.as_mut_ptr(),title.len() as i32);
                    if len<4 || !String::from_utf16_lossy(&title[..len as usize]).to_ascii_lowercase().starts_with("larp"){return None}
                    let mut rect=RECT::default();
                    let mut origin=POINT::default();
                    if GetClientRect(target,&mut rect)==0 || ClientToScreen(target,&mut origin)==0 {return None}
                    (rect.right >= 320 && rect.bottom >= 200).then_some((origin.x,origin.y,rect.right,rect.bottom,tags))
                });
                if let Some((x,y,w,h,_)) = &current {
                    if current != previous {
                        let _ = SetWindowPos(hwnd,HWND_TOPMOST,*x,*y,*w,*h,SWP_NOACTIVATE|SWP_SHOWWINDOW);
                        let _ = InvalidateRect(hwnd,null(),0);
                        shown = true;
                    }
                } else if shown {
                    let _ = ShowWindow(hwnd,SW_HIDE);
                    shown = false;
                }
                previous = current;
                thread::sleep(Duration::from_millis(16));
            }
            let _ = DestroyWindow(hwnd);
        }
        let _ = UnregisterClassW(class.as_ptr(),instance);
    }
}

unsafe extern "system" fn window_proc(hwnd:HWND,msg:u32,w:WPARAM,l:LPARAM)->LRESULT {
    match msg {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            // SAFETY: this runs on the overlay's window thread between Begin/EndPaint.
            unsafe {
                let mut ps=PAINTSTRUCT::default();
                let dc=BeginPaint(hwnd,&mut ps);
                if !dc.is_null() {
                    let mut client=RECT::default();
                    let _=GetClientRect(hwnd,&mut client);
                    FillRect(dc,&client,GetStockObject(BLACK_BRUSH));
                    let font=SelectObject(dc,GetStockObject(DEFAULT_GUI_FONT));
                    SetBkMode(dc,TRANSPARENT as i32);
                    SetTextColor(dc,0x00ffffff);
                    for tag in live().unwrap_or_default() {
                        let px=(tag.x*client.right as f32) as i32;
                        let py=(tag.y*client.bottom as f32) as i32;
                        let mut box_=RECT{left:px-54,top:py-23,right:px+54,bottom:py-4};
                        if box_.left<0 || box_.top<0 || box_.right>client.right || box_.bottom>client.bottom {continue}
                        FillRect(dc,&box_,GetStockObject(DKGRAY_BRUSH));
                        let text:Vec<u16>=format!("Player[{}]", tag.id).encode_utf16().collect();
                        DrawTextW(dc,text.as_ptr(),text.len() as i32,&mut box_,DT_CENTER|DT_VCENTER|DT_SINGLELINE|DT_NOPREFIX);
                    }
                    if !font.is_null(){SelectObject(dc,font);}
                }
                let _=EndPaint(hwnd,&ps);
            }
            0
        }
        // SAFETY: forwarded unhandled message to the OS for this HWND.
        _ => unsafe { DefWindowProcW(hwnd,msg,w,l) },
    }
}
