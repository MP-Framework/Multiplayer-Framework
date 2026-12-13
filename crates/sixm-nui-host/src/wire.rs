use serde_json::Value;
use std::io::{self, Read, Write};
pub const MAX_FRAME: usize = 16 * 1024 * 1024;
pub const MAX_EVENT: usize = 96 * 1024;
pub fn read_frame(r: &mut impl Read, limit: usize) -> io::Result<Value> {
    let mut h = [0; 4];
    r.read_exact(&mut h)?;
    let len = u32::from_le_bytes(h) as usize;
    if len == 0 || len > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid NUI frame length",
        ));
    }
    let mut buf = vec![0; len];
    r.read_exact(&mut buf)?;
    serde_json::from_slice(&buf).map_err(io::Error::other)
}
pub fn write_frame(w: &mut impl Write, v: &Value, limit: usize) -> io::Result<()> {
    let b = serde_json::to_vec(v)?;
    if b.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "NUI frame too large",
        ));
    }
    w.write_all(&(b.len() as u32).to_le_bytes())?;
    w.write_all(&b)?;
    w.flush()
}
pub fn stage_page(enabled: bool, name: &str, directory: &str) -> bool {
    enabled && name != directory
        && !matches!(name, "sixm-system-console" | "peds" | "chat" | "roster")
}

/// Client coordinates, not desktop or CSS pixels. None of these fields can
/// address a window. The existing eight-page limit bounds the total area.
pub fn screen_ok([x, y, w, h]: [i32; 4]) -> bool {
    (0..=16384).contains(&x) && (0..=16384).contains(&y)
        && (1..=1920).contains(&w) && (1..=1080).contains(&h)
}

pub fn name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
pub fn path_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 240
        && s.split('/').all(|p| {
            !p.is_empty()
                && p != "."
                && p != ".."
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
}
/// Where a page finds the jQuery FiveM has for every page (3.6.0, MIT).
pub const JQUERY: &str = ".sixm/jquery.js";

/// FiveM's own addresses in a page's text, as this page's: its game's jQuery
/// and its own resource's files.
pub fn local_addresses(resource: &str, path: &str, bytes: Vec<u8>) -> Vec<u8> {
    let kind = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    if !matches!(kind.as_str(), "html" | "htm" | "css" | "js" | "mjs") {
        return bytes;
    }
    let Ok(text) = std::str::from_utf8(&bytes) else { return bytes };
    if !text.contains("nui://") && !text.contains("https://cfx-nui-") {
        return bytes;
    }
    let mut text = text.to_owned();
    for at in ["nui://", "https://cfx-nui-"] {
        text = text.replace(&format!("{at}game/ui/jquery.js"), &format!("/{JQUERY}"));
        text = text.replace(&format!("{at}{resource}/"), "/");
    }
    text.into_bytes()
}
pub fn route_ok(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.len() <= 96
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}
#[cfg(test)]
mod test {
    use super::*;
    #[test]
    fn experimental_mount_starts_hidden_except_stock_pages() {
        assert!(stage_page(true, "radio", "directory"));
        assert!(!stage_page(false, "radio", "directory"));
        for name in ["directory", "sixm-system-console", "peds", "chat", "roster"] {
            assert!(!stage_page(true, name, "directory"));
        }
    }
    #[test]
    fn screen_caps_are_per_axis() {
        assert!(screen_ok([0, 0, 1920, 1080]));
        for bad in [[-1, 0, 1, 1], [0, 16385, 1, 1], [0, 0, 0, 1],
                    [0, 0, 1, -1], [0, 0, 1921, 1], [0, 0, 1, 1081]] {
            assert!(!screen_ok(bad));
        }
    }
    #[test]
    fn bounded_frames() {
        let mut v = vec![];
        write_frame(&mut v, &serde_json::json!({"ok":true}), 256).unwrap();
        assert!(read_frame(&mut &v[..], 1).is_err());
        assert_eq!(read_frame(&mut &v[..], 256).unwrap()["ok"], true);
    }
    #[test]
    fn fivem_addresses_become_the_pages() {
        let page = r#"<script src="nui://game/ui/jquery.js"></script><img src="https://cfx-nui-radar/a.png"><img src="nui://other/b.png">"#;
        let out = String::from_utf8(local_addresses("radar", "ui/a.html", page.into())).unwrap();
        assert_eq!(out, r#"<script src="/.sixm/jquery.js"></script><img src="/a.png"><img src="nui://other/b.png">"#);
        assert_eq!(local_addresses("radar", "a.png", page.into()), page.as_bytes());
        assert!(path_ok(JQUERY));
    }
    #[test]
    fn paths_and_routes() {
        for s in ["../foo", "/absolute", "a//b", "a%2fb", "https:", "a\\b"] {
            assert!(!path_ok(s));
        }
        assert!(path_ok("ui/assets/app.12-ab.js"));
        assert!(!route_ok("a/b"));
        assert!(route_ok("save.name"));
    }
}
