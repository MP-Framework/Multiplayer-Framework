//! Phase 1: the game's side of sixm's network (`larp-net`).
//!
//! `mod sixm connect <ip[:port]>` joins a sixm-server as the name set with
//! `mod sixm name` (kept in the mod's data folder) and the key made on first
//! use (`identity.key` there). While in, the player's state goes out 20
//! times a second; `players` lists everyone with their ping (every player
//! is pinged every 3 s), `ping <id>|all` pings at once, `say` chats (shown on
//! screen). A dropped connection is tried again, after 2 s and then waiting
//! twice as long each time up to 30 s, until `disconnect`. Everyone else shows as a puppet ([`crate::puppets`]).
//! `record <name>` writes the player's states to `<name>.csv` in the mod's
//! data folder, for `sixm-server bot --path` to play back.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use std::io::Write;

use larp_mod_api::{Mod, game};
use larp_net::{Client, Event, Identity, PlayerState, flags};

use crate::{puppets, world};

struct Net {
    client: Option<Client>,
    last_state: Option<Instant>,
    seq: u32,
    /// Our clock for [`PlayerState::time`].
    start: Option<Instant>,
    /// A path being recorded: the file, when it started, points so far.
    record: Option<(std::fs::File, Instant, u32, String)>,
    /// The server last connected to, while we mean to stay in.
    server: Option<String>,
    /// A dropped connection's next try, and the wait after that one.
    retry: Option<(Instant, Duration)>,
}

static NET: Mutex<Net> = Mutex::new(Net { client: None, last_state: None, seq: 0, start: None, record: None, server: None, retry: None });

fn net() -> std::sync::MutexGuard<'static, Net> {
    NET.lock().unwrap_or_else(|e| e.into_inner())
}

const SEND_EVERY: Duration = Duration::from_millis(50);
/// Waits between tries after a dropped connection: doubling from the first
/// to the last.
const RETRY_FIRST: Duration = Duration::from_secs(2);
const RETRY_MOST: Duration = Duration::from_secs(30);

pub fn name(m: &Mod) -> String {
    std::fs::read_to_string(m.data_dir().join("name.txt")).ok().map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| "player".into())
}

pub fn set_name(m: &Mod, name: &str) -> Result<String, String> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(32).collect();
    if name.is_empty() {
        return Err("give a name".into());
    }
    std::fs::create_dir_all(m.data_dir()).map_err(|e| e.to_string())?;
    std::fs::write(m.data_dir().join("name.txt"), &name).map_err(|e| e.to_string())?;
    Ok(format!("name set to {name} (takes effect at the next connect)"))
}

pub fn connect(m: &Mod, addr: &str) -> Result<String, String> {
    disconnect();
    let said = open(m, addr)?;
    let mut n = net();
    n.server = Some(addr.to_owned());
    n.retry = None;
    Ok(said)
}

/// A new client to `addr`, kept as the one in use.
fn open(m: &Mod, addr: &str) -> Result<String, String> {
    let identity = Identity::load_or_create(&m.data_dir().join("identity.key")).map_err(|e| e.to_string())?;
    let key = identity.public_hex();
    let name = name(m);
    let client = Client::connect(addr, &name, identity).map_err(|e| e.to_string())?;
    net().client = Some(client);
    Ok(format!("connecting to {addr} as {name} ({})", &key[..8]))
}

pub fn disconnect_and_clear(m: &Mod) -> bool {
    let was = disconnect();
    puppets::clear(m);
    was
}

pub fn disconnect() -> bool {
    let c = {
        let mut n = net();
        n.server = None;
        n.retry = None;
        n.client.take()
    };
    match c {
        Some(c) => {
            c.close();
            true
        }
        None => false,
    }
}

/// The player's state as larp-net sends it: the vehicle's place and
/// motion when in one.
fn player_state(m: &Mod, time: u32) -> Option<PlayerState> {
    let player = game::player_ped(m)?;
    let health = game::health(m, player).unwrap_or(0).clamp(-32768, 32767) as i16;
    let model = world::model_of(m, player).unwrap_or(0);
    let weapon = world::weapon(m, player);
    let mut s = PlayerState { time, health, model, weapon, ..PlayerState::default() };
    match world::vehicle_of(m, player) {
        Some(v) => {
            let at = game::coords(m, v)?;
            let vel = world::velocity(m, v);
            s.pos = [at.x, at.y, at.z];
            s.heading = world::heading(m, v)?;
            s.speed = world::speed(m, v);
            s.velocity = [vel.x, vel.y, vel.z];
            s.vehicle = world::model_of(m, v).unwrap_or(0);
            s.flags = flags::IN_VEHICLE;
            s.seat = world::seat_of(m, player, v).unwrap_or(-1);
            if s.seat == -1 {
                s.flags |= flags::DRIVER;
            }
            if let Some(r) = world::rotation(m, v) {
                (s.pitch, s.roll) = (r.x, r.y);
            }
        }
        None => {
            let at = game::coords(m, player)?;
            s.pos = [at.x, at.y, at.z];
            s.heading = world::heading(m, player)?;
            s.speed = world::speed(m, player);
            s.flags = world::move_flags(m, player);
            if world::is_jumping(m, player) {
                s.flags |= flags::JUMPING;
            }
            if world::is_crouching(m, player) {
                s.flags |= flags::CROUCHING;
            }
        }
    }
    Some(s)
}

/// Logs the client's events, sends the player's state 20 times a second
/// (and records it, if recording) and steers the puppets.
pub fn tick(m: &Mod) {
    let mut n = net();
    let mut dropped = None;
    if let Some(client) = n.client.as_ref() {
        for e in client.events() {
            // Pings go every few seconds on their own: `players` shows them.
            if !matches!(e, Event::PingedBy(_) | Event::Pong { .. }) {
                m.log(&format!("net: {e}"));
            }
            match &e {
                Event::Connected { .. } | Event::Joined(_) | Event::Left(_) | Event::Refused(_) => m.notify(&format!("sixm: {e}"), 3000),
                Event::Chat { from, text } => {
                    let v = client.view();
                    let who = if v.id == Some(*from) {
                        "you".to_owned()
                    } else {
                        v.players.get(from).map_or(format!("#{from}"), |p| p.name.clone())
                    };
                    m.notify(&format!("{who}: {text}"), 6000);
                }
                Event::Disconnected(why) => dropped = Some(why.clone()),
                _ => {}
            }
        }
    }
    if let Some(why) = dropped {
        // Refused, or the same player came in from elsewhere: no use
        // trying again. Anything else (the server went, the network did):
        // try again, waiting longer each time.
        let hopeless = why.contains("refused") || why.contains("connected again");
        let wait = match n.retry {
            Some((_, w)) => (w * 2).min(RETRY_MOST),
            None => RETRY_FIRST,
        };
        if hopeless || n.server.is_none() {
            n.server = None;
            m.notify(&format!("sixm: disconnected: {why}"), 5000);
        } else {
            m.notify(&format!("sixm: disconnected ({why}); trying again in {} s", wait.as_secs()), 5000);
            n.retry = Some((Instant::now() + wait, wait));
        }
    }
    if let Some((at, wait)) = n.retry
        && Instant::now() >= at
        && let Some(addr) = n.server.clone()
    {
        drop(n);
        let opened = open(m, &addr);
        n = net();
        match opened {
            Ok(said) => {
                m.log(&format!("net: again: {said}"));
                // Kept until a connection holds: if this one drops too, the
                // next try waits longer.
                n.retry = Some((Instant::now() + RETRY_MOST * 100, wait));
            }
            Err(e) => {
                m.log(&format!("net: again failed: {e}"));
                let wait = (wait * 2).min(RETRY_MOST);
                n.retry = Some((Instant::now() + wait, wait));
            }
        }
    }
    if n.client.as_ref().is_some_and(|c| c.view().id.is_some()) && n.retry.is_some_and(|(at, _)| at > Instant::now() + RETRY_MOST) {
        // In again (or in for a while): the next drop starts from the first wait.
        n.retry = None;
    }
    let connected = n.client.as_ref().is_some_and(|c| c.view().id.is_some());
    let due = n.last_state.is_none_or(|at| at.elapsed() >= SEND_EVERY);
    if due && (connected || n.record.is_some()) {
        let start = *n.start.get_or_insert_with(Instant::now);
        if let Some(mut state) = player_state(m, start.elapsed().as_millis() as u32) {
            n.seq = n.seq.wrapping_add(1);
            state.seq = n.seq;
            if connected && let Some(c) = n.client.as_ref() {
                c.send_state(state);
            }
            if let Some((file, began, points, _)) = n.record.as_mut() {
                let s = state;
                let _ = writeln!(
                    file,
                    "{},{:.3},{:.3},{:.3},{:.2},{:.3},{},{:x},{:.2},{:.2},{}",
                    began.elapsed().as_millis(),
                    s.pos[0],
                    s.pos[1],
                    s.pos[2],
                    s.heading,
                    s.speed,
                    s.flags,
                    s.vehicle,
                    s.pitch,
                    s.roll,
                    s.seat
                );
                *points += 1;
            }
            // Due every SEND_EVERY on average: frames longer than half of
            // it would otherwise round each send up to two frames.
            let now = Instant::now();
            n.last_state = Some(match n.last_state {
                Some(last) if now.duration_since(last) < SEND_EVERY * 2 => last + SEND_EVERY,
                _ => now,
            });
        }
    }
    let view = n.client.as_ref().map(Client::view);
    drop(n);
    if let Some(view) = view {
        let local = game::player_ped(m).and_then(|p| world::model_of(m, p)).unwrap_or(world::PLAYER_MODEL_FALLBACK);
        puppets::tick(m, &view, local);
    }
}

/// Starts (`name`) or stops (`stop`) recording the player's path.
pub fn record(m: &Mod, what: &str) -> Result<String, String> {
    let mut n = net();
    if what == "stop" {
        let (_, began, points, path) = n.record.take().ok_or("not recording")?;
        return Ok(format!("recorded {points} points over {:.1} s to {path}", began.elapsed().as_secs_f32()));
    }
    let name: String = what.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    if name.is_empty() {
        return Err("record <name> | record stop".into());
    }
    std::fs::create_dir_all(m.data_dir()).map_err(|e| e.to_string())?;
    let path = m.data_dir().join(format!("{name}.csv"));
    let mut file = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let _ = writeln!(file, "# ms,x,y,z,heading,speed,flags,vehicle,pitch,roll,seat (sixm record; sixm-server bot --path)");
    let path = path.display().to_string();
    n.record = Some((file, Instant::now(), 0, path.clone()));
    Ok(format!("recording to {path} (`mod sixm record stop` ends it)"))
}

pub fn view() -> Option<larp_net::View> {
    net().client.as_ref().map(Client::view)
}

pub fn players() -> String {
    let n = net();
    let Some(c) = n.client.as_ref() else { return "not connected (mod sixm connect <ip>)".into() };
    let v = c.view();
    let ms = |d: Option<&Duration>| d.map_or("-".to_owned(), |d| format!("{:.1} ms", d.as_secs_f64() * 1000.0));
    let mut lines = vec![format!("{}; server {}", v.status, ms(v.server_rtt.as_ref()))];
    if let Some(id) = v.id {
        lines.push(format!("#{id} (you)"));
    }
    for p in v.players.values() {
        let state = v.states.get(&p.id).map_or("no state yet".to_owned(), |(s, at)| {
            format!("at ({:.1}, {:.1}, {:.1}) {:.0} ms ago", s.pos[0], s.pos[1], s.pos[2], at.elapsed().as_secs_f64() * 1000.0)
        });
        let more = v.states.get(&p.id).map_or(String::new(), |(s, _)| {
            format!(" speed {:.1} flags {:#x} weapon {:x} vehicle {:x}", s.speed, s.flags, s.weapon, s.vehicle)
        });
        lines.push(format!("#{} {} ({}) ping {} {state}{more}", p.id, p.name, p.short_key(), ms(v.player_rtt.get(&p.id))));
    }
    lines.push(format!("{} players", v.players.len() + usize::from(v.id.is_some())));
    lines.join("\n")
}

pub fn ping(which: &str) -> Result<String, String> {
    let n = net();
    let c = n.client.as_ref().ok_or("not connected")?;
    let v = c.view();
    let ids: Vec<u32> = if which == "all" {
        v.players.keys().copied().collect()
    } else {
        vec![which.trim_start_matches('#').parse().map_err(|_| format!("`{which}` is no player id"))?]
    };
    for id in &ids {
        c.ping(*id);
    }
    Ok(format!("pinged {ids:?}; `mod sixm players` shows the round trips"))
}

pub fn say(text: &str) -> Result<String, String> {
    let n = net();
    let c = n.client.as_ref().ok_or("not connected")?;
    c.chat(text);
    Ok("sent".into())
}
