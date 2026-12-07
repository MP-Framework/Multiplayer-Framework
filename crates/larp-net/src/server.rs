//! The server: holds who is in, checks their keys, passes pings and chat
//! along reliably and states unreliably. It owns the game's state (phase 2
//! hangs ownership of entities here).

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc;

use crate::identity;
use crate::proto::{ClientMsg, Datagram, PlayerInfo, ServerMsg, VERSION, read_msg, write_msg};
use crate::{Error, tls};

/// How a server runs.
#[derive(Clone, Debug)]
pub struct ServerOptions {
    pub bind: SocketAddr,
    pub max_players: usize,
}

impl Default for ServerOptions {
    fn default() -> Self {
        ServerOptions { bind: SocketAddr::from(([0, 0, 0, 0], crate::proto::DEFAULT_PORT)), max_players: 64 }
    }
}

struct Peer {
    info: PlayerInfo,
    conn: quinn::Connection,
    tx: mpsc::UnboundedSender<ServerMsg>,
}

#[derive(Default)]
struct Hub {
    next_id: u32,
    peers: BTreeMap<u32, Peer>,
}

type Shared = Arc<Mutex<Hub>>;
type Log = Arc<dyn Fn(String) + Send + Sync>;

fn hub(s: &Shared) -> std::sync::MutexGuard<'_, Hub> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

/// A started server: where it listens, its certificate's fingerprint, and
/// the task serving.
pub struct Server {
    pub addr: SocketAddr,
    pub fingerprint: String,
    pub task: tokio::task::JoinHandle<()>,
    hub: Shared,
}

impl Server {
    /// The players in now.
    pub fn players(&self) -> Vec<PlayerInfo> {
        hub(&self.hub).peers.values().map(|p| p.info.clone()).collect()
    }
}

/// Starts serving on the current Tokio runtime; `log` gets a line per event.
pub async fn start(options: ServerOptions, log: impl Fn(String) + Send + Sync + 'static) -> Result<Server, Error> {
    let (config, fingerprint) = tls::server_config()?;
    let endpoint = quinn::Endpoint::server(config, options.bind).map_err(|e| Error::Io(e.to_string()))?;
    let addr = endpoint.local_addr().map_err(|e| Error::Io(e.to_string()))?;
    let shared: Shared = Arc::new(Mutex::new(Hub { next_id: 1, ..Hub::default() }));
    let log: Log = Arc::new(log);
    let hub2 = shared.clone();
    let task = tokio::spawn(async move {
        while let Some(incoming) = endpoint.accept().await {
            let (shared, log, max) = (hub2.clone(), log.clone(), options.max_players);
            tokio::spawn(async move {
                let from = incoming.remote_address();
                match incoming.await {
                    Ok(conn) => {
                        if let Err(e) = serve(conn, shared, log.clone(), max).await {
                            log(format!("{from}: {e}"));
                        }
                    }
                    Err(e) => log(format!("{from}: handshake failed: {e}")),
                }
            });
        }
    });
    Ok(Server { addr, fingerprint, task, hub: shared })
}

/// Tells everyone but `except`.
fn broadcast(shared: &Shared, except: u32, msg: &ServerMsg) {
    for (id, p) in &hub(shared).peers {
        if *id != except {
            let _ = p.tx.send(msg.clone());
        }
    }
}

fn send_to(shared: &Shared, to: u32, msg: ServerMsg) -> bool {
    hub(shared).peers.get(&to).is_some_and(|p| p.tx.send(msg).is_ok())
}

/// Tells the client why it is turned away and waits (a little) for it to
/// have read that before closing.
async fn refuse_with(conn: &quinn::Connection, send: &mut quinn::SendStream, reason: String) {
    let _ = write_msg(send, &ServerMsg::Refused { reason: reason.clone() }).await;
    let _ = send.finish();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), send.stopped()).await;
    conn.close(1u32.into(), reason.as_bytes());
}

async fn serve(conn: quinn::Connection, shared: Shared, log: Log, max_players: usize) -> Result<(), Error> {
    let from = conn.remote_address();
    let (mut send, mut recv) = conn.accept_bi().await.map_err(|e| Error::Io(e.to_string()))?;
    let Some(ClientMsg::Hello { name, key, version }) = read_msg::<ClientMsg>(&mut recv).await? else {
        return Err(Error::Protocol("no hello".into()));
    };
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(32).collect();
    let problem = if version != VERSION {
        Some(format!("protocol {version}, this server speaks {VERSION}"))
    } else if name.is_empty() {
        Some("no name".into())
    } else if hub(&shared).peers.len() >= max_players {
        Some("the server is full".into())
    } else {
        None
    };
    if let Some(reason) = problem {
        refuse_with(&conn, &mut send, reason.clone()).await;
        return Err(Error::Refused(reason));
    }
    let nonce: [u8; 32] = {
        let mut n = [0u8; 32];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut n).map_err(|_| Error::Key("no randomness".into()))?;
        n
    };
    write_msg(&mut send, &ServerMsg::Challenge { nonce: tls::hex(&nonce) }).await?;
    let Some(ClientMsg::Proof { signature }) = read_msg::<ClientMsg>(&mut recv).await? else {
        return Err(Error::Protocol("no proof".into()));
    };
    if !identity::verify(&key, &nonce, &signature) {
        refuse_with(&conn, &mut send, "the signature does not match the key".into()).await;
        return Err(Error::Refused("bad signature".into()));
    }
    // The same key again, proven: the player came back (a game that crashed
    // or lost its network) before its old connection timed out. The new
    // connection takes over; the old one is closed and leaves as usual.
    let stale: Vec<(u32, quinn::Connection)> =
        hub(&shared).peers.iter().filter(|(_, p)| p.info.key == key).map(|(id, p)| (*id, p.conn.clone())).collect();
    for (old, c) in stale {
        log(format!("{from}: {name} came back; #{old} closed"));
        c.close(2u32.into(), b"the same player connected again");
    }
    let (tx, mut rx) = mpsc::unbounded_channel::<ServerMsg>();
    let (id, others) = {
        let mut h = hub(&shared);
        h.peers.retain(|_, p| p.info.key != key);
        let id = h.next_id;
        h.next_id += 1;
        let others: Vec<PlayerInfo> = h.peers.values().map(|p| p.info.clone()).collect();
        h.peers.insert(id, Peer { info: PlayerInfo { id, name: name.clone(), key: key.clone() }, conn: conn.clone(), tx });
        (id, others)
    };
    let me = PlayerInfo { id, name, key };
    log(format!("{from}: #{id} {} ({}) in; {} players", me.name, me.short_key(), others.len() + 1));
    write_msg(&mut send, &ServerMsg::Welcome { id, players: others }).await?;
    broadcast(&shared, id, &ServerMsg::Joined { player: me.clone() });

    let writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if write_msg(&mut send, &msg).await.is_err() {
                break;
            }
        }
    });
    let mut incoming = crate::proto::reader::<ClientMsg>(recv);
    let ended = loop {
        tokio::select! {
            msg = incoming.recv() => match msg.unwrap_or(Ok(None)) {
                Ok(Some(msg)) => match msg {
                    ClientMsg::Ping { to, nonce } => { send_to(&shared, to, ServerMsg::Ping { from: id, nonce }); }
                    ClientMsg::Pong { to, nonce } => { send_to(&shared, to, ServerMsg::Pong { from: id, nonce }); }
                    ClientMsg::Chat { text } => {
                        let text: String = text.chars().take(256).collect();
                        log(format!("#{id} says: {text}"));
                        broadcast(&shared, 0, &ServerMsg::Chat { from: id, text });
                    }
                    ClientMsg::Bye => break "said bye".to_owned(),
                    other => break format!("out of turn: {other:?}"),
                },
                Ok(None) => break "closed its stream".to_owned(),
                Err(e) => break e.to_string(),
            },
            datagram = conn.read_datagram() => match datagram {
                Ok(bytes) => match Datagram::decode(&bytes) {
                    Some(Datagram::Echo { .. }) => { let _ = conn.send_datagram(bytes); }
                    Some(d @ Datagram::State { .. }) => {
                        let out = bytes::Bytes::from(d.from_player(id).encode());
                        let others: Vec<quinn::Connection> =
                            hub(&shared).peers.iter().filter(|(pid, _)| **pid != id).map(|(_, p)| p.conn.clone()).collect();
                        for c in others {
                            let _ = c.send_datagram(out.clone());
                        }
                    }
                    None => {}
                },
                Err(e) => break e.to_string(),
            },
        }
    };
    hub(&shared).peers.remove(&id);
    writer.abort();
    broadcast(&shared, id, &ServerMsg::Left { id });
    log(format!("#{id} {} out: {ended}", me.name));
    conn.close(0u32.into(), b"bye");
    Ok(())
}
