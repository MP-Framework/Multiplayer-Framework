use larp_net::update::{FROM, Manifest, fetch, sha256_hex};
mod portable_host;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env,
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{self, IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

const RELEASE_KEY: &str = "4ff860b1fac61cad8bddc5d74929ec740df2a81506e20d71ad8309efe26e0377";
const JSON_LIMIT: u64 = 1024 * 1024;
const DLL_LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Clone, Default, Deserialize, Serialize)]
struct Profile {
    larp: Option<PathBuf>,
    game: Option<PathBuf>,
    local_app_data: Option<PathBuf>,
    mods: Option<PathBuf>,
    data: Option<PathBuf>,
    cache: Option<PathBuf>,
    shader_replace: Option<PathBuf>,
    skip_pipeline_replay: Option<bool>,
}
fn path(p: Option<PathBuf>) -> Option<PathBuf> {
    p.filter(|p| p.is_absolute())
}
fn env_path(key: &str) -> Option<PathBuf> {
    path(env::var_os(key).map(PathBuf::from))
}

fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut bs = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bs)?;
    if bs.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file exceeds size limit",
        ));
    }
    Ok(bs)
}
fn json<T: serde::de::DeserializeOwned>(p: &Path) -> Result<T, String> {
    let text = read(p, JSON_LIMIT).map_err(|e| format!("{}: {e}", p.display()))?;
    serde_json::from_slice(text.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&text))
        .map_err(|e| format!("{}: {e}", p.display()))
}
fn atomic(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(
        dest.parent()
            .ok_or_else(|| io::Error::other("missing destination folder"))?,
    )?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(dest).map_err(|e| e.error)?;
    Ok(())
}
fn is_exe(p: &Path) -> bool {
    p.is_absolute() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) && p.is_file()
}
fn is_larp(p: &Path) -> bool {
    is_exe(p)
        && p.file_name()
            .is_some_and(|x| x.eq_ignore_ascii_case("larp.exe"))
}
fn safe_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn str_field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}
fn text_path(v: &Value, key: &str) -> Option<PathBuf> {
    path(str_field(v, key).map(PathBuf::from))
}
fn resolve_game(v: &Value) -> Option<PathBuf> {
    let folder = text_path(v, "GameFolder");
    let req = str_field(v, "GameExe").map(PathBuf::from);
    let absolute = match (req, &folder) {
        (Some(p), _) if p.is_absolute() => Some(p),
        (Some(p), Some(root)) if p.components().count() == 1 => Some(root.join(p)),
        _ => None,
    };
    absolute.filter(|p| is_exe(p)).or_else(|| {
        folder
            .map(|p| p.join("game_scarlett_master.exe"))
            .filter(|p| is_exe(p))
    })
}
struct Americas {
    dir: PathBuf,
    config: Value,
    options: Value,
}
impl Americas {
    fn load(dir: PathBuf) -> Self {
        let config = json(&dir.join("config.json")).unwrap_or_default();
        let options = json(&dir.join("launch-options.json")).unwrap_or_default();
        Self {
            dir,
            config,
            options,
        }
    }
    fn runner_in(&self, id: &str) -> Option<PathBuf> {
        let sources = text_path(&self.config, "CustomRunnersDir")
            .unwrap_or_else(|| self.dir.clone())
            .join("sources");
        let dir = sources.join(id);
        ["target/release/larp.exe", "larp.exe", "bin/larp.exe"]
            .iter()
            .map(|part| dir.join(part))
            .find(|p| is_larp(p))
    }
    fn installed_larp(&self) -> Result<Option<(PathBuf, String)>, String> {
        let ids = ["SelectedRunnerId", "OneClickRunnerId"];
        for key in ids {
            if let Some(id) = str_field(&self.config, key).filter(|s| safe_id(s))
                && let Some(exe) = self.runner_in(id)
            {
                return Ok(Some((exe, id.to_owned())));
            }
        }
        let mut known = vec!["larp", "larpcity", "custom", "custom2", "custom3"];
        if let Some(v) = self.config["InstalledVersions"].as_object() {
            known.extend(v.keys().map(String::as_str).filter(|s| safe_id(s)));
        }
        known.sort_unstable();
        known.dedup();
        let mut matches = known
            .into_iter()
            .filter_map(|id| self.runner_in(id).map(|p| (p, id.to_owned())));
        let found = matches.next();
        if matches.next().is_some() {
            return Err(
                "Several LARP runners found; run launcher.bat --setup to choose one.".into(),
            );
        }
        Ok(found)
    }
    fn env(&self, id: &str) -> BTreeMap<String, String> {
        const ALLOWED: &[&str] = &[
            "LARP_MODS",
            "LARP_MODS_DIR",
            "LARP_DATA_DIR",
            "LARP_CACHE_DIR",
            "LARP_SHADER_REPLACE",
            "LARP_FSR_PATH",
            "LARP_RESOLUTION",
            "LARP_FRAME_RATE",
            "LARP_UPSCALER",
            "LARP_UPSCALER_SCALE",
            "LARP_SHARPENING",
            "LARP_REFLEX",
            "LARP_FRAME_GENERATION",
            "LARP_FRAME_GENERATOR",
            "LARP_PIPELINES_LISTED",
        ];
        self.options["runners"]
            .as_object()
            .and_then(|v| v.iter().find(|(key, _)| key.eq_ignore_ascii_case(id)))
            .and_then(|(_, runner)| runner["env"].as_object())
            .map(|v| {
                v.iter()
                    .filter_map(|(k, v)| {
                        let key = k.to_ascii_uppercase();
                        if !ALLOWED.contains(&key.as_str()) {
                            return None;
                        }
                        let val = v.as_str()?.trim().to_owned();
                        if val.is_empty() || val.contains('\0') {
                            return None;
                        }
                        Some((key, val))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}
struct Plan {
    larp: PathBuf,
    game: PathBuf,
    local: PathBuf,
    mods: PathBuf,
    data: PathBuf,
    cache: PathBuf,
    options: BTreeMap<String, String>,
    runner: Option<(String, String)>,
}
fn neo_root(runner: &Path) -> Option<PathBuf> {
    let root = runner.parent()?.parent()?;
    root.join("README-NEO.txt")
        .is_file()
        .then(|| root.to_owned())
}

fn plan(p: Profile, a: &Americas, local: &Path, adjacent: &Path) -> Result<Plan, String> {
    let detected = a.installed_larp();
    let explicit = path(p.larp).or_else(|| env_path("LARP_EXE"));
    if let Some(p) = explicit.as_ref().filter(|p| !is_larp(p)) {
        return Err(format!("Not a compatible larp.exe path: {}", p.display()));
    }
    let runner = if explicit.is_some() {
        detected.ok().flatten()
    } else {
        detected?
    };
    let active_id = match (&explicit, &runner) {
        (Some(x), Some((found, id))) if x == found => Some(id.as_str()),
        (None, Some((_, id))) => Some(id.as_str()),
        _ => None,
    };
    let mut options = active_id.map(|id| a.env(id)).unwrap_or_default();
    if let Some(shaders) = path(p.shader_replace) {
        options.insert(
            "LARP_SHADER_REPLACE".into(),
            shaders.to_string_lossy().into_owned(),
        );
    }
    if p.skip_pipeline_replay == Some(true) {
        options.insert("LARP_PIPELINES_LISTED".into(), "0".into());
    }
    let opt_path = |k: &str| path(options.get(k).map(PathBuf::from));
    let larp = explicit
        .or_else(|| runner.as_ref().map(|(p, _)| p.clone()))
        .or_else(|| Some(adjacent.join("larp.exe")).filter(|p| is_larp(p)))
        .ok_or("No compatible LARP runner found. Select your larp.exe.")?;
    let game = path(p.game)
        .or_else(|| env_path("LARP_GAME_DIR").map(|p| p.join("game_scarlett_master.exe")))
        .or_else(|| resolve_game(&a.config))
        .or_else(|| {
            larp.parent()
                .map(|p| p.join("game_scarlett_master.exe"))
                .filter(|p| is_exe(p))
        })
        .ok_or("No game executable found. Select your existing game EXE.")?;
    if !is_exe(&game) || is_larp(&game) {
        return Err(format!("Invalid game executable: {}", game.display()));
    }
    let neo = neo_root(&larp);
    let local = path(p.local_app_data).unwrap_or_else(|| {
        neo.as_ref()
            .map_or_else(|| local.to_owned(), |root| root.join("Local"))
    });
    let d = local.join("larp");
    let mods = path(p.mods)
        .or_else(|| env_path("LARP_MODS"))
        .or_else(|| env_path("LARP_MODS_DIR"))
        .or_else(|| opt_path("LARP_MODS"))
        .or_else(|| opt_path("LARP_MODS_DIR"))
        .unwrap_or_else(|| d.join("mods"));
    let data = path(p.data)
        .or_else(|| env_path("LARP_DATA_DIR"))
        .or_else(|| opt_path("LARP_DATA_DIR"))
        .unwrap_or_else(|| {
            neo.as_ref()
                .map_or_else(|| d.join("data"), |root| root.join("data"))
        });
    let cache = path(p.cache)
        .or_else(|| env_path("LARP_CACHE_DIR"))
        .or_else(|| opt_path("LARP_CACHE_DIR"))
        .or_else(|| {
            neo.is_none()
                .then(|| text_path(&a.config, "CustomCacheDir"))
                .flatten()
                .filter(|dir| dir.join("pipelines/created-pipelines.bin").is_file())
        })
        .unwrap_or_else(|| {
            neo.as_ref()
                .map_or_else(|| d.join("cache"), |root| root.join("cache"))
        });
    let version = active_id.map(|id| {
        (
            id.to_owned(),
            str_field(&a.config["InstalledVersions"], id)
                .unwrap_or("not reported")
                .to_owned(),
        )
    });
    Ok(Plan {
        larp,
        game,
        local,
        mods,
        data,
        cache,
        options,
        runner: version,
    })
}

fn prepare_port_profile(selected: &Plan) -> Result<(), String> {
    if neo_root(&selected.larp).is_some() {
        let keys = selected.local.join("larp/mods-data/sixm/keys.txt");
        fs::create_dir_all(keys.parent().unwrap()).map_err(|e| e.to_string())?;
        match OpenOptions::new().write(true).create_new(true).open(&keys) {
            Ok(mut file) => file
                .write_all(b"menu=HOME\nconsole=F8\n")
                .map_err(|e| e.to_string())?,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("Cannot prepare the Neo menu binding: {e}")),
        }
        println!("Neo: Home opens SixM for new profiles; existing key bindings are preserved.");
    }
    Ok(())
}
fn parse_input(label: &str) -> Result<PathBuf, String> {
    print!("{label}: ");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let mut line = String::new();
    io::stdin()
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    let p = PathBuf::from(line.trim().trim_matches('"'));
    if !p.is_absolute() {
        return Err("An absolute file path is required.".into());
    }
    Ok(p)
}
fn save_profile(p: &Profile, file: &Path) -> Result<(), String> {
    fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
    atomic(
        file,
        &serde_json::to_vec_pretty(p).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}
fn update(mods: &Path, game_is_running: impl Fn() -> Result<bool, String>) -> Result<(), String> {
    #[cfg(windows)]
    use std::os::windows::fs::OpenOptionsExt;
    fs::create_dir_all(mods).map_err(|e| format!("{}: {e}", mods.display()))?;
    let mut open = OpenOptions::new();
    open.read(true).write(true).create(true).truncate(false);
    #[cfg(windows)]
    open.share_mode(0);
    let _lock = open
        .open(mods.join(".sixm-launcher.lock"))
        .map_err(|e| format!("Could not lock the mods folder: {e}"))?;
    let target = mods.join("sixm.dll");
    let state = mods.join(".sixm-launcher-state.json");
    let old = match read(&target, DLL_LIMIT) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("Cannot read existing SixM DLL: {e}")),
    };
    let old_hash = old.as_deref().map(sha256_hex);
    let known = json::<Manifest>(&state)
        .ok()
        .filter(|m| old_hash.as_ref() == Some(&m.sha256));
    let have = known.as_ref().map_or(0, |m| m.build);
    println!("Checking the signed SixM release...");
    let offer = match fetch(FROM, RELEASE_KEY, have) {
        Ok(r) => r,
        Err(e) if have > 0 => {
            println!("Update unavailable ({e}); keeping verified SixM build {have}.");
            return Ok(());
        }
        Err(e) => {
            return Err(format!(
                "Could not verify the SixM download: {e}. No DLL was changed."
            ));
        }
    };
    let Some((build, dll)) = offer else {
        if have == 0 {
            return Err("No verified installation found.".into());
        }
        println!("SixM build {have} is up to date.");
        return Ok(());
    };
    if !dll.starts_with(b"MZ") {
        return Err("The signed download is not a Windows DLL.".into());
    }
    let sha256 = sha256_hex(&dll);
    if old_hash.as_ref() != Some(&sha256) {
        if game_is_running()? {
            return Err("LARP started during the download. Close it and rerun the launcher; the DLL was not changed.".into());
        }
        if let Some(bytes) = old {
            atomic(&mods.join("sixm.dll.before-launcher.bak"), &bytes)
                .map_err(|e| format!("Could not back up SixM: {e}"))?;
        }
        atomic(&target, &dll)
            .map_err(|e| format!("Could not install SixM (is LARP closed?): {e}"))?;
    }
    let s = serde_json::to_vec(&Manifest { build, sha256 }).map_err(|e| e.to_string())?;
    atomic(&state, &s)
        .map_err(|e| format!("SixM installed, but version record could not be written: {e}"))?;
    println!("SixM build {build} verified and ready.");
    Ok(())
}
#[cfg(windows)]
fn game_running() -> Result<bool, String> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::*,
    };
    unsafe {
        let s = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if s == INVALID_HANDLE_VALUE {
            return Err("Could not check for a running LARP process.".into());
        }
        let mut p = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut okay = Process32FirstW(s, &mut p);
        if okay == 0 {
            CloseHandle(s);
            return Err("Could not read the Windows process list.".into());
        }
        let mut running = false;
        while okay != 0 {
            let n = p
                .szExeFile
                .iter()
                .position(|x| *x == 0)
                .unwrap_or(p.szExeFile.len());
            if String::from_utf16_lossy(&p.szExeFile[..n]).eq_ignore_ascii_case("larp.exe") {
                running = true;
                break;
            }
            okay = Process32NextW(s, &mut p);
        }
        CloseHandle(s);
        Ok(running)
    }
}
#[cfg(not(windows))]
fn game_running() -> Result<bool, String> {
    Err("This launcher requires Windows.".into())
}

#[cfg(windows)]
fn open_mods_folder(folder: &Path) -> Result<(), String> {
    fs::create_dir_all(folder)
        .map_err(|e| format!("Could not create mods folder {}: {e}", folder.display()))?;
    let windows = env_path("SystemRoot").ok_or("Windows SystemRoot is unavailable.")?;
    Command::new(windows.join("explorer.exe"))
        .arg(folder)
        .spawn()
        .map_err(|e| format!("Could not open mods folder {}: {e}", folder.display()))?;
    Ok(())
}

#[cfg(not(windows))]
fn open_mods_folder(_: &Path) -> Result<(), String> {
    Err("Opening the mods folder requires Windows.".into())
}

fn run() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let mut check = false;
    let mut install_only = false;
    let mut setup = false;
    let mut open_mods = false;
    let mut mods_arg = None;
    let mut profile_arg = None;
    let mut americas_arg = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--verify-host-package") => {
                portable_host::verify()?;
                println!("Bundled SixM host verified (API v4).");
                return Ok(());
            }
            Some("--help" | "-h" | "/?") => {
                println!(
                    "launcher.bat [--check | --install-only | --setup | --open-mods] [--profile FILE] [--mods-dir FOLDER]"
                );
                return Ok(());
            }
            Some("--check") => check = true,
            Some("--install-only") => install_only = true,
            Some("--setup") => setup = true,
            Some("--open-mods") => open_mods = true,
            Some("--mods-dir") => {
                let arg = args.next().ok_or("--mods-dir requires a folder")?;
                let mut folder = env::current_dir().map_err(|e| e.to_string())?;
                folder.push(arg);
                mods_arg = Some(folder);
            }
            Some("--profile") => {
                profile_arg = Some(PathBuf::from(
                    args.next().ok_or("--profile requires a file")?,
                ))
            }
            Some("--americas-dir") => {
                americas_arg = Some(PathBuf::from(
                    args.next().ok_or("--americas-dir requires a folder")?,
                ))
            }
            _ => return Err(format!("Unknown option: {}", arg.to_string_lossy())),
        }
    }
    if open_mods && (check || setup || install_only) {
        return Err(
            "--open-mods cannot be combined with --check, --setup or --install-only.".into(),
        );
    }
    if check && setup {
        return Err("--check and --setup cannot be combined.".into());
    }
    let local = env_path("LOCALAPPDATA").ok_or("Windows LOCALAPPDATA is unavailable.")?;
    let default_profile = local.join("SixMLauncher/settings.json");
    let mut p = match profile_arg.as_ref() {
        Some(f) => json(f)?,
        None if default_profile.exists() => json(&default_profile)?,
        None => Profile::default(),
    };
    let saved_mods = p.mods.clone();
    if let Some(folder) = mods_arg {
        p.mods = Some(folder);
    }
    let a = Americas::load(americas_arg.unwrap_or_else(|| local.join("AmericasLauncher")));
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let adjacent = exe.parent().ok_or("Missing launcher folder")?;
    let chosen = plan(p.clone(), &a, &local, adjacent);
    let selected = if setup
        || (chosen.is_err() && !check && profile_arg.is_none() && io::stdin().is_terminal())
    {
        if let Err(e) = chosen.as_ref() {
            println!("{e}");
        }
        println!("Paste the full paths. Only the SixM launcher preferences will be saved.");
        p.larp = Some(parse_input("LARP runner (larp.exe)")?);
        p.game = Some(parse_input("Game executable")?);
        let selected = plan(p.clone(), &a, &local, adjacent)?;
        // A per-launch override must not replace the saved mods preference.
        p.mods = saved_mods;
        save_profile(&p, &default_profile)?;
        selected
    } else {
        chosen?
    };
    if let Some((id, rev)) = &selected.runner {
        println!("Americas runner: {id} ({rev})");
    }
    println!(
        "Runner: {}\nGame: {}\nMods: {}\nSave data: {}\nShader cache: {}",
        selected.larp.display(),
        selected.game.display(),
        selected.mods.display(),
        selected.data.display(),
        selected.cache.display()
    );
    println!("Host: {}", portable_host::target(&selected.larp)?.display());
    if open_mods {
        return open_mods_folder(&selected.mods);
    }
    if check {
        return Ok(());
    }
    if game_running()? {
        return Err(
            "Close LARP before installing or launching SixM. No files were changed.".into(),
        );
    }
    portable_host::verify()?;
    update(&selected.mods, game_running)?;
    portable_host::install(&selected.larp, game_running)?;
    prepare_port_profile(&selected)?;
    if install_only {
        return Ok(());
    }
    let folder = selected.game.parent().ok_or("Missing game folder")?;
    let work = selected.larp.parent().ok_or("Missing runner folder")?;
    let opts = selected
        .options
        .iter()
        .filter(|(k, _)| {
            !matches!(
                k.as_str(),
                "LARP_CACHE_DIR" | "LARP_MODS" | "LARP_MODS_DIR" | "LARP_DATA_DIR"
            )
        })
        .filter(|(k, _)| env::var_os(k).is_none());
    let mut child = Command::new(&selected.larp);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let logs = selected.local.join("larp/logs");
        fs::create_dir_all(&logs).map_err(|e| format!("Could not prepare the game log: {e}"))?;
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(logs.join("sixm-launcher.log"))
            .map_err(|e| format!("Could not open the game log: {e}"))?;
        writeln!(
            log,
            "\n[SixM Launcher] Startup mod folder: {}",
            selected.mods.display()
        )
        .map_err(|e| format!("Could not write the game log: {e}"))?;
        child
            .creation_flags(0x08000000)
            .stdin(std::process::Stdio::null())
            .stdout(log.try_clone().map_err(|e| e.to_string())?)
            .stderr(log);
    }
    child
        .current_dir(work)
        .arg(OsStr::new("run"))
        .arg(&selected.game)
        .arg("--execute")
        .envs(opts)
        .env("LOCALAPPDATA", &selected.local)
        .env("LARP_GAME_DIR", folder)
        .env("LARP_GAME_EXE", &selected.game)
        .env("LARP_NO_MODS", "0")
        .env("SIXM_CLIENT_DLL", selected.mods.join("sixm.dll"))
        .env(
            "SIXM_HOST_LOG",
            selected.local.join("larp/logs/sixm-host.log"),
        )
        .env("LARP_MODS", &selected.mods)
        .env("LARP_MODS_DIR", &selected.mods)
        .env("LARP_DATA_DIR", &selected.data)
        .env("LARP_CACHE_DIR", &selected.cache)
        .spawn()
        .map_err(|e| format!("Could not launch LARP: {e}"))?;
    println!(
        "Runner started with the bundled SixM host. Startup errors: {}",
        selected.local.join("larp/logs/sixm-host.log").display()
    );
    Ok(())
}
fn main() -> ExitCode {
    if let Err(e) = run() {
        eprintln!("SixM Launcher: {e}");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picks_selected_larp_and_real_game_with_spaces() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path();
        let cache = root.join("Warm Cache");
        let source = root.join("runner root/sources/custom2/target/release");
        fs::create_dir_all(&source).unwrap();
        let larp = source.join("larp.exe");
        fs::write(&larp, []).unwrap();
        let folder = root.join("Game Content");
        fs::create_dir_all(&folder).unwrap();
        let game = folder.join("Game.exe");
        fs::write(&game, []).unwrap();
        let a = Americas {
            dir: root.into(),
            config: serde_json::json!({"SelectedRunnerId":"custom2","CustomRunnersDir":root.join("runner root"),
                "GameFolder":folder,"GameExe":"Game.exe","InstalledVersions":{"custom2":"r42"}}),
            options: serde_json::json!({"runners":{"custom2":{"env":{"LARP_CACHE_DIR":cache,"PATH":"denied"}}}}),
        };
        let got = plan(Profile::default(), &a, root, root).unwrap();
        assert_eq!(got.larp, larp);
        assert_eq!(got.game, game);
        assert_eq!(got.cache, cache);
        assert_eq!(got.runner.unwrap(), ("custom2".into(), "r42".into()));
        assert!(!got.options.contains_key("PATH"));
        assert!(!got.mods.exists());
        assert!(!got.data.exists());
    }
    #[test]
    fn does_not_use_another_americas_runner_or_traverse_id() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path();
        let other = root.join("sources/custom/target/release");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("victory.exe"), []).unwrap();
        let a = Americas {
            dir: root.into(),
            config: serde_json::json!({"SelectedRunnerId":"../custom","InstalledVersions":{"../custom":"x"}}),
            options: Value::Null,
        };
        assert!(a.installed_larp().unwrap().is_none());
    }
    #[test]
    fn neo_defaults_keep_cache_separate_and_preserve_existing_bindings() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path();
        let neo = root.join("LarpNeo");
        fs::create_dir_all(neo.join("bin")).unwrap();
        let larp = neo.join("bin/larp.exe");
        let game = root.join("game.exe");
        fs::write(&larp, []).unwrap();
        fs::write(&game, []).unwrap();
        fs::write(neo.join("README-NEO.txt"), "Neo").unwrap();
        let regular_cache = root.join("regular-cache");
        fs::create_dir_all(regular_cache.join("pipelines")).unwrap();
        fs::write(
            regular_cache.join("pipelines/created-pipelines.bin"),
            "keep",
        )
        .unwrap();
        let a = Americas {
            dir: root.into(),
            config: serde_json::json!({"CustomCacheDir":regular_cache}),
            options: Value::Null,
        };
        let selected = plan(
            Profile {
                larp: Some(larp),
                game: Some(game),
                ..Default::default()
            },
            &a,
            root,
            root,
        )
        .unwrap();
        assert_eq!(selected.cache, neo.join("cache"));
        assert_eq!(selected.data, neo.join("data"));
        assert_eq!(selected.local, neo.join("Local"));
        prepare_port_profile(&selected).unwrap();
        let keys = selected.local.join("larp/mods-data/sixm/keys.txt");
        assert!(fs::read_to_string(&keys).unwrap().contains("menu=HOME"));
        fs::write(&keys, "menu=F9\n").unwrap();
        prepare_port_profile(&selected).unwrap();
        assert_eq!(fs::read_to_string(keys).unwrap(), "menu=F9\n");
        assert_eq!(
            fs::read(regular_cache.join("pipelines/created-pipelines.bin")).unwrap(),
            b"keep"
        );
    }
    #[test]
    #[ignore = "downloads the current signed SixM release, without changing the real game"]
    fn signed_install_second_launch_is_noop_and_preserves_files() {
        let root = tempfile::tempdir().unwrap();
        let mods = root.path().join("mods");
        let data = root.path().join("data");
        let cache = root.path().join("cache");
        for dir in [&mods, &data, &cache] {
            fs::create_dir(dir).unwrap();
        }
        let save = data.join("save.bin");
        fs::write(&save, b"Existing save").unwrap();
        let shader = cache.join("pipelines.bin");
        fs::write(&shader, b"Existing shader cache").unwrap();
        let dll = mods.join("sixm.dll");
        fs::write(&dll, b"Old local copy").unwrap();
        let other = mods.join("another.dll");
        fs::write(&other, b"Separate mod").unwrap();
        update(&mods, || Ok(false)).unwrap();
        let bytes = fs::read(&dll).unwrap();
        assert!(bytes.starts_with(b"MZ"));
        let stamp = fs::metadata(&dll).unwrap().modified().unwrap();
        let marker = json::<Manifest>(&mods.join(".sixm-launcher-state.json")).unwrap();
        assert!(marker.build >= 56);
        assert_eq!(marker.sha256, sha256_hex(&bytes));
        assert_eq!(
            fs::read(mods.join("sixm.dll.before-launcher.bak")).unwrap(),
            b"Old local copy"
        );
        update(&mods, || {
            panic!("Already current: no install should be attempted")
        })
        .unwrap();
        assert_eq!(fs::metadata(&dll).unwrap().modified().unwrap(), stamp);
        assert_eq!(fs::read(save).unwrap(), b"Existing save");
        assert_eq!(fs::read(shader).unwrap(), b"Existing shader cache");
        assert_eq!(fs::read(other).unwrap(), b"Separate mod");
    }
}
