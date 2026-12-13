//! Coordinates browser resource generations and focus on the SixM side.

use serde_json::Value;
use std::collections::BTreeMap;

#[cfg(windows)]
mod platform {
    use super::{BTreeMap, Value};
    use crate::nui_browser::{Browser, Event};
    use std::{
        collections::VecDeque,
        io::Write,
        sync::{LazyLock, Mutex},
        time::{Duration, Instant},
    };

    static HOST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sixm-nui-host.exe"));
    static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));
    const MAX_PANES: usize = 8;
    const MAX_PENDING: usize = 16;
    const MAX_CALLBACKS: usize = 128;
    const CALLBACK_TTL: Duration = Duration::from_secs(15);
    const MAX_MESSAGE: usize = 32 * 1024;
    const START_TIMEOUT: Duration = Duration::from_secs(20);

    struct Engine {
        // Browser drops and waits before the containing scratch folder is removed.
        browser: Browser,
        _folder: tempfile::TempDir,
    }

    impl Engine {
        fn start() -> Result<Self, String> {
            if HOST.is_empty() {
                return Err("This build was packaged without the SixM NUI helper.".into());
            }
            let folder = tempfile::Builder::new()
                .prefix("sixm-nui-")
                .tempdir()
                .map_err(|e| format!("Could not prepare the NUI helper: {e}"))?;
            let path = folder.path().join("sixm-nui-host.exe");
            {
                let mut exe = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                    .map_err(|e| format!("Could not create the NUI helper: {e}"))?;
                exe.write_all(HOST)
                    .map_err(|e| format!("Could not extract the NUI helper: {e}"))?;
            }
            let browser = Browser::start(&path)?;
            Ok(Self {
                browser,
                _folder: folder,
            })
        }
    }

    struct Pane {
        generation: u64,
        input_generation: u64,
        mounted_at: Instant,
        ready: bool,
        keep_input: bool,
        wants_visible: bool,
        queued: VecDeque<Value>,
    }

    struct Request {
        resource: String,
        generation: u64,
        host_id: u64,
        received: Instant,
    }

    #[derive(Default)]
    struct State {
        engine: Option<Engine>,
        next_generation: u64,
        next_callback: u64,
        callbacks: BTreeMap<u64, Request>,
        panes: BTreeMap<String, Pane>,
        focus: Option<(String, bool, bool)>,
        controller: crate::controller::Navigation,
        keymap_sent: Option<(u64,u64)>,
        suspended: bool,
        map_hidden: bool,
        mute_pages: bool,
        chat_mask_generation: Option<u64>,
        last_error: Option<String>,
    }

    fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut STATE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()))
    }

    const MUTE_MARKER: &str = "mute-pages";
    fn read_audio(dir: &std::path::Path) -> std::io::Result<bool> {
        dir.join(MUTE_MARKER).try_exists()
    }

    fn save_audio(dir: &std::path::Path, muted: bool) -> std::io::Result<()> {
        let marker = dir.join(MUTE_MARKER);
        if muted {
            std::fs::create_dir_all(dir)?;
            match std::fs::File::create_new(marker) {
                Ok(_) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
                Err(e) => Err(e),
            }
        } else {
            match std::fs::remove_file(marker) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                other => other,
            }
        }
    }

    pub fn load_audio(dir: &std::path::Path) {
        with_state(|s| {
            s.mute_pages = read_audio(dir).unwrap_or_else(|e| {
                s.last_error = Some(format!("Could not read page mute setting: {e}"));
                true
            });
        });
    }

    fn change_audio(current: &mut bool, next: bool) -> bool {
        std::mem::replace(current, next) != next
    }

    #[test]
    fn redundant_unmute_never_requires_runtime_audio_support() {
        let mut current = false;
        let changes = [false, false, true, true, false, false]
            .into_iter().filter(|&next| change_audio(&mut current, next)).collect::<Vec<_>>();
        assert_eq!(changes, [true, false]);
    }

    pub fn mute(dir: &std::path::Path, muted: bool) -> Result<String, String> {
        with_state(|s| {
            save_audio(dir, muted).map_err(|e| format!("Could not save page mute: {e}"))?;
            if change_audio(&mut s.mute_pages, muted)
                && let Some(engine) = &s.engine
                && let Err(e) = engine.browser.audio(muted)
            {
                s.fail(format!("Page audio change failed: {e}"));
                return Err("Preference saved; closed browser after transport failure.".into());
            }
            let choice = if muted { "on" } else { "off" };
            Ok(format!("Page mute preference saved: {choice}. Check nui status for errors."))
        })
    }

    #[test]
    fn page_mute_survives_restart_and_repeated_changes() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        assert!(!read_audio(dir.path())?);
        for muted in [true, true, false, true, false, false] {
            save_audio(dir.path(), muted)?;
            assert_eq!(read_audio(dir.path())?, muted);
        }
        Ok(())
    }

    impl State {
        fn live(&self, resource: &str, generation: u64) -> bool {
            self.panes
                .get(resource)
                .is_some_and(|pane| pane.generation == generation)
        }

        fn drop_pane(&mut self, resource: &str) {
            self.callbacks.retain(|_, req| req.resource != resource);
            if self.panes.remove(resource).is_none() {
                return;
            }
            if self.focus.as_ref().is_some_and(|f| f.0 == resource) {
                self.focus = None;
            }
            if let Some(engine) = self.engine.as_mut()
                && engine.browser.remove(resource).is_err()
            {
                self.fail("Could not detach a browser pane.".into());
            }
            if self.panes.is_empty() {
                self.engine = None;
            }
        }

        fn fail(&mut self, reason: String) {
            self.last_error = Some(reason.chars().take(240).collect());
            self.focus = None;
            self.panes.clear();
            self.callbacks.clear();
            self.engine = None;
        }

        fn force_release_focus(&mut self) {
            // Revoke both input claims without invalidating the browser session,
            // its outstanding replies or any other pane's input.
            if let Some((owner, _, _)) = &self.focus
                && let Some(pane) = self.panes.get_mut(owner)
            {
                self.next_generation = self.next_generation.wrapping_add(1);
                pane.input_generation = self.next_generation;
            }
            self.release_focus();
        }

        fn release_focus(&mut self) {
            if let Some((resource, _, _)) = self.focus.take()
                && let Some(engine) = self.engine.as_mut()
                && let Err(reason) = engine.browser.focus(&resource, false, false)
            {
                self.fail(reason);
            }
        }

        fn chat_mask(&mut self, hidden: bool) {
            let changed = self.map_hidden != hidden;
            self.map_hidden = hidden;
            if hidden && self.focus.as_ref().is_some_and(|f| f.0 == "chat") {
                // The stock resource closes its web composer when it loses focus.
                self.release_focus();
            }
            let Some(p) = self.panes.get("chat") else {
                self.chat_mask_generation = None;
                return;
            };
            if (changed || self.chat_mask_generation != Some(p.generation))
                && let Some(engine) = self.engine.as_ref()
            {
                if let Err(reason) = engine.browser.visibility("chat", !hidden && p.wants_visible) {
                    self.last_error = Some(reason);
                    self.chat_mask_generation = None;
                } else {
                    self.chat_mask_generation = Some(p.generation);
                }
            }
        }

        fn push_focus(&mut self) -> Result<(), String> {
            let Some((resource, keyboard, cursor)) = self.focus.as_ref() else {
                return Ok(());
            };
            if !self.suspended
                && self.panes.get(resource).is_some_and(|pane| pane.ready)
                && let Some(engine) = self.engine.as_mut()
            {
                engine.browser.focus(resource, *keyboard, *cursor)?;
            }
            Ok(())
        }
    }

    pub fn mount(
        resource: &str,
        page: &str,
        assets: BTreeMap<String, Vec<u8>>,
    ) -> Result<(), String> {
        with_state(|s| {
            s.drop_pane(resource);
            let reserved = [crate::directory::OWNER, crate::console_ui::OWNER]
                .into_iter().filter(|&owner| owner != resource && !s.panes.contains_key(owner)).count();
            if s.panes.len() >= MAX_PANES - reserved {
                return Err("SixM's NUI page limit was reached.".into());
            }
            if s.engine.is_none() {
                let engine = Engine::start().inspect_err(|e| s.last_error = Some(e.clone()))?;
                // The helper consumes one ordered queue: apply before any page is mounted.
                if s.mute_pages {
                    engine.browser.audio(true)?;
                }
                s.engine = Some(engine);
                if s.suspended {
                    let result = s.engine.as_mut().unwrap().browser.suspend(true);
                    if let Err(reason) = result {
                        s.fail(reason.clone());
                        return Err(reason);
                    }
                }
            }
            s.next_generation = s.next_generation.wrapping_add(1);
            let generation = s.next_generation;
            let result = s
                .engine
                .as_mut()
                .unwrap()
                .browser
                .mount(resource, generation, page, assets);
            if let Err(reason) = result {
                s.fail(reason.clone());
                return Err(reason);
            }
            s.panes.insert(
                resource.into(),
                Pane {
                    generation,
                    input_generation: generation,
                    mounted_at: Instant::now(),
                    ready: false,
                    keep_input: false,
                    wants_visible: !Browser::staging(resource),
                    queued: VecDeque::new(),
                },
            );
            if resource == "chat" && s.map_hidden { s.chat_mask(true); }
            Ok(())
        })
    }

    pub fn unmount(resource: &str) {
        with_state(|s| s.drop_pane(resource));
    }

    pub fn send(resource: &str, message: Value) -> Result<(), String> {
        if serde_json::to_vec(&message)
            .map_err(|e| e.to_string())?
            .len()
            > MAX_MESSAGE
        {
            return Err("NUI message exceeds 32 KiB.".into());
        }
        with_state(|s| {
            let pane = s
                .panes
                .get_mut(resource)
                .ok_or("No browser page for this resource.")?;
            if !pane.ready {
                if pane.queued.len() >= MAX_PENDING {
                    return Err("NUI page has too many messages waiting to load.".into());
                }
                pane.queued.push_back(message);
                return Ok(());
            }
            s.engine
                .as_mut()
                .ok_or("NUI browser is unavailable.")?
                .browser
                .message(resource, &message)
        })
    }

    pub fn focus(resource: &str, keyboard: bool, cursor: bool) -> Result<(), String> {
        if resource == crate::console_ui::OWNER { return Err("The console uses native input.".into()); }
        with_state(|s| {
            if !s.panes.contains_key(resource) {
                return Err("No browser page for this resource.".into());
            }
            if resource == "chat" && s.map_hidden && (keyboard || cursor) {
                // Accept then immediately relinquish the request. Returning an error
                // would make the stock web chat fall back to native keyboard capture.
                return Ok(());
            }
            if let Some((old, _, _)) = &s.focus {
                if old == crate::directory::OWNER && old != resource {
                    return Err("The SixM server browser has focus.".into());
                }
                if !keyboard && !cursor && old != resource {
                    return Ok(());
                }
                if old != resource || (!keyboard && !cursor) {
                    let result = s
                        .engine
                        .as_mut()
                        .ok_or("NUI browser is unavailable.")?
                        .browser
                        .focus(old, false, false);
                    if let Err(reason) = result {
                        s.fail(reason.clone());
                        return Err(reason);
                    }
                }
            }
            s.focus = (keyboard || cursor).then(|| (resource.to_owned(), keyboard, cursor));
            if let Err(reason) = s.push_focus() {
                s.fail(reason.clone());
                return Err(reason);
            }
            Ok(())
        })
    }

    pub fn keep_input(resource: &str, keep: bool) -> Result<(), String> {
        with_state(|s| {
            s.panes
                .get_mut(resource)
                .ok_or("No browser page for this resource.")?
                .keep_input = keep;
            Ok(())
        })
    }

    pub fn set_suspended(suspended: bool) {
        with_state(|s| {
            if s.suspended == suspended {
                return;
            }
            s.suspended = suspended;
            if let Some(engine) = s.engine.as_mut()
                && let Err(reason) = engine
                    .browser
                    .suspend(suspended)
                    .and_then(|_| s.push_focus())
            {
                s.fail(reason);
            }
        });
    }

    pub fn has_page(resource: &str) -> bool {
        with_state(|s| s.panes.contains_key(resource))
    }
    pub fn input_generation(resource: &str) -> Option<u64> {
        with_state(|s| s.panes.get(resource).map(|p| p.input_generation))
    }
    pub fn focused_input_generation(resource: &str) -> Option<u64> {
        with_state(|s| {
            s.focus.as_ref().filter(|f| f.0 == resource)?;
            s.panes.get(resource).map(|p| p.input_generation)
        })
    }
    pub fn page_ready(resource: &str) -> bool {
        with_state(|s| s.panes.get(resource).is_some_and(|p| p.ready))
    }
    pub fn owns_focus(resource: &str) -> bool {
        with_state(|s| s.focus.as_ref().is_some_and(|f| f.0 == resource))
    }

    pub fn captures_game_input() -> bool {
        with_state(|s| {
            !s.suspended
                && s.focus.as_ref().is_some_and(|(resource, _, _)| {
                    s.panes
                        .get(resource)
                        .is_some_and(|p| !p.keep_input) // focus is reserved even while the page loads
                })
        })
    }

    pub fn controller_tick(m: &larp_mod_api::Mod) {
        let hidden = crate::map_visibility::open();
        with_state(|s| {
            s.chat_mask(hidden);
            let owner = s.focus.as_ref().and_then(|(name, keys, _)| {
                (*keys && !s.suspended && crate::controller::foreground())
                    .then(|| s.panes.get(name)).flatten().filter(|p| p.ready).map(|p| p.generation)
            });
            if let Some(generation)=owner
                && let Some((resource,_,_))=s.focus.as_ref()
                && matches!(resource.as_str(), crate::directory::OWNER | "peds" | "chat" | "roster")
                && let Some(engine)=s.engine.as_mut()
            {
                let token=(generation,crate::keys::epoch());
                if s.keymap_sent!=Some(token)
                    && engine.browser.message(resource,&crate::keys::browser_map(m)).is_ok()
                {s.keymap_sent=Some(token);}
            } else {s.keymap_sent=None;}
            let mapping = crate::keys::nav(m);
            let mut pressed = 0;
            if owner.is_some() {
                for binding in mapping {
                    let bit = crate::keys::pad_primary(binding);
                    if bit != 0 && crate::pad_source::pressed(m, bit) { pressed |= bit; }
                }
            }
            let taps = if owner.is_some() { crate::pad_source::taps(m) } else { 0 };
            if let Some(action) = s.controller.tick_sample(owner, crate::pad_source::sample(m), Instant::now(), mapping, pressed, taps)
                && let Some((resource, _, _)) = s.focus.as_ref()
                && let Some(engine) = s.engine.as_mut()
            {
                let _ = engine.browser.message(resource, &serde_json::json!({
                    "type": "sixm-controller", "action": action
                }));
            }
        });
    }

    pub fn pop_callback() -> Option<(String, String, u64, u64, Value)> {
        with_state(|s| {
            s.callbacks
                .retain(|_, req| req.received.elapsed() < CALLBACK_TTL);
            // A fixed poll budget keeps a busy page from monopolising the game thread.
            for _ in 0..32 {
                let event = s.engine.as_mut()?.browser.poll();
                match event {
                    None => break,
                    Some(Event::Exited { message }) => {
                        s.fail(message);
                        return None;
                    }
                    Some(Event::ReleaseFocus) => s.force_release_focus(),
                    Some(Event::Ready {
                        resource,
                        generation,
                    }) if s.live(&resource, generation) => {
                        let pane = s.panes.get_mut(&resource).unwrap();
                        if pane.ready {
                            continue;
                        }
                        pane.ready = true;
                        let queued = std::mem::take(&mut pane.queued);
                        for message in queued {
                            if let Err(reason) =
                                s.engine.as_mut()?.browser.message(&resource, &message)
                            {
                                s.fail(reason);
                                return None;
                            }
                        }
                        if let Err(reason) = s.push_focus() {
                            s.fail(reason);
                            return None;
                        }
                    }
                    Some(Event::Callback {
                        resource,
                        generation,
                        id,
                        route,
                        data,
                    }) if s.live(&resource, generation) => {
                        if s.callbacks.len() >= MAX_CALLBACKS {
                            let error = serde_json::json!({ "ok": false, "error": "browser callback queue full" });
                            let _ = s
                                .engine
                                .as_mut()?
                                .browser
                                .reply(&resource, generation, id, &error);
                            continue;
                        }
                        s.next_callback = s.next_callback.wrapping_add(1);
                        let token = s.next_callback;
                        s.callbacks.insert(
                            token,
                            Request {
                                resource: resource.clone(),
                                generation,
                                host_id: id,
                                received: Instant::now(),
                            },
                        );
                        let input_generation = s.panes[&resource].input_generation;
                        return Some((resource, route, token, input_generation, data));
                    }
                    Some(Event::Error {
                        resource,
                        generation,
                        message,
                    }) if s.live(&resource, generation) => {
                        s.last_error = Some(message.chars().take(240).collect());
                        s.drop_pane(&resource);
                    }
                    _ => {}
                }
            }
            let expired: Vec<_> = s
                .panes
                .iter()
                .filter(|(_, pane)| !pane.ready && pane.mounted_at.elapsed() >= START_TIMEOUT)
                .map(|(resource, _)| resource.clone())
                .collect();
            for resource in expired {
                s.last_error = Some("The NUI browser did not finish loading a page.".into());
                s.drop_pane(&resource);
            }
            None
        })
    }

    pub fn reply(resource: &str, id: u64, result: Result<Value, String>) {
        with_state(|s| {
            if !s
                .callbacks
                .get(&id)
                .is_some_and(|req| req.resource == resource)
            {
                return;
            }
            let req = s.callbacks.remove(&id).unwrap();
            if s.live(resource, req.generation)
                && req.received.elapsed() < CALLBACK_TTL
                && let Some(engine) = s.engine.as_mut()
            {
                let result = result
                    .unwrap_or_else(|error| serde_json::json!({ "ok": false, "error": error }));
                if let Err(reason) =
                    engine
                        .browser
                        .reply(resource, req.generation, req.host_id, &result)
                {
                    s.last_error = Some(reason.chars().take(240).collect());
                }
            }
        });
    }

    pub fn last_error() -> Option<String> {
        with_state(|s| s.last_error.clone())
    }
    // Called only after startup scripts have queued their initial rectangle.
    // The helper consumes the visibility request after the bounds request.
    pub fn finish_layout(resource: &str) {
        if !Browser::staging(resource) {
            return;
        }
        with_state(|s| {
            let Some(pane) = s.panes.get_mut(resource) else { return };
            if let Some(engine) = &s.engine
                && engine.browser.visibility(resource, true).is_ok()
            {
                pane.wants_visible = true;
            } else {
                s.last_error = Some("Could not reveal resource page.".into());
                s.drop_pane(resource);
            }
        });
    }

    pub fn screen(resource: &str, rect: [i32; 4]) -> Result<(), String> {
        if !Browser::staging(resource) {
            return Err("Page screens disabled or reserved stock page.".into());
        }
        with_state(|s| {
            let pane = s.panes.get(resource).ok_or("No page for this resource.")?;
            let result = s.engine.as_ref().ok_or("Browser host closed.")?
                .browser.screen(resource, pane.generation, rect);
            // Rejecting bad dimensions after startup preserves the old rectangle.
            // Never fall back to fullscreen on failed startup or transport loss.
            if result.is_err() && (!pane.wants_visible || Browser::valid_screen(rect)) {
                s.drop_pane(resource);
            }
            result
        })
    }

    pub fn visibility(resource: &str, visible: bool) -> Result<(), String> {
        with_state(|s| {
            let pane = s.panes.get_mut(resource).ok_or("No page to show.")?;
            pane.wants_visible = visible;
            let visible = visible && !(s.map_hidden && resource == "chat");
            s.engine
                .as_mut()
                .ok_or("Browser host closed.")?
                .browser
                .visibility(resource, visible)
        })
    }

    pub fn status() -> String {
        with_state(|s| {
            let ready = s.panes.values().filter(|p| p.ready).count();
            let owner = s.focus.as_ref().map(|f| f.0.as_str()).unwrap_or("none");
            let mut out = format!(
                "NUI: {ready}/{} pages ready; focus: {owner}; paused: {}",
                s.panes.len(),
                s.suspended
            );
            out.push_str(if s.mute_pages {
                "\nPage mute requested; unsupported pages are blocked."
            } else {
                "\nPage mute off."
            });
            if HOST.is_empty() {
                out.push_str("\nThis build lacks the embedded NUI helper.");
            }
            if s.engine.as_ref().is_some_and(|e| e.browser.directory_is_composed()) {
                out.push_str("\nF7 browser: single-window composition");
            }
            if let Some(reason) = &s.last_error {
                out.push_str("\nLast NUI error: ");
                out.push_str(reason);
            }
            out
        })
    }

    pub fn release_focus() {
        with_state(State::force_release_focus);
    }

    #[cfg(test)]
    #[test]
    fn forced_release_keeps_the_page_but_retires_its_input_generation() {
        let mut s = State::default();
        for (name, generation) in [("editor", 1), ("other", 2)] {
            s.panes.insert(name.into(), Pane {
                generation,
                input_generation: generation,
                mounted_at: Instant::now(),
                ready: true,
                keep_input: false,
                wants_visible: true,
                queued: VecDeque::new(),
            });
        }
        s.next_generation = 2;
        s.focus = Some(("editor".into(), true, false));
        s.force_release_focus();
        assert!(s.focus.is_none());
        assert!(s.live("editor", 1));
        assert_eq!(s.panes["editor"].input_generation, 3);
        assert_eq!(s.panes["other"].input_generation, 2);
        s.force_release_focus(); // No current owner.
        assert_eq!(s.panes["editor"].input_generation, 3);
    }

    pub fn shutdown() {
        with_state(|s| *s = State::default());
    }
}

#[cfg(not(windows))]
mod platform {
    use super::{BTreeMap, Value};
    const UNSUPPORTED: &str = "SixM's browser backend is only available on Windows.";
    pub fn mount(_: &str, _: &str, _: BTreeMap<String, Vec<u8>>) -> Result<(), String> {
        Err(UNSUPPORTED.into())
    }
    pub fn send(_: &str, _: Value) -> Result<(), String> {
        Err(UNSUPPORTED.into())
    }
    pub fn focus(_: &str, _: bool, _: bool) -> Result<(), String> {
        Err(UNSUPPORTED.into())
    }
    pub fn keep_input(_: &str, _: bool) -> Result<(), String> {
        Err(UNSUPPORTED.into())
    }

    pub fn has_page(_: &str) -> bool {
        false
    }
    pub fn input_generation(_: &str) -> Option<u64> {
        None
    }
    pub fn focused_input_generation(_: &str) -> Option<u64> {
        None
    }
    pub fn page_ready(_: &str) -> bool {
        false
    }
    pub fn owns_focus(_: &str) -> bool {
        false
    }
    pub fn captures_game_input() -> bool {
        false
    }
    pub fn controller_tick(_: &larp_mod_api::Mod) {}
    pub fn pop_callback() -> Option<(String, String, u64, u64, Value)> {
        None
    }
    pub fn reply(_: &str, _: u64, _: Result<Value, String>) {}
    pub fn unmount(_: &str) {}
    pub fn set_suspended(_: bool) {}
    pub fn last_error() -> Option<String> {
        None
    }
    pub fn finish_layout(_: &str) {}
    pub fn screen(_: &str, _: [i32; 4]) -> Result<(), String> {
        Err(UNSUPPORTED.into())
    }
    pub fn visibility(_: &str, _: bool) -> Result<(), String> {
        Err(UNSUPPORTED.into())
    }
    pub fn status() -> String {
        UNSUPPORTED.into()
    }
    pub fn release_focus() {}
    pub fn shutdown() {}
}

pub(crate) use platform::*;
