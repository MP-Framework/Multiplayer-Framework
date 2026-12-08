//! The mod's own updates: a signed manifest beside the new `sixm.dll` on the
//! latest release. Nothing is taken that the release key did not sign, or
//! that is not newer than what runs.
//!
//! `update.json` is `{"build": N, "sha256": "<of sixm.dll>"}` and
//! `update.sig` the release key's signature of those bytes, in hex.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::identity::verify;

/// Where the latest release's files are.
pub const FROM: &str = "https://github.com/traidy2222/sixm/releases/latest/download";
/// The largest files read.
const MOST_DLL: u64 = 64 << 20;
const MOST_TEXT: u64 = 4096;

#[derive(Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub build: u32,
    pub sha256: String,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let d = ring::digest::digest(&ring::digest::SHA256, bytes);
    d.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// The manifest, if `key` signed it and it is newer than `have`.
pub fn newer(manifest: &[u8], signature: &str, key: &str, have: u32) -> Result<Option<Manifest>, String> {
    if !verify(key, manifest, signature.trim()) {
        return Err("the update is not signed with the release key".into());
    }
    let m: Manifest = serde_json::from_slice(manifest).map_err(|e| format!("the update's manifest: {e}"))?;
    Ok((m.build > have).then_some(m))
}

/// The newer `sixm.dll` at `from` and its build, or None if there is none.
pub fn fetch(from: &str, key: &str, have: u32) -> Result<Option<(u32, Vec<u8>)>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().into();
    let get = |name: &str, most: u64| -> Result<Vec<u8>, String> {
        let mut response = agent.get(format!("{from}/{name}")).call().map_err(|e| format!("{name}: {e}"))?;
        response.body_mut().with_config().limit(most).read_to_vec().map_err(|e| format!("{name}: {e}"))
    };
    let manifest = get("update.json", MOST_TEXT)?;
    let signature = String::from_utf8(get("update.sig", MOST_TEXT)?).map_err(|_| "update.sig is not text".to_owned())?;
    let Some(m) = newer(&manifest, &signature, key, have)? else { return Ok(None) };
    let dll = get("sixm.dll", MOST_DLL)?;
    if sha256_hex(&dll) != m.sha256 {
        return Err("the downloaded sixm.dll is not the one signed".into());
    }
    Ok(Some((m.build, dll)))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;
    use crate::identity::Identity;

    /// A web server for `files` on this machine; gives its address.
    fn serve(files: Vec<(&'static str, Vec<u8>)>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut asked = [0u8; 2048];
                let n = stream.read(&mut asked).unwrap();
                let asked = String::from_utf8_lossy(&asked[..n]).into_owned();
                let body = files.iter().find(|(name, _)| asked.starts_with(&format!("GET /{name} "))).map(|(_, b)| b.clone());
                let status = if body.is_some() { "200 OK" } else { "404 Not Found" };
                let body = body.unwrap_or_default();
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(&body);
            }
        });
        at
    }

    fn release(key: &Identity, build: u32, signed_dll: &[u8], served_dll: &[u8]) -> String {
        let manifest = serde_json::to_vec(&Manifest { build, sha256: sha256_hex(signed_dll) }).unwrap();
        let signature = key.sign_hex(&manifest).into_bytes();
        serve(vec![("update.json", manifest), ("update.sig", signature), ("sixm.dll", served_dll.to_vec())])
    }

    #[test]
    fn takes_only_a_newer_signed_update() {
        let key = Identity::generate().unwrap();
        let public = key.public_hex();
        let good = release(&key, 5, b"new", b"new");
        assert_eq!(fetch(&good, &public, 4).unwrap(), Some((5, b"new".to_vec())));
        assert_eq!(fetch(&good, &public, 5).unwrap(), None, "not newer");
        assert_eq!(fetch(&good, &public, 6).unwrap(), None, "no going back");
        let other = Identity::generate().unwrap();
        assert!(fetch(&release(&other, 5, b"new", b"new"), &public, 4).unwrap_err().contains("not signed"));
        assert!(fetch(&release(&key, 5, b"new", b"swapped"), &public, 4).unwrap_err().contains("not the one signed"));
        assert!(fetch(&serve(Vec::new()), &public, 4).is_err(), "no update files");
    }
}
