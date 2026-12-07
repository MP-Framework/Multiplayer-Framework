//! sixm's networking.
//!
//! - [`server`]: the server (`sixm-server` runs it): it checks who players
//!   are, keeps the list of who is in, and passes messages along.
//! - [`client`]: a client with its own threads, for the game's mod and for
//!   headless test clients (`sixm-server bot`).
//! - [`proto`]: what they say: reliable JSON messages on one QUIC stream per
//!   client, and hand-packed datagrams for states.
//! - [`identity`]: a player is an Ed25519 key made and kept locally, plus a
//!   name; no accounts anywhere.
//!
//! The transport is QUIC (quinn): a server makes itself a certificate at each
//! start and clients take it as it is ([`tls`]).

pub mod client;
pub mod identity;
pub mod proto;
pub mod server;
pub mod tls;

pub use client::{Client, Event, HISTORY, View};
pub use identity::Identity;
pub use proto::{NO_SEAT, PlayerInfo, PlayerState, flags};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(String),
    #[error("tls: {0}")]
    Tls(String),
    #[error("key: {0}")]
    Key(String),
    #[error("protocol: {0}")]
    Protocol(String),
    #[error("refused: {0}")]
    Refused(String),
    #[error("message: {0}")]
    Json(#[from] serde_json::Error),
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn wait_for(c: &Client, what: impl Fn(&View) -> bool) -> View {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let v = c.view();
            if what(&v) || Instant::now() > until {
                return v;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Two clients join one server, see each other, ping each other and
    /// pass a state along.
    #[test]
    fn two_clients_see_and_ping_each_other() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let options = server::ServerOptions { bind: "127.0.0.1:0".parse().unwrap(), max_players: 8 };
        let server = rt.block_on(server::start(options, |l| eprintln!("server: {l}"))).unwrap();
        let addr = server.addr.to_string();

        let a = Client::connect(&addr, "alice", Identity::generate().unwrap()).unwrap();
        assert!(wait_for(&a, |v| v.id.is_some()).id.is_some(), "a got in");
        let b = Client::connect(&addr, "bob", Identity::generate().unwrap()).unwrap();
        let vb = wait_for(&b, |v| v.players.len() == 1);
        assert_eq!(vb.players.values().next().unwrap().name, "alice");
        let va = wait_for(&a, |v| v.players.len() == 1);
        let bob_id = *va.players.keys().next().unwrap();
        assert_eq!(va.players[&bob_id].name, "bob");

        a.ping(bob_id);
        let va = wait_for(&a, |v| v.player_rtt.contains_key(&bob_id));
        assert!(va.player_rtt.contains_key(&bob_id), "a's ping of b came back");
        assert!(b.events().contains(&Event::PingedBy(va.id.unwrap())));

        b.send_state(PlayerState { seq: 1, pos: [1.0, 2.0, 3.0], ..PlayerState::default() });
        let va = wait_for(&a, |v| v.states.contains_key(&bob_id));
        assert_eq!(va.states[&bob_id].0.pos, [1.0, 2.0, 3.0]);
        assert!(wait_for(&a, |v| v.server_rtt.is_some()).server_rtt.is_some());

        b.close();
        assert!(wait_for(&a, |v| v.players.is_empty()).players.is_empty(), "a saw b leave");
        drop(a);
        drop(server);
    }

    /// Reliable messages stay whole while datagrams pour in both ways: the
    /// streams' readers must not be dropped mid-message by `select!` (once
    /// they were, and a body was read as a length: "a message of 578036347
    /// bytes").
    #[test]
    fn chat_survives_a_flood_of_states() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let options = server::ServerOptions { bind: "127.0.0.1:0".parse().unwrap(), max_players: 8 };
        let server = rt.block_on(server::start(options, |_| {})).unwrap();
        let addr = server.addr.to_string();
        let a = Client::connect(&addr, "alice", Identity::generate().unwrap()).unwrap();
        let b = Client::connect(&addr, "bob", Identity::generate().unwrap()).unwrap();
        wait_for(&a, |v| v.players.len() == 1);
        wait_for(&b, |v| v.players.len() == 1);
        let text = "a chat line long enough to span more than one read of the stream ".repeat(20);
        let mut got = 0;
        for i in 0..300u32 {
            a.send_state(PlayerState { seq: i, ..PlayerState::default() });
            b.send_state(PlayerState { seq: i, ..PlayerState::default() });
            if i % 3 == 0 {
                a.chat(&text);
            }
            got += b.events().iter().filter(|e| matches!(e, Event::Chat { text: t, .. } if *t == text[..256])).count();
            std::thread::sleep(Duration::from_millis(2));
        }
        let until = Instant::now() + Duration::from_secs(5);
        while got < 100 && Instant::now() < until {
            got += b.events().iter().filter(|e| matches!(e, Event::Chat { text: t, .. } if *t == text[..256])).count();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(got, 100, "every chat line came, whole");
        assert!(b.view().id.is_some() && a.view().id.is_some(), "both still in");
        drop((a, b, server));
    }

    /// A player whose game crashed comes back with the same key before the
    /// old connection timed out: the new one takes over, and the others see
    /// the old id leave and the new one join.
    #[test]
    fn the_same_key_again_takes_over() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let options = server::ServerOptions { bind: "127.0.0.1:0".parse().unwrap(), max_players: 8 };
        let server = rt.block_on(server::start(options, |_| {})).unwrap();
        let addr = server.addr.to_string();
        let watcher = Client::connect(&addr, "w", Identity::generate().unwrap()).unwrap();
        let id = Identity::generate().unwrap();
        let again = Identity::from_pkcs8(&id_bytes(&id)).unwrap();
        let a = Client::connect(&addr, "a", id).unwrap();
        let first = wait_for(&a, |v| v.id.is_some()).id.unwrap();
        wait_for(&watcher, |v| v.players.contains_key(&first));
        let b = Client::connect(&addr, "a", again).unwrap();
        let second = wait_for(&b, |v| v.id.is_some()).id.expect("the same key got back in");
        assert_ne!(first, second);
        let v = wait_for(&a, |v| v.status.starts_with("not connected"));
        assert!(v.status.starts_with("not connected"), "the old connection was closed: {}", v.status);
        let w = wait_for(&watcher, |v| !v.players.contains_key(&first) && v.players.contains_key(&second));
        assert_eq!(w.players.len(), 1, "the watcher sees only the new one: {:?}", w.players.keys());
        drop((a, b, watcher, server));
    }

    /// Players ping each other on their own: the list has round trips
    /// without anyone asking.
    #[test]
    fn players_are_pinged_on_their_own() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let options = server::ServerOptions { bind: "127.0.0.1:0".parse().unwrap(), max_players: 8 };
        let server = rt.block_on(server::start(options, |_| {})).unwrap();
        let addr = server.addr.to_string();
        let a = Client::connect(&addr, "a", Identity::generate().unwrap()).unwrap();
        let b = Client::connect(&addr, "b", Identity::generate().unwrap()).unwrap();
        let v = wait_for(&a, |v| !v.player_rtt.is_empty());
        assert_eq!(v.player_rtt.len(), 1, "a has b's round trip");
        drop((a, b, server));
    }

    fn id_bytes(id: &Identity) -> Vec<u8> {
        id.pkcs8().to_vec()
    }
}
