//! A launcher's explicit choice for this start. Never run a console command.
use std::path::Path;
use std::time::Duration;

#[derive(Debug, PartialEq)]
pub(crate) struct Choice {
    pub address: String,
    pub fingerprint: String,
    pub story: Option<bool>,
}

fn parse(line: &str) -> Option<Choice> {
    let mut fields = line.split_ascii_whitespace();
    let address = fields.next()?;
    let pin = fields.next()?;
    let story = match fields.next()? {
        "free" => Some(false),
        "story" => Some(true),
        "any" => None,
        _ => return None,
    };
    if fields.next().is_some() || pin.len() != 64 || !pin.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(Choice {
        address: address.to_owned(),
        fingerprint: pin.to_ascii_lowercase(),
        story,
    })
}

// An invalid choice must not put the player on a different remembered server.
pub(crate) fn take(dir: &Path) -> Result<Option<Choice>, ()> {
    use std::io::Read;
    let path = dir.join("launch-join.txt");
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(m) if m.is_file() => m,
        _ => return Err(()),
    };
    let mut text = String::new();
    let age = meta.modified().ok().and_then(|t| t.elapsed().ok());
    let read = std::fs::File::open(&path).and_then(|f| f.take(513).read_to_string(&mut text));
    std::fs::remove_file(path).map_err(|_| ())?;
    if read.is_err() || text.len() > 512 || !age.is_some_and(|a| a <= Duration::from_secs(900)) {
        return Err(());
    }
    parse(&text).map(Some).ok_or(())
}

// A DLL reload loses Rust statics. Wine can reuse the same PID on the next launch.
#[cfg(windows)]
fn process_stamp() -> Option<String> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut created = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: the current process handle is valid and all outputs are distinct.
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    (ok != 0 && (created.dwHighDateTime != 0 || created.dwLowDateTime != 0)).then(|| {
        format!(
            "{}:{}:{}",
            std::process::id(),
            created.dwHighDateTime,
            created.dwLowDateTime
        )
    })
}

pub(crate) fn at_start(dir: &Path) -> Result<Option<Choice>, ()> {
    #[cfg(windows)]
    let stamp = process_stamp();
    #[cfg(not(windows))]
    let stamp: Option<String> = None;
    for_process(dir, stamp.as_deref())
}

fn line(c: &Choice) -> String {
    let mode = match c.story {
        Some(true) => "story",
        Some(false) => "free",
        None => "any",
    };
    format!("{} {} {mode}", c.address, c.fingerprint)
}

const PENDING: &str = "launch-join.pending";

/// The choice was joined, refused or given up on: a later reload of this
/// process takes the normal path.
pub(crate) fn handled(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(PENDING));
}

// Only a successfully consumed request lets an absent file mean normal reload.
// Until the menu has handled it, the choice is kept for this process: a
// reload (a startup update) before then gets it back instead of autojoin.
fn for_process(dir: &Path, stamp: Option<&str>) -> Result<Option<Choice>, ()> {
    use std::fs;
    use std::io::Write;
    let marker = dir.join("launch-join.used");
    let pending = dir.join(PENDING);
    let choice = take(dir);
    if let Ok(None) = choice {
        let stamp = stamp.ok_or(())?;
        let meta = marker.symlink_metadata().map_err(|_| ())?;
        if !(meta.is_file()
            && meta.len() == stamp.len() as u64
            && fs::read_to_string(marker).as_deref().ok() == Some(stamp))
        {
            return Err(());
        }
        return match fs::read_to_string(&pending) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Ok(text) => match text.split_once('\n') {
                Some((owner, row)) if owner == stamp => parse(row).map(Some).ok_or(()),
                _ => Err(()),
            },
            Err(_) => Err(()),
        };
    }
    let _ = fs::remove_file(&marker);
    let _ = fs::remove_file(&pending);
    let choice = choice?;
    if let Some(stamp) = stamp {
        let mut file = fs::File::create_new(marker).map_err(|_| ())?;
        file.write_all(stamp.as_bytes()).map_err(|_| ())?;
        if let Some(c) = &choice {
            fs::write(&pending, format!("{stamp}\n{}", line(c))).map_err(|_| ())?;
        }
    }
    Ok(choice)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_valid_take_allows_normal_reload_in_the_same_process() {
        let dir = std::env::temp_dir().join(format!("sixm-reload-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("launch-join.txt");
        let text = format!("target {} free", "ab".repeat(32));
        let stamp = Some("32:1:2");
        assert_eq!(for_process(&dir, stamp), Err(()));
        std::fs::write(&file, &text).unwrap();
        assert_eq!(for_process(&dir, stamp), Ok(parse(&text)));
        assert!(!file.exists());
        // A reload before the menu handled it gets the same choice back.
        assert_eq!(for_process(&dir, stamp), Ok(parse(&text)));
        assert_eq!(for_process(&dir, Some("32:1:3")), Err(()));
        handled(&dir);
        assert_eq!(for_process(&dir, stamp), Ok(None));
        assert_eq!(for_process(&dir, Some("32:1:3")), Err(()));
        assert_eq!(for_process(&dir, None), Err(()));
        std::fs::write(&file, "bad").unwrap();
        assert_eq!(for_process(&dir, stamp), Err(()));
        assert_eq!(for_process(&dir, stamp), Err(()));
        std::fs::write(&file, &text).unwrap();
        let past = std::time::SystemTime::now() - Duration::from_secs(901);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(past)
            .unwrap();
        assert_eq!(for_process(&dir, stamp), Err(()));
        assert_eq!(for_process(&dir, stamp), Err(()));
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn exact_pin_and_explicit_mode() {
        let pin = "ab".repeat(32);
        for (word, expected) in [("story", Some(true)), ("free", Some(false)), ("any", None)] {
            let row = parse(&format!("target {} {word}\n", pin.to_uppercase())).unwrap();
            assert_eq!(row.story, expected);
            assert_eq!(row.fingerprint, pin);
        }
        for bad in ["target", "target short free", "target missing story extra"] {
            assert!(parse(bad).is_none());
        }
        assert!(parse(&format!("target {pin} unknown")).is_none());
        assert!(parse(&format!("target {pin} free\njoin")).is_none());
        assert!(parse(&format!("target {} free", "xy".repeat(32))).is_none());
    }

    #[test]
    fn one_shot_and_expiry() {
        let dir = std::env::temp_dir().join(format!("sixm-choice-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("launch-join.txt");
        let text = format!("target {} free", "ab".repeat(32));
        std::fs::write(&file, &text).unwrap();
        assert_eq!(take(&dir), Ok(parse(&text)));
        assert_eq!(take(&dir), Ok(None));
        std::fs::write(&file, &text).unwrap();
        let past = std::time::SystemTime::now() - Duration::from_secs(901);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(past)
            .unwrap();
        assert_eq!(take(&dir), Err(()));
        assert_eq!(take(&dir), Ok(None));
        std::fs::write(&file, "bad").unwrap();
        assert_eq!(take(&dir), Err(()));
        assert_eq!(take(&dir), Ok(None));
        std::fs::remove_dir(dir).unwrap();
    }
}
