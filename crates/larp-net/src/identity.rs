//! Who a player is: an Ed25519 key made on their machine and kept in a
//! file, and the name they chose. No accounts anywhere: the public key is
//! the identity, and a server checks it by having the client sign a fresh
//! challenge.

use std::path::Path;

use ring::rand::SystemRandom;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};

use crate::Error;
use crate::tls::{hex, unhex};

pub struct Identity {
    key: Ed25519KeyPair,
    pkcs8: Vec<u8>,
}

impl Identity {
    /// A new key.
    pub fn generate() -> Result<Identity, Error> {
        let doc = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_| Error::Key("could not make a key".into()))?;
        Identity::from_pkcs8(doc.as_ref())
    }

    pub fn from_pkcs8(pkcs8: &[u8]) -> Result<Identity, Error> {
        let key = Ed25519KeyPair::from_pkcs8(pkcs8).map_err(|e| Error::Key(e.to_string()))?;
        Ok(Identity { key, pkcs8: pkcs8.to_vec() })
    }

    /// The key in `path`, or a new one written there.
    pub fn load_or_create(path: &Path) -> Result<Identity, Error> {
        match std::fs::read(path) {
            Ok(bytes) => Identity::from_pkcs8(&bytes),
            Err(_) => {
                let id = Identity::generate()?;
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| Error::Io(e.to_string()))?;
                }
                std::fs::write(path, &id.pkcs8).map_err(|e| Error::Io(e.to_string()))?;
                Ok(id)
            }
        }
    }

    /// The key's PKCS#8 bytes (what [`Identity::load_or_create`] keeps).
    pub fn pkcs8(&self) -> &[u8] {
        &self.pkcs8
    }

    /// The public key, hex.
    pub fn public_hex(&self) -> String {
        hex(self.key.public_key().as_ref())
    }

    /// `message` signed, hex.
    pub fn sign_hex(&self, message: &[u8]) -> String {
        hex(self.key.sign(message).as_ref())
    }
}

/// Whether `signature_hex` is `key_hex`'s signature of `message`.
pub fn verify(key_hex: &str, message: &[u8], signature_hex: &str) -> bool {
    let (Some(key), Some(sig)) = (unhex(key_hex), unhex(signature_hex)) else { return false };
    key.len() == 32 && UnparsedPublicKey::new(&ED25519, key).verify(message, &sig).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_and_checks() {
        let id = Identity::generate().unwrap();
        let sig = id.sign_hex(b"nonce");
        assert!(verify(&id.public_hex(), b"nonce", &sig));
        assert!(!verify(&id.public_hex(), b"other", &sig));
        let again = Identity::from_pkcs8(&id.pkcs8).unwrap();
        assert_eq!(again.public_hex(), id.public_hex());
    }
}
