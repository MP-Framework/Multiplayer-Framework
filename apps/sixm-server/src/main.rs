//! sixm-server: the server players join with `connect <ip>`, and `bot`, a
//! headless client to test with on one machine.
//!
//!     sixm-server                       # serve on 0.0.0.0:30120
//!     sixm-server --bind 0.0.0.0:4000
//!     sixm-server bot 127.0.0.1 --name bot1 --ping 2 --walk
//!
//! A bot keeps its key in `--key` (default `bot-<name>.key` beside the
//! program's working folder), answers pings, pings everyone every `--ping`
//! seconds and, with `--walk`, sends a state 20 times a second walking a
//! circle around `--at x,y,z`. With `--path <csv>` it plays a recorded path
//! instead, over and over: what `mod sixm record <name>` writes in the
//! game (lines `ms,x,y,z,heading,speed,flags,vehicle[,pitch,roll,seat]`, ms
//! since the start). `--seat N` plays a vehicle path from passenger seat N
//! (a second bot on the same path as a driver gives a car with a
//! passenger); `--jump-every S` jumps every S seconds and `--crouch-every S`
//! crouches for S seconds out of every 2S, to test those on one machine.

use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use larp_net::server::{ServerOptions, start};
use larp_net::{Client, Identity, PlayerState};

#[derive(Parser)]
#[command(about = "sixm's server")]
struct Args {
    /// Where to listen.
    #[arg(long, default_value = "0.0.0.0:30120")]
    bind: String,
    #[arg(long, default_value_t = 64)]
    max_players: usize,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// A headless client, for testing.
    Bot {
        /// The server: ip, host, or ip:port.
        server: String,
        #[arg(long, default_value = "bot")]
        name: String,
        /// The key file (made if missing).
        #[arg(long)]
        key: Option<String>,
        /// Ping every player this often (seconds; 0: never).
        #[arg(long, default_value_t = 2.0)]
        ping: f32,
        /// Send states walking a circle.
        #[arg(long)]
        walk: bool,
        /// Play a recorded path (csv) in a loop.
        #[arg(long)]
        path: Option<String>,
        /// The ped model to show as (a 64-bit hash, hex; default: the receiver's own).
        #[arg(long)]
        model: Option<String>,
        /// The circle's centre.
        #[arg(long, default_value = "-1739.3,-4256.4,2.6")]
        at: String,
        /// Stop after this many seconds (0: run until stopped).
        #[arg(long, default_value_t = 0.0)]
        seconds: f32,
        /// In a vehicle, sit in this seat (0 and up: a passenger) instead of driving.
        #[arg(long, allow_hyphen_values = true)]
        seat: Option<i8>,
        /// Jump every this many seconds (0: never).
        #[arg(long, default_value_t = 0.0)]
        jump_every: f32,
        /// Crouch this many seconds out of every twice as many (0: never).
        #[arg(long, default_value_t = 0.0)]
        crouch_every: f32,
    },
}

fn stamp() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let s = t.as_secs() % 86_400;
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

fn main() {
    let args = Args::parse();
    match args.command {
        None => serve(args.bind, args.max_players),
        Some(Command::Bot { server, name, key, ping, walk, path, model, at, seconds, seat, jump_every, crouch_every }) => {
            let model = model.and_then(|m| u64::from_str_radix(m.trim_start_matches("0x"), 16).ok()).unwrap_or(0);
            let moves = Moves { seat, jump_every, crouch_every };
            bot(&server, &name, key, ping, walk, path.as_deref(), model, &at, seconds, moves)
        }
    }
}

fn serve(bind: String, max_players: usize) {
    let rt = tokio::runtime::Runtime::new().expect("a Tokio runtime");
    rt.block_on(async move {
        let bind = match larp_net::client::resolve(&bind) {
            Ok(b) => b,
            Err(e) => return eprintln!("--bind: {e}"),
        };
        let server = match start(ServerOptions { bind, max_players }, |line| println!("{} {line}", stamp())).await {
            Ok(s) => s,
            Err(e) => return eprintln!("could not start: {e}"),
        };
        println!("{} sixm-server on {} (UDP/QUIC); certificate sha256 {}", stamp(), server.addr, server.fingerprint);
        let _ = tokio::signal::ctrl_c().await;
        println!("{} stopping; {} players were in", stamp(), server.players().len());
    });
}

/// What a bot does on top of its path or circle.
#[derive(Clone, Copy)]
struct Moves {
    seat: Option<i8>,
    jump_every: f32,
    crouch_every: f32,
}

impl Moves {
    /// `s` at `t` seconds in, with the seat, jumps and crouching put in.
    fn apply(self, mut s: PlayerState, t: f32) -> PlayerState {
        use larp_net::flags as f;
        if let Some(seat) = self.seat
            && s.flags & f::IN_VEHICLE != 0
        {
            s.seat = seat;
            if seat >= 0 {
                s.flags &= !f::DRIVER;
            }
        }
        if s.flags & f::IN_VEHICLE == 0 {
            // A jump lasts about 0.8 s.
            if self.jump_every > 0.0 && t % self.jump_every < 0.8 {
                s.flags |= f::JUMPING;
            }
            if self.crouch_every > 0.0 && t % (self.crouch_every * 2.0) >= self.crouch_every {
                s.flags |= f::CROUCHING;
            }
        }
        s
    }
}

/// One recorded state: when (ms from the path's start) and what.
struct PathPoint {
    ms: u64,
    state: PlayerState,
}

/// Reads `ms,x,y,z,heading,speed,flags[,vehicle hex]` lines; `#` comments.
fn read_path(file: &str) -> Result<Vec<PathPoint>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let mut points = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split(',').map(str::trim).collect();
        let num = |i: usize| f.get(i).and_then(|v| v.parse::<f32>().ok()).ok_or_else(|| format!("{file}:{}: field {i}", n + 1));
        let flags = num(6)? as u16;
        let opt = |i: usize| f.get(i).and_then(|v| v.parse::<f32>().ok());
        let in_vehicle = flags & larp_net::flags::IN_VEHICLE != 0;
        let state = PlayerState {
            pos: [num(1)?, num(2)?, num(3)?],
            heading: num(4)?,
            speed: num(5)?,
            flags,
            vehicle: f.get(7).and_then(|v| u64::from_str_radix(v.trim_start_matches("0x"), 16).ok()).unwrap_or(0),
            health: 200,
            pitch: opt(8).unwrap_or(0.0),
            roll: opt(9).unwrap_or(0.0),
            // Paths recorded before seats were: in a vehicle, the driver.
            seat: opt(10).map_or(if in_vehicle { -1 } else { larp_net::NO_SEAT }, |v| v as i8),
            ..PlayerState::default()
        };
        points.push(PathPoint { ms: num(0)? as u64, state });
    }
    if points.is_empty() {
        return Err(format!("{file}: no points"));
    }
    Ok(points)
}

/// The state `at_ms` into the path (looping), between its two points.
fn path_state(points: &[PathPoint], at_ms: u64) -> PlayerState {
    let length = points.last().map_or(1, |p| p.ms.max(1));
    let t = at_ms % length;
    let i = points.partition_point(|p| p.ms <= t).clamp(1, points.len().max(2) - 1);
    let (a, b) = (&points[i - 1], &points[i.min(points.len() - 1)]);
    let k = if b.ms > a.ms { (t.saturating_sub(a.ms)) as f32 / (b.ms - a.ms) as f32 } else { 0.0 };
    let lerp = |x: f32, y: f32| x + (y - x) * k.clamp(0.0, 1.0);
    let mut s = a.state;
    s.pos = [lerp(a.state.pos[0], b.state.pos[0]), lerp(a.state.pos[1], b.state.pos[1]), lerp(a.state.pos[2], b.state.pos[2])];
    let turn = ((b.state.heading - a.state.heading + 540.0) % 360.0) - 180.0;
    s.heading = (a.state.heading + turn * k + 360.0) % 360.0;
    s.speed = lerp(a.state.speed, b.state.speed);
    // The motion between the two points: a vehicle's velocity, which its
    // receivers drive the vehicle by.
    if b.ms > a.ms {
        let dt = (b.ms - a.ms) as f32 / 1000.0;
        s.velocity = [(b.state.pos[0] - a.state.pos[0]) / dt, (b.state.pos[1] - a.state.pos[1]) / dt, (b.state.pos[2] - a.state.pos[2]) / dt];
    }
    s
}

#[allow(clippy::too_many_arguments)]
fn bot(server: &str, name: &str, key: Option<String>, ping: f32, walk: bool, path: Option<&str>, model: u64, at: &str, seconds: f32, moves: Moves) {
    let points = match path.map(read_path).transpose() {
        Ok(p) => p,
        Err(e) => return eprintln!("{e}"),
    };
    if let Some(p) = &points {
        println!("{} path: {} points, {:.1} s", stamp(), p.len(), p.last().map_or(0, |p| p.ms) as f32 / 1000.0);
    }
    let key = key.unwrap_or_else(|| format!("bot-{name}.key"));
    let identity = match Identity::load_or_create(std::path::Path::new(&key)) {
        Ok(i) => i,
        Err(e) => return eprintln!("{key}: {e}"),
    };
    let centre: Vec<f32> = at.split(',').filter_map(|v| v.trim().parse().ok()).collect();
    let centre = [centre.first().copied().unwrap_or(0.0), centre.get(1).copied().unwrap_or(0.0), centre.get(2).copied().unwrap_or(0.0)];
    println!("{} bot {name} ({}) connecting to {server}", stamp(), &identity.public_hex()[..8]);
    let client = match Client::connect(server, name, identity) {
        Ok(c) => c,
        Err(e) => return eprintln!("{e}"),
    };
    let start = Instant::now();
    let mut last_ping = Instant::now();
    let mut last_list = Instant::now();
    let mut seq = 0u32;
    loop {
        for e in client.events() {
            println!("{} {e}", stamp());
            if matches!(e, larp_net::Event::Disconnected(_) | larp_net::Event::Refused(_)) {
                return;
            }
        }
        let v = client.view();
        if ping > 0.0 && last_ping.elapsed().as_secs_f32() >= ping && v.id.is_some() {
            last_ping = Instant::now();
            for id in v.players.keys() {
                client.ping(*id);
            }
        }
        if last_list.elapsed() >= Duration::from_secs(10) && v.id.is_some() {
            last_list = Instant::now();
            let others: Vec<String> = v
                .players
                .values()
                .map(|p| {
                    let rtt = v.player_rtt.get(&p.id).map_or("-".into(), |d| format!("{:.1} ms", d.as_secs_f64() * 1000.0));
                    format!("#{} {} ({rtt})", p.id, p.name)
                })
                .collect();
            let server_rtt = v.server_rtt.map_or("-".into(), |d| format!("{:.1} ms", d.as_secs_f64() * 1000.0));
            println!("{} players: [{}]; server {server_rtt}", stamp(), others.join(", "));
        }
        if let (Some(points), Some(_)) = (&points, v.id) {
            seq += 1;
            let state = path_state(points, start.elapsed().as_millis() as u64);
            let state = moves.apply(state, start.elapsed().as_secs_f32());
            client.send_state(PlayerState { seq, time: start.elapsed().as_millis() as u32, model, ..state });
        } else if walk && v.id.is_some() {
            seq += 1;
            // 6 m circle at 0.2 rad/s: 1.2 m/s, a walk. Heading is the
            // game's (degrees, 0 north, counter-clockwise): along the circle.
            let t = start.elapsed().as_secs_f32() * 0.2;
            let pos = [centre[0] + 6.0 * t.cos(), centre[1] + 6.0 * t.sin(), centre[2]];
            let heading = t.to_degrees() % 360.0;
            let state = PlayerState { seq, time: start.elapsed().as_millis() as u32, pos, heading, speed: 1.2, health: 200, flags: larp_net::flags::WALKING, model, ..PlayerState::default() };
            client.send_state(moves.apply(state, start.elapsed().as_secs_f32()));
        }
        if seconds > 0.0 && start.elapsed().as_secs_f32() >= seconds {
            println!("{} done after {seconds} s", stamp());
            client.close();
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
