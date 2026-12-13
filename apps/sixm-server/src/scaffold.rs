use std::fs;
use std::io::{self, Write};
use std::path::Path;

fn valid(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    !name.is_empty() && name.len() <= 48
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && !matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "VOICE" | "WEAPONS")
        && !["COM", "LPT"].iter().any(|prefix| {
            upper.strip_prefix(*prefix).is_some_and(|rest| rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit())
        })
}

fn plain_folder(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other("refusing a reparse point"));
        }
    }
    if !metadata.is_dir() {
        return Err(io::Error::other("expected an ordinary directory"));
    }
    Ok(())
}

// Run from a trusted working directory. Never merge into an existing resource.
// Publish the manifest last so an interrupted write is easy to spot.
pub fn create(root: &Path, name: &str) -> io::Result<()> {
    if !valid(name) {
        return Err(io::Error::other("use 1-48 ASCII letters, digits, - or _; no device names, voice or weapons"));
    }
    let resources = root.join("resources");
    match fs::create_dir(&resources) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    plain_folder(&resources)?;
    let dir = resources.join(name);
    fs::create_dir(&dir)?;
    let write = |file: &str, data: &[u8]| {
        plain_folder(&resources)?;
        plain_folder(&dir)?;
        fs::File::create_new(dir.join(file))?.write_all(data)
    };
    write("server.luau", b"-- Put server commands here.\n")?;
    write("client.luau", b"-- Put client display code here.\n")?;
    write("resource.toml", b"server_scripts = [\"server.luau\"]\nclient_scripts = [\"client.luau\"]\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_new_resource_folders() {
        let root = std::env::temp_dir().join(format!("sixm-scaffold-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        for bad in ["", "..", "a/b", "a\\b", "a:b", "com1", "NuL", "lpt9", "a.", "a b", "voice", "VoIcE", "weapons", "WEAPONS"] {
            assert!(create(&root, bad).is_err());
        }
        assert!(!root.join("resources").exists());
        assert!(!valid(&"x".repeat(49)));
        assert!(valid(&"x".repeat(48)));
        create(&root, "job_1-a").unwrap();
        let dir = root.join("resources/job_1-a");
        let manifest: toml::Value = toml::from_str(&fs::read_to_string(dir.join("resource.toml")).unwrap()).unwrap();
        for side in ["server", "client"] {
            let key = format!("{side}_scripts");
            let file = manifest[key.as_str()][0].as_str().unwrap();
            assert!(dir.join(file).is_file());
        }
        fs::write(dir.join("server.luau"), "mine").unwrap();
        assert!(create(&root, "job_1-a").is_err());
        assert_eq!(fs::read_to_string(dir.join("server.luau")).unwrap(), "mine");
        for file in ["resource.toml", "server.luau", "client.luau"] {
            fs::remove_file(dir.join(file)).unwrap();
        }
        fs::remove_dir(dir).unwrap();
        fs::remove_dir(root.join("resources")).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
