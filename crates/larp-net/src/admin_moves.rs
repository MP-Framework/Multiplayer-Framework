//! VM-owned invitations, and admins moving players (`tp`, at once: the
//! server's owner can turn that off). Always take roles before the admission
//! lock.
use super::{BTreeMap, Duration, Handle, Hub, Instant, Peer, ServerMsg, hub};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub(super) struct Status { pub free: bool, since: Option<Instant>, time: u32, far: [Option<(u32,u32)>;2] }
impl Status {
    pub fn reset(&mut self) { self.since = None; self.far = [None;2]; }
    // Keep the previous broadcast too: the latest can still be in flight.
    pub fn broadcast(&mut self, seq: u32) {
        if self.since.is_some() { self.far = [Some((self.time,seq)),self.far[0]]; }
    }
    pub fn sample(&mut self, time: u32, flags: u16) {
        self.time = time;
        if flags & crate::proto::flags::DEAD != 0 { self.reset(); }
        else { self.since.get_or_insert_with(Instant::now); }
    }
}

impl Handle {
    pub fn role_changed(&self, key: &str) {
        for p in hub(&self.hub).peers.values_mut().filter(|p| p.info.key == key) { p.mobility.reset(); }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Pair { admin: u32, sessions: [u64; 2], since: [Instant; 2] }
struct Entry { pair: Pair, code: String, at: Instant }
impl Entry {
    fn matches(&self, pair: Pair, ttl: u64) -> bool { self.pair == pair && self.at.elapsed() < Duration::from_secs(ttl) }
}
#[derive(Default)]
pub struct Moves { invites: BTreeMap<u32, Entry> }

/// Whether `p` is in, alive in main Free Roam and sending where they are.
fn ready(p: &Peer) -> bool {
    p.announced
        && p.conn.close_reason().is_none()
        && p.zone == 0
        && p.mobility.free
        && p.mobility.since.is_some()
        && p.raw_pose
            .is_some_and(|(_, at)| at.elapsed() < Duration::from_secs(2))
}

fn pair(h: &Hub, roles: &HashSet<String>, admin: u32, id: u32) -> Option<Pair> {
    let (a,b) = (h.peers.get(&admin)?, h.peers.get(&id)?);
    if admin == id || !crate::server::is_admin(roles, &a.info.key, a.fluxer.as_ref()) || crate::server::is_admin(roles, &b.info.key, b.fluxer.as_ref()) { return None }
    for p in [a,b] {
        if !ready(p) { return None }
    }
    Some(Pair { admin, sessions: [a.session,b.session], since: [a.mobility.since?,b.mobility.since?] })
}

fn dispatch(p: &Peer, other: &Peer, op: &str, code: &str) -> bool {
    p.tx.send(ServerMsg::Event { name: "moderation:move".into(), args: vec![
        op.into(), code.into(), p.mobility.time.into(), other.info.id.into(),
        serde_json::json!([other.last_state_seq.map(|n| (other.mobility.time,n)),other.mobility.far[0],other.mobility.far[1]]),
    ] }).is_ok()
}

impl Moves {
    pub fn run(&mut self, server: &Handle, roles: &HashSet<String>, (session,queued): (Option<u64>, Instant),
        src: u32, action: &str, other: u32, code: &str) -> String {
        self.invites.retain(|_,e| e.at.elapsed() < Duration::from_secs(30));
        let (admin,id) = if action == "acceptbring" { (other,src) } else { (src,other) };
        let h = hub(&server.hub);
        let Some(p) = pair(&h,roles,admin,id) else {
            return "Check the player number. Both players must be alive in main Free Roam with one admin.".into()
        };
        if session != Some(h.peers[&src].session) || queued.elapsed() >= Duration::from_secs(2)
            || p.since.iter().any(|t| *t > queued) { return "Please try again.".into() }
        let (a,b) = (&h.peers[&admin], &h.peers[&id]);
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let sent = match action {
            "bring" => {
                let e = Entry { pair: p, code: NEXT.fetch_add(1, Ordering::Relaxed).to_string(), at: Instant::now() };
                let text = format!("An admin invited you over. Type /acceptbring #{admin} {} to go, or ignore to stay.", e.code);
                self.invites.insert(id,e);
                b.tx.send(ServerMsg::Notice { text }).is_ok()
            }
            "acceptbring" => {
                if !self.invites.get(&id).is_some_and(|e| e.matches(p,30) && e.at <= queued && e.code == code) {
                    return "No matching invitation. Ask for a new one.".into()
                }
                self.invites.remove(&id);
                dispatch(b,a,"bring",code)
            }
            "goto" => {
                let _ = b.tx.send(ServerMsg::Notice { text: "An admin requested to visit you.".into() });
                dispatch(a,b,"goto","")
            }
            // Moved at once, to `code`'s player (the admin, or anyone ready).
            "tp" => {
                let Some(to) = code
                    .parse::<u32>()
                    .ok()
                    .filter(|to| *to != id)
                    .and_then(|to| h.peers.get(&to))
                    .filter(|p| ready(p))
                else {
                    return "The player to go to must be alive in main Free Roam.".into();
                };
                let _ = b.tx.send(ServerMsg::Notice {
                    text: format!("An admin moved you to {}.", to.info.name),
                });
                dispatch(b, to, "summon", "")
            }
            _ => false,
        };
        drop(h);
        (server.log)(format!("#{src} {action} #{other}: queued={sent}"));
        match (sent, action) {
            (true, "tp") => "Moved.".into(),
            (true, _) => "Request sent.".into(),
            _ => "Request not sent.".into(),
        }
    }
}

#[test]
fn exact_life_and_connection() {
    let now = Instant::now();
    let p = Pair { admin: 1, sessions: [2,3], since: [now;2] };
    let e = Entry { pair:p, code:"4".into(), at:now };
    assert!(e.matches(p,5));
    assert!(!e.matches(Pair { sessions:[2,4], ..p },5));
    assert!(!e.matches(Pair { since:[now + Duration::from_secs(1);2], ..p },5));
    assert!(!e.matches(p,0));
    let mut s = Status::default(); s.sample(0,0);
    s.broadcast(9); s.sample(1000,0); s.broadcast(29); s.sample(1050,0);
    assert_eq!(s.far,[Some((1000,29)),Some((0,9))]);
    s.sample(1,crate::proto::flags::DEAD);
    assert!(s.since.is_none() && s.far == [None;2]);
}
