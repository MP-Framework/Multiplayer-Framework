//! How far a listed server is, for the F8 browser: the round trip a QUIC
//! handshake with it measures. The connection is closed with [`CLOSE`] at once,
//! before any hello, so nothing joins. A server that knows the code doesn't log
//! it ([`was_ping`]); an older one logs it as a connection that left.

use std::net::SocketAddr;
use std::time::Duration;

/// The application close code of a ping.
pub const CLOSE: u32 = 0x7069;

/// Whether `conn` was closed by the other side as a ping.
pub fn was_ping(conn: &quinn::Connection) -> bool {
    matches!(conn.close_reason(), Some(quinn::ConnectionError::ApplicationClosed(c)) if c.error_code == quinn::VarInt::from_u32(CLOSE))
}

/// The round trip to each `(host:port, fingerprint)`, in order; None for one
/// that didn't answer within `wait`, or answered with another certificate.
/// All are asked at once, each from a socket of its own.
pub fn round_trips(targets: &[(String, String)], wait: Duration) -> Vec<Option<Duration>> {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return vec![None; targets.len()];
    };
    rt.block_on(async {
        let mut set = tokio::task::JoinSet::new();
        for (i, (address, fingerprint)) in targets.iter().cloned().enumerate() {
            set.spawn(async move {
                (
                    i,
                    tokio::time::timeout(wait, one(&address, fingerprint))
                        .await
                        .ok()
                        .flatten(),
                )
            });
        }
        let mut out = vec![None; targets.len()];
        while let Some(Ok((i, rtt))) = set.join_next().await {
            out[i] = rtt;
        }
        out
    })
}

async fn one(address: &str, fingerprint: String) -> Option<Duration> {
    let to: SocketAddr = tokio::net::lookup_host(address).await.ok()?.next()?;
    let bind: SocketAddr = if to.is_ipv6() {
        "[::]:0".parse().ok()?
    } else {
        "0.0.0.0:0".parse().ok()?
    };
    let socket = crate::socket::Shared::new(std::net::UdpSocket::bind(bind).ok()?, false).ok()?;
    let endpoint = socket.endpoint(None).ok()?;
    let config = crate::tls::client_config_pinned(Some(fingerprint)).ok()?;
    let conn = endpoint.connect_with(config, to, "sixm").ok()?.await.ok()?;
    let rtt = conn.rtt();
    conn.close(quinn::VarInt::from_u32(CLOSE), b"ping");
    // Long enough for the close to leave, not for the drain.
    let _ = tokio::time::timeout(Duration::from_millis(250), endpoint.wait_idle()).await;
    Some(rtt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ping_measures_the_server_and_leaves_no_trace_in_its_log() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (logs, lines) = std::sync::mpsc::channel();
        let opts = crate::server::ServerOptions {
            bind: (std::net::Ipv4Addr::LOCALHOST, 0).into(),
            ..Default::default()
        };
        let server = rt
            .block_on(crate::server::start(opts, move |line| {
                let _ = logs.send(line);
            }))
            .unwrap();
        let here = server.addr.to_string();
        let found = round_trips(
            &[
                (here.clone(), server.fingerprint.clone()),
                (here, "ab".repeat(32)),
            ],
            Duration::from_secs(5),
        );
        assert!(
            found[0].is_some_and(|rtt| rtt < Duration::from_secs(1)),
            "{found:?}"
        );
        // Another certificate: not the server listed, so no answer.
        assert_eq!(found[1], None);
        std::thread::sleep(Duration::from_millis(300));
        let said: Vec<String> = lines.try_iter().collect();
        assert!(
            !said
                .iter()
                .any(|l| l.contains("127.0.0.1") && !l.contains("handshake failed")),
            "{said:?}"
        );
    }

    #[test]
    fn nothing_there_is_no_round_trip() {
        let found = round_trips(
            &[
                ("127.0.0.1:1".into(), "ab".repeat(32)),
                ("no-such-host.invalid:7777".into(), "ab".repeat(32)),
            ],
            Duration::from_millis(600),
        );
        assert_eq!(found, [None, None]);
    }
}
