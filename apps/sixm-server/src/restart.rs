//! `restart` in the console: the server says it is going, leaves the list,
//! stops cleanly, takes the latest release of itself if that is a newer
//! build, and starts again with the same arguments, on the old build when
//! there is nothing newer or anything goes wrong.
//!
//! Where the new program goes, and who starts it again:
//!
//! - **As a plain process** (the default): beside the running program. The
//!   new one is downloaded as `sixm-server.new[.exe]` and must run
//!   (`--help`) before anything changes. After the clean stop the running
//!   program is renamed `sixm-server.previous[.exe]` (Windows lets a running
//!   program be renamed, not replaced) and the new one takes its name. The
//!   server then starts itself again: on Linux in place (`exec`: the same
//!   process, terminal and service), on Windows as a new process in the same
//!   window. A new build that then fails to start puts the previous program
//!   back and starts that ([`failed_start`]).
//!   With `SIXM_RESTART=exit` (the release zip's `start.bat`, a service
//!   manager) it exits with [`EXIT_CODE`] instead, for that to start it
//!   again; a note beside the program then names the previous one.
//! - **In Docker** (`SIXM_UPDATE_DIR` and `SIXM_RESTART=exit`, set by the
//!   image): the image's own program can't be replaced, so the new one goes
//!   into the data volume, `SIXM_UPDATE_DIR/sixm-server`, with its build in
//!   `build` beside it. The server exits with [`EXIT_CODE`]; the restart
//!   policy starts the container again, and the entrypoint asks the image's
//!   program which to run (`sixm-server pick-binary`, [`pick`]): the
//!   downloaded one only when it is newer than the image's, runs, and has
//!   not failed to start before.
//!
//! `SIXM_SERVER_UPDATE=off` restarts without looking for an update; a URL
//! there is another release folder to look in (for tests).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// The exit code that asks whoever started the server (Docker's restart
/// policy, a service manager) to start it again.
pub const EXIT_CODE: i32 = 75;
/// `exit`: leave restarting to whoever started the server.
const MODE_VAR: &str = "SIXM_RESTART";
/// A folder the server can write to, for a downloaded program (Docker).
const DIR_VAR: &str = "SIXM_UPDATE_DIR";
/// Set on a program that has just replaced another: where that one is.
const PREVIOUS_VAR: &str = "SIXM_PREVIOUS";
/// `off`, or another release folder.
const SOURCE_VAR: &str = "SIXM_SERVER_UPDATE";
/// The countdown when none is given.
pub const DEFAULT_WAIT: Duration = Duration::from_secs(30);
/// Seconds before the restart at which everyone is told again.
const TELL_AT: [u64; 9] = [600, 300, 120, 60, 30, 10, 5, 3, 1];

/// The program and the arguments it was started with, kept before anything
/// is renamed (Linux names a replaced program `... (deleted)`).
static STARTED_AS: LazyLock<(Option<PathBuf>, Vec<OsString>)> = LazyLock::new(|| {
    (
        std::env::current_exe().ok(),
        std::env::args_os().skip(1).collect(),
    )
});

/// Notes how the server was started; call first thing.
pub fn remember() {
    LazyLock::force(&STARTED_AS);
}

/// What the release calls this system's server program.
pub fn asset_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("sixm-server.exe"),
        ("linux", "x86_64") => Some("sixm-server-linux-x86_64"),
        ("linux", "aarch64") => Some("sixm-server-linux-aarch64"),
        _ => None,
    }
}

/// What `restart ...` asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    /// Restart after this long.
    In(Duration),
    Cancel,
}

/// `restart`'s words: none (the usual wait), `now`, `cancel`, or a wait in
/// seconds (`90`) or minutes (`5m`), at most an hour. Anything else is a
/// resource's name.
pub fn parse(rest: &str) -> Option<Asked> {
    let rest = rest.trim();
    let secs = |n: &str, unit: u64| {
        n.parse::<u64>()
            .ok()
            .map(|n| Asked::In(Duration::from_secs((n * unit).min(3600))))
    };
    match rest {
        "" => Some(Asked::In(DEFAULT_WAIT)),
        "now" => Some(Asked::In(Duration::ZERO)),
        "cancel" => Some(Asked::Cancel),
        _ if rest.bytes().all(|b| b.is_ascii_digit()) => secs(rest, 1),
        _ => rest
            .strip_suffix('m')
            .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|n| secs(n, 60)),
    }
}

/// Whether to tell everyone again with `left` seconds to go, having last
/// told them at `told` seconds.
pub fn tell_now(left: u64, told: Option<u64>) -> bool {
    match told {
        None => true,
        Some(t) => left < t && TELL_AT.contains(&left),
    }
}

/// "30 seconds", "2 minutes".
pub fn wait_words(secs: u64) -> String {
    match secs {
        0 => "now".into(),
        1 => "in 1 second".into(),
        s if s < 120 => format!("in {s} seconds"),
        s if s % 60 == 0 => format!("in {} minutes", s / 60),
        s => format!("in {} minutes {} seconds", s / 60, s % 60),
    }
}

/// A countdown under way.
pub struct Pending {
    pub at: Instant,
    pub told: Option<u64>,
    /// The update being fetched and checked.
    pub update: Option<tokio::task::JoinHandle<Prepared>>,
    pub waiting_said: bool,
}

impl Pending {
    pub fn left(&self, now: Instant) -> u64 {
        let d = self.at.saturating_duration_since(now);
        d.as_secs() + u64::from(d.subsec_nanos() > 0)
    }
}

/// Where a downloaded program goes, and what is kept beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// What the server runs as, once installed.
    pub current: PathBuf,
    /// The checked download, waiting for the clean stop.
    pub staged: PathBuf,
    /// The program it replaced, to go back to.
    pub previous: PathBuf,
    /// A build that failed to start (in place), or the mark that it did (a folder).
    pub failed: PathBuf,
    /// In a folder, the build of `current` is written here.
    pub build_file: Option<PathBuf>,
}

/// `dir/sixm-server.exe` → `dir/sixm-server.<tag>.exe`; no extension: `dir/sixm-server.<tag>`.
fn sibling(exe: &Path, tag: &str) -> PathBuf {
    let stem = exe
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "sixm-server".into());
    let name = match exe.extension() {
        Some(ext) => format!("{stem}.{tag}.{}", ext.to_string_lossy()),
        None => format!("{stem}.{tag}"),
    };
    exe.with_file_name(name)
}

impl Place {
    /// Beside the running program.
    pub fn beside(exe: &Path) -> Place {
        Place {
            current: exe.to_owned(),
            staged: sibling(exe, "new"),
            previous: sibling(exe, "previous"),
            failed: sibling(exe, "failed"),
            build_file: None,
        }
    }

    /// In a folder of its own (`SIXM_UPDATE_DIR`).
    pub fn folder(dir: &Path) -> Place {
        let program = dir.join(if cfg!(windows) {
            "sixm-server.exe"
        } else {
            "sixm-server"
        });
        Place {
            staged: sibling(&program, "new"),
            previous: sibling(&program, "previous"),
            current: program,
            failed: dir.join("failed"),
            build_file: Some(dir.join("build")),
        }
    }

    /// Where this server's updates go.
    pub fn here() -> Result<Place, String> {
        if let Some(dir) = std::env::var_os(DIR_VAR).filter(|d| !d.is_empty()) {
            return Ok(Place::folder(Path::new(&dir)));
        }
        STARTED_AS
            .0
            .as_deref()
            .map(Place::beside)
            .ok_or_else(|| "where this program is isn't known".into())
    }
}

/// A checked new build, staged.
#[derive(Debug)]
pub struct Staged {
    pub build: u32,
    pub place: Place,
    pub checked_by: &'static str,
}

impl Staged {
    /// A restart that was called off: the download goes.
    pub fn discard(self) {
        let _ = std::fs::remove_file(&self.place.staged);
    }
}

/// What the restart starts on.
#[derive(Debug)]
pub enum Prepared {
    Update(Staged),
    /// The same build, and why.
    Same(String),
}

/// Runs `program --help`: a download that can't do that (another system's,
/// cut short, a folder that may not run programs) is not installed.
pub fn runs(program: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    let mut child = std::process::Command::new(program)
        .arg("--help")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .env_remove(PREVIOUS_VAR)
        .spawn()
        .map_err(|e| format!("it doesn't start: {e}"))?;
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(()),
            Ok(Some(s)) => return Err(format!("it ended with {s}")),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                let _ = child.kill();
                return Err("it didn't answer in 15 seconds".into());
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Looks for a newer release, downloads it beside where it goes and checks
/// it, without touching what runs. Blocking: the countdown runs meanwhile.
pub fn prepare(have: u32) -> Prepared {
    let from = std::env::var(SOURCE_VAR).unwrap_or_else(|_| larp_net::update::FROM.to_owned());
    if from.trim().eq_ignore_ascii_case("off") {
        return Prepared::Same(format!("updates are off ({SOURCE_VAR}=off)"));
    }
    let Some(asset) = asset_name() else {
        return Prepared::Same(format!(
            "releases have no server for {} {}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
    };
    let place = match Place::here() {
        Ok(p) => p,
        Err(e) => return Prepared::Same(e),
    };
    let found = match larp_net::update::server_binary(
        from.trim_end_matches('/'),
        larp_net::update::RELEASE_KEY,
        have,
        asset,
    ) {
        Ok(Some(f)) => f,
        Ok(None) => return Prepared::Same(format!("build {have} is the latest")),
        Err(e) => return Prepared::Same(format!("no update: {e}")),
    };
    if let Some(dir) = place.staged.parent()
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        return Prepared::Same(format!("no update: {}: {e}", dir.display()));
    }
    if let Err(e) = std::fs::write(&place.staged, &found.bytes) {
        return Prepared::Same(format!(
            "no update: couldn't write {}: {e}",
            place.staged.display()
        ));
    }
    if let Err(e) = runs(&place.staged) {
        let _ = std::fs::remove_file(&place.staged);
        return Prepared::Same(format!(
            "no update: build {} won't run here: {e}",
            found.build
        ));
    }
    Prepared::Update(Staged {
        build: found.build,
        place,
        checked_by: found.checked_by,
    })
}

/// Puts `new` where `current` is, keeping `current` as `previous` (in place
/// of an earlier one). Gives whether there was a `current` to keep. If `new`
/// can't take its place, `current` stays or is put back.
pub fn swap(current: &Path, new: &Path, previous: &Path) -> std::io::Result<bool> {
    if !new.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{} is gone", new.display()),
        ));
    }
    let had = current.exists();
    if had {
        // Replaces an earlier `previous` (Windows, too, unless that one runs).
        std::fs::rename(current, previous)?;
    }
    if let Err(e) = std::fs::rename(new, current) {
        if had {
            let _ = std::fs::rename(previous, current);
        }
        return Err(e);
    }
    Ok(had)
}

/// Installs a staged build, after the clean stop. `Err`: the old one stays.
pub fn install(staged: &Staged) -> Result<bool, String> {
    let p = &staged.place;
    let had = swap(&p.current, &p.staged, &p.previous)
        .map_err(|e| format!("couldn't put build {} in place: {e}", staged.build))?;
    if let Some(file) = &p.build_file {
        if let Err(e) = std::fs::write(file, format!("{}\n", staged.build)) {
            // Without its build the folder's program is never picked: as if not installed.
            let _ = swap(&p.current, &p.staged, &p.previous);
            let _ = std::fs::remove_file(&p.staged);
            return Err(format!("couldn't write {}: {e}", file.display()));
        }
        let _ = std::fs::remove_file(&p.failed);
    }
    Ok(had)
}

/// Says why, and ends this process: what starts the server again.
fn starts_again(program: &Path, previous: Option<&Path>) -> ! {
    let args = &STARTED_AS.1;
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    match previous {
        Some(p) => cmd.env(PREVIOUS_VAR, p),
        None => cmd.env_remove(PREVIOUS_VAR),
    };
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let e = cmd.exec();
        eprintln!("couldn't start {} again: {e}", program.display());
        std::process::exit(1);
    }
    #[cfg(not(unix))]
    match cmd.spawn() {
        Ok(_) => std::process::exit(0),
        Err(e) => {
            eprintln!("couldn't start {} again: {e}", program.display());
            std::process::exit(1);
        }
    }
}

fn leave_to_supervisor() -> bool {
    std::env::var(MODE_VAR).is_ok_and(|m| m.trim().eq_ignore_ascii_case("exit"))
}

/// After the clean stop: installs the update, if any, and starts again.
pub fn relaunch(prepared: Prepared, log: impl Fn(String)) -> ! {
    let mut previous = None;
    let mut program = STARTED_AS.0.clone();
    match prepared {
        Prepared::Same(why) => log(format!("restarting on build {} ({why})", larp_net::BUILD)),
        Prepared::Update(staged) => match install(&staged) {
            Ok(had) => {
                log(format!(
                    "restarting on build {} (checked by {}; the previous program is kept as {})",
                    staged.build,
                    staged.checked_by,
                    staged.place.previous.display()
                ));
                previous = had.then(|| staged.place.previous.clone());
                program = Some(staged.place.current.clone());
            }
            Err(e) => {
                let _ = std::fs::remove_file(&staged.place.staged);
                log(format!("restarting on build {}: {e}", larp_net::BUILD));
            }
        },
    }
    if leave_to_supervisor() {
        // Started again by someone else, without `SIXM_PREVIOUS`: a note
        // beside the program says what to go back to until it has started.
        if let (Some(p), Some(exe)) = (&previous, &program)
            && let Err(e) = std::fs::write(unproven(exe), p.as_os_str().as_encoded_bytes())
        {
            log(format!("couldn't note the previous program: {e}"));
        }
        log(format!(
            "exiting with code {EXIT_CODE} for start.bat or the restart policy to start it again"
        ));
        std::process::exit(EXIT_CODE);
    }
    match program {
        Some(p) => starts_again(&p, previous.as_deref()),
        None => {
            log("where this program is isn't known: start it again by hand".into());
            std::process::exit(EXIT_CODE);
        }
    }
}

/// A server that could not start. If it is a build `restart` has just put
/// in, the previous one goes back and starts (in place), or the download is
/// marked so the entrypoint goes back to the image's (Docker). Returns only
/// when there is nothing to go back to.
pub fn failed_start() {
    let Some(exe) = STARTED_AS.0.clone() else {
        return;
    };
    let noted = std::fs::read(unproven(&exe))
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .map(PathBuf::from);
    if let Some(previous) = std::env::var_os(PREVIOUS_VAR).map(PathBuf::from).or(noted) {
        let place = Place::beside(&exe);
        if !previous.is_file() {
            return;
        }
        eprintln!(
            "build {} didn't start: going back to {}",
            larp_net::BUILD,
            previous.display()
        );
        // Keep the failed one aside (a running program can be renamed, not deleted, on Windows).
        let _ = std::fs::remove_file(&place.failed);
        if std::fs::rename(&exe, &place.failed).is_err()
            || std::fs::rename(&previous, &exe).is_err()
        {
            eprintln!("couldn't put {} back: start it by hand", previous.display());
            return;
        }
        let _ = std::fs::remove_file(unproven(&exe));
        if leave_to_supervisor() {
            std::process::exit(EXIT_CODE);
        }
        starts_again(&exe, None);
    }
    if let Some(dir) = std::env::var_os(DIR_VAR).filter(|d| !d.is_empty()) {
        let place = Place::folder(Path::new(&dir));
        if same_file(&exe, &place.current) {
            let _ = std::fs::write(&place.failed, format!("{}\n", larp_net::BUILD));
            eprintln!(
                "build {} didn't start: the next start uses the image's own program",
                larp_net::BUILD
            );
        }
    }
}

/// `sixm-server.exe` → `sixm-server.unproven`: names the previous program
/// while a new build hasn't started yet, when no `SIXM_PREVIOUS` is passed.
fn unproven(exe: &Path) -> PathBuf {
    let stem = exe
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "sixm-server".into());
    exe.with_file_name(format!("{stem}.unproven"))
}

/// The server is up: a new build has proven itself.
pub fn started() {
    if let Some(exe) = &STARTED_AS.0 {
        let _ = std::fs::remove_file(unproven(exe));
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Which program the entrypoint should run: the downloaded one in `place`
/// when it is newer than `own` (this program's build), hasn't failed to
/// start, and `check` finds it runs; else `this`. Gives the program and
/// what to say about the choice ("" for nothing to say).
pub fn pick(
    this: &Path,
    own: u32,
    place: &Place,
    check: impl Fn(&Path) -> Result<(), String>,
) -> (PathBuf, String) {
    let keep = |why: String| (this.to_owned(), why);
    if !place.current.is_file() {
        return keep(String::new());
    }
    let Some(build) = place
        .build_file
        .as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|b| b.trim().parse::<u32>().ok())
    else {
        return keep(format!(
            "{} has no build number: running the image's build {own}",
            place.current.display()
        ));
    };
    if build <= own {
        return keep(format!(
            "the image's build {own} is as new as the downloaded build {build}"
        ));
    }
    if place.failed.exists() {
        return keep(format!(
            "the downloaded build {build} failed to start: running the image's build {own}"
        ));
    }
    match check(&place.current) {
        Ok(()) => (
            place.current.clone(),
            format!("running the downloaded build {build}"),
        ),
        Err(e) => keep(format!(
            "the downloaded build {build} doesn't run ({e}): running the image's build {own}"
        )),
    }
}

/// `sixm-server pick-binary [folder]`: prints the program to run.
pub fn pick_command(dir: Option<String>) {
    let this = STARTED_AS
        .0
        .clone()
        .unwrap_or_else(|| PathBuf::from("sixm-server"));
    let dir = dir.map(PathBuf::from).or_else(|| {
        std::env::var_os(DIR_VAR)
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
    });
    let (program, why) = match dir {
        Some(d) => pick(&this, larp_net::BUILD, &Place::folder(&d), runs),
        None => (this, String::new()),
    };
    if !why.is_empty() {
        eprintln!("{why}");
    }
    println!("{}", program.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sixm-restart-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn words() {
        assert_eq!(parse(""), Some(Asked::In(DEFAULT_WAIT)));
        assert_eq!(parse("now"), Some(Asked::In(Duration::ZERO)));
        assert_eq!(parse(" cancel "), Some(Asked::Cancel));
        assert_eq!(parse("90"), Some(Asked::In(Duration::from_secs(90))));
        assert_eq!(parse("5m"), Some(Asked::In(Duration::from_secs(300))));
        assert_eq!(
            parse("999m"),
            Some(Asked::In(Duration::from_secs(3600))),
            "an hour at most"
        );
        for resource in ["chat", "m", "car-tools", "5x", "-1"] {
            assert_eq!(parse(resource), None, "{resource} is a resource");
        }
    }

    #[test]
    fn countdown_tells_at_the_start_then_at_round_numbers() {
        assert!(tell_now(42, None));
        assert!(!tell_now(41, Some(42)));
        assert!(tell_now(30, Some(42)));
        assert!(!tell_now(30, Some(30)), "once each");
        assert!(tell_now(1, Some(3)));
        assert_eq!(wait_words(0), "now");
        assert_eq!(wait_words(30), "in 30 seconds");
        assert_eq!(wait_words(300), "in 5 minutes");
        assert_eq!(wait_words(150), "in 2 minutes 30 seconds");
    }

    #[test]
    fn places_keep_the_extension_runnable() {
        let p = Place::beside(Path::new("srv/sixm-server.exe"));
        assert_eq!(p.staged, Path::new("srv/sixm-server.new.exe"));
        assert_eq!(p.previous, Path::new("srv/sixm-server.previous.exe"));
        assert_eq!(p.failed, Path::new("srv/sixm-server.failed.exe"));
        let p = Place::beside(Path::new("/opt/sixm/sixm-server"));
        assert_eq!(p.previous, Path::new("/opt/sixm/sixm-server.previous"));
        let f = Place::folder(Path::new("/data/server-update"));
        assert_eq!(
            f.build_file.as_deref(),
            Some(Path::new("/data/server-update/build"))
        );
        assert!(f.current.starts_with("/data/server-update"));
    }

    #[test]
    fn a_swap_keeps_the_previous_program_and_undoes_itself() {
        let d = temp("swap");
        let place = Place::beside(&d.join("sixm-server.exe"));
        std::fs::write(&place.current, "old").unwrap();
        std::fs::write(&place.previous, "older").unwrap();
        std::fs::write(&place.staged, "new").unwrap();
        let staged = Staged {
            build: 9,
            place: place.clone(),
            checked_by: "signed",
        };
        assert!(install(&staged).unwrap());
        assert_eq!(std::fs::read_to_string(&place.current).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(&place.previous).unwrap(), "old");
        assert!(!place.staged.exists());
        // Nothing staged: the swap fails and the program stays as it was.
        assert!(install(&staged).is_err());
        assert_eq!(std::fs::read_to_string(&place.current).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(&place.previous).unwrap(), "old");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_folder_gets_its_first_program_and_a_build() {
        let d = temp("folder");
        let place = Place::folder(&d);
        std::fs::write(&place.staged, "new").unwrap();
        std::fs::write(&place.failed, "8").unwrap();
        assert!(
            !install(&Staged {
                build: 9,
                place: place.clone(),
                checked_by: "signed"
            })
            .unwrap(),
            "nothing before it"
        );
        assert_eq!(
            std::fs::read_to_string(place.build_file.as_ref().unwrap())
                .unwrap()
                .trim(),
            "9"
        );
        assert!(!place.failed.exists(), "a new download gets a new chance");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_entrypoint_runs_a_download_only_when_newer_working_and_not_failed() {
        let d = temp("pick");
        let image = Path::new("/usr/local/bin/sixm-server");
        let place = Place::folder(&d);
        let fine = |_: &Path| Ok(());
        // Nothing downloaded.
        assert_eq!(
            pick(image, 188, &place, fine),
            (image.to_owned(), String::new())
        );
        std::fs::write(&place.current, "program").unwrap();
        let (p, why) = pick(image, 188, &place, fine);
        assert_eq!(p, image, "no build number: not trusted");
        assert!(why.contains("no build number"));
        std::fs::write(place.build_file.as_ref().unwrap(), "188\n").unwrap();
        assert_eq!(
            pick(image, 188, &place, fine).0,
            image,
            "not newer than the image"
        );
        std::fs::write(place.build_file.as_ref().unwrap(), "190\n").unwrap();
        assert_eq!(
            pick(image, 188, &place, fine).0,
            place.current,
            "newer and runs"
        );
        assert_eq!(
            pick(image, 191, &place, fine).0,
            image,
            "a newer image wins"
        );
        let (p, why) = pick(image, 188, &place, |_: &Path| {
            Err("exec format error".into())
        });
        assert_eq!(p, image);
        assert!(why.contains("exec format error"));
        std::fs::write(&place.failed, "190\n").unwrap();
        assert_eq!(
            pick(image, 188, &place, fine).0,
            image,
            "failed to start before"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_program_that_runs_passes_and_one_that_does_not_fails() {
        let d = temp("runs");
        let junk = d.join(if cfg!(windows) { "junk.exe" } else { "junk" });
        std::fs::write(&junk, b"not a program").unwrap();
        assert!(runs(&junk).is_err());
        // This test program answers --help and exits 0.
        let me = std::env::current_exe().unwrap();
        assert!(runs(&me).is_ok(), "{:?}", runs(&me));
        let _ = std::fs::remove_dir_all(&d);
    }
}
