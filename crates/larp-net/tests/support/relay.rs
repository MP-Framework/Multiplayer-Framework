//! Bidirectional per-peer impairment on real loopback QUIC. No configurable external target.
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub struct Profile {
    pub leg_ms: u64,
    pub jitter_ms: u64,
    pub loss_per_mille: u64,
    pub reorder_per_mille: u64,
    pub bytes_per_s: u64,
}
impl Profile {
    pub const WAN: Self = Self {
        leg_ms: 77,
        jitter_ms: 14,
        loss_per_mille: 12,
        reorder_per_mille: 30,
        bytes_per_s: 512_000,
    };
}
struct Link {
    profile: Profile,
    rng: u64,
    next_tx_us: u64,
}
impl Link {
    fn draw(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }
    fn arrive(&mut self, now: u64, n: usize, outage: bool) -> Option<u64> {
        let p = self.profile;
        // Even a subsequently lost packet uses wire time; bound the backlog.
        if self.next_tx_us.saturating_sub(now) > 500_000 {
            return None;
        }
        self.next_tx_us = now.max(self.next_tx_us) + (n as u64 * 1_000_000).div_ceil(p.bytes_per_s);
        if outage || self.draw() % 1000 < p.loss_per_mille {
            return None;
        }
        let jitter = self.draw() % (2 * p.jitter_ms + 1);
        let extra = if self.draw() % 1000 < p.reorder_per_mille {
            2 * p.jitter_ms + 20
        } else {
            0
        };
        Some(self.next_tx_us + 1000 * (p.leg_ms.saturating_sub(p.jitter_ms) + jitter + extra))
    }
}
pub struct Relay {
    pub addr: SocketAddr,
    bytes: Arc<[AtomicU64; 2]>,
    outage: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl Relay {
    pub fn new(server: SocketAddr, seed: u64, profile: Profile) -> Self {
        assert_eq!(server.ip(), Ipv4Addr::LOCALHOST);
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        let addr = socket.local_addr().unwrap();
        let bytes = Arc::new([AtomicU64::new(0), AtomicU64::new(0)]);
        let stop = Arc::new(AtomicBool::new(false));
        let outage = Arc::new(AtomicBool::new(false));
        let (end, count, out) = (stop.clone(), bytes.clone(), outage.clone());
        let worker = thread::spawn(move || {
            let mut links = [seed.max(1), (seed ^ 0x37214ab).max(1)].map(|rng| Link {
                profile,
                rng,
                next_tx_us: 0,
            });
            let start = Instant::now();
            let mut peer = None;
            let mut queue = BTreeMap::<(u64, u64), (SocketAddr, Vec<u8>)>::new();
            let mut serial = 0;
            let mut buf = [0; 65535];
            while !end.load(Relaxed) {
                let now = start.elapsed().as_micros() as u64;
                for _ in 0..128 {
                    let (n, src) = match socket.recv_from(&mut buf) {
                        Ok(v) => v,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(e) if e.raw_os_error() == Some(10054) => continue,
                        Err(e) => panic!("{e}"),
                    };
                    let (lane, dest) = if src == server {
                        let Some(p) = peer else { continue };
                        (1, p)
                    } else {
                        if !src.ip().is_loopback() || *peer.get_or_insert(src) != src {
                            continue;
                        }
                        (0, server)
                    };
                    count[lane].fetch_add(n as u64, Relaxed);
                    if let Some(at) = links[lane].arrive(now, n, out.load(Relaxed)) {
                        serial += 1;
                        queue.insert((at, serial), (dest, buf[..n].to_vec()));
                    }
                }
                while queue.first_key_value().is_some_and(|(k, _)| k.0 <= now) {
                    let (_, (to, data)) = queue.pop_first().unwrap();
                    if !out.load(Relaxed) {
                        match socket.send_to(&data, to) {
                            Ok(_) => (),
                            Err(e)
                                if e.kind() == std::io::ErrorKind::WouldBlock
                                    || e.raw_os_error() == Some(10054) =>
                            {
                                ()
                            }
                            Err(e) => panic!("{e}"),
                        }
                    }
                }
                thread::sleep(Duration::from_millis(2));
            }
        });
        Self {
            addr,
            bytes,
            stop,
            outage,
            worker: Some(worker),
        }
    }
    pub fn outage(&self, value: bool) {
        self.outage.store(value, Relaxed);
    }
    pub fn bytes(&self) -> (u64, u64) {
        (self.bytes[0].load(Relaxed), self.bytes[1].load(Relaxed))
    }
}
impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        self.worker.take().unwrap().join().unwrap();
    }
}

#[test]
fn seeded_link_replays_loss_reordering_outage_and_serialization() {
    let trace = |seed| {
        let mut link = Link {
            profile: Profile {
                loss_per_mille: 150,
                reorder_per_mille: 180,
                ..Profile::WAN
            },
            rng: seed,
            next_tx_us: 0,
        };
        (0..1000)
            .map(|i| link.arrive(i * 2000, 500, (300..310).contains(&i)))
            .collect::<Vec<_>>()
    };
    let a = trace(123);
    assert_eq!(a, trace(123));
    assert_ne!(a, trace(124));
    assert!(a[300..310].iter().all(Option::is_none));
    assert!(a[..300].iter().any(Option::is_none));
    let arrivals: Vec<_> = a.iter().flatten().collect();
    assert!(arrivals.windows(2).any(|p| p[1] < p[0]));
    let mut narrow = Link {
        profile: Profile {
            leg_ms: 0,
            jitter_ms: 0,
            loss_per_mille: 0,
            reorder_per_mille: 0,
            bytes_per_s: 1000,
        },
        rng: 1,
        next_tx_us: 0,
    };
    assert_eq!(narrow.arrive(0, 250, false), Some(250_000));
    assert_eq!(narrow.arrive(0, 250, false), Some(500_000));
}
