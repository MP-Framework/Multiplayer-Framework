//! Which microphone voice chat uses: Windows' default, or the one the player
//! chose in the settings. Kept by Windows' own id for it, and by its name
//! for one plugged into another port. Names are only shown on the player's
//! own screen: never logged or sent.
use larp_mod_api::Mod;
use std::{
    io,
    path::Path,
    sync::{Mutex, mpsc::{self, SyncSender}},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Microphone {
    pub id: String,
    pub name: String,
}

const FILE: &str = "voice-microphone.json";
/// While the settings are open, how often Windows is asked again.
const LOOK_EVERY: Duration = Duration::from_secs(2);

struct State {
    chosen: Option<Microphone>,
    /// Those connected; none before the first look.
    found: Option<Vec<Microphone>>,
    asked: Option<Instant>,
    /// Asks Windows off the game's thread; one thread, until the unload.
    worker: Option<(SyncSender<()>, JoinHandle<()>)>,
}

static STATE: Mutex<State> = Mutex::new(State { chosen: None, found: None, asked: None, worker: None });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where the microphone chosen is in `found`: by its id, or by its name if
/// only one has it.
pub fn matching(chosen: &Microphone, found: &[Microphone]) -> Option<usize> {
    found.iter().position(|m| m.id == chosen.id).or_else(|| {
        let mut named = found.iter().enumerate().filter(|(_, m)| m.name == chosen.name);
        named.next().filter(|_| named.next().is_none()).map(|(i, _)| i)
    })
}

/// The microphone chosen; none is Windows' default.
pub fn chosen() -> Option<Microphone> {
    state().chosen.clone()
}

/// The microphones connected as last seen, and has them looked up again.
pub fn connected() -> Option<Vec<Microphone>> {
    let mut s = state();
    if s.asked.is_none_or(|at| at.elapsed() >= LOOK_EVERY) {
        s.asked = Some(Instant::now());
        if s.worker.as_ref().is_none_or(|(_, t)| t.is_finished()) {
            let (ask, asked) = mpsc::sync_channel(1);
            s.worker = thread::Builder::new()
                .name("sixm-microphones".into())
                .spawn(move || {
                    while asked.recv().is_ok() {
                        let found = look();
                        state().found = Some(found);
                    }
                })
                .ok()
                .map(|t| (ask, t));
        }
        if let Some((ask, _)) = &s.worker {
            let _ = ask.try_send(());
        }
    }
    s.found.clone()
}

/// Saves the choice; voice opens it the next time the player talks.
pub fn choose(m: &Mod, microphone: Option<Microphone>) -> Result<(), String> {
    save(&m.data_dir(), microphone.as_ref()).map_err(|err| format!("Could not save the microphone: {err}"))?;
    state().chosen = microphone;
    Ok(())
}

fn save(data: &Path, microphone: Option<&Microphone>) -> io::Result<()> {
    let file = data.join(FILE);
    let Some(m) = microphone else {
        return match std::fs::remove_file(file) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        };
    };
    std::fs::create_dir_all(data)?;
    let staging = data.join(format!("voice-microphone-{}.tmp", std::process::id()));
    std::fs::write(&staging, serde_json::json!({"id": m.id, "name": m.name}).to_string())?;
    std::fs::rename(staging, file)
}

/// The choice saved; a file that can't be read is Windows' default.
fn load(data: &Path) -> Option<Microphone> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(data.join(FILE)).ok()?).ok()?;
    let text = |key: &str| v[key].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    Some(Microphone { id: text("id")?, name: text("name")? })
}

pub fn start(m: &Mod) {
    state().chosen = load(&m.data_dir());
}

/// Ends the thread before this DLL goes.
pub fn stop() {
    let worker = state().worker.take();
    if let Some((ask, thread)) = worker {
        drop(ask);
        let _ = thread.join();
    }
}

#[cfg(windows)]
mod devices {
    use super::{Microphone, matching};
    use cpal::{Device, traits::{DeviceTrait, HostTrait}};

    fn id(d: &Device) -> Option<String> {
        d.id().ok().map(|id| id.1)
    }

    /// The name Windows shows, with the device in it ("Microphone (USB
    /// Headset)"): the short one is the same for most of them. The library
    /// panics if a device's properties can't be opened.
    fn microphone(d: &Device) -> Option<Microphone> {
        let about = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.description())).ok()?.ok()?;
        let name = about.extended().first().map_or(about.name(), String::as_str).trim().to_owned();
        Some(Microphone { id: id(d)?, name })
    }

    pub fn look() -> Vec<Microphone> {
        let Ok(all) = cpal::default_host().input_devices() else { return Vec::new() };
        let mut found: Vec<Microphone> = all.filter_map(|d| microphone(&d)).collect();
        found.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        found
    }

    /// The device to record from: the one chosen, or Windows' default if
    /// none is or it isn't connected.
    pub fn device() -> Option<Device> {
        let host = cpal::default_host();
        super::chosen()
            .and_then(|chosen| {
                let mut all: Vec<Device> = host.input_devices().ok()?.collect();
                let at = all.iter().position(|d| id(d).as_ref() == Some(&chosen.id)).or_else(|| {
                    let (places, found): (Vec<usize>, Vec<Microphone>) =
                        all.iter().enumerate().filter_map(|(i, d)| Some((i, microphone(d)?))).unzip();
                    matching(&chosen, &found).map(|i| places[i])
                })?;
                Some(all.swap_remove(at))
            })
            .or_else(|| host.default_input_device())
    }
}
#[cfg(windows)]
pub use devices::device;
#[cfg(windows)]
use devices::look;
#[cfg(not(windows))]
fn look() -> Vec<Microphone> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mic(id: &str, name: &str) -> Microphone {
        Microphone { id: id.into(), name: name.into() }
    }

    #[test]
    fn the_chosen_one_is_found_by_id_then_by_a_name_only_it_has() {
        let found = [mic("a", "Headset"), mic("b", "Webcam"), mic("c", "Webcam")];
        assert_eq!(matching(&mic("c", "Webcam"), &found), Some(2));
        // Plugged into another port: a new id, the same name.
        assert_eq!(matching(&mic("old", "Headset"), &found), Some(0));
        // Two with that name: neither is guessed.
        assert_eq!(matching(&mic("old", "Webcam"), &found), None);
        assert_eq!(matching(&mic("old", "Desk"), &found), None);
    }

    #[test]
    fn the_choice_is_kept_and_the_default_forgets_it() -> io::Result<()> {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("sixm-microphone-{}-{nonce}", std::process::id()));
        assert_eq!(load(&dir), None);
        save(&dir, None)?;
        let one = mic("{0.0.1}.{id}", "Mikrofon (Ger\u{e4}t \"2\")");
        save(&dir, Some(&one))?;
        assert_eq!(load(&dir), Some(one));
        std::fs::write(dir.join(FILE), "{\"id\":3}")?;
        assert_eq!(load(&dir), None);
        save(&dir, None)?;
        assert!(!dir.join(FILE).exists());
        std::fs::remove_dir_all(dir)
    }
}
