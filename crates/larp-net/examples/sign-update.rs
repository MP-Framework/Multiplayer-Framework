//! Signs a release's `sixm.dll` for the mod's self-update:
//! `sign-update <release.key> [<build> <sixm.dll> <out folder>]`.
//! The key is made if missing; its public half is printed, and goes in the
//! mod. Keep the key file private and backed up.

use std::path::Path;

use larp_net::update::{Manifest, sha256_hex};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let key = larp_net::Identity::load_or_create(Path::new(args.first().ok_or("give the key file")?))?;
    println!("public key {}", key.public_hex());
    if let [_, build, dll, out] = args.as_slice() {
        let manifest = serde_json::to_vec(&Manifest { build: build.parse()?, sha256: sha256_hex(&std::fs::read(dll)?) })?;
        std::fs::write(Path::new(out).join("update.sig"), key.sign_hex(&manifest))?;
        std::fs::write(Path::new(out).join("update.json"), manifest)?;
        println!("signed build {build}");
    }
    Ok(())
}
