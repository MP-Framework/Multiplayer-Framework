//! The keys sixm listens for, changed with `bind` and kept in `keys.txt`.

use std::sync::Mutex;

use larp_mod_api::{Mod, vk};

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Menu,
    Console,
    Ride,
}

const ACTIONS: [(Action, &str, u32); 3] = [(Action::Menu, "menu", vk::F7), (Action::Console, "console", vk::F8), (Action::Ride, "ride", 'H' as u32)];

static BOUND: Mutex<Option<[u32; 3]>> = Mutex::new(None);

const NAMED: [(&str, u32); 4] = [("INSERT", vk::INSERT), ("DELETE", vk::DELETE), ("HOME", vk::HOME), ("END", vk::END)];

fn code(name: &str) -> Option<u32> {
    let n = name.trim().to_ascii_uppercase();
    if let Some(f) = n.strip_prefix('F').and_then(|f| f.parse::<u32>().ok()) {
        return (1..=12).contains(&f).then(|| vk::F1 + f - 1);
    }
    if let [c] = n.as_bytes()
        && c.is_ascii_alphanumeric()
    {
        return Some(u32::from(*c));
    }
    NAMED.iter().find(|(k, _)| *k == n).map(|&(_, v)| v)
}

fn name_of(code: u32) -> String {
    if (vk::F1..=vk::F12).contains(&code) {
        return format!("F{}", code - vk::F1 + 1);
    }
    match NAMED.iter().find(|(_, v)| *v == code) {
        Some((k, _)) => (*k).to_owned(),
        None => char::from_u32(code).map_or_else(String::new, String::from),
    }
}

/// A letter would also be typed in the boxes the menu and console keys close.
fn fits(action: Action, code: u32) -> bool {
    action == Action::Ride || !matches!(char::from_u32(code), Some('0'..='9' | 'A'..='Z'))
}

fn all(m: &Mod) -> [u32; 3] {
    let mut bound = BOUND.lock().unwrap_or_else(|e| e.into_inner());
    *bound.get_or_insert_with(|| {
        let kept = std::fs::read_to_string(m.data_dir().join("keys.txt")).unwrap_or_default();
        ACTIONS.map(|(action, name, default)| {
            kept.lines()
                .filter_map(|l| l.split_once('='))
                .find(|(k, _)| k.trim() == name)
                .and_then(|(_, v)| code(v))
                .filter(|&c| fits(action, c))
                .unwrap_or(default)
        })
    })
}

pub fn of(m: &Mod, action: Action) -> u32 {
    all(m)[action as usize]
}

pub fn name(m: &Mod, action: Action) -> String {
    name_of(of(m, action))
}

/// `bind [menu|console|ride <key>]`.
pub fn command(m: &Mod, action: Option<&str>, key: Option<&str>) -> Result<String, String> {
    let mut now = all(m);
    if let Some(action) = action {
        let &(a, _, _) = ACTIONS.iter().find(|(_, n, _)| *n == action).ok_or("bind menu|console|ride <key>")?;
        let c = code(key.ok_or("bind menu|console|ride <key>")?).ok_or("keys are F1-F12, A-Z, 0-9, INSERT, DELETE, HOME, END")?;
        if !fits(a, c) {
            return Err("the menu and console need a key that types nothing (F1-F12, INSERT, ...)".into());
        }
        if ACTIONS.iter().any(|&(other, _, _)| other != a && now[other as usize] == c) {
            return Err("that key is taken by another of sixm's".into());
        }
        now[a as usize] = c;
        let text: String = ACTIONS.iter().map(|&(a, n, _)| format!("{n}={}\n", name_of(now[a as usize]))).collect();
        std::fs::create_dir_all(m.data_dir()).and_then(|()| std::fs::write(m.data_dir().join("keys.txt"), text)).map_err(|e| e.to_string())?;
        *BOUND.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
    }
    Ok(ACTIONS.iter().map(|&(a, n, _)| format!("{n}: {}", name_of(now[a as usize]))).collect::<Vec<_>>().join("\n"))
}
