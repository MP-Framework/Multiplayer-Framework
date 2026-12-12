//! Asks the home router to let players in (UPnP, what game consoles use), so a
//! host needs neither its settings page nor a tunnel. The router forwards one
//! UDP port to this PC for an hour at a time, renewed while the server runs and
//! taken back when it stops.
//!
//! The router is whoever answers on the local network, so it is held to that:
//! only a private address is spoken to, only the one that answered, and only
//! short replies are read.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

const LEASE: u32 = 3600;
/// Ports tried on the router, ours first, when another PC has it.
const TRIES: u16 = 10;
const SERVICES: [&str; 3] = ["WANIPConnection:2", "WANIPConnection:1", "WANPPPConnection:1"];
/// What our entries are called in the router's list.
const NAME: &str = "sixm server";

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// No router answered: UPnP is off, or it has none.
    NoRouter,
    /// It answered, and would not.
    Refused(String),
}

/// A port open on the router.
#[derive(Clone, Debug)]
pub struct Mapping {
    /// The port players use from outside.
    pub port: u16,
    /// The router's own address outside, when it says.
    pub outside: Option<Ipv4Addr>,
    inside: (Ipv4Addr, u16),
    router: Router,
    /// It was there before us (forwarded by hand): not ours to take away.
    kept: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Router {
    control: String,
    service: String,
}

/// Opens UDP `port` of this PC to the outside. Blocks for some seconds.
pub fn open(port: u16) -> Result<Mapping, Problem> {
    // SIXM_ROUTER: a stand-in router's search address, to test with.
    let test = std::env::var("SIXM_ROUTER").ok().and_then(|a| a.parse().ok());
    let everyone = test.unwrap_or_else(|| SocketAddr::from((Ipv4Addr::new(239, 255, 255, 250), 1900)));
    let (router, me) = find(everyone, &crate::nearby::own_addresses()).ok_or(Problem::NoRouter)?;
    open_on(&router, (me, port))
}

fn open_on(router: &Router, inside: (Ipv4Addr, u16)) -> Result<Mapping, Problem> {
    let outside = router.ask("GetExternalIPAddress", &[]).ok().and_then(|t| tag(&t, "NewExternalIPAddress")?.parse().ok());
    let mut why = Problem::Refused("every port near it is taken".into());
    for port in (0..TRIES).filter_map(|i| inside.1.checked_add(i)) {
        let there = router.ask("GetSpecificPortMappingEntry", &[("NewRemoteHost", ""), ("NewExternalPort", &port.to_string()), ("NewProtocol", "UDP")]);
        let mut kept = false;
        if let Ok(t) = &there {
            let to = (tag(t, "NewInternalClient").and_then(|c| c.parse().ok()), tag(t, "NewInternalPort").and_then(|p| p.parse().ok()));
            if to != (Some(inside.0), Some(inside.1)) {
                // Another PC's, or another server's here.
                continue;
            }
            kept = tag(t, "NewPortMappingDescription").is_none_or(|d| d != NAME);
        }
        let m = Mapping { port, outside, inside, router: router.clone(), kept };
        if kept {
            return Ok(m);
        }
        match m.add() {
            Ok(()) => return Ok(m),
            Err(e) => why = Problem::Refused(e),
        }
    }
    Err(why)
}

impl Mapping {
    fn add(&self) -> Result<(), String> {
        let add = |lease: u32| {
            let fields = [
                ("NewRemoteHost", String::new()),
                ("NewExternalPort", self.port.to_string()),
                ("NewProtocol", "UDP".to_owned()),
                ("NewInternalPort", self.inside.1.to_string()),
                ("NewInternalClient", self.inside.0.to_string()),
                ("NewEnabled", "1".to_owned()),
                ("NewPortMappingDescription", NAME.to_owned()),
                ("NewLeaseDuration", lease.to_string()),
            ];
            let fields: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
            self.router.ask("AddPortMapping", &fields).map(drop)
        };
        match add(LEASE) {
            // Some routers only do it for good; it is taken back at the stop.
            Err(e) if e.starts_with("725") => add(0),
            r => r,
        }
    }

    /// Whether the router itself has a real internet address. One without is
    /// behind another (often the provider's), which lets no one in.
    pub fn is_outside(&self) -> Option<bool> {
        self.outside.map(|a| {
            let o = a.octets();
            let shared = o[0] == 100 && (64..128).contains(&o[1]);
            !(a.is_private() || a.is_loopback() || a.is_link_local() || a.is_unspecified() || shared)
        })
    }

    /// Takes it back (one made by hand stays).
    pub fn close(&self) {
        if !self.kept {
            let _ = self.router.ask("DeletePortMapping", &[("NewRemoteHost", ""), ("NewExternalPort", &self.port.to_string()), ("NewProtocol", "UDP")]);
        }
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(4))).http_status_as_error(false).max_redirects(0).proxy(None).build().into()
}

fn body(r: &mut ureq::http::Response<ureq::Body>) -> String {
    r.body_mut().with_config().limit(256 * 1024).read_to_string().unwrap_or_default()
}

impl Router {
    /// One request; an error is `<code> <words>`.
    fn ask(&self, action: &str, args: &[(&str, &str)]) -> Result<String, String> {
        let service = format!("urn:schemas-upnp-org:service:{}", self.service);
        let fields: String = args.iter().map(|(k, v)| format!("<{k}>{v}</{k}>")).collect();
        let text = format!(
            "<?xml version=\"1.0\"?>\r\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
             s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body>\
             <u:{action} xmlns:u=\"{service}\">{fields}</u:{action}></s:Body></s:Envelope>\r\n"
        );
        let mut r = agent()
            .post(&self.control)
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .header("SOAPAction", &format!("\"{service}#{action}\""))
            .send(text.as_bytes())
            .map_err(|e| format!("0 {e}"))?;
        let ok = r.status().is_success();
        let t = body(&mut r);
        if ok {
            return Ok(t);
        }
        Err(format!("{} {}", tag(&t, "errorCode").unwrap_or_else(|| r.status().as_str().to_owned()), tag(&t, "errorDescription").unwrap_or_default()))
    }
}

/// The text of the first `<name>` in `xml` (any namespace).
fn tag(xml: &str, name: &str) -> Option<String> {
    let mut rest = xml;
    loop {
        let (_, after) = rest.split_once('<')?;
        let (head, value) = after.split_once('>')?;
        let word = head.split_whitespace().next().unwrap_or("");
        if !word.starts_with('/') && word.rsplit(':').next() == Some(name) {
            let t = value.split('<').next()?.trim();
            return Some(t.chars().filter(|c| !c.is_control()).take(200).collect());
        }
        rest = value;
    }
}

/// The first router that can do it, and this PC's address on its network.
fn find(to: SocketAddr, mine: &[Ipv4Addr]) -> Option<(Router, Ipv4Addr)> {
    const TARGETS: [&str; 3] = ["device:InternetGatewayDevice:1", "device:InternetGatewayDevice:2", "service:WANIPConnection:1"];
    let sockets: Vec<(UdpSocket, Ipv4Addr)> = mine
        .iter()
        .filter_map(|a| {
            let s = UdpSocket::bind((*a, 0)).ok()?;
            s.set_nonblocking(true).ok()?;
            Some((s, *a))
        })
        .collect();
    let began = Instant::now();
    let mut asked = 0;
    let mut tried: Vec<String> = Vec::new();
    let mut buf = [0u8; 2048];
    while began.elapsed() < Duration::from_secs(3) {
        // Twice: either way a datagram may be lost.
        if asked < 2 && began.elapsed() >= Duration::from_millis(800 * asked) {
            asked += 1;
            for (s, _) in &sockets {
                for t in TARGETS {
                    let text = format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: urn:schemas-upnp-org:{t}\r\n\r\n");
                    let _ = s.send_to(text.as_bytes(), to);
                }
            }
        }
        for (s, me) in &sockets {
            let Ok((n, from)) = s.recv_from(&mut buf) else { continue };
            let text = String::from_utf8_lossy(&buf[..n]);
            let location = text.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("location")).map(|(_, v)| v.trim().to_owned()));
            let Some(at) = location else { continue };
            if crate::nearby::is_private(from.ip()) && host(&at) == Some(from.ip()) && !tried.contains(&at) {
                if let Some(r) = describe(&at) {
                    return Some((r, *me));
                }
                tried.push(at);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

/// The address in `http://1.2.3.4:5000/...`.
fn host(url: &str) -> Option<IpAddr> {
    let a = url.strip_prefix("http://")?.split('/').next()?;
    a.parse::<SocketAddr>().map(|s| s.ip()).or_else(|_| a.parse::<IpAddr>()).ok()
}

/// Reads a router's description for the service that opens ports.
fn describe(at: &str) -> Option<Router> {
    let mut r = agent().get(at).call().ok()?;
    let xml = body(&mut r);
    let root = &at[..at[7..].find('/').map_or(at.len(), |i| i + 7)];
    for service in SERVICES {
        let Some(i) = xml.find(&format!("service:{service}")) else { continue };
        let part = &xml[i..];
        let part = &part[..part.find("</service>").unwrap_or(part.len())];
        let path = tag(part, "controlURL")?;
        let control = if path.starts_with("http://") { path } else { format!("{root}/{}", path.trim_start_matches('/')) };
        // Only ever the router that answered.
        if host(&control) == host(at) {
            return Some(Router { control, service: service.to_owned() });
        }
    }
    None
}

#[cfg(test)]
#[path = "portmap_tests.rs"]
mod tests;
