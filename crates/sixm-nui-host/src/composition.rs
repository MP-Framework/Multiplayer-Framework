//! Windowless WebView2 presentation on a window owned by this process.
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::{
    Win32::{
        Foundation::{E_ACCESSDENIED, HWND, POINT, RECT},
        Graphics::{DirectComposition::*, Dxgi::IDXGIDevice},
    },
    core::{Error, Interface, Result},
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

pub struct Surface {
    device: IDCompositionDevice,
    target: IDCompositionTarget,
    visual: IDCompositionVisual,
    pub controller: ICoreWebView2Controller,
    composition: ICoreWebView2CompositionController,
}

pub fn verify_owner(hwnd: HWND) -> Result<()> {
    let mut pid = 0;
    let tid = unsafe { GetWindowThreadProcessId(hwnd.0, &mut pid) };
    if tid == 0 || pid != std::process::id() {
        return Err(Error::from(E_ACCESSDENIED));
    }
    Ok(())
}

impl Surface {
    // Caller owns an STA with a running message pump. Browser and visual are
    // detached before that apartment exits. The game window remains untouched.
    pub fn attach(hwnd: HWND, composition: ICoreWebView2CompositionController) -> Result<Self> {
        verify_owner(hwnd)?;
        unsafe {
            let device: IDCompositionDevice = DCompositionCreateDevice(None::<&IDXGIDevice>)?;
            let target = device.CreateTargetForHwnd(hwnd, true)?;
            let visual = device.CreateVisual()?;
            let controller = composition.cast::<ICoreWebView2Controller>()?;
            controller.SetIsVisible(false)?;
            let surface = Self {
                device,
                target,
                visual,
                controller,
                composition,
            };
            // Prewarm the browser against a detached visual. It is attached
            // to the window only while the pane is logically open.
            surface.composition.SetRootVisualTarget(&surface.visual)?;
            surface.device.Commit()?;
            Ok(surface)
        }
    }

    pub fn size(&self, width: i32, height: i32) -> Result<()> {
        unsafe {
            self.controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: width.max(1),
                bottom: height.max(1),
            })
        }
    }

    pub fn show(&self, visible: bool) -> Result<()> {
        unsafe {
            if visible {
                self.controller.SetIsVisible(true)?;
                self.target.SetRoot(&self.visual)?;
                self.device.Commit()
            } else {
                // Detach the whole pane atomically at the next compositor
                // commit; don't wait for the WebView renderer to repaint.
                self.target.SetRoot(None)?;
                self.device.Commit()?;
                self.controller.SetIsVisible(false)
            }
        }
    }

    pub fn mouse(
        &self,
        kind: COREWEBVIEW2_MOUSE_EVENT_KIND,
        flags: COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS,
        data: u32,
        point: POINT,
    ) -> Result<()> {
        unsafe { self.composition.SendMouseInput(kind, flags, data, point) }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            let _ = self.target.SetRoot(None);
            let _ = self.device.Commit();
            let _ = self.controller.SetIsVisible(false);
            let _ = self.composition.SetRootVisualTarget(None);
            let _ = self.controller.Close();
        }
    }
}
