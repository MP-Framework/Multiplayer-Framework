//! What client and server say.
//!
//! Reliable messages go on one bidirectional stream per client, each a
//! little-endian `u32` length and then that much JSON. Positions and the
//! like go as QUIC datagrams (unreliable, unordered), packed by hand: see
//! [`Datagram`].

use serde::{Deserialize, Serialize};

/// The protocol's version; a server refuses clients of another.
pub const VERSION: u32 = 3;
/// The ALPN both sides offer.
pub const ALPN: &[u8] = b"sixm/3";
/// The port a server takes unless told otherwise.
pub const DEFAULT_PORT: u16 = 30_120;
/// The longest reliable message accepted.
pub const MAX_MESSAGE: usize = 64 * 1024;

/// A player as everyone sees them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerInfo {
    /// The server's number for them, for this connection.
    pub id: u32,
    pub name: String,
    /// Their public key, hex: who they are across connections.
    pub key: String,
}

impl PlayerInfo {
    /// The first 8 hex digits of the key, to tell players apart at a glance.
    pub fn short_key(&self) -> &str {
        &self.key[..self.key.len().min(8)]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientMsg {
    /// First thing sent: who this is (name, public key hex) and the version.
    Hello { name: String, key: String, version: u32 },
    /// The server's challenge signed with the key (hex).
    Proof { signature: String },
    /// Asks the server to pass a ping to player `to`.
    Ping { to: u32, nonce: u64 },
    /// The answer to a ping from player `to`.
    Pong { to: u32, nonce: u64 },
    Chat { text: String },
    Bye,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ServerMsg {
    /// Sign these bytes (hex) with your key: proves the key is yours.
    Challenge { nonce: String },
    /// In: your id and everyone already here.
    Welcome { id: u32, players: Vec<PlayerInfo> },
    Refused { reason: String },
    Joined { player: PlayerInfo },
    Left { id: u32 },
    /// Player `from` pings you: answer with [`ClientMsg::Pong`].
    Ping { from: u32, nonce: u64 },
    /// Player `from` answered your ping.
    Pong { from: u32, nonce: u64 },
    Chat { from: u32, text: String },
}

/// A player's state as sent 20 times a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerState {
    /// The sender's count, to drop old ones.
    pub seq: u32,
    /// The sender's clock (ms) when this was its state: receivers play
    /// states back on it, not on when they came.
    pub time: u32,
    /// The ped's place, or its vehicle's when in one.
    pub pos: [f32; 3],
    /// Degrees, the ped's or its vehicle's.
    pub heading: f32,
    /// Metres a second.
    pub speed: f32,
    /// The vehicle's velocity when driving (m/s), else zero.
    pub velocity: [f32; 3],
    pub health: i16,
    /// [`flags`] bits: movement state, in a vehicle, driving.
    pub flags: u16,
    /// The weapon in hand (a 64-bit hash), 0 for none known.
    pub weapon: u64,
    /// The vehicle's model if in one, else 0.
    pub vehicle: u64,
    /// The ped's own model (0: the receiver picks).
    pub model: u64,
    /// The vehicle's pitch and roll in degrees when in one (its heading is
    /// [`heading`](Self::heading)), else zero.
    pub pitch: f32,
    pub roll: f32,
    /// The seat in the vehicle: -1 the driver's, 0 and up passengers'; [`NO_SEAT`] on foot.
    pub seat: i8,
}

/// [`PlayerState::seat`] on foot.
pub const NO_SEAT: i8 = -128;

impl Default for PlayerState {
    fn default() -> Self {
        PlayerState {
            seq: 0,
            time: 0,
            pos: [0.0; 3],
            heading: 0.0,
            speed: 0.0,
            velocity: [0.0; 3],
            health: 0,
            flags: 0,
            weapon: 0,
            vehicle: 0,
            model: 0,
            pitch: 0.0,
            roll: 0.0,
            seat: NO_SEAT,
        }
    }
}

/// [`PlayerState::flags`] bits.
pub mod flags {
    pub const WALKING: u16 = 1;
    pub const RUNNING: u16 = 2;
    pub const SPRINTING: u16 = 4;
    pub const IN_VEHICLE: u16 = 8;
    /// In a vehicle, in the driver's seat: the vehicle's state is this player's to send.
    pub const DRIVER: u16 = 16;
    /// Mid-jump (a receiver starts a jump when this turns on).
    pub const JUMPING: u16 = 32;
    /// Crouched, sneaking.
    pub const CROUCHING: u16 = 64;
}

/// An unreliable message.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Datagram {
    /// A player's state; `from` is 0 when a client sends it (the server
    /// puts the sender in when passing it on).
    State { from: u32, state: PlayerState },
    /// A ping of the server itself, echoed back as it is.
    Echo { nonce: u64, sent_micros: u64 },
}

const STATE: u8 = 1;
const ECHO: u8 = 2;
const STATE_LEN: usize = 1 + 4 + 4 + 4 + 12 + 4 + 4 + 12 + 2 + 2 + 8 + 8 + 8 + 4 + 4 + 1;

impl Datagram {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(STATE_LEN);
        match *self {
            Datagram::State { from, state: s } => {
                b.push(STATE);
                b.extend_from_slice(&from.to_le_bytes());
                b.extend_from_slice(&s.seq.to_le_bytes());
                b.extend_from_slice(&s.time.to_le_bytes());
                for v in s.pos {
                    b.extend_from_slice(&v.to_le_bytes());
                }
                b.extend_from_slice(&s.heading.to_le_bytes());
                b.extend_from_slice(&s.speed.to_le_bytes());
                for v in s.velocity {
                    b.extend_from_slice(&v.to_le_bytes());
                }
                b.extend_from_slice(&s.health.to_le_bytes());
                b.extend_from_slice(&s.flags.to_le_bytes());
                b.extend_from_slice(&s.weapon.to_le_bytes());
                b.extend_from_slice(&s.vehicle.to_le_bytes());
                b.extend_from_slice(&s.model.to_le_bytes());
                b.extend_from_slice(&s.pitch.to_le_bytes());
                b.extend_from_slice(&s.roll.to_le_bytes());
                b.push(s.seat as u8);
            }
            Datagram::Echo { nonce, sent_micros } => {
                b.push(ECHO);
                b.extend_from_slice(&nonce.to_le_bytes());
                b.extend_from_slice(&sent_micros.to_le_bytes());
            }
        }
        b
    }

    pub fn decode(b: &[u8]) -> Option<Datagram> {
        let u32_at = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
        let f32_at = |i: usize| u32_at(i).map(f32::from_bits);
        let u16_at = |i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?));
        let u64_at = |i: usize| Some(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?));
        match *b.first()? {
            STATE if b.len() >= STATE_LEN => Some(Datagram::State {
                from: u32_at(1)?,
                state: PlayerState {
                    seq: u32_at(5)?,
                    time: u32_at(9)?,
                    pos: [f32_at(13)?, f32_at(17)?, f32_at(21)?],
                    heading: f32_at(25)?,
                    speed: f32_at(29)?,
                    velocity: [f32_at(33)?, f32_at(37)?, f32_at(41)?],
                    health: u16_at(45)? as i16,
                    flags: u16_at(47)?,
                    weapon: u64_at(49)?,
                    vehicle: u64_at(57)?,
                    model: u64_at(65)?,
                    pitch: f32_at(73)?,
                    roll: f32_at(77)?,
                    seat: *b.get(81)? as i8,
                },
            }),
            ECHO => Some(Datagram::Echo { nonce: u64_at(1)?, sent_micros: u64_at(9)? }),
            _ => None,
        }
    }

    /// The same datagram with the sender put in (the server's job).
    pub fn from_player(self, id: u32) -> Datagram {
        match self {
            Datagram::State { state, .. } => Datagram::State { from: id, state },
            other => other,
        }
    }
}

/// Writes one reliable message.
pub async fn write_msg<T: Serialize>(send: &mut quinn::SendStream, msg: &T) -> Result<(), crate::Error> {
    let body = serde_json::to_vec(msg)?;
    send.write_all(&(body.len() as u32).to_le_bytes()).await.map_err(|e| crate::Error::Io(e.to_string()))?;
    send.write_all(&body).await.map_err(|e| crate::Error::Io(e.to_string()))?;
    Ok(())
}

/// Reads `recv`'s messages one after another on a task of their own, into
/// a channel: what a `select!` loop waits on. (`read_msg` itself is not
/// cancel-safe: dropped half-way, as a `select!` drops the branches that
/// lose, it leaves the stream mid-message and the next read takes body
/// bytes for a length.) The channel ends after the stream's end or an error,
/// which it gives as the last item.
pub fn reader<T: for<'de> Deserialize<'de> + Send + 'static>(
    mut recv: quinn::RecvStream,
) -> tokio::sync::mpsc::UnboundedReceiver<Result<Option<T>, crate::Error>> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let msg = read_msg::<T>(&mut recv).await;
            let last = !matches!(msg, Ok(Some(_)));
            if tx.send(msg).is_err() || last {
                break;
            }
        }
    });
    rx
}

/// Reads one reliable message; `None` at the stream's end.
pub async fn read_msg<T: for<'de> Deserialize<'de>>(recv: &mut quinn::RecvStream) -> Result<Option<T>, crate::Error> {
    let mut len = [0u8; 4];
    match recv.read_exact(&mut len).await {
        Ok(()) => {}
        Err(quinn::ReadExactError::FinishedEarly(_)) => return Ok(None),
        Err(e) => return Err(crate::Error::Io(e.to_string())),
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_MESSAGE {
        return Err(crate::Error::Protocol(format!("a message of {len} bytes")));
    }
    let mut body = vec![0u8; len];
    recv.read_exact(&mut body).await.map_err(|e| crate::Error::Io(e.to_string()))?;
    Ok(Some(serde_json::from_slice(&body)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datagrams_round_trip() {
        let s = Datagram::State {
            from: 7,
            state: PlayerState {
                seq: 9,
                time: 123_456,
                pos: [1.0, -2.5, 3.25],
                heading: 90.0,
                speed: 1.5,
                velocity: [0.5, -1.0, 2.0],
                health: -3,
                flags: 5,
                weapon: 11,
                vehicle: 0x3d45_e1e6_9ec0_9232,
                model: u64::MAX,
                pitch: -4.5,
                roll: 12.0,
                seat: 2,
            },
        };
        assert_eq!(Datagram::decode(&s.encode()), Some(s));
        let e = Datagram::Echo { nonce: 42, sent_micros: 1234 };
        assert_eq!(Datagram::decode(&e.encode()), Some(e));
        assert_eq!(Datagram::decode(&[1, 2, 3]), None);
    }

    #[test]
    fn messages_are_tagged_json() {
        let m = ClientMsg::Ping { to: 3, nonce: 4 };
        let j = serde_json::to_string(&m).unwrap();
        assert_eq!(j, r#"{"t":"ping","to":3,"nonce":4}"#);
        assert_eq!(serde_json::from_str::<ClientMsg>(&j).unwrap(), m);
    }
}
