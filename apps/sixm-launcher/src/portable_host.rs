use larp_net::update::sha256_hex;
use std::{
    fs,
    path::{Path, PathBuf},
};

const DLL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sixm_host.dll"));
const EXPECTED: &str = include_str!("../host.sha256");

pub fn target(runner: &Path) -> Result<PathBuf, String> {
    let bin = runner.parent().ok_or("Missing runner folder")?;
    // Test 5 and regular Larp both deduplicate before loading: repair the
    // earlier root copy when it exists, instead of installing a hidden copy.
    if let Some(root) = bin.parent() {
        let first = root.join("mods/sixm_host.dll");
        if first.is_file() {
            return Ok(first);
        }
    }
    Ok(bin.join("mods/sixm_host.dll"))
}

pub fn verify() -> Result<(), String> {
    verify_bytes(DLL, EXPECTED.trim())
}

fn verify_bytes(bytes: &[u8], expected: &str) -> Result<(), String> {
    if !bytes.starts_with(b"MZ") || sha256_hex(bytes) != expected {
        return Err("The launcher has no valid bundled SixM host. Extract the complete current SixM-Windows-Launcher.zip, or rebuild with tools/build_launcher.ps1.".into());
    }
    Ok(())
}

pub fn install(
    runner: &Path,
    game_is_running: impl Fn() -> Result<bool, String>,
) -> Result<PathBuf, String> {
    verify()?;
    let dest = target(runner)?;
    install_bytes(&dest, DLL, EXPECTED.trim(), game_is_running)?;
    println!("SixM host verified: {}", dest.display());
    Ok(dest)
}

fn install_bytes(
    dest: &Path,
    bytes: &[u8],
    expected: &str,
    game_is_running: impl Fn() -> Result<bool, String>,
) -> Result<(), String> {
    verify_bytes(bytes, expected)?;
    let old = match super::read(dest, super::DLL_LIMIT) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("Cannot read the installed SixM host: {e}")),
    };
    if old.as_deref() == Some(bytes) {
        return Ok(());
    }
    if game_is_running()? {
        return Err("LARP started during installation; the SixM host was not changed. Close the game and rerun the launcher.".into());
    }
    fs::create_dir_all(dest.parent().ok_or("Missing host folder")?)
        .map_err(|e| format!("Cannot create the runner's mods folder: {e}"))?;
    if let Some(old) = old {
        super::atomic(&dest.with_extension("dll.before-launcher.bak"), &old)
            .map_err(|e| format!("Cannot back up the SixM host: {e}"))?;
    }
    super::atomic(dest, bytes).map_err(|e| {
        format!("Cannot install the SixM host beside this runner (is the folder writable?): {e}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_the_first_scanned_copy_and_preserves_other_mods() {
        let root = tempfile::tempdir().unwrap();
        let runner = root.path().join("bin/larp.exe");
        let first = root.path().join("mods/sixm_host.dll");
        assert_eq!(
            target(&runner).unwrap(),
            root.path().join("bin/mods/sixm_host.dll")
        );
        fs::create_dir_all(first.parent().unwrap()).unwrap();
        fs::write(&first, b"old").unwrap();
        fs::write(first.parent().unwrap().join("another-mod.dll"), b"keep").unwrap();
        assert_eq!(target(&runner).unwrap(), first);
        let bytes = b"MZ test host";
        install_bytes(&first, bytes, &sha256_hex(bytes), || Ok(false)).unwrap();
        assert_eq!(fs::read(&first).unwrap(), bytes);
        assert_eq!(
            fs::read(first.with_extension("dll.before-launcher.bak")).unwrap(),
            b"old"
        );
        assert_eq!(
            fs::read(first.parent().unwrap().join("another-mod.dll")).unwrap(),
            b"keep"
        );
        install_bytes(&first, bytes, &sha256_hex(bytes), || {
            panic!("unchanged host must not be rewritten")
        })
        .unwrap();
    }

    #[test]
    fn rejects_corrupt_host_and_game_started_during_installation() {
        let root = tempfile::tempdir().unwrap();
        let dest = root.path().join("sixm_host.dll");
        let bytes = b"MZ test host";
        assert!(install_bytes(&dest, bytes, "wrong hash", || Ok(false)).is_err());
        assert!(!dest.exists());
        fs::write(&dest, b"existing").unwrap();
        assert!(install_bytes(&dest, bytes, &sha256_hex(bytes), || Ok(true)).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"existing");
    }

    #[test]
    #[ignore = "requires SIXM_TEST_RUNNER and SIXM_TEST_CLIENT_DLL; stops before gameplay"]
    fn installed_host_is_loaded_with_a_client_in_a_separate_profile_folder() {
        let root = tempfile::tempdir().unwrap();
        let runner = root.path().join("bin/larp.exe");
        fs::create_dir_all(runner.parent().unwrap()).unwrap();
        fs::copy(
            std::env::var_os("SIXM_TEST_RUNNER").expect("SIXM_TEST_RUNNER"),
            &runner,
        )
        .unwrap();
        let mods = root.path().join("custom selected mods");
        fs::create_dir_all(&mods).unwrap();
        let client = mods.join("sixm.dll");
        fs::copy(
            std::env::var_os("SIXM_TEST_CLIENT_DLL").expect("SIXM_TEST_CLIENT_DLL"),
            &client,
        )
        .unwrap();
        install(&runner, || Ok(false)).unwrap();
        let log = root.path().join("logs/host.log");
        let game = root.path().join("game_scarlett_master.exe");
        // A missing file lets a fast runner exit before the DLL's worker is
        // scheduled. Reading an inert file gives it time without executing
        // any title or creating a GPU device. This is not a game executable.
        std::fs::File::create(&game)
            .unwrap()
            .set_len(64 * 1024 * 1024)
            .unwrap();
        let output = std::process::Command::new(&runner)
            .current_dir(root.path())
            .args([
                std::ffi::OsStr::new("run"),
                game.as_os_str(),
                std::ffi::OsStr::new("--execute"),
            ])
            .env("LARP_NO_MODS", "0")
            .env("LARP_NO_ADVISOR", "1")
            .env("LARP_GAME_EXE", &game)
            .env("SIXM_CLIENT_DLL", &client)
            .env("SIXM_HOST_LOG", &log)
            .env("LARP_CACHE_DIR", root.path().join("cache"))
            .env("LARP_DATA_DIR", root.path().join("data"))
            .env("LOCALAPPDATA", root.path().join("local"))
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(errors.contains("Mod sixm_host loaded"), "{errors}");
        let log = fs::read_to_string(log).unwrap();
        assert!(log.contains("client found"), "{log}");
        assert!(log.contains("custom selected mods"), "{log}");
        assert!(!log.contains("host: installed"), "{log}");
    }
}
