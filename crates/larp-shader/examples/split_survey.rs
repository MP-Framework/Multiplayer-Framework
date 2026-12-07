//! Which compute programs of larp's list of the title's shaders run each console wave of 64 as
//! two host waves of 32 that meet at a group barrier around their LDS accesses
//! (`HostShader::lds_meetings`), translated as for a host of 32-lane waves (NVIDIA).
//!
//!     cargo run --release -p larp-shader --example split_survey -- <created-shaders.bin> > survey.tsv
//!
//! Prints one line per compute program that translates: its hash (the first 16 hex digits of
//! its container's BLAKE3, as larp names its GPU zones "compute <hash>"), the meetings made and
//! those left out, tab-separated. Translations run on every core.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file] = args.as_slice() else {
        eprintln!("usage: split_survey <created-shaders.bin>");
        std::process::exit(2);
    };
    larp_shader::emit::set_host_max_wave(32);
    let bytes = std::fs::read(file).expect("read the shaders file");
    let mut containers = Vec::new();
    let mut at = 8usize;
    while at + 4 <= bytes.len() {
        let len = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        at += 4;
        let Some(container) = bytes.get(at..at + len) else { break };
        at += len;
        containers.push(container);
    }
    eprintln!("{} containers", containers.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let lines = std::sync::Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(8, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                larp_shader::emit::set_host_max_wave(32);
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(container) = containers.get(i) else { break };
                    let Ok(t) = std::panic::catch_unwind(|| larp_shader::emit::translate(container)) else { continue };
                    let Ok(t) = t else { continue };
                    if t.stage != larp_shader::HwStage::Cs {
                        continue;
                    }
                    let hash = blake3::hash(container).to_hex()[..16].to_owned();
                    lines.lock().unwrap().push(format!("{hash}\t{}\t{}", t.lds_meetings[0], t.lds_meetings[1]));
                }
            });
        }
    });
    for line in lines.into_inner().unwrap() {
        println!("{line}");
    }
}
