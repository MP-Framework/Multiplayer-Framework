//! First-party server directory. No remote page can impersonate its callback owner.
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

pub const OWNER: &str = "sixm-system-browser";
const PAGE: &str = "index.html";
const WARM_IDLE: Duration = Duration::from_secs(25);
struct Screen {
    mounted: bool,
    parked: Option<Instant>,
    last: Option<Value>,
    calls: VecDeque<(String, u64, Value)>,
}
static STATE: LazyLock<Mutex<Screen>> = LazyLock::new(|| {
    Mutex::new(Screen {
        mounted: false,
        parked: None,
        last: None,
        calls: VecDeque::new(),
    })
});
fn state() -> std::sync::MutexGuard<'static, Screen> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub enum Visible {
    Waiting,
    Active,
    Released,
    Failed(String),
}

pub fn ready() -> bool {
    let s = state();
    s.mounted && s.parked.is_none() && crate::nui::page_ready(OWNER)
}

pub fn present(payload: Value) -> Visible {
    let mut s = state();
    if s.parked.take().is_some() {
        if !crate::nui::has_page(OWNER) {
            retire(&mut s);
        } else if let Err(error) = crate::nui::focus(OWNER, true, true) {
            return Visible::Failed(error);
        }
    }
    if !s.mounted {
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
        if let Err(error) = crate::nui::mount(OWNER, PAGE, assets) {
            return Visible::Failed(error);
        }
        s.mounted = true;
        if let Err(error) = crate::nui::focus(OWNER, true, true) {
            return Visible::Failed(error);
        }
    }
    if !crate::nui::has_page(OWNER) {
        return Visible::Failed(
            crate::nui::last_error().unwrap_or_else(|| "Browser helper is unavailable.".into()),
        );
    }
    if !crate::nui::owns_focus(OWNER) {
        return Visible::Released;
    }
    if s.last.as_ref() != Some(&payload) {
        if !crate::nui::page_ready(OWNER) && s.last.is_some() {
            return Visible::Waiting;
        }
        // Swap to a large directory only after the page receives all its rows.
        let rows = payload["servers"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if rows.len() <= 48 {
            if let Err(error) = crate::nui::send(OWNER, payload.clone()) {
                return Visible::Failed(error);
            }
        } else {
            let mut meta = payload.clone();
            meta["servers"] = serde_json::json!([]);
            meta["type"] = "sixm-directory-start".into();
            if let Err(error) = crate::nui::send(OWNER, meta) {
                return Visible::Failed(error);
            }
            let total = rows.len().div_ceil(48);
            for (i, batch) in rows.chunks(48).enumerate() {
                let part = serde_json::json!({"type":"sixm-directory-part","servers":batch,"done":i+1==total});
                if let Err(error) = crate::nui::send(OWNER, part) {
                    return Visible::Failed(error);
                }
            }
        }
        s.last = Some(payload);
    }
    if crate::nui::page_ready(OWNER) {
        Visible::Active
    } else {
        Visible::Waiting
    }
}

fn retire(s: &mut Screen) {
    if s.mounted {
        crate::nui::unmount(OWNER);
    }
    s.mounted = false;
    s.parked = None;
    s.last = None;
    s.calls.clear();
}

pub fn hide() {
    retire(&mut state());
}

/// Keep only an already-ready page for a short reopen window. Pending or
/// broken pages, and emergency focus releases, never linger.
pub fn close() {
    let mut s = state();
    if s.mounted
        && s.parked.is_none()
        && crate::nui::page_ready(OWNER)
        && crate::nui::owns_focus(OWNER)
        && crate::nui::focus(OWNER, false, false).is_ok()
        && crate::nui::send(OWNER, serde_json::json!({"type":"sixm-directory-park"})).is_ok()
    {
        s.parked = Some(Instant::now());
        s.last = None;
        s.calls.clear();
    } else {
        retire(&mut s);
    }
}

pub fn idle() {
    let mut s = state();
    if s.parked
        .is_some_and(|at| at.elapsed() >= WARM_IDLE || !crate::nui::has_page(OWNER))
    {
        retire(&mut s);
    }
}

pub fn enqueue(route: String, token: u64, payload: Value) {
    let mut s = state();
    if s.calls.len() < 12 {
        s.calls.push_back((route, token, payload));
    } else {
        crate::nui::reply(OWNER, token, Err("The server browser is busy.".into()));
    }
}
pub fn calls() -> VecDeque<(String, u64, Value)> {
    std::mem::take(&mut state().calls)
}
