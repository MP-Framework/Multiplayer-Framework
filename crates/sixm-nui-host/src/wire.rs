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
    fn bounded_frames() {
        let mut v = vec![];
        write_frame(&mut v, &serde_json::json!({"ok":true}), 256).unwrap();
        assert!(read_frame(&mut &v[..], 1).is_err());
        assert_eq!(read_frame(&mut &v[..], 256).unwrap()["ok"], true);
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
