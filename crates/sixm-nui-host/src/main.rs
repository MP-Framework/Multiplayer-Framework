//! Browser helper isolated from the hot-reloadable SixM DLL.
#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
mod host;
mod wire;
#[cfg(windows)]
fn main() {
    if let Err(e) = host::run() {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
#[cfg(not(windows))]
fn main() {
    eprintln!("The SixM NUI browser host requires Windows.");
}
