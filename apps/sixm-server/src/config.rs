//! `server.toml` (the server's settings, as the flags; a flag given on the
//! command line wins), `admins.txt` (the admins' keys), and `init`, which
//! writes both and the default resources beside the program's working folder.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use clap::ArgMatches;
use clap::parser::ValueSource;
use serde::Deserialize;

use crate::Args;

/// The template `init` writes.
pub const TEMPLATE: &str = include_str!("../server.toml");

/// The resources every server starts with (`init` writes them).
const DEFAULT_RESOURCES: &[(&str, &str)] = &[
    ("voice/resource.toml", include_str!("../resources/voice/resource.toml")),
    ("voice/server.luau", include_str!("../resources/voice/server.luau")),
    ("voice/client.luau", include_str!("../resources/voice/client.luau")),
    ("car/resource.toml", include_str!("../resources/car/resource.toml")),
    ("car/server.luau", include_str!("../resources/car/server.luau")),
    ("chat/resource.toml", include_str!("../resources/chat/resource.toml")),
    ("chat/server.luau", include_str!("../resources/chat/server.luau")),
    ("chat/client.luau", include_str!("../resources/chat/client.luau")),
    ("chat/ui/index.html", include_str!("../resources/chat/ui/index.html")),
    ("chat/ui/menu.css", include_str!("../resources/chat/ui/menu.css")),
    ("chat/ui/chat.css", include_str!("../resources/chat/ui/chat.css")),
    ("chat/ui/chat.js", include_str!("../resources/chat/ui/chat.js")),
    ("peds/resource.toml", include_str!("../resources/peds/resource.toml")),
    ("peds/menu.luau", include_str!("../resources/peds/menu.luau")),
    ("peds/client.luau", include_str!("../resources/peds/client.luau")),
    ("peds/peds.txt", include_str!("../resources/peds/peds.txt")),
    ("peds/vehicles.txt", include_str!("../resources/peds/vehicles.txt")),
    ("peds/ui/index.html", include_str!("../resources/peds/ui/index.html")),
    ("peds/ui/menu.css", include_str!("../resources/peds/ui/menu.css")),
    ("peds/ui/menu.js", include_str!("../resources/peds/ui/menu.js")),
    ("roster/resource.toml", include_str!("../resources/roster/resource.toml")),
    ("roster/client.luau", include_str!("../resources/roster/client.luau")),
    ("roster/ui/index.html", include_str!("../resources/roster/ui/index.html")),
    ("roster/ui/roster.css", include_str!("../resources/roster/ui/roster.css")),
    ("roster/ui/roster.js", include_str!("../resources/roster/ui/roster.js")),
    ("roster/ui/coast.svg", include_str!("../resources/roster/ui/coast.svg")),
    ("README.md", include_str!("../resources/README.md")),
];

const ADMINS_HEADER: &str = "\
# The players who may run restricted commands (such as /say): a player's key
# a line, with what follows a # ignored. `admin add <player>` and
# `admin remove <player>`, typed into the running server, change this file.
";

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Config {
    bind: Option<String>,
    max_players: Option<usize>,
    time: Option<String>,
    minute_ms: Option<u32>,
    weather: Option<String>,
    ambient: Option<bool>,
    first_join: Option<bool>,
    resources: Option<String>,
    key: Option<String>,
    #[serde(default)]
    list: ListConfig,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ListConfig {
    #[serde(default)]
    enabled: bool,
    site: Option<String>,
    name: Option<String>,
    description: Option<String>,
    tags: Option<Vec<String>>,
    public: Option<String>,
    /// Listed twice: free roam and story mode.
    story: Option<bool>,
}

/// Reads `path`. A missing file is no settings, unless it was asked for
/// (`--config` given).
pub fn read(path: &Path, asked: bool) -> Result<Option<Config>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map(Some).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !asked => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Puts `c`'s settings into `args` where the command line gave none.
pub fn apply(args: &mut Args, given: &ArgMatches, c: Config) {
    let flag = |id: &str| given.value_source(id) == Some(ValueSource::CommandLine);
    macro_rules! take {
        ($field:ident) => {
            if let Some(v) = c.$field
                && !flag(stringify!($field))
            {
                args.$field = v;
            }
        };
    }
    take!(bind);
    take!(max_players);
    take!(time);
    take!(minute_ms);
    take!(resources);
    take!(first_join);
    take!(key);
    if let Some(w) = c.weather
        && !flag("weather")
    {
        args.weather = (!w.trim().is_empty()).then_some(w);
    }
    if let Some(a) = c.ambient
        && !flag("no_ambient")
    {
        args.no_ambient = !a;
    }
    let l = c.list;
    if l.enabled && !flag("list") {
        args.list = Some(l.site.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| larp_net::list::DEFAULT_LIST.to_owned()));
    }
    if let Some(v) = l.name
        && !flag("name")
    {
        args.name = v;
    }
    if let Some(v) = l.description
        && !flag("description")
    {
        args.description = v;
    }
    if let Some(v) = l.tags
        && !flag("tags")
    {
        args.tags = v.join(",");
    }
    if let Some(v) = l.story
        && !flag("list_story")
    {
        args.list_story = v;
    }
    if let Some(v) = l.public.filter(|p| !p.trim().is_empty())
        && !flag("public")
    {
        args.public = Some(v);
    }
}

/// The keys in an admins file (none if it is missing).
pub fn read_admins(path: &Path) -> HashSet<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim().to_lowercase())
        .filter(|k| !k.is_empty())
        .collect()
}

/// Adds `key` (with `name`, as a comment) to the admins file.
pub fn add_admin(path: &Path, key: &str, name: &str) -> Result<(), String> {
    let mut text = std::fs::read_to_string(path).unwrap_or_else(|_| ADMINS_HEADER.to_owned());
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("{key}  # {name}\n"));
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Takes `key`'s lines out of the admins file.
pub fn remove_admin(path: &Path, key: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let kept: String = text
        .lines()
        .filter(|l| l.split('#').next().unwrap_or("").trim().to_lowercase() != key)
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(path, kept).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes what a new server needs into `dir`: `server.toml`, `admins.txt`
/// and the default resources. Leaves alone what is there. Says what it did.
pub fn init(dir: &Path) -> Result<Vec<String>, String> {
    let mut did = Vec::new();
    let mut write = |path: PathBuf, text: &str| -> Result<(), String> {
        if path.exists() {
            did.push(format!("kept {}", path.display()));
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        did.push(format!("wrote {}", path.display()));
        Ok(())
    };
    write(dir.join("server.toml"), TEMPLATE)?;
    write(dir.join("admins.txt"), ADMINS_HEADER)?;
    for (path, text) in DEFAULT_RESOURCES {
        write(dir.join("resources").join(path), text)?;
    }
    Ok(did)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::{CommandFactory, FromArgMatches};

    fn parse(line: &[&str]) -> (Args, ArgMatches) {
        let m = Args::command().get_matches_from(line);
        (Args::from_arg_matches(&m).unwrap(), m)
    }

    #[test]
    fn the_template_reads_and_flags_win() {
        let c: Config = toml::from_str(TEMPLATE).expect("the template is valid");
        let (mut a, m) = parse(&["sixm-server", "--max-players", "5"]);
        apply(&mut a, &m, c);
        assert_eq!(a.max_players, 5, "the flag wins");
        assert_eq!(a.bind, "0.0.0.0:30120");
        assert!(a.weather.is_none() && !a.no_ambient && a.list.is_none());

        let c: Config = toml::from_str("weather = \"rain\"\nambient = false\n[list]\nenabled = true\nname = \"x\"\ntags = [\"a\", \"b\"]\n").unwrap();
        let (mut a, m) = parse(&["sixm-server"]);
        apply(&mut a, &m, c);
        assert_eq!(a.weather.as_deref(), Some("rain"));
        assert!(a.no_ambient);
        assert_eq!(a.list.as_deref(), Some(larp_net::list::DEFAULT_LIST));
        assert_eq!((a.name.as_str(), a.tags.as_str()), ("x", "a,b"));

        assert!(toml::from_str::<Config>("bnid = \"x\"").is_err(), "a misspelt setting is an error, not ignored");
    }

    #[test]
    fn init_and_admins() {
        let dir = std::env::temp_dir().join(format!("sixm-init-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let did = init(&dir).unwrap();
        assert!(did.iter().all(|d| d.starts_with("wrote")), "{did:?}");
        assert!(dir.join("resources/chat/client.luau").exists());
        assert!(dir.join("resources/voice/server.luau").exists());
        assert!(dir.join("resources/roster/client.luau").exists());
        assert!(dir.join("resources/roster/ui/roster.js").exists());
        assert!(init(&dir).unwrap().iter().all(|d| d.starts_with("kept")), "a second init changes nothing");

        let admins = dir.join("admins.txt");
        assert!(read_admins(&admins).is_empty());
        add_admin(&admins, "ab12", "alice").unwrap();
        add_admin(&admins, "cd34", "bob").unwrap();
        assert_eq!(read_admins(&admins), HashSet::from(["ab12".to_owned(), "cd34".to_owned()]));
        remove_admin(&admins, "ab12").unwrap();
        assert_eq!(read_admins(&admins), HashSet::from(["cd34".to_owned()]));
        assert!(std::fs::read_to_string(&admins).unwrap().starts_with("# The players"), "the header stays");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
