//! The files a key is kept in. Whoever can read one can pose as its owner,
//! and a lost one can't be made again: so they are their owner's only, and
//! never replaced because one could not be read just then.

use std::fs::File;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::Error;

/// The key's bytes, or `None` only when there is no such file. One others may
/// read (as older builds left them on Linux) is made its owner's only.
pub(crate) fn read(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    let bytes = read_open(path)?;
    if bytes.is_some() {
        make_private(path);
    }
    Ok(bytes)
}

/// As [`read`], for a file anyone may read (a certificate).
pub(crate) fn read_open(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::Io(format!("{}: it is there but can't be read, and is left as it is: {e}", path.display()))),
    }
}

/// Puts a key at `path`, which only its owner may read.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    publish(path, bytes, true)
}

/// As [`write`], for a file anyone may read (a certificate).
pub(crate) fn write_open(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    publish(path, bytes, false)
}

/// Held while a key is looked for and made, so that of programs starting at
/// once one makes it and the others read that one. Let go when dropped, or
/// when the program ends. Without a lock no key is made: two programs could
/// then each go on with one of their own.
pub(crate) fn hold(path: &Path) -> Result<File, Error> {
    let lock = beside(path, ".lock");
    let file = File::options().create(true).truncate(false).write(true).open(&lock).map_err(|e| failed(&lock, &e))?;
    file.lock().map_err(|e| {
        Error::Io(format!("{}: no new key is made, as files here can't be locked (keep it on another disk, or copy a key there): {e}", lock.display()))
    })?;
    Ok(file)
}

/// Written whole beside `path` first, then moved there: no one reads half a
/// file, and a failed write leaves what was there.
fn publish(path: &Path, bytes: &[u8], private: bool) -> Result<(), Error> {
    let part = beside(path, ".new");
    match std::fs::remove_file(&part) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(failed(&part, &e)),
        _ => {}
    }
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut file = options.open(&part).map_err(|e| failed(&part, &e))?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written.and_then(|()| std::fs::rename(&part, path)).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        failed(path, &e)
    })
}

/// Moves what is at `path`, if anything, to `<path>.old`, or to `.old2`,
/// `.old3` and so on: what was set aside before is never written over.
pub(crate) fn set_aside(path: &Path) -> Result<(), Error> {
    let mut to = beside(path, ".old");
    let mut count = 1;
    // Only a name known to be free: one that can't be looked at is not.
    while to.try_exists().map_err(|e| failed(&to, &e))? {
        count += 1;
        to = beside(path, &format!(".old{count}"));
    }
    match std::fs::rename(path, to) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(failed(path, &e)),
        _ => Ok(()),
    }
}

/// The path with `end` added to its name.
pub(crate) fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(end);
    name.into()
}

pub(crate) fn failed(path: &Path, e: &std::io::Error) -> Error {
    Error::Io(format!("{}: {e}", path.display()))
}

/// Takes away what others may do, and leaves the owner's part as it is. Not
/// every mount lets this be changed: the key still works then, and it is said.
#[cfg(unix)]
fn make_private(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let done = std::fs::metadata(path).map(|m| m.permissions().mode()).and_then(|mode| match mode & 0o077 {
        0 => Ok(()),
        _ => std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & 0o700)),
    });
    if let Err(e) = done {
        eprintln!("warning: others on this machine may be able to read the key in {}, and that could not be changed: {e}", path.display());
    }
}

#[cfg(not(unix))]
fn make_private(_: &Path) {}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An empty folder of the test's own.
    pub(crate) fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sixm-keyfile-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_failed_write_leaves_what_was_there() {
        let file = folder("failed").join("a.key");
        assert!(read(&file).unwrap().is_none());
        write(&file, b"first").unwrap();
        // Something in the way of the new one.
        std::fs::create_dir(beside(&file, ".new")).unwrap();
        assert!(write(&file, b"second").is_err());
        assert_eq!(read(&file).unwrap().unwrap(), b"first");
    }

    #[test]
    fn unreadable_is_not_missing() {
        // A folder in its place: there, and no read of it works.
        let file = folder("unreadable").join("a.key");
        std::fs::create_dir(&file).unwrap();
        assert!(read(&file).is_err());
        assert!(file.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn only_its_owner_may_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let file = folder("private").join("a.key");
        let mode = || std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        let set = |m| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(m)).unwrap();
        write(&file, b"key").unwrap();
        assert_eq!(mode(), 0o600);
        // As older builds left it.
        set(0o644);
        assert_eq!(read(&file).unwrap().unwrap(), b"key");
        assert_eq!(mode(), 0o600);
        // One its owner made read-only stays so.
        set(0o444);
        assert_eq!(read(&file).unwrap().unwrap(), b"key");
        assert_eq!(mode(), 0o400);
    }
}
