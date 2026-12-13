//! Scale HTML, not the child window, composition surface or pointer coordinates.

/// CSS pixels already include WebView2's raster scale. Use the game client
/// as the 1080p reference, independent of the game's render target.
fn menu_zoom((w, h): (i32, i32), raster: f64, overlay: bool) -> Option<f64> {
    if w <= 0 || h <= 0 || !raster.is_finite() || raster <= 0.0 {
        return None;
    }
    let fit = (f64::from(w) / 1920.0).min(f64::from(h) / 1080.0);
    // WebView2's default zoom is main's physical text floor on every page.
    // Explicitly restore it after resizing down or changing monitors.
    if fit <= 1.0 {
        return Some(1.0);
    }
    let zoom = (fit / raster).clamp(1.0, 5.0);
    if overlay && zoom > 1.0 && !overlay_fits((w, h), raster * zoom) {
        return Some(1.0);
    }
    Some(zoom)
}

// Retain the compact 1280x720 layout, including the integer quarter-height
// console. If the proposed enlargement would clip it, keep main's zoom.
fn overlay_fits((w, h): (i32, i32), scale: f64) -> bool {
    f64::from(w) >= 1280.0 * scale
        && f64::from(h) >= 720.0 * scale
        && f64::from(h / 4) >= 180.0 * scale
}

#[cfg(windows)]
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Controller, ICoreWebView2Controller3,
};

#[cfg(windows)]
pub struct MenuScale {
    controller: ICoreWebView2Controller3,
    overlay: bool,
    last: Option<f64>,
}

#[cfg(windows)]
impl MenuScale {
    pub fn new(controller: &ICoreWebView2Controller, overlay: bool) -> Option<Self> {
        use windows::core::Interface;
        // Older runtimes without RasterizationScale retain their usual zoom.
        Some(Self {
            controller: controller.cast().ok()?,
            overlay,
            last: None,
        })
    }

    pub fn update(&mut self, client: (i32, i32)) {
        // Monitor scale can change without a resize. Use the controller's
        // own scale, not a guess based on the game's DPI awareness.
        let mut raster = 0.0;
        // SAFETY: both calls run on the controller's owning STA.
        unsafe {
            if self.controller.RasterizationScale(&mut raster).is_ok()
                && let Some(zoom) = menu_zoom(client, raster, self.overlay)
                && self.last != Some(zoom)
                && self.controller.SetZoomFactor(zoom).is_ok()
            {
                self.last = Some(zoom);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::menu_zoom;

    #[test]
    fn directory_only_enlarges_beyond_the_monitor_scale() {
        // Expected zoom at 100%, 150% and 225% monitor scaling.
        for (client, expected) in [
            ((1280, 720), [1.0; 3]),
            ((1280, 800), [1.0; 3]),
            ((1920, 1080), [1.0; 3]),
            ((2560, 1440), [4.0 / 3.0, 1.0, 1.0]),
            ((3440, 1440), [4.0 / 3.0, 1.0, 1.0]),
            ((3840, 2160), [2.0, 4.0 / 3.0, 1.0]),
        ] {
            for (raster, zoom) in [1.0, 1.5, 2.25].into_iter().zip(expected) {
                assert_eq!(menu_zoom(client, raster, false), Some(zoom));
            }
        }
    }

    #[test]
    fn directory_resets_zoom_when_either_dimension_returns_to_the_boundary() {
        assert!(menu_zoom((1921, 1081), 1.0, false).unwrap() > 1.0);
        for client in [(1920, 1081), (1921, 1080), (1920, 1079), (1280, 720)] {
            assert_eq!(menu_zoom(client, 1.0, false), Some(1.0));
        }
    }

    #[test]
    fn physical_text_never_shrinks_relative_to_main() {
        for (client, expected_scale) in [
            ((960, 480), [1.0, 1.5, 2.25]),
            ((1280, 720), [1.0, 1.5, 2.25]),
            ((1920, 1080), [1.0, 1.5, 2.25]),
            ((2560, 1440), [4.0 / 3.0, 1.5, 2.25]),
            ((3840, 2160), [2.0, 2.0, 2.25]),
        ] {
            for (raster, expected) in [1.0, 1.5, 2.25].into_iter().zip(expected_scale) {
                for page in ["directory", "console", "peds", "roster", "chat"] {
                    let overlay = page != "directory";
                    let zoom = menu_zoom(client, raster, overlay).unwrap();
                    // Stock body fonts, console.css (.console, 4.9dvh)
                    // and chat.css (#chat, 1.12vw) in physical pixels.
                    let text = |scale: f64| {
                        let css = match page {
                            "directory" | "peds" => 15.0,
                            "roster" => 14.0,
                            "console" => (0.049 * f64::from(client.1 / 4) / scale).clamp(12.0, 17.0),
                            "chat" => (0.0112 * f64::from(client.0) / scale).clamp(13.0, 16.0),
                            _ => unreachable!(),
                        };
                        css * scale
                    };
                    let main_px = text(raster);
                    let actual_px = text(raster * zoom);
                    assert!(actual_px + 1e-6 >= main_px, "{page} {client:?} {raster}");
                    assert!((actual_px - text(expected)).abs() < 1e-6);
                    assert!((raster * zoom - expected).abs() < 1e-6);
                }
            }
        }
    }

    #[test]
    fn overlay_fit_accounts_for_console_rounding() {
        assert!(super::overlay_fits((1920, 1080), 1.5));
        assert!(!super::overlay_fits((1919, 1080), 1.5));
        assert!(!super::overlay_fits((1920, 1079), 1079.0 / 720.0));
        for client in [(1920, 2160), (3840, 1080), (1921, 1081)] {
            assert_eq!(menu_zoom(client, 1.5, true), Some(1.0));
        }
    }

    #[test]
    fn no_zoom_for_a_minimized_window_or_invalid_scale() {
        assert_eq!(menu_zoom((0, 1080), 1.5, true), None);
        assert_eq!(menu_zoom((1920, 0), 1.0, false), None);
        assert_eq!(menu_zoom((1920, 1080), 0.0, true), None);
        assert_eq!(menu_zoom((1920, 1080), f64::NAN, false), None);
    }
}
