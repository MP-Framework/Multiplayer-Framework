//! The mod's own updates: a signed manifest beside the new `sixm.dll` on the
//! latest release. Nothing is taken that the release key did not sign, or
//! that is not newer than what runs.
//!
//! `update.json` is `{"build": N, "sha256": "<of sixm.dll>"}` and
//! `update.sig` the release key's signature of those bytes, in hex.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use ureq::ResponseExt;

use crate::identity::verify;

/// Where the latest release's files are.
pub const FROM: &str = "https://github.com/traidy2222/sixm/releases/latest/download";
/// The release key's public half: what signs `update.json`.
pub const RELEASE_KEY: &str = "4ff860b1fac61cad8bddc5d74929ec740df2a81506e20d71ad8309efe26e0377";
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
pub fn newer(
    manifest: &[u8],
    signature: &str,
    key: &str,
    have: u32,
) -> Result<Option<Manifest>, String> {
    if !verify(key, manifest, signature.trim()) {
        return Err("the update is not signed with the release key".into());
    }
    let m: Manifest =
        serde_json::from_slice(manifest).map_err(|e| format!("the update's manifest: {e}"))?;
    Ok((m.build > have).then_some(m))
}

/// An ETag is a performance hint only. Never trust it for an installation.
#[derive(Clone, Debug)]
pub struct Validator {
    from: String,
    build: u32,
    tag: String,
}
pub struct Checked {
    pub asset: Option<(u32, Vec<u8>)>,
    pub validator: Option<Validator>,
}
#[derive(Debug)]
pub struct Failure {
    pub message: String,
    pub retry: Duration,
}
fn error(message: impl Into<String>) -> Failure {
    Failure {
        message: message.into(),
        retry: Duration::ZERO,
    }
}
fn http_error(name: &str, response: &ureq::http::Response<ureq::Body>) -> Failure {
    let status = response.status().as_u16();
    let get = |field: &str| response.headers().get(field).and_then(|v| v.to_str().ok());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let wait = get("Retry-After")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let rate = status == 429 || status == 403;
    let reset = if rate {
        get("x-ratelimit-reset")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
            .saturating_sub(now)
    } else {
        0
    };
    Failure {
        message: format!("{name}: HTTP {status}"),
        retry: Duration::from_secs(wait.max(reset).max(if rate { 900 } else { 0 })),
    }
}
/// Only the fixed canonical alias may pin to a tagged release. The signature
/// and DLL hash are still verified even when a tag was found in redirects.
fn tagged_release(uri: &ureq::http::Uri) -> Option<String> {
    if uri.scheme_str() != Some("https") || uri.authority()?.as_str() != "github.com" || uri.query().is_some() {
        return None;
    }
    let root = "/traidy2222/sixm/releases/download/";
    let tag = uri.path().strip_prefix(root)?.strip_suffix("/update.json")?;
    if tag.is_empty() || tag.len() > 80 || matches!(tag, "." | "..")
        || !tag.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)) {
        return None;
    }
    Some(format!("https://github.com{root}{tag}"))
}
/// Limit how long a normal request can reuse an old latest-release redirect.
/// Use a shared time bucket, not a unique URL per player, and keep conditional
/// requests and explicit rate limits. Custom sources are left untouched.
fn manifest_url(from: &str, epoch: u64) -> String {
    if from == FROM { format!("{from}/update.json?release_check={}", epoch / 20) }
    else { format!("{from}/update.json") }
}

pub fn check(
    from: &str,
    key: &str,
    have: u32,
    prior: Option<&Validator>,
) -> Result<Checked, Failure> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .save_redirect_history(from == FROM)
        .build()
        .into();
    let prior = prior.filter(|v| v.from == from && v.build <= have);
    let epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    let mut req = agent
        .get(manifest_url(from, epoch))
        .header("Cache-Control", "no-cache");
    if let Some(v) = prior {
        req = req.header("If-None-Match", v.tag.as_str());
    }
    let mut res = req.call().map_err(|e| error(format!("update.json: {e}")))?;
    if res.status().as_u16() == 304 && prior.is_some() {
        return Ok(Checked {
            asset: None,
            validator: prior.cloned(),
        });
    }
    if res.status().as_u16() != 200 {
        return Err(http_error("update.json", &res));
    }
    let tagged = if from == FROM {
        res.get_redirect_history().and_then(|history| history.iter().find_map(tagged_release))
    } else { None };
    // Use the manifest's tagged release for the payload. A publication
    // between lookups must not make signature and binary come from another build.
    let asset_from = tagged.as_deref().unwrap_or(from);
    let tag = res
        .headers()
        .get("etag")
        .and_then(|s| s.to_str().ok())
        .filter(|s| !s.is_empty() && s.len() <= 256)
        .map(str::to_owned);
    let manifest = res
        .body_mut()
        .with_config()
        .limit(MOST_TEXT)
        .read_to_vec()
        .map_err(|e| error(e.to_string()))?;
    // Unauthenticated metadata can only *skip* work, never authorize a build.
    let hint: Manifest =
        serde_json::from_slice(&manifest).map_err(|e| error(format!("update manifest: {e}")))?;
    let validator = tag.map(|tag| Validator {
        from: from.to_owned(),
        build: hint.build,
        tag,
    });
    if hint.build <= have {
        return Ok(Checked {
            asset: None,
            validator,
        });
    }
    let get = |name: &str, most: u64| -> Result<Vec<u8>, Failure> {
        let mut res = agent
            .get(format!("{asset_from}/{name}"))
            .call()
            .map_err(|e| error(format!("{name}: {e}")))?;
        if res.status().as_u16() != 200 {
            return Err(http_error(name, &res));
        }
        res.body_mut()
            .with_config()
            .limit(most)
            .read_to_vec()
            .map_err(|e| error(e.to_string()))
    };
    let sig = String::from_utf8(get("update.sig", MOST_TEXT)?)
        .map_err(|_| error("invalid signature encoding"))?;
    let m = newer(&manifest, &sig, key, have)
        .map_err(error)?
        .ok_or_else(|| error("not a newer signed build"))?;
    let dll = get("sixm.dll", MOST_DLL)?;
    if sha256_hex(&dll) != m.sha256 {
        return Err(error("the downloaded sixm.dll is not the one signed"));
    }
    Ok(Checked {
        asset: Some((m.build, dll)),
        validator,
    })
}
/// The largest server program read.
const MOST_SERVER: u64 = 128 << 20;

/// The server programs a signed manifest may also name, beside the mod's
/// DLL: `"servers": {"<release file>": "<sha256>"}`. Older readers skip the
/// field, and older manifests have none.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ServerHashes {
    #[serde(default)]
    pub servers: std::collections::BTreeMap<String, String>,
}

/// A newer server program from the latest release.
#[derive(Debug)]
pub struct ServerBinary {
    pub build: u32,
    pub bytes: Vec<u8>,
    /// Its SHA-256, as the signed manifest gives it: kept beside it to check
    /// it again before it runs.
    pub sha256: String,
    pub proof: ServerProof,
}

/// Keep the original signed bytes: a checksum in the same writable folder
/// as the program would not authenticate anything on the next start.
#[derive(Debug, Serialize, Deserialize)]
pub struct ServerProof {
    pub manifest: Vec<u8>,
    pub signature: String,
}

impl ServerProof {
    fn expected(&self, key: &str, have: u32, asset: &str) -> Result<(u32, String), String> {
        let signed = newer(&self.manifest, &self.signature, key, have)?.ok_or("not a newer signed build")?;
        let hashes: ServerHashes = serde_json::from_slice(&self.manifest).map_err(|e| e.to_string())?;
        let hash = hashes.servers.get(asset)
            .filter(|h| h.len() == 64 && h.bytes().all(|c| c.is_ascii_hexdigit()))
            .ok_or_else(|| format!("build {} has no {asset} signed hash", signed.build))?;
        Ok((signed.build, hash.to_ascii_lowercase()))
    }

    pub fn verify_file(&self, key: &str, have: u32, asset: &str, path: &std::path::Path) -> Result<u32, String> {
        use std::io::Read;
        let (build, want) = self.expected(key, have, asset)?;
        let mut bytes = Vec::new();
        std::fs::File::open(path).and_then(|f| f.take(MOST_SERVER + 1).read_to_end(&mut bytes))
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MOST_SERVER || sha256_hex(&bytes) != want {
            return Err(format!("{asset} does not match its signed hash"));
        }
        Ok(build)
    }
}

/// The release file `asset` (a server program), if the latest release is a
/// build newer than `have` that the release key signed. Its bytes must match
/// the hash the signed manifest gives it: a release that signs only the mod
/// has no server update (an unsigned checksum list would let whoever can
/// change the release files run their program on every server). Every file
/// comes from one tagged release, as the mod's update does.
pub fn server_binary(from: &str, key: &str, have: u32, asset: &str) -> Result<Option<ServerBinary>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .http_status_as_error(false)
        .save_redirect_history(from == FROM)
        .build()
        .into();
    let epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    let mut res = agent.get(manifest_url(from, epoch)).header("Cache-Control", "no-cache").call().map_err(|e| format!("update.json: {e}"))?;
    if res.status().as_u16() != 200 {
        return Err(http_error("update.json", &res).message);
    }
    let tagged = if from == FROM { res.get_redirect_history().and_then(|h| h.iter().find_map(tagged_release)) } else { None };
    let asset_from = tagged.as_deref().unwrap_or(from);
    let manifest = res.body_mut().with_config().limit(MOST_TEXT).read_to_vec().map_err(|e| e.to_string())?;
    let hint: Manifest = serde_json::from_slice(&manifest).map_err(|e| format!("update manifest: {e}"))?;
    if hint.build <= have {
        return Ok(None);
    }
    let get = |name: &str, most: u64| -> Result<Vec<u8>, String> {
        let mut res = agent.get(format!("{asset_from}/{name}")).call().map_err(|e| format!("{name}: {e}"))?;
        if res.status().as_u16() != 200 {
            return Err(http_error(name, &res).message);
        }
        res.body_mut().with_config().limit(most).read_to_vec().map_err(|e| format!("{name}: {e}"))
    };
    let sig = String::from_utf8(get("update.sig", MOST_TEXT)?).map_err(|_| "invalid signature encoding".to_owned())?;
    let signed = newer(&manifest, &sig, key, have)?.ok_or("not a newer signed build")?;
    let hashes: ServerHashes = serde_json::from_slice(&manifest).unwrap_or_default();
    let want = hashes
        .servers
        .get(asset)
        .map(|h| h.to_ascii_lowercase())
        .ok_or_else(|| format!("build {} has no signed {asset} for this system", signed.build))?;
    let bytes = get(asset, MOST_SERVER)?;
    if sha256_hex(&bytes) != want {
        return Err(format!("the downloaded {asset} is not the one the release lists"));
    }
    Ok(Some(ServerBinary { build: signed.build, bytes, sha256: want, proof: ServerProof { manifest, signature: sig } }))
}

pub fn fetch(from: &str, key: &str, have: u32) -> Result<Option<(u32, Vec<u8>)>, String> {
    check(from, key, have, None)
        .map(|r| r.asset)
        .map_err(|e| e.message)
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
                let body = files
                    .iter()
                    .find(|(name, _)| asked.starts_with(&format!("GET /{name} ")))
                    .map(|(_, b)| b.clone());
                let status = if body.is_some() {
                    "200 OK"
                } else {
                    "404 Not Found"
                };
                let body = body.unwrap_or_default();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
            }
        });
        at
    }

    fn release(key: &Identity, build: u32, signed_dll: &[u8], served_dll: &[u8]) -> String {
        let manifest = serde_json::to_vec(&Manifest {
            build,
            sha256: sha256_hex(signed_dll),
        })
        .unwrap();
        let signature = key.sign_hex(&manifest).into_bytes();
        serve(vec![
            ("update.json", manifest),
            ("update.sig", signature),
            ("sixm.dll", served_dll.to_vec()),
        ])
    }

    /// A release with the mod signed and, if `signed`, a server program's
    /// hash (of `listed`) in the signed manifest. Its checksum list always
    /// names the program: it must not be enough.
    fn server_release(key: &Identity, build: u32, program: &[u8], signed: bool, listed: &[u8]) -> String {
        let mut manifest = serde_json::json!({"build": build, "sha256": sha256_hex(b"dll")});
        if signed {
            manifest["servers"] = serde_json::json!({"sixm-server.exe": sha256_hex(listed)});
        }
        let manifest = serde_json::to_vec(&manifest).unwrap();
        let sums = format!("{} *sixm.dll\n{} *sixm-server.exe\n", sha256_hex(b"dll"), sha256_hex(listed));
        serve(vec![
            ("update.sig", key.sign_hex(&manifest).into_bytes()),
            ("update.json", manifest),
            ("SHA256SUMS.txt", sums.into_bytes()),
            ("sixm-server.exe", program.to_vec()),
        ])
    }

    #[test]
    fn a_server_takes_only_a_newer_build_whose_hash_is_signed() {
        let key = Identity::generate().unwrap();
        let public = key.public_hex();
        let at = server_release(&key, 9, b"server", true, b"server");
        let got = server_binary(&at, &public, 8, "sixm-server.exe").unwrap().unwrap();
        assert_eq!((got.build, got.bytes.as_slice()), (9, &b"server"[..]));
        assert_eq!(got.sha256, sha256_hex(b"server"));
        assert!(server_binary(&at, &public, 9, "sixm-server.exe").unwrap().is_none(), "not newer");
        let swapped = server_release(&key, 9, b"swapped", true, b"server");
        assert!(server_binary(&swapped, &public, 8, "sixm-server.exe").unwrap_err().contains("not the one"));
        // Listed only in the unsigned checksum list: no update.
        let unsigned = server_release(&key, 9, b"server", false, b"server");
        assert!(server_binary(&unsigned, &public, 8, "sixm-server.exe").unwrap_err().contains("no signed sixm-server.exe"));
        assert!(server_binary(&at, &public, 8, "sixm-server-linux-x86_64").unwrap_err().contains("no signed sixm-server-linux-x86_64"));
        let other = Identity::generate().unwrap();
        let forged = server_release(&other, 9, b"server", true, b"server");
        assert!(server_binary(&forged, &public, 8, "sixm-server.exe").unwrap_err().contains("not signed"));
    }

    #[test]
    fn only_the_canonical_alias_rotates_cache_keys() {
        assert_eq!(manifest_url(FROM,100),manifest_url(FROM,119));
        assert_ne!(manifest_url(FROM,119),manifest_url(FROM,120));
        assert_eq!(manifest_url("http://127.0.0.1:54321",120),"http://127.0.0.1:54321/update.json");
    }

    #[test]
    fn canonical_redirect_can_pin_a_release_but_not_another_origin() {
        let good="https://github.com/traidy2222/sixm/releases/download/p11.109/update.json".parse().unwrap();
        assert_eq!(tagged_release(&good).as_deref(),Some("https://github.com/traidy2222/sixm/releases/download/p11.109"));
        for invalid in [
            "http://github.com/traidy2222/sixm/releases/download/v5/update.json",
            "https://github.com.example/traidy2222/sixm/releases/download/v5/update.json",
            "https://github.com/other/sixm/releases/download/v5/update.json",
            "https://github.com/traidy2222/sixm/releases/download/../update.json",
            "https://github.com/traidy2222/sixm/releases/download/v5/sub/update.json",
            "https://github.com/traidy2222/sixm/releases/download/v5/update.json?q=1"
        ] {
            assert_eq!(tagged_release(&invalid.parse().unwrap()),None);
        }
    }

    #[test]
    fn takes_only_a_newer_signed_update() {
        let key = Identity::generate().unwrap();
        let public = key.public_hex();
        let good = release(&key, 5, b"new", b"new");
        assert_eq!(
            fetch(&good, &public, 4).unwrap(),
            Some((5, b"new".to_vec()))
        );
        assert_eq!(fetch(&good, &public, 5).unwrap(), None, "not newer");
        assert_eq!(fetch(&good, &public, 6).unwrap(), None, "no going back");
        let other = Identity::generate().unwrap();
        assert!(
            fetch(&release(&other, 5, b"new", b"new"), &public, 4)
                .unwrap_err()
                .contains("not signed")
        );
        assert!(
            fetch(&release(&key, 5, b"new", b"swapped"), &public, 4)
                .unwrap_err()
                .contains("not the one signed")
        );
        assert!(
            fetch(&serve(Vec::new()), &public, 4).is_err(),
            "no update files"
        );
    }

    #[test]
    fn unchanged_uses_only_manifest_and_conditional_request() {
        use std::io::{BufRead, BufReader};
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", socket.local_addr().unwrap());
        let waiter = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for i in 0..2 {
                let (mut stream, _) = socket.accept().unwrap();
                let mut buf = BufReader::new(&stream);
                let mut all = String::new();
                loop {
                    let mut line = String::new();
                    if buf.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                    all.push_str(&line);
                }
                requests.push(all.to_ascii_lowercase());
                let body = if i == 0 {
                    r#"{"build":5,"sha256":"irrelevant-no-install"}"#
                } else {
                    ""
                };
                let status = if i == 0 { "200 OK" } else { "304 Not Modified" };
                write!(stream,"HTTP/1.1 {status}\r\nETag: \"v5\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            }
            requests
        });
        let first = check(&url, "not needed", 5, None).unwrap();
        assert!(first.asset.is_none());
        let second = check(&url, "not needed", 5, first.validator.as_ref()).unwrap();
        assert!(second.asset.is_none());
        let requests = waiter.join().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|r| r.starts_with("get /update.json ")));
        assert!(!requests[0].contains("if-none-match"));
        assert!(requests[1].contains("if-none-match: \"v5\""));
    }
    #[test]
    fn rate_limit_respects_server_minimum() {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", socket.local_addr().unwrap());
        let waiter = std::thread::spawn(move || {
            let (mut s, _) = socket.accept().unwrap();
            let mut b = [0; 2048];
            let _ = s.read(&mut b);
            s.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 7200\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        let e = check(&url, "none", 5, None).err().unwrap();
        assert!(e.retry >= Duration::from_secs(7200));
        waiter.join().unwrap();
    }
}
