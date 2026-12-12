//! TLS for QUIC with no certificate authority: a server makes itself a
//! certificate each start, and clients take any (sixm has no accounts and
//! no central service; who a *player* is rests on their signed key, not on
//! TLS). The server's certificate fingerprint is logged for those who want
//! to compare.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};

use crate::Error;
use crate::proto::{ALPN, VERSION};

#[allow(deprecated)] // ring has no post-quantum key exchange; fine for this.
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn transport() -> quinn::TransportConfig {
    let mut t = quinn::TransportConfig::default();
    t.keep_alive_interval(Some(std::time::Duration::from_secs(2)));
    t.max_idle_timeout(Some(std::time::Duration::from_secs(15).try_into().expect("15 s is a valid idle time")));
    t.datagram_receive_buffer_size(Some(1 << 20));
    t.datagram_send_buffer_size(crate::outbox::QUIC_HOLDS);
    t.congestion_controller_factory(Arc::new(crate::line::Lines::default()));
    t
}

/// A server's QUIC configuration with a self-signed certificate, and that
/// certificate's SHA-256 (hex). With `keep`, the certificate is kept there
/// (DER, and its key at `<keep>.key`) and used again next time, so the
/// fingerprint a server list shows (and games joining from it check) stays
/// the same across restarts; without, a new one each time.
/// With `introduce`, it also speaks to hosts and games to be introduced
/// ([`crate::meet`]). Gives the certificate and its key too.
pub(crate) fn server_config(keep: Option<&std::path::Path>, introduce: bool) -> Result<(quinn::ServerConfig, Vec<u8>, Vec<u8>), Error> {
    let (cert_der, key_der) = certificate(keep)?;
    let (cert, key) = (CertificateDer::from(cert_der.clone()), key_der.clone());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key));
    let mut tls = rustls::ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| Error::Tls(e.to_string()))?
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .map_err(|e| Error::Tls(e.to_string()))?;
    tls.alpn_protocols = alpns();
    if introduce {
        tls.alpn_protocols.push(crate::meet::ALPN.to_vec());
    }
    let crypto = quinn::crypto::rustls::QuicServerConfig::try_from(tls).map_err(|e| Error::Tls(e.to_string()))?;
    let mut config = quinn::ServerConfig::with_crypto(Arc::new(crypto));
    config.transport_config(Arc::new(transport()));
    Ok((config, cert_der, key_der))
}

/// The certificate and its key (DER), read from `keep` or made (and written
/// there).
fn certificate(keep: Option<&std::path::Path>) -> Result<(Vec<u8>, Vec<u8>), Error> {
    let key_path = keep.map(|p| {
        let mut k = p.as_os_str().to_owned();
        k.push(".key");
        std::path::PathBuf::from(k)
    });
    if let (Some(c), Some(k)) = (keep, &key_path)
        && let (Ok(cert), Ok(key)) = (std::fs::read(c), std::fs::read(k))
    {
        return Ok((cert, key));
    }
    let made = rcgen::generate_simple_self_signed(vec!["sixm".to_owned()]).map_err(|e| Error::Tls(e.to_string()))?;
    let (cert, key) = (made.cert.der().to_vec(), made.signing_key.serialize_der());
    if let (Some(c), Some(k)) = (keep, &key_path) {
        std::fs::write(c, &cert).map_err(|e| Error::Io(format!("{}: {e}", c.display())))?;
        std::fs::write(k, &key).map_err(|e| Error::Io(format!("{}: {e}", k.display())))?;
    }
    Ok((cert, key))
}

/// A client's QUIC configuration that takes any server certificate (checking
/// only that the handshake is signed by it).
pub fn client_config() -> Result<quinn::ClientConfig, Error> {
    client_config_pinned(None)
}

/// As [`client_config`], and with `pin` (hex SHA-256 of the certificate)
/// only a server with that certificate.
pub fn client_config_pinned(pin: Option<String>) -> Result<quinn::ClientConfig, Error> {
    client_config_for(pin, alpns())
}

/// To the introducer with this certificate ([`crate::meet`]).
pub(crate) fn meet_config(pin: String) -> Result<quinn::ClientConfig, Error> {
    client_config_for(Some(pin), vec![crate::meet::ALPN.to_vec()])
}

fn client_config_for(pin: Option<String>, alpns: Vec<Vec<u8>>) -> Result<quinn::ClientConfig, Error> {
    let p = provider();
    let mut tls = rustls::ClientConfig::builder_with_provider(p.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| Error::Tls(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyCert(p, pin)))
        .with_no_client_auth();
    tls.alpn_protocols = alpns;
    let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(tls).map_err(|e| Error::Tls(e.to_string()))?;
    let mut config = quinn::ClientConfig::new(Arc::new(crypto));
    config.transport_config(Arc::new(transport()));
    Ok(config)
}

#[derive(Debug)]
struct AnyCert(Arc<CryptoProvider>, Option<String>);

impl ServerCertVerifier for AnyCert {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if let Some(pin) = &self.1 {
            let got = fingerprint(end_entity.as_ref());
            if &got != pin {
                return Err(rustls::Error::General(format!("the server's certificate is {got}, not the listed {pin}")));
            }
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// A certificate's SHA-256, hex.
pub(crate) fn fingerprint(cert: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, cert).as_ref())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// The protocols offered in the handshake: this one and every older one,
/// newest first. A game and a server of different versions still connect,
/// so the server can say which is behind (in its refusal) instead of the
/// handshake failing with nothing to show.
fn alpns() -> Vec<Vec<u8>> {
    let mut out = vec![ALPN.to_vec()];
    out.extend((1..VERSION).rev().map(|v| format!("sixm/{v}").into_bytes()));
    out
}
