//! Pulls one shader out of larp's list of the title's shaders and translates it.
//!
//!     cargo run -p larp-shader --example shader_dump -- <created-shaders.bin> <16-digit hash> <out dir>
//!
//! Writes `<hash>.cdxil` (the container as the title gave it) and `<hash>.dxil` (the translation,
//! with this process's host defaults: wave size and view heap limits as the translator starts),
//! and prints what the translation binds. The file is larp-gpu's `pipeline/created.rs`
//! `SHADERS_FILE`: an 8-byte tag, then each container behind its little-endian u32 length; a
//! shader's hash is the first 16 hex digits of its container's BLAKE3.

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, wanted, out] = args.as_slice() else {
        eprintln!("usage: shader_dump <created-shaders.bin> <hash> <out dir>");
        std::process::exit(2);
    };
    let bytes = std::fs::read(file).expect("read the shaders file");
    let mut at = 8usize;
    let mut found = None;
    while at + 4 <= bytes.len() {
        let len = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        at += 4;
        let Some(container) = bytes.get(at..at + len) else { break };
        at += len;
        if blake3::hash(container).to_hex()[..16] == *wanted {
            found = Some(container.to_vec());
            break;
        }
    }
    let Some(container) = found else {
        eprintln!("{wanted}: not in {file}");
        std::process::exit(1);
    };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("make the out dir");
    std::fs::write(out.join(format!("{wanted}.cdxil")), &container).expect("write the container");
    println!("{wanted}: container {} bytes", container.len());
    match larp_shader::emit::translate(&container) {
        Ok(t) => {
            std::fs::write(out.join(format!("{wanted}.dxil")), &t.dxil).expect("write the translation");
            println!(
                "translated: stage {:?}, dxil {} bytes, user data {}, samplers {}, static samplers {}, root cbvs {:?}, root srvs {:?}, root uavs {:?}, half views {:?}",
                t.stage,
                t.dxil.len(),
                t.user_data.len(),
                t.samplers.len(),
                t.static_samplers.len(),
                t.root_cbvs,
                t.root_srvs,
                t.root_uavs,
                t.half_views
            );
        }
        Err(e) => println!("does not translate: {e}"),
    }
}
