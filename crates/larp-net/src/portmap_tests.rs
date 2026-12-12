use super::*;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

/// Outside port -> (PC, its port, description, lease).
type Ports = Arc<Mutex<HashMap<u16, (String, u16, String, u32)>>>;

/// One HTTP request, whole.
fn request(s: &mut std::net::TcpStream) -> String {
    let mut text = String::new();
    let mut b = [0u8; 4096];
    loop {
        let n = s.read(&mut b).unwrap_or(0);
        text.push_str(&String::from_utf8_lossy(&b[..n]));
        let whole = text.split_once("\r\n\r\n").is_some_and(|(h, body)| {
            let len = h.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()));
            body.len() >= len.unwrap_or(0)
        });
        if n == 0 || whole {
            return text;
        }
    }
}

/// What the router says to `text`.
fn reply(text: &str, p: &mut HashMap<u16, (String, u16, String, u32)>, only_for_good: bool, outside: &str) -> (u16, String) {
    let get = |k: &str| tag(text, k).unwrap_or_default();
    let port = get("NewExternalPort").parse::<u16>().unwrap_or(0);
    let fail = |c: u32| (500, format!("<s:Fault><errorCode>{c}</errorCode><errorDescription>no</errorDescription></s:Fault>"));
    let ok = |t: String| (200, t);
    if text.starts_with("GET /root.xml") {
        return ok("<root><service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType><controlURL>/no</controlURL></service>\
                   <service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType><controlURL>/ctl/IPConn</controlURL></service></root>".into());
    }
    if text.starts_with("GET") {
        return ok("<root><service><serviceType>urn:tv:1</serviceType></service></root>".into());
    }
    if !text.starts_with("POST /ctl/IPConn") {
        return fail(404);
    }
    if text.contains("#GetExternalIPAddress") {
        ok(format!("<u:R xmlns:u=\"x\"><NewExternalIPAddress>{outside}</NewExternalIPAddress></u:R>"))
    } else if text.contains("#GetSpecificPortMappingEntry") {
        match p.get(&port) {
            None => fail(714),
            Some((c, i, d, _)) => ok(format!("<NewInternalPort>{i}</NewInternalPort><NewInternalClient>{c}</NewInternalClient><NewPortMappingDescription>{d}</NewPortMappingDescription>")),
        }
    } else if text.contains("#AddPortMapping") {
        let lease = get("NewLeaseDuration").parse().unwrap();
        if only_for_good && lease != 0 {
            return fail(725);
        }
        p.insert(port, (get("NewInternalClient"), get("NewInternalPort").parse().unwrap(), get("NewPortMappingDescription"), lease));
        ok("<ok/>".into())
    } else if text.contains("#DeletePortMapping") {
        p.remove(&port);
        ok("<ok/>".into())
    } else {
        fail(401)
    }
}

/// A router on this PC: answers the search, describes itself and keeps ports.
fn router(only_for_good: bool, outside: &'static str) -> (SocketAddr, Ports) {
    let ports: Ports = Arc::default();
    let web = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = web.local_addr().unwrap();
    let ssdp = UdpSocket::bind("127.0.0.1:0").unwrap();
    let search = ssdp.local_addr().unwrap();
    std::thread::spawn(move || {
        let mut b = [0u8; 2048];
        while let Ok((_, from)) = ssdp.recv_from(&mut b) {
            // First one that points elsewhere, and one that is no router.
            for l in ["http://8.8.8.8/x.xml".to_owned(), format!("http://{at}/tv.xml"), format!("http://{at}/root.xml")] {
                let _ = ssdp.send_to(format!("HTTP/1.1 200 OK\r\nLocation: {l}\r\n\r\n").as_bytes(), from);
            }
        }
    });
    let kept = ports.clone();
    std::thread::spawn(move || {
        for s in web.incoming() {
            let mut s = s.unwrap();
            let text = request(&mut s);
            let (code, answer) = reply(&text, &mut kept.lock().unwrap(), only_for_good, outside);
            let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
        }
    });
    (search, ports)
}

fn open_at(search: SocketAddr, port: u16) -> Result<Mapping, Problem> {
    let (r, me) = find(search, &[Ipv4Addr::LOCALHOST]).ok_or(Problem::NoRouter)?;
    open_on(&r, (me, port))
}

#[test]
fn a_port_is_opened_renewed_and_taken_back() {
    let (search, ports) = router(false, "8.8.4.4");
    let m = open_at(search, 30120).unwrap();
    assert_eq!((m.port, m.is_outside()), (30120, Some(true)));
    assert_eq!(ports.lock().unwrap()[&30120], ("127.0.0.1".into(), 30120, NAME.into(), LEASE));
    // Again (the renewal, or a start after a crash): the same port, still ours.
    let again = open_at(search, 30120).unwrap();
    assert_eq!((again.port, ports.lock().unwrap().len()), (30120, 1));
    again.close();
    assert!(ports.lock().unwrap().is_empty());
}

#[test]
fn others_ports_are_left_alone() {
    let (search, ports) = router(true, "100.72.1.1");
    ports.lock().unwrap().insert(30120, ("192.168.1.9".into(), 30120, "console".into(), 0));
    ports.lock().unwrap().insert(30121, ("127.0.0.1".into(), 30120, "by hand".into(), 0));
    let m = open_at(search, 30120).unwrap();
    assert_eq!((m.port, m.is_outside()), (30121, Some(false)), "forwarded by hand; a shared address");
    m.close();
    assert_eq!(ports.lock().unwrap().len(), 2, "neither is ours to remove");
    ports.lock().unwrap().remove(&30121);
    assert_eq!(open_at(search, 30120).unwrap().port, 30121);
    assert_eq!(ports.lock().unwrap()[&30121].3, 0, "a router that only opens for good");
}

#[test]
fn no_router_is_said_as_such() {
    let quiet = UdpSocket::bind("127.0.0.1:0").unwrap();
    assert_eq!(open_at(quiet.local_addr().unwrap(), 30120).unwrap_err(), Problem::NoRouter);
    assert_eq!(host("http://192.168.1.1:5000/a"), Some("192.168.1.1".parse().unwrap()));
    assert_eq!(host("http://router.example/a"), None);
}

/// What the router in this home says, without opening anything: `cargo test
/// -p larp-net this_homes_router -- --ignored --nocapture`. Shows no address.
#[test]
#[ignore = "asks the real router"]
fn this_homes_router() {
    let everyone = SocketAddr::from((Ipv4Addr::new(239, 255, 255, 250), 1900));
    match find(everyone, &crate::nearby::own_addresses()) {
        None => println!("no router answered"),
        Some((r, me)) => {
            let outside = r.ask("GetExternalIPAddress", &[]).ok().and_then(|t| tag(&t, "NewExternalIPAddress")?.parse().ok());
            let m = Mapping { port: 0, outside, inside: (me, 0), router: r, kept: true };
            println!("a router answered as {}; a real internet address: {:?}", m.router.service, m.is_outside());
        }
    }
}
