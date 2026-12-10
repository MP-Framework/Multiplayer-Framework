//! First-party server directory. It loads hidden, then takes focus only on open.
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

pub const OWNER: &str = "sixm-system-browser";
const PAGE: &str = "index.html";
const WARM_IDLE: Duration = Duration::from_secs(25);
#[derive(Default)]
struct Screen {
    mounted: bool,
    activated: bool,
    keep_warm: bool,
    parked: Option<Instant>,
    last: Option<Value>,
    calls: VecDeque<(String, u64, Value)>,
}
static STATE: LazyLock<Mutex<Screen>> = LazyLock::new(|| Mutex::new(Screen::default()));
fn state() -> std::sync::MutexGuard<'static, Screen> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub enum Visible {
    Waiting,
    Active,
    Released,
    Failed(String),
}

fn mount(s: &mut Screen) -> Result<(), String> {
    if s.mounted {
        return Ok(());
    }
    let assets = BTreeMap::from([
        (PAGE.into(), include_bytes!("directory/index.html").to_vec()),
        (
            "night.css".into(),
            include_bytes!("directory/night.css").to_vec(),
        ),
        (
            "coast.svg".into(),
            include_bytes!("directory/coast.svg").to_vec(),
        ),
        (
            "directory.js".into(),
            include_bytes!("directory/directory.js").to_vec(),
        ),
    ]);
    // The reserved system browser is mounted hidden at the IPC boundary.
    crate::nui::mount(OWNER, PAGE, assets)?;
    s.mounted = true;
    Ok(())
}

pub fn prewarm() -> Result<(), String> {
    let mut s = state();
    s.keep_warm = true;
    if !s.mounted {
        mount(&mut s)?;
        s.parked = Some(Instant::now());
    }
    Ok(())
}

pub fn ready() -> bool {
    let s = state();
    s.activated && crate::nui::page_ready(OWNER)
}

fn send_model(payload: &Value) -> Result<(), String> {
    let rows = payload["servers"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if rows.len() <= 48 {
        return crate::nui::send(OWNER, payload.clone());
    }
    let mut meta = payload.clone();
    meta["servers"] = serde_json::json!([]);
    meta["type"] = "sixm-directory-start".into();
    crate::nui::send(OWNER, meta)?;
    let total = rows.len().div_ceil(48);
    for (i, batch) in rows.chunks(48).enumerate() {
        crate::nui::send(
            OWNER,
            serde_json::json!({
                "type":"sixm-directory-part","servers":batch,"done":i+1==total
            }),
        )?;
    }
    Ok(())
}

pub fn present(payload: Value) -> Visible {
    let mut s = state();
    if s.parked.take().is_some() && !crate::nui::has_page(OWNER) {
        retire(&mut s);
    }
    if let Err(error) = mount(&mut s) {
        return Visible::Failed(error);
    }
    if !crate::nui::has_page(OWNER) {
        return Visible::Failed(
            crate::nui::last_error().unwrap_or_else(|| "Browser helper is unavailable.".into()),
        );
    }
    if s.activated && !crate::nui::owns_focus(OWNER) {
        return Visible::Released;
    }
    if !crate::nui::page_ready(OWNER) {
        return Visible::Waiting;
    }
    if s.last.as_ref() != Some(&payload) {
        if let Err(error) = send_model(&payload) {
            return Visible::Failed(error);
        }
        s.last = Some(payload);
    }
    if !s.activated {
        if let Err(error) =
            crate::nui::visibility(OWNER, true).and_then(|_| crate::nui::focus(OWNER, true, true))
        {
            return Visible::Failed(error);
        }
        s.activated = true;
    }
    Visible::Active
}

fn retire(s: &mut Screen) {
    if s.mounted {
        crate::nui::unmount(OWNER);
    }
    s.mounted = false;
    s.activated = false;
    s.parked = None;
    s.last = None;
    s.calls.clear();
}
pub fn hide() {
    retire(&mut state());
}

pub fn close() {
    let mut s = state();
    if !s.mounted {
        return;
    }
    if !s.activated {
        if s.keep_warm {
            s.parked = Some(Instant::now());
        } else {
            retire(&mut s);
        }
        return;
    }
    if crate::nui::page_ready(OWNER)
        && crate::nui::owns_focus(OWNER)
        && crate::nui::visibility(OWNER, false).is_ok()
        && crate::nui::focus(OWNER, false, false).is_ok()
        && crate::nui::send(OWNER, serde_json::json!({"type":"sixm-directory-park"})).is_ok()
    {
        s.activated = false;
        s.parked = Some(Instant::now());
        s.last = None;
        s.calls.clear();
    } else {
        retire(&mut s);
    }
}
fn retire_parked(keep_warm: bool, age: Duration, has_page: bool) -> bool {
    !has_page || (!keep_warm && age >= WARM_IDLE)
}

/// Returns true only for a live, warmed page that is still hidden.
pub fn idle() -> bool {
    let mut s = state();
    if let Some(at) = s.parked {
        if retire_parked(s.keep_warm, at.elapsed(), crate::nui::has_page(OWNER)) {
            retire(&mut s);
        } else {
            return crate::nui::page_ready(OWNER);
        }
    }
    false
}
pub fn enqueue(route: String, token: u64, payload: Value) {
    let mut s = state();
    if s.activated && s.calls.len() < 12 {
        s.calls.push_back((route, token, payload));
    } else {
        crate::nui::reply(
            OWNER,
            token,
            Err("The server browser is closed or busy.".into()),
        );
    }
}
pub fn calls() -> VecDeque<(String, u64, Value)> {
    std::mem::take(&mut state().calls)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn healthy_preload_survives_quiet_play_but_dead_page_never_lingers() {
        let elapsed = Duration::from_secs(90);
        assert!(!retire_parked(true, elapsed, true));
        assert!(retire_parked(true, elapsed, false));
        assert!(retire_parked(false, elapsed, true));
        assert!(!retire_parked(false, Duration::from_secs(10), true));
    }
}
