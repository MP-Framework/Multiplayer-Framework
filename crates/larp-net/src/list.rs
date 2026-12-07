//! The server list: a website (`apps/sixm-list`, on Vercel) where sixm
//! servers put themselves and games find them.
//!
//! A server sends a [`heartbeat`] every [`HEARTBEAT_EVERY`]: its
//! [`Listing`] with its key and the time, as a JSON string, signed with the
//! server's key. The list keeps a server for two minutes past its last
//! heartbeat, and only a heartbeat signed by the same key updates it, so no
//! one else can change or take over a listing. [`fetch`] reads the list.
//!
//! A server with no address of its own is listed at the address its
//! heartbeats come from (a port-forwarded home server); `public` names
//! another (a tunnel's, such as playit.gg's).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{Error, Identity};

/// How often a server tells the list it is still up.
pub const HEARTBEAT_EVERY: Duration = Duration::from_secs(30);
/// The list's address unless one is given (the deployed site's API).
pub const DEFAULT_LIST: &str = "https://sixm-servers.vercel.app";

/// What a server says about itself.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Listing {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Where players connect: a host or ip, `None` for the address the
    /// heartbeat comes from.
    #[serde(default)]
    pub address: Option<String>,
    pub port: u16,
    #[serde(default)]
    pub players: Vec<String>,
    pub max_players: u32,
    /// The server certificate's SHA-256 (hex): a game joining from the list
    /// checks it, so a server can't be stood in for.
    pub fingerprint: String,
    /// The protocol it speaks ([`crate::proto::VERSION`]).
    pub version: u32,
}

/// A listing as signed: the listing, whose it is, and when.
#[derive(Serialize, Deserialize)]
struct Signed {
    #[serde(flatten)]
    listing: Listing,
    key: String,
    time: u64,
}

/// A heartbeat's body.
#[derive(Serialize, Deserialize)]
struct Beat {
    payload: String,
    sig: String,
}

/// A server on the list.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Listed {
    #[serde(flatten)]
    pub listing: Listing,
    /// The server's key (hex).
    pub key: String,
    /// Where to connect, `host:port`, as the list worked it out.
    pub join: String,
    /// Unix seconds of its last heartbeat.
    pub seen: u64,
}

#[derive(Deserialize)]
struct ServerList {
    servers: Vec<Listed>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).http_status_as_error(false).build().into()
}

fn api(list: &str, path: &str) -> String {
    format!("{}/api/{path}", list.trim_end_matches('/'))
}

/// The body of a heartbeat for `listing`, signed with `identity`, at `time`
/// (unix seconds).
pub fn beat_body(identity: &Identity, listing: &Listing, time: u64) -> Result<String, Error> {
    let payload = serde_json::to_string(&Signed { listing: listing.clone(), key: identity.public_hex(), time })?;
    let sig = identity.sign_hex(payload.as_bytes());
    Ok(serde_json::to_string(&Beat { payload, sig })?)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Tells the list at `list` (the site's address) that this server is up.
/// Blocks for the request (at most 10 s).
pub fn heartbeat(list: &str, identity: &Identity, listing: &Listing) -> Result<String, Error> {
    let body = beat_body(identity, listing, now())?;
    let mut r = agent()
        .post(&api(list, "heartbeat"))
        .header("Content-Type", "application/json")
        .send(body.as_bytes())
        .map_err(|e| Error::Io(format!("the list: {e}")))?;
    let status = r.status();
    let text = r.body_mut().read_to_string().unwrap_or_default();
    if !status.is_success() {
        return Err(Error::Refused(format!("the list said {status}: {}", text.trim())));
    }
    Ok(text)
}

/// Tells the list this server is going (it would drop off in two minutes
/// anyway).
pub fn goodbye(list: &str, identity: &Identity) -> Result<(), Error> {
    let payload = serde_json::to_string(&serde_json::json!({ "key": identity.public_hex(), "time": now(), "gone": true }))?;
    let sig = identity.sign_hex(payload.as_bytes());
    let body = serde_json::to_string(&Beat { payload, sig })?;
    agent()
        .post(&api(list, "heartbeat"))
        .header("Content-Type", "application/json")
        .send(body.as_bytes())
        .map_err(|e| Error::Io(format!("the list: {e}")))?;
    Ok(())
}

/// The servers on the list at `list`. Blocks for the request (at most 10 s).
pub fn fetch(list: &str) -> Result<Vec<Listed>, Error> {
    let mut r = agent().get(&api(list, "servers")).call().map_err(|e| Error::Io(format!("the list: {e}")))?;
    let status = r.status();
    let text = r.body_mut().read_to_string().map_err(|e| Error::Io(format!("the list: {e}")))?;
    if !status.is_success() {
        return Err(Error::Refused(format!("the list said {status}: {}", text.trim())));
    }
    Ok(serde_json::from_str::<ServerList>(&text)?.servers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_beat_is_signed_by_its_key() {
        let id = Identity::generate().unwrap();
        let listing = Listing { name: "test".into(), port: 30120, max_players: 8, fingerprint: "ab".into(), version: 6, ..Listing::default() };
        let body = beat_body(&id, &listing, 1234).unwrap();
        let beat: Beat = serde_json::from_str(&body).unwrap();
        assert!(crate::identity::verify(&id.public_hex(), beat.payload.as_bytes(), &beat.sig));
        let signed: Signed = serde_json::from_str(&beat.payload).unwrap();
        assert_eq!((signed.listing, signed.key, signed.time), (listing, id.public_hex(), 1234));
        assert!(!crate::identity::verify(&id.public_hex(), b"something else", &beat.sig));
    }
}
