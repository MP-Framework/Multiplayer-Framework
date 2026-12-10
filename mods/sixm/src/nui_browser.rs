//! Mod endpoint: an owned helper process renders the UI; no WebView/COM callbacks survive mod unload.
#[path = "../../../crates/sixm-nui-host/src/wire.rs"]
mod wire;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::os::windows::process::CommandExt;
use std::{
    collections::BTreeMap,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender, TrySendError},
    thread::{self, JoinHandle},
};

#[derive(Debug)]
pub enum Event {
    ReleaseFocus,
    Ready {
        resource: String,
        generation: u64,
    },
    Callback {
        resource: String,
        generation: u64,
        id: u64,
        route: String,
        data: Value,
    },
    Error {
        resource: String,
        generation: u64,
        message: String,
    },
    Exited {
        message: String,
    },
}

pub struct Browser {
    child: Child,
    tx: Option<SyncSender<Value>>,
    rx: Receiver<Event>,
    threads: Vec<JoinHandle<()>>,
    exited: bool,
}
impl Browser {
    pub fn start(exe: &Path) -> Result<Self, String> {
        if !exe.is_absolute() || !exe.is_file() {
            return Err("verified NUI helper missing".into());
        }
        let mut child = Command::new(exe)
            .arg("--game-pid")
            .arg(std::process::id().to_string())
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut out = child.stdout.take().expect("stdout piped");
        let mut input = child.stdin.take().expect("stdin piped");
        let (tx, commands) = mpsc::sync_channel::<Value>(32);
        let (events, rx) = mpsc::sync_channel(128);
        let writer = thread::spawn(move || {
            while let Ok(v) = commands.recv() {
                if wire::write_frame(&mut input, &v, wire::MAX_FRAME).is_err() {
                    break;
                }
            }
        });
        let reader = thread::spawn(move || {
            while let Ok(v) = wire::read_frame(&mut out, wire::MAX_EVENT) {
                let Some(kind) = v["op"].as_str() else {
                    continue;
                };
                let resource = v["name"].as_str().unwrap_or("").to_owned();
                let generation = v["gen"].as_u64().unwrap_or(0);
                let ev = match kind {
                    "fatal" => Event::Exited {
                        message: v["message"]
                            .as_str()
                            .unwrap_or("Browser helper could not start")
                            .to_owned(),
                    },
                    "release_focus" => Event::ReleaseFocus,
                    "ready" => Event::Ready {
                        resource,
                        generation,
                    },
                    "call" => {
                        let (Some(id), Some(route)) = (v["id"].as_u64(), v["route"].as_str())
                        else {
                            continue;
                        };
                        if !wire::route_ok(route) {
                            continue;
                        }
                        Event::Callback {
                            resource,
                            generation,
                            id,
                            route: route.to_owned(),
                            data: v["data"].clone(),
                        }
                    }
                    "error" => Event::Error {
                        resource,
                        generation,
                        message: v["message"].as_str().unwrap_or("browser error").to_owned(),
                    },
                    _ => continue,
                };
                if events.send(ev).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            tx: Some(tx),
            rx,
            threads: vec![writer, reader],
            exited: false,
        })
    }
    fn send(&self, v: Value) -> Result<(), String> {
        self.tx
            .as_ref()
            .ok_or("browser closed")?
            .try_send(v)
            .map_err(|e| match e {
                TrySendError::Full(_) => "browser queue full".into(),
                _ => "browser closed".into(),
            })
    }
    pub fn mount(
        &self,
        name: &str,
        generation: u64,
        entry: &str,
        files: BTreeMap<String, Vec<u8>>,
    ) -> Result<(), String> {
        if !wire::name_ok(name)
            || !wire::path_ok(entry)
            || !files.contains_key(entry)
            || files.len() > 512
            || files.keys().any(|k| !wire::path_ok(k))
            || files.values().map(Vec::len).sum::<usize>() > 8 * 1024 * 1024
        {
            return Err("invalid or oversized NUI asset bundle".into());
        }
        let files = files
            .into_iter()
            .map(|(k, v)| (k, STANDARD.encode(v)))
            .collect::<BTreeMap<_, _>>();
        self.send(json!({"op":"mount","name":name,"hidden":name == crate::directory::OWNER,"gen":generation,"entry":entry,"files":files}))
    }
    pub fn remove(&self, name: &str) -> Result<(), String> {
        self.send(json!({"op":"remove","name":name}))
    }
    pub fn message(&self, name: &str, data: &Value) -> Result<(), String> {
        if data.to_string().len() > 32768 {
            return Err("message too large".into());
        }
        self.send(json!({"op":"msg","name":name,"data":data}))
    }
    pub fn focus(&self, name: &str, keyboard: bool, cursor: bool) -> Result<(), String> {
        self.send(json!({"op":"focus","name":name,"key":keyboard,"cursor":cursor}))
    }
    pub fn visibility(&self, name: &str, visible: bool) -> Result<(), String> {
        self.send(json!({"op":"visibility","name":name,"value":visible}))
    }
    pub fn suspend(&self, value: bool) -> Result<(), String> {
        self.send(json!({"op":"suspend","value":value}))
    }
    pub fn reply(&self, name: &str, generation: u64, id: u64, data: &Value) -> Result<(), String> {
        if data.to_string().len() > 32768 {
            return Err("reply too large".into());
        }
        self.send(json!({"op":"reply","name":name,"gen":generation,"id":id,"data":data}))
    }
    pub fn poll(&mut self) -> Option<Event> {
        if let Ok(ev) = self.rx.try_recv() {
            return Some(ev);
        }
        if !self.exited && self.child.try_wait().map_or(true, |s| s.is_some()) {
            self.exited = true;
            return Some(Event::Exited {
                message: "NUI browser host exited".into(),
            });
        }
        None
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.tx.take();
        let (_, discard) = mpsc::sync_channel(1);
        drop(std::mem::replace(&mut self.rx, discard));
        let _ = self.child.kill();
        let _ = self.child.wait();
        for th in self.threads.drain(..) {
            let _ = th.join();
        }
    }
}
