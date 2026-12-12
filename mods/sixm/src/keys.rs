//! Player-owned SixM bindings. The server never receives or writes them.
use std::{
    fs,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use larp_mod_api::{Mod, pad, vk};

use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Menu,
    Console,
    Ride,
    Spawn,
    Chat,
    CommandChat,
    Roster,
    Talk,
    Up,
    Down,
    Left,
    Right,
    Accept,
    Back,
    Secondary,
    Tertiary,
    PageUp,
    PageDown,
}
use Action::*;

const N: usize = 18;
const ACTIONS: [(Action, &str, &str, u32, u32); N] = [
    (
        Menu,
        "menu",
        "Server browser",
        vk::F7,
        pad::RIGHT_SHOULDER | pad::UP,
    ),
    (Console, "console", "SixM console", vk::F8, 0),
    (
        Ride,
        "ride",
        "Enter passenger seat",
        b'H' as u32,
        pad::RIGHT_SHOULDER | pad::RIGHT,
    ),
    (
        Spawn,
        "spawn",
        "Spawn menu",
        vk::F1 + 2,
        pad::LEFT_SHOULDER | pad::LEFT,
    ),
    (
        Chat,
        "chat",
        "Open chat",
        b'T' as u32,
        pad::LEFT_SHOULDER | pad::RIGHT,
    ),
    (CommandChat, "command_chat", "Open chat with /", 0xBF, 0),
    (
        Roster,
        "roster",
        "Player list",
        0xC0,
        pad::RIGHT_SHOULDER | pad::DOWN,
    ),
    (Talk, "talk", "Proximity chat (hold to talk)", b'N' as u32, 0),
    (Up, "up", "Move up", vk::UP, pad::UP),
    (Down, "down", "Move down", vk::DOWN, pad::DOWN),
    (Left, "left", "Move left", vk::LEFT, pad::LEFT),
    (Right, "right", "Move right", vk::RIGHT, pad::RIGHT),
    (Accept, "accept", "Select / confirm", vk::ENTER, pad::A),
    (Back, "back", "Back / close", vk::ESCAPE, pad::B),
    (
        Secondary,
        "secondary",
        "Secondary action",
        b'R' as u32,
        pad::X,
    ),
    (Tertiary, "tertiary", "Third action", b'M' as u32, pad::Y),
    (PageUp, "page_up", "Previous page", vk::PAGE_UP, 0),
    (PageDown, "page_down", "Next page", vk::PAGE_DOWN, 0),
];
const KEYS: &[(&str, u32)] = &[
    ("Enter", vk::ENTER),
    ("Escape", vk::ESCAPE),
    ("Space", vk::SPACE),
    ("Tab", vk::TAB),
    ("Backspace", vk::BACK),
    ("Up", vk::UP),
    ("Down", vk::DOWN),
    ("Left", vk::LEFT),
    ("Right", vk::RIGHT),
    ("Page Up", vk::PAGE_UP),
    ("Page Down", vk::PAGE_DOWN),
    ("Home", vk::HOME),
    ("End", vk::END),
    ("Insert", vk::INSERT),
    ("Delete", vk::DELETE),
    ("/", 0xBF),
    ("Backtick", 0xC0),
    ("-", 0xBD),
    ("=", 0xBB),
    ("[", 0xDB),
    ("]", 0xDD),
    ("Backslash", 0xDC),
    (";", 0xBA),
    ("Apostrophe", 0xDE),
    (",", 0xBC),
    (".", 0xBE),
];
/// Keys only a held action can have: they type nothing, and some (the mouse's)
/// never come as a key press from larp.
const HOLD_KEYS: &[(&str, u32)] = &[
    ("Mouse 4", 0x05),
    ("Mouse 5", 0x06),
    ("Middle Mouse", 0x04),
    ("Caps Lock", 0x14),
    ("Left Alt", 0xA4),
    ("Right Alt", 0xA5),
    ("Left Ctrl", vk::CTRL),
    ("Right Ctrl", 0xA3),
    ("Left Shift", vk::SHIFT),
    ("Right Shift", 0xA1),
];
const BUTTONS: &[(&str, u32)] = &[
    ("A", pad::A),
    ("B", pad::B),
    ("X", pad::X),
    ("Y", pad::Y),
    ("D-pad Up", pad::UP),
    ("D-pad Down", pad::DOWN),
    ("D-pad Left", pad::LEFT),
    ("D-pad Right", pad::RIGHT),
    ("LB", pad::LEFT_SHOULDER),
    ("RB", pad::RIGHT_SHOULDER),
    ("LS click", pad::LEFT_STICK),
    ("RS click", pad::RIGHT_STICK),
];
const MODS: u32 = pad::LEFT_SHOULDER | pad::RIGHT_SHOULDER;

#[derive(Clone, Copy)]

struct Binding {
    key: u32,
    pad: u32,
}
type Profile = [Binding; N];
static BOUND: Mutex<Option<Profile>> = Mutex::new(None);
static EPOCH: AtomicU64 = AtomicU64::new(0);
pub fn epoch() -> u64 {
    EPOCH.load(Ordering::Relaxed)
}

fn defaults() -> Profile {
    ACTIONS.map(|(_, _, _, key, pad)| Binding { key, pad })
}
fn index(id: &str) -> Option<Action> {
    ACTIONS.iter().find(|r| r.1 == id).map(|r| r.0)
}
fn modal(action: Action) -> bool {
    action as usize >= Up as usize
}

fn code(name: &str) -> Option<u32> {
    let n = name.trim();
    if let Some(f) = n
        .to_ascii_uppercase()
        .strip_prefix('F')
        .and_then(|v| v.parse::<u32>().ok())
    {
        return (1..=12).contains(&f).then(|| vk::F1 + f - 1);
    }
    let bytes = n.as_bytes();
    if bytes.len() == 1 && bytes[0].is_ascii_alphanumeric() {
        return Some(u32::from(bytes[0].to_ascii_uppercase()));
    }
    // `mouse4` as well as `Mouse 4`: the console splits its line at spaces.
    let plain = |s: &str| s.replace(' ', "").to_ascii_lowercase();
    KEYS.iter()
        .chain(HOLD_KEYS)
        .find(|r| plain(r.0) == plain(n))
        .map(|r| r.1)
}
fn name_of(k: u32) -> String {
    if k == 0 {
        return "Unbound".into();
    }
    if (vk::F1..=vk::F12).contains(&k) {
        return format!("F{}", k - vk::F1 + 1);
    }
    KEYS.iter().chain(HOLD_KEYS).find(|r| r.1 == k).map_or_else(
        || char::from_u32(k).unwrap_or('?').to_string(),
        |r| r.0.into(),
    )
}
fn key_ok(k: u32) -> bool {
    k == 0
        || (vk::F1..=vk::F12).contains(&k)
        || (48..=57).contains(&k)
        || (65..=90).contains(&k)
        || KEYS.iter().any(|r| r.1 == k)
}
fn hold_key(k: u32) -> bool {
    HOLD_KEYS.iter().any(|r| r.1 == k)
}
pub fn pad_primary(bits: u32) -> u32 {
    let non_modifier = bits & !MODS;
    if non_modifier == 0 {
        bits
    } else {
        non_modifier
    }
}
fn pad_ok(bits: u32) -> bool {
    let primary = pad_primary(bits);
    (bits == 0 || BUTTONS.iter().any(|r| r.1 == primary))
        && (bits & !primary & !MODS) == 0
        && (bits & !primary).count_ones() <= 1
}
fn pad_label(bits: u32) -> String {
    if bits == 0 {
        return "Unbound".into();
    }
    let primary = pad_primary(bits);
    let prefix = match bits & !primary {
        pad::LEFT_SHOULDER => "LB + ",
        pad::RIGHT_SHOULDER => "RB + ",
        _ => "",
    };
    format!(
        "{prefix}{}",
        BUTTONS.iter().find(|r| r.1 == primary).map_or("?", |r| r.0)
    )
}
/// Whether one key can't do both: a shortcut and a menu control may share it,
/// but the server browser's and the console's keys work inside menus too.
fn clash(a: Action, b: Action) -> bool {
    modal(a) == modal(b) || [a, b].iter().any(|x| matches!(x, Menu | Console))
}
fn validate(p: &Profile) -> Result<(), String> {
    for (i, (action, _, label, _, _)) in ACTIONS.iter().enumerate() {
        let b = p[i];
        if !(key_ok(b.key) || *action == Talk && hold_key(b.key)) || !pad_ok(b.pad) {
            return Err(format!("{label}: unsupported key or controller binding."));
        }
        if matches!(action, Menu | Console)
            && b.key != 0
            && !(vk::F1..=vk::F12).contains(&b.key)
            && ![vk::HOME, vk::END, vk::INSERT, vk::DELETE].contains(&b.key)
        {
            return Err(format!("{label}: use F1–F12, Home, End, Insert or Delete."));
        }
        if matches!(
            action,
            Up | Down | Left | Right | Accept | Back | PageUp | PageDown
        ) && (b.key == vk::SPACE
            || (48..=57).contains(&b.key)
            || (65..=90).contains(&b.key)
            || b.key >= 0xBA)
        {
            return Err(format!(
                "{label}: choose a key that does not type a character."
            ));
        }
        if matches!(action, Menu | Console | Accept | Back) && b.key == 0 && b.pad == 0 {
            return Err(format!("{label} needs at least one binding."));
        }
        for (j, (other, _, other_label, _, _)) in ACTIONS[..i].iter().enumerate() {
            if !clash(*action, *other) {
                continue;
            }
            if b.key != 0 && p[j].key == b.key {
                return Err(format!(
                    "{} is assigned to {other_label} and {label}.",
                    name_of(b.key)
                ));
            }
            if b.pad != 0 && p[j].pad == b.pad {
                return Err(format!(
                    "{} is assigned to {other_label} and {label}.",
                    pad_label(b.pad)
                ));
            }
        }
    }
    Ok(())
}
fn load_profile(dir: &Path) -> Profile {
    if let Some(p) = fs::read(dir.join("bindings.json"))
        .ok()
        .filter(|b| b.len() <= 8192)
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| parse_saved(v).ok())
    {
        return p;
    }
    let mut p = defaults();
    if let Ok(text) = fs::read_to_string(dir.join("keys.txt")) {
        for (id, value) in text.lines().filter_map(|line| line.split_once('=')) {
            let Some(a) = index(id.trim()).filter(|a| matches!(a, Menu | Console | Ride)) else {
                continue;
            };
            let Some(key) = code(value) else { continue };
            let mut trial = p;
            trial[a as usize].key = key;
            if validate(&trial).is_ok() {
                p = trial;
            }
        }
    }
    p
}
fn all(m: &Mod) -> Profile {
    let mut kept = BOUND.lock().unwrap_or_else(|e| e.into_inner());
    *kept.get_or_insert_with(|| load_profile(&m.data_dir()))
}
fn save(m: &Mod, p: Profile) -> Result<(), String> {
    validate(&p)?;
    let dir = m.data_dir();
    let path = dir.join("bindings.json");
    let temp = dir.join(format!("bindings-{}.tmp", std::process::id()));
    let rows = ACTIONS
        .iter()
        .enumerate()
        .map(|(i, (_, id, _, _, _))| json!({"id":id,"key":p[i].key,"pad":p[i].pad}))
        .collect::<Vec<_>>();
    let bytes = serde_json::to_vec_pretty(&json!({"rows":rows})).map_err(|e| e.to_string())?;
    let mut kept = BOUND.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(dir)
        .and_then(|()| fs::write(&temp, bytes))
        .and_then(|()| fs::rename(&temp, &path))
        .map_err(|e| format!("Could not save your bindings: {e}"))?;
    *kept = Some(p);
    EPOCH.fetch_add(1, Ordering::Relaxed);
    Ok(())
}
pub fn name(m: &Mod, a: Action) -> String {
    name_of(of(m, a))
}
pub fn of(m: &Mod, a: Action) -> u32 {
    all(m)[a as usize].key
}
fn pad_bits(m: &Mod, a: Action) -> u32 {
    all(m)[a as usize].pad
}
pub fn pad_matches(held: u32, binding: u32) -> bool {
    if binding == 0 || held & binding != binding {
        return false;
    }
    let primary = pad_primary(binding);
    primary == binding && binding & MODS != 0 || held & MODS == binding & MODS
}
/// The host latches a press even if its primary button is already back up.
/// A chord still needs its modifiers held; unrelated clicks never open it.
pub fn pad_edge_matches(held: u32, binding: u32, pressed: u32) -> bool {
    let primary = pad_primary(binding);
    primary != 0 && pressed & primary != 0 && pad_matches(held | primary, binding)
}
pub fn pad_pressed(m: &Mod, a: Action) -> bool {
    let b = pad_bits(m, a);
    let primary = pad_primary(b);
    primary != 0
        && crate::pad_source::pressed(m, primary)
        && crate::controller::foreground()
        && crate::pad_source::sample(m).is_some_and(|p| pad_edge_matches(p.buttons, b, primary))
}
pub fn pressed(m: &Mod, a: Action) -> bool {
    let k = of(m, a);
    k != 0 && m.key_pressed(k) || pad_pressed(m, a)
}
/// Whether the talk key or button is held. `was`: it was last time, so letting
/// go of nothing but pressing LB or RB too does not cut a sentence off.
pub fn talk_held(m: &Mod, was: bool) -> bool {
    let b = all(m)[Talk as usize];
    let key = b.key != 0 && if b.key < 0x08 { mouse_down(b.key) } else { m.key_down(b.key) };
    key || b.pad != 0
        && crate::pad_source::sample(m).is_some_and(|p| pad_matches(p.buttons, b.pad) || was && p.buttons & b.pad == b.pad)
}
#[cfg(windows)]
fn mouse_down(k: u32) -> bool {
    // SAFETY: a plain query.
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(k as i32) < 0 }
}
#[cfg(not(windows))]
fn mouse_down(_: u32) -> bool {
    false
}
/// What to hold to talk, as shown to the player; none if nothing is bound.
pub fn talk_name(m: &Mod) -> Option<String> {
    let b = all(m)[Talk as usize];
    match (b.key, b.pad) {
        (0, 0) => None,
        (0, pad) => Some(pad_label(pad)),
        (key, _) => Some(name_of(key)),
    }
}
pub fn resource_pressed(m: &Mod, id: &str, pad_only: bool) -> bool {
    index(id).is_some_and(|a| {
        if pad_only {
            pad_pressed(m, a)
        } else {
            pressed(m, a)
        }
    })
}
pub fn resource_key(m: &Mod, id: &str) -> Option<String> {
    index(id).map(|a| dom_as(of(m, a)))
}
pub fn nav(m: &Mod) -> [u32; 10] {
    let p = all(m);
    [
        Up, Down, Left, Right, Accept, Back, Secondary, Tertiary, PageUp, PageDown,
    ]
    .map(|a| p[a as usize].pad)
}
fn dom_as(k: u32) -> String {
    match k {
        0 => String::new(),
        0xC0 => char::from(96u8).to_string(),
        vk::SPACE => " ".into(),
        vk::UP => "ARROWUP".into(),
        vk::DOWN => "ARROWDOWN".into(),
        vk::LEFT => "ARROWLEFT".into(),
        vk::RIGHT => "ARROWRIGHT".into(),
        vk::PAGE_UP => "PAGEUP".into(),
        vk::PAGE_DOWN => "PAGEDOWN".into(),
        0xDC => "\\".into(),
        0xDE => "'".into(),
        _ => name_of(k).to_ascii_uppercase(),
    }
}
pub fn browser_map(m: &Mod) -> Value {
    let p = all(m);
    let default = defaults();
    let rows = ACTIONS
        .iter()
        .filter(|(a, _, _, _, _)| modal(*a))
        .map(|(a, id, _, _, _)| {
            let i = *a as usize;
            json!({"action":id,"key":dom_as(p[i].key),"default":dom_as(default[i].key)})
        })
        .collect::<Vec<_>>();
    json!({"type":"sixm-keymap","rows":rows})
}
pub fn model(m: &Mod) -> Value {
    let p = all(m);
    let rows=ACTIONS.iter().enumerate().map(|(i,(a,id,label,key,pad))|
        json!({"id":id,"label":label,"group":if modal(*a){"Menu controls"}else{"Shortcuts"},"key":p[i].key,"pad":p[i].pad,"defaultKey":key,"defaultPad":pad})).collect::<Vec<_>>();
    let keys = (0..=255)
        .filter(|&k| key_ok(k))
        .map(|k| json!([k, name_of(k)]))
        .collect::<Vec<_>>();
    // The hold-only keys first: they are what most people talk with.
    let talk = std::iter::once(0)
        .chain(HOLD_KEYS.iter().map(|r| r.1))
        .chain((1..=255).filter(|&k| key_ok(k)))
        .map(|k| json!([k, name_of(k)]))
        .collect::<Vec<_>>();
    let mut pads = vec![json!([0, "Unbound"])];
    for &(_, b) in BUTTONS {
        pads.push(json!([b, pad_label(b)]));
        if b & MODS == 0 {
            for r in [pad::LEFT_SHOULDER, pad::RIGHT_SHOULDER] {
                pads.push(json!([b | r, pad_label(b | r)]));
            }
        }
    }
    json!({"type":"sixm-rebinds","rows":rows,"keys":keys,"holdKeys":{"talk":talk},"pads":pads,"voice":crate::voice::settings_model()})
}
/// The saved file: one from before the talk key could be changed (build 169)
/// has no row for it. Everything else in it stays as the player set it; the talk
/// key is N as it was, or unbound if they gave N to something else.
fn parse_saved(mut body: Value) -> Result<Profile, String> {
    if let Some(rows) = body["rows"].as_array_mut()
        && rows.len() == N - 1
        && !rows.iter().any(|r| r["id"] == "talk")
    {
        let default = ACTIONS[Talk as usize].3;
        let taken = rows.iter().any(|r| r["key"] == default && r["id"].as_str().and_then(index).is_some_and(|a| !modal(a)));
        rows.push(json!({"id":"talk","key":if taken { 0 } else { default },"pad":0}));
    }
    parse_rows(&body)
}
fn parse_rows(body: &Value) -> Result<Profile, String> {
    let rows = body["rows"]
        .as_array()
        .filter(|r| r.len() == N)
        .ok_or("Invalid binding list.")?;
    let mut p = defaults();
    let mut seen = [false; N];
    for r in rows {
        let a = r["id"]
            .as_str()
            .and_then(index)
            .ok_or("Unknown SixM action.")? as usize;
        if std::mem::replace(&mut seen[a], true) {
            return Err("Duplicate SixM action.".into());
        }
        let read = |field: &str| {
            r[field]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or("Invalid binding value.")
        };
        p[a] = Binding {
            key: read("key")?,
            pad: read("pad")?,
        };
    }
    validate(&p)?;
    Ok(p)
}
pub fn save_model(m: &Mod, body: &Value) -> Result<(), String> {
    save(m, parse_rows(body)?)
}
/// `p` with `a`'s key (or its button) changed to `to`. What had it before gets
/// `a`'s old one, or none where it can't take that.
fn assign(p: &Profile, a: Action, pad: bool, to: u32) -> Result<(Profile, Vec<Action>), String> {
    fn slot(b: &mut Binding, pad: bool) -> &mut u32 {
        if pad { &mut b.pad } else { &mut b.key }
    }
    let mut next = *p;
    let old = std::mem::replace(slot(&mut next[a as usize], pad), to);
    let Err(why) = validate(&next) else { return Ok((next, Vec::new())) };
    // The choice by itself has to be a good one before anything gives way.
    let mut moved = Vec::new();
    for &(other, ..) in &ACTIONS {
        if to != 0 && other != a && clash(a, other) && *slot(&mut next[other as usize], pad) == to {
            *slot(&mut next[other as usize], pad) = 0;
            moved.push(other);
        }
    }
    if let Some(&first) = moved.first() {
        let mut swapped = next;
        *slot(&mut swapped[first as usize], pad) = old;
        if validate(&swapped).is_ok() {
            return Ok((swapped, moved));
        }
        if validate(&next).is_ok() {
            return Ok((next, moved));
        }
    }
    Err(why)
}
/// One change from the settings page, saved at once. The answer has every
/// binding as it is now, and what to tell the player.
pub fn set_one(m: &Mod, body: &Value) -> Result<Value, String> {
    let a = body["id"].as_str().and_then(index).ok_or("Unknown SixM action.")?;
    let pad = match body["field"].as_str() {
        Some("key") => false,
        Some("pad") => true,
        _ => return Err("Invalid binding value.".into()),
    };
    let to = body["value"].as_u64().and_then(|v| u32::try_from(v).ok()).ok_or("Invalid binding value.")?;
    let (p, moved) = assign(&all(m), a, pad, to)?;
    save(m, p)?;
    let shown = |a: Action| if pad { pad_label(p[a as usize].pad) } else { name_of(p[a as usize].key) };
    let mut note = format!("{} is now {}.", ACTIONS[a as usize].2, shown(a));
    for other in moved {
        note += &format!(" {} had it and is now {}.", ACTIONS[other as usize].2, shown(other));
    }
    let rows = ACTIONS.iter().enumerate().map(|(i, r)| json!({"id":r.1,"key":p[i].key,"pad":p[i].pad})).collect::<Vec<_>>();
    Ok(json!({"ok":true,"rows":rows,"note":note}))
}
pub fn command(m: &Mod, action: Option<&str>, key: Option<&str>) -> Result<String, String> {
    let mut p = all(m);
    if let Some(action) = action {
        let a = index(action).ok_or("Unknown SixM action. Open /rebinds for the full list.")?;
        p[a as usize].key = code(key.ok_or("bind <action> <key>")?).ok_or("Unknown key.")?;
        save(m, p)?;
    }
    Ok(ACTIONS
        .iter()
        .map(|(a, id, _, _, _)| {
            let b = p[*a as usize];
            format!("{id}: {} / {}", name_of(b.key), pad_label(b.pad))
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_validate_and_conflicts_are_contextual() {
        let mut p = defaults();
        assert!(validate(&p).is_ok());
        p[Roster as usize].key = p[Spawn as usize].key;
        assert!(validate(&p).is_err());
        p[Roster as usize].key = vk::UP;
        assert!(validate(&p).is_ok());
        p[Roster as usize].pad = p[Chat as usize].pad;
        assert!(validate(&p).is_err());
    }
    #[cfg(windows)]
    #[test]
    fn saves_valid_choices_and_preserves_typing_actions() {
        let mut p = defaults();
        p[Chat as usize].key = b'U' as u32;
        let rows = ACTIONS
            .iter()
            .enumerate()
            .map(|(i, (_, id, _, _, _))| json!({"id":id,"key":p[i].key,"pad":p[i].pad}))
            .collect::<Vec<_>>();
        let disk = json!({"rows":rows});
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("bindings.json"), disk.to_string()).unwrap();
        assert_eq!(load_profile(dir.path())[Chat as usize].key, b'U' as u32);
        p[Accept as usize].key = b'E' as u32;
        assert!(validate(&p).is_err());
        let mut malformed = disk;
        malformed["rows"][1]["id"] = json!("menu");
        assert!(parse_rows(&malformed).is_err());
    }
    #[test]
    fn bindings_from_before_the_talk_key_are_kept() {
        let old = |edit: &[(Action, u32)]| {
            let rows = ACTIONS
                .iter()
                .filter(|r| r.0 != Talk)
                .map(|(a, id, _, key, pad)| json!({"id":id,"key":edit.iter().find(|e| e.0 == *a).map_or(*key, |e| e.1),"pad":pad}))
                .collect::<Vec<_>>();
            parse_saved(json!({"rows":rows})).unwrap()
        };
        let p = old(&[(Chat, b'U' as u32)]);
        assert_eq!((p[Chat as usize].key, p[Talk as usize].key), (b'U' as u32, b'N' as u32));
        // N was given to something else: theirs stays, talking waits for a key.
        let p = old(&[(Ride, b'N' as u32)]);
        assert_eq!((p[Ride as usize].key, p[Talk as usize].key), (b'N' as u32, 0));
    }
    #[test]
    fn only_talking_takes_the_hold_keys() {
        for k in HOLD_KEYS {
            let mut p = defaults();
            p[Talk as usize].key = k.1;
            assert!(validate(&p).is_ok(), "{}", k.0);
            assert_eq!(code(&name_of(k.1)), Some(k.1));
            p[Chat as usize].key = k.1;
            p[Talk as usize].key = b'N' as u32;
            assert!(validate(&p).is_err(), "{}", k.0);
        }
        assert_eq!((code("mouse4"), code("CapsLock")), (Some(0x05), Some(0x14)));
        // In order: an action's place in the list is its number.
        assert!(ACTIONS.iter().enumerate().all(|(i, a)| a.0 as usize == i));
    }
    #[test]
    fn a_key_in_use_is_swapped() {
        let d = defaults();
        // Free: nothing else changes.
        let (p, moved) = assign(&d, Chat, false, b'Y' as u32).unwrap();
        assert!(p[Chat as usize].key == b'Y' as u32 && moved.is_empty());
        // Another shortcut's: it takes the old one.
        let (p, moved) = assign(&d, Chat, false, b'H' as u32).unwrap();
        assert_eq!((p[Chat as usize].key, p[Ride as usize].key), (b'H' as u32, b'T' as u32));
        assert_eq!(moved, [Ride]);
        // A menu control may share a shortcut's key.
        let (p, moved) = assign(&d, Chat, false, b'R' as u32).unwrap();
        assert!(p[Secondary as usize].key == b'R' as u32 && moved.is_empty());
        // The old key is no key for the other one: it has none then.
        let (p, _) = assign(&d, Talk, false, 0x05).unwrap();
        let (p, moved) = assign(&p, Talk, false, b'H' as u32).unwrap();
        assert_eq!((p[Talk as usize].key, p[Ride as usize].key, moved), (b'H' as u32, 0, vec![Ride]));
        // Buttons as well.
        let (p, _) = assign(&d, Chat, true, pad::RIGHT_SHOULDER | pad::RIGHT).unwrap();
        assert_eq!(p[Ride as usize].pad, pad::LEFT_SHOULDER | pad::RIGHT);
        // None at all, where that is allowed.
        assert_eq!(assign(&d, Chat, false, 0).unwrap().0[Chat as usize].key, 0);
        assert!(assign(&d, Console, false, 0).is_err(), "no way left into the console");
        assert!(assign(&d, Menu, false, b'G' as u32).is_err(), "a typing key for the browser");
        assert!(assign(&d, Chat, false, 0x05).is_err(), "only talking takes the mouse");
    }
    #[test]
    fn quick_confirm_and_back_work_even_after_release() {
        assert!(pad_edge_matches(0, pad::A, pad::A));
        assert!(pad_edge_matches(0, pad::B, pad::B));
        assert!(!pad_edge_matches(0, pad::B, pad::A));
        assert!(!pad_edge_matches(0, pad::LEFT_SHOULDER | pad::LEFT, pad::LEFT));
        assert!(pad_edge_matches(pad::LEFT_SHOULDER, pad::LEFT_SHOULDER | pad::LEFT, pad::LEFT));
    }
    #[test]
    fn chord_does_not_also_trigger_plain_dpad() {
        let combo = pad::LEFT_SHOULDER | pad::DOWN;
        assert!(pad_matches(combo, combo));
        assert!(!pad_matches(combo, pad::DOWN));
        assert!(!pad_matches(combo, pad::RIGHT_SHOULDER | pad::DOWN));
        assert!(!pad_ok(pad::UP | pad::LEFT));
    }
}
