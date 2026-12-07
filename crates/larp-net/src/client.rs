//! A client, for the game's mod and for headless test clients: it runs its
//! own small Tokio runtime on threads of its own, so a caller that is not
//! async (a game's tick) just calls in and reads [`Client::view`] and
//! [`Client::events`].

use std::collections::{BTreeMap, HashMap};
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::mpsc;

use crate::identity::Identity;
use crate::proto::{ClientMsg, DEFAULT_PORT, Datagram, PlayerInfo, PlayerState, ServerMsg, VERSION, read_msg, write_msg};
use crate::{Error, tls};

/// What happened, for the caller to show or act on.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Connected { id: u32, players: usize },
    Refused(String),
    Disconnected(String),
    Joined(PlayerInfo),
    Left(u32),
    /// Player `from` pinged us (answered already).
    PingedBy(u32),
    /// Our ping of `from` came back after `rtt`.
    Pong { from: u32, rtt: Duration },
    Chat { from: u32, text: String },
}

impl std::fmt::Display for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Event::Connected { id, players } => write!(f, "connected as #{id}; {players} others here"),
            Event::Refused(r) => write!(f, "refused: {r}"),
            Event::Disconnected(r) => write!(f, "disconnected: {r}"),
            Event::Joined(p) => write!(f, "#{} {} ({}) joined", p.id, p.name, p.short_key()),
            Event::Left(id) => write!(f, "#{id} left"),
            Event::PingedBy(id) => write!(f, "#{id} pinged us"),
            Event::Pong { from, rtt } => write!(f, "pong from #{from} in {:.1} ms", rtt.as_secs_f64() * 1000.0),
            Event::Chat { from, text } => write!(f, "#{from}: {text}"),
        }
    }
}

/// The connection as it stands.
#[derive(Clone, Debug, Default)]
pub struct View {
    /// What the connection is doing, in words.
    pub status: String,
    pub id: Option<u32>,
    /// Everyone else, by id.
    pub players: BTreeMap<u32, PlayerInfo>,
    /// The last round trip to the server (datagram echo).
    pub server_rtt: Option<Duration>,
    /// The last ping round trip to each player.
    pub player_rtt: HashMap<u32, Duration>,
    /// Each player's latest state and when it came.
    pub states: HashMap<u32, (PlayerState, Instant)>,
    /// Each player's last [`HISTORY`] states in the order sent, each with
    /// when it came: what a receiver plays back a little behind.
    pub history: HashMap<u32, std::collections::VecDeque<(PlayerState, Instant)>>,
}

/// How many states [`View::history`] keeps per player (a second at 20 Hz).
pub const HISTORY: usize = 20;

enum Cmd {
    Ping(u32),
    State(PlayerState),
    Chat(String),
    Close,
}

pub struct Client {
    runtime: Option<tokio::runtime::Runtime>,
    cmd: mpsc::UnboundedSender<Cmd>,
    events: Mutex<std::sync::mpsc::Receiver<Event>>,
    view: Arc<Mutex<View>>,
}

/// `host`, `host:port` or `ip:port` as an address (the default port if none).
pub fn resolve(addr: &str) -> Result<SocketAddr, Error> {
    let with_port = if addr.parse::<SocketAddr>().is_ok() || addr.rsplit_once(':').is_some_and(|(h, p)| !h.contains(':') && p.parse::<u16>().is_ok())
    {
        addr.to_owned()
    } else {
        format!("{addr}:{DEFAULT_PORT}")
    };
    with_port.to_socket_addrs().map_err(|e| Error::Io(format!("{addr}: {e}")))?.next().ok_or_else(|| Error::Io(format!("{addr}: no address")))
}

impl Client {
    /// Starts connecting to `addr` as `name` with `identity`; returns at
    /// once (see [`Client::view`] and [`Client::events`]).
    pub fn connect(addr: &str, name: &str, identity: Identity) -> Result<Client, Error> {
        let to = resolve(addr)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("sixm-net")
            .enable_all()
            .build()
            .map_err(|e| Error::Io(e.to_string()))?;
        let (cmd, rx) = mpsc::unbounded_channel();
        let (etx, erx) = std::sync::mpsc::channel();
        let view = Arc::new(Mutex::new(View { status: format!("connecting to {to}"), ..View::default() }));
        let (v, name) = (view.clone(), name.to_owned());
        runtime.spawn(async move {
            let why = match run(to, name, identity, rx, etx.clone(), v.clone()).await {
                Ok(why) => why,
                Err(e) => e.to_string(),
            };
            let mut v = lock(&v);
            v.status = format!("not connected: {why}");
            v.id = None;
            v.players.clear();
            let _ = etx.send(Event::Disconnected(why));
        });
        Ok(Client { runtime: Some(runtime), cmd, events: Mutex::new(erx), view })
    }

    pub fn view(&self) -> View {
        lock(&self.view).clone()
    }

    /// The events since the last call.
    pub fn events(&self) -> Vec<Event> {
        let rx = self.events.lock().unwrap_or_else(|e| e.into_inner());
        rx.try_iter().collect()
    }

    pub fn ping(&self, player: u32) {
        let _ = self.cmd.send(Cmd::Ping(player));
    }

    pub fn send_state(&self, state: PlayerState) {
        let _ = self.cmd.send(Cmd::State(state));
    }

    pub fn chat(&self, text: &str) {
        let _ = self.cmd.send(Cmd::Chat(text.to_owned()));
    }

    /// Says bye and stops the client's threads (waits up to a second).
    pub fn close(mut self) {
        self.shut();
    }

    fn shut(&mut self) {
        let _ = self.cmd.send(Cmd::Close);
        if let Some(rt) = self.runtime.take() {
            std::thread::sleep(Duration::from_millis(100));
            rt.shutdown_timeout(Duration::from_secs(1));
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.shut();
    }
}

fn lock(v: &Arc<Mutex<View>>) -> std::sync::MutexGuard<'_, View> {
    v.lock().unwrap_or_else(|e| e.into_inner())
}

/// Echo ticks (a second each) between automatic pings of every player.
const AUTO_PING_EVERY: u32 = 3;

async fn run(
    to: SocketAddr,
    name: String,
    identity: Identity,
    mut cmd: mpsc::UnboundedReceiver<Cmd>,
    events: std::sync::mpsc::Sender<Event>,
    view: Arc<Mutex<View>>,
) -> Result<String, Error> {
    let bind: SocketAddr = if to.is_ipv6() { "[::]:0".parse().expect("address") } else { "0.0.0.0:0".parse().expect("address") };
    let mut endpoint = quinn::Endpoint::client(bind).map_err(|e| Error::Io(e.to_string()))?;
    endpoint.set_default_client_config(tls::client_config()?);
    let conn = tokio::time::timeout(Duration::from_secs(8), endpoint.connect(to, "sixm").map_err(|e| Error::Io(e.to_string()))?)
        .await
        .map_err(|_| Error::Io(format!("no answer from {to} in 8 s")))?
        .map_err(|e| Error::Io(e.to_string()))?;
    let (mut send, mut recv) = conn.open_bi().await.map_err(|e| Error::Io(e.to_string()))?;
    write_msg(&mut send, &ClientMsg::Hello { name, key: identity.public_hex(), version: VERSION }).await?;
    let nonce = match read_msg::<ServerMsg>(&mut recv).await? {
        Some(ServerMsg::Challenge { nonce }) => nonce,
        Some(ServerMsg::Refused { reason }) => {
            let _ = events.send(Event::Refused(reason.clone()));
            return Ok(format!("refused: {reason}"));
        }
        other => return Err(Error::Protocol(format!("expected a challenge, got {other:?}"))),
    };
    let nonce = tls::unhex(&nonce).ok_or_else(|| Error::Protocol("challenge not hex".into()))?;
    write_msg(&mut send, &ClientMsg::Proof { signature: identity.sign_hex(&nonce) }).await?;
    let (id, players) = match read_msg::<ServerMsg>(&mut recv).await? {
        Some(ServerMsg::Welcome { id, players }) => (id, players),
        Some(ServerMsg::Refused { reason }) => {
            let _ = events.send(Event::Refused(reason.clone()));
            return Ok(format!("refused: {reason}"));
        }
        other => return Err(Error::Protocol(format!("expected a welcome, got {other:?}"))),
    };
    {
        let mut v = lock(&view);
        v.status = format!("connected to {to} as #{id}");
        v.id = Some(id);
        v.players = players.iter().map(|p| (p.id, p.clone())).collect();
    }
    let _ = events.send(Event::Connected { id, players: players.len() });

    let start = Instant::now();
    let mut pings: HashMap<u64, (u32, Instant)> = HashMap::new();
    let mut next_nonce = 1u64;
    let mut ticks = 0u32;
    let mut echo = tokio::time::interval(Duration::from_secs(1));
    let mut incoming = crate::proto::reader::<ServerMsg>(recv);
    let why = loop {
        tokio::select! {
            c = cmd.recv() => match c {
                Some(Cmd::Ping(to)) => {
                    let nonce = next_nonce;
                    next_nonce += 1;
                    pings.insert(nonce, (to, Instant::now()));
                    write_msg(&mut send, &ClientMsg::Ping { to, nonce }).await?;
                }
                Some(Cmd::State(s)) => {
                    let _ = conn.send_datagram(Datagram::State { from: 0, state: s }.encode().into());
                }
                Some(Cmd::Chat(text)) => write_msg(&mut send, &ClientMsg::Chat { text }).await?,
                Some(Cmd::Close) | None => {
                    let _ = write_msg(&mut send, &ClientMsg::Bye).await;
                    let _ = send.finish();
                    break "closed".to_owned();
                }
            },
            msg = incoming.recv() => match msg.unwrap_or(Ok(None))? {
                Some(ServerMsg::Joined { player }) => {
                    lock(&view).players.insert(player.id, player.clone());
                    let _ = events.send(Event::Joined(player));
                }
                Some(ServerMsg::Left { id }) => {
                    let mut v = lock(&view);
                    v.players.remove(&id);
                    v.states.remove(&id);
                    v.history.remove(&id);
                    v.player_rtt.remove(&id);
                    drop(v);
                    let _ = events.send(Event::Left(id));
                }
                Some(ServerMsg::Ping { from, nonce }) => {
                    write_msg(&mut send, &ClientMsg::Pong { to: from, nonce }).await?;
                    let _ = events.send(Event::PingedBy(from));
                }
                Some(ServerMsg::Pong { from, nonce }) => {
                    if let Some((to, at)) = pings.remove(&nonce) && to == from {
                        let rtt = at.elapsed();
                        lock(&view).player_rtt.insert(from, rtt);
                        let _ = events.send(Event::Pong { from, rtt });
                    }
                }
                Some(ServerMsg::Chat { from, text }) => { let _ = events.send(Event::Chat { from, text }); }
                Some(other) => break format!("out of turn: {other:?}"),
                None => break "the server closed the stream".to_owned(),
            },
            d = conn.read_datagram() => match d {
                Ok(bytes) => match Datagram::decode(&bytes) {
                    Some(Datagram::State { from, state }) => {
                        let mut v = lock(&view);
                        let newer = v.states.get(&from).is_none_or(|(s, _)| state.seq > s.seq || s.seq.wrapping_sub(state.seq) > u32::MAX / 2);
                        if newer {
                            let now = Instant::now();
                            v.states.insert(from, (state, now));
                            let h = v.history.entry(from).or_default();
                            h.push_back((state, now));
                            while h.len() > HISTORY {
                                h.pop_front();
                            }
                        }
                    }
                    Some(Datagram::Echo { sent_micros, .. }) => {
                        let now = start.elapsed().as_micros() as u64;
                        lock(&view).server_rtt = Some(Duration::from_micros(now.saturating_sub(sent_micros)));
                    }
                    None => {}
                },
                Err(e) => break e.to_string(),
            },
            _ = echo.tick() => {
                let d = Datagram::Echo { nonce: 0, sent_micros: start.elapsed().as_micros() as u64 };
                let _ = conn.send_datagram(d.encode().into());
                pings.retain(|_, (_, at)| at.elapsed() < Duration::from_secs(30));
                // Every player is pinged every few seconds, so the list
                // always has a round trip for each (`ping` asks at once).
                ticks += 1;
                if ticks % AUTO_PING_EVERY == 0 {
                    let ids: Vec<u32> = lock(&view).players.keys().copied().collect();
                    for to in ids {
                        let nonce = next_nonce;
                        next_nonce += 1;
                        pings.insert(nonce, (to, Instant::now()));
                        write_msg(&mut send, &ClientMsg::Ping { to, nonce }).await?;
                    }
                }
            }
        }
    };
    conn.close(0u32.into(), b"bye");
    endpoint.wait_idle().await;
    Ok(why)
}
