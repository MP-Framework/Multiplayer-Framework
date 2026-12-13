//! Opt-in, one worker. Neither pipe I/O nor the shutdown join holds STATE.
use larp_mod_api::Mod;
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};
const APP: &str = "1581703760181469318";
const LIMIT: usize = 16 * 1024;
const SHORT: Duration = Duration::from_millis(250);
const GAP: Duration = Duration::from_secs(15);
const PREF: &str = "discord.txt";
fn configured(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())
}
pub fn available() -> bool {
    cfg!(windows) && configured(APP)
}
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

#[derive(Default)]
struct State {
    on: bool,
    clear: bool,
    stop: bool,
}
static MODE: AtomicU8 = AtomicU8::new(0);
/// When what is shown began, in seconds since 1970; 0: not known yet.
static SINCE: AtomicU64 = AtomicU64::new(0);
pub fn sample(joined: bool, story: bool) {
    let mode = if joined { 2 } else { u8::from(story) };
    if SINCE.load(Ordering::Relaxed) == 0 || MODE.load(Ordering::Relaxed) != mode {
        let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs());
        SINCE.store(now, Ordering::Relaxed);
        MODE.store(mode, Ordering::Relaxed);
    }
}
/// Fixed words and how long, never which server.
fn activity(mode: u8, since: u64) -> Value {
    let details = match mode {
        0 => "In the menus",
        1 => "Story mode",
        _ => "Playing online",
    };
    if since == 0 { json!({"details":details}) } else { json!({"details":details,"timestamps":{"start":since}}) }
}

static STATE: std::sync::LazyLock<Mutex<State>> = std::sync::LazyLock::new(Default::default);
static WORKER: Mutex<Option<thread::JoinHandle<()>>> = Mutex::new(None);
fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}
pub fn preferences() -> Option<bool> {
    available().then(|| state().on)
}
pub fn start(m: &Mod) {
    if !available() {
        return;
    }
    let pref = std::fs::read_to_string(m.data_dir().join(PREF)).unwrap_or_default();
    *state() = State { on: pref == "on", ..Default::default() };
    let worker = thread::Builder::new().name("sixm-presence".into()).spawn(|| run(&STATE, pipe)).ok();
    *WORKER.lock().unwrap() = worker;
    m.on_unload(|| {
        state().stop = true;
        if let Some(t) = WORKER.lock().unwrap().take() {
            t.thread().unpark();
            let _ = t.join();
        }
    });
}
pub fn save(m: &Mod, on: bool) -> Result<String, String> {
    let worker = WORKER.lock().unwrap();
    let pref = if on { "on" } else { "off" };
    let saved = std::fs::create_dir_all(m.data_dir()).and_then(|_| std::fs::write(m.data_dir().join(PREF), pref));
    let mut s = state();
    s.clear = s.clear || !on || saved.is_err();
    s.on = on && saved.is_ok();
    if let Some(t) = worker.as_ref() {
        t.thread().unpark()
    }
    if saved.is_err() {
        return Err("Discord off for now. Couldn't save. Check before restarting.".into());
    }
    if on && worker.is_none() {
        return Err("Saved. Restart SixM to try Discord again.".into());
    }
    Ok(if on { "Discord sharing on." } else { "Discord sharing off." }.into())
}
/// Discord's pipe, whose reads and writes return at once.
struct Pipe(std::fs::File);
impl Read for Pipe {
    #[cfg(windows)]
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        use std::os::windows::io::AsRawHandle;
        // Asked first: a read of an empty pipe comes back as a closed one
        // (`File` takes ERROR_NO_DATA for the end).
        let (mut ready, none) = (0, std::ptr::null_mut::<std::ffi::c_void>());
        // SAFETY: our own open handle; only the count is written.
        let open = unsafe {
            windows_sys::Win32::System::Pipes::PeekNamedPipe(self.0.as_raw_handle(), none, 0, none.cast(), &mut ready, none.cast())
        };
        if open != 0 && ready == 0 {
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        self.0.read(buf)
    }
    #[cfg(not(windows))]
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}
impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn pipe(i: u8) -> Option<Pipe> {
    open(&format!(r"\\.\pipe\discord-ipc-{i}"))
}
#[cfg(windows)]
fn open(name: &str) -> Option<Pipe> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::System::Pipes::{PIPE_NOWAIT, SetNamedPipeHandleState};
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(0) // SECURITY_ANONYMOUS; OpenOptionsExt adds SECURITY_SQOS_PRESENT.
        .open(name)
        .ok()?;
    // SAFETY: live, owned handle; byte reads and immediate returns for reads AND writes.
    let ok = unsafe { SetNamedPipeHandleState(file.as_raw_handle(), &PIPE_NOWAIT, std::ptr::null(), std::ptr::null()) };
    (ok != 0).then_some(Pipe(file))
}
#[cfg(not(windows))]
fn open(_: &str) -> Option<Pipe> {
    None
}
fn send(p: &mut impl Write, op: u32, data: &[u8]) -> Option<()> {
    let frame = [&op.to_le_bytes()[..], &(data.len() as u32).to_le_bytes(), data].concat();
    let mut rest = frame.as_slice();
    let deadline = Instant::now() + SHORT;
    while !rest.is_empty() {
        if Instant::now() >= deadline {
            return None;
        }
        match p.write(rest).ok()? {
            0 => thread::sleep(Duration::from_millis(5)),
            n => rest = &rest[n..],
        }
    }
    Some(())
}
fn set(p: &mut impl Write, a: Value, nonce: &mut u64) -> Option<()> {
    *nonce += 1;
    let msg = json!({"cmd":"SET_ACTIVITY","args":{"pid":std::process::id(),"activity":a},"nonce":nonce.to_string()});
    send(p, 1, msg.to_string().as_bytes())
}
#[derive(Default)]
struct Pace {
    next: Option<Instant>,
    nonce: u64,
    retry: u64,
}
fn session(p: &mut (impl Read + Write), state: &Mutex<State>, pace: &mut Pace) -> Option<()> {
    send(p, 0, json!({"v":1,"client_id":APP}).to_string().as_bytes())?;
    let mut ready = false;
    let mut ack = None;
    let mut last = Value::Null;
    let mut frame = vec![0; 8];
    let mut got = 0;
    let mut deadline = Some(Instant::now() + Duration::from_secs(3));
    loop {
        let exit = {
            let s = state.lock().ok()?;
            s.stop || !s.on || s.clear
        };
        if exit {
            if !last.is_null() {
                set(p, Value::Null, &mut pace.nonce)?;
            }
            return Some(());
        }
        let activity = activity(MODE.load(Ordering::Relaxed), SINCE.load(Ordering::Relaxed));
        let at = Instant::now();
        if ack.is_some_and(|d| at >= d) {
            return None;
        }
        if deadline.is_some_and(|d| at >= d) {
            return None;
        }
        if ready && last != activity && pace.next.is_none_or(|d| at >= d) {
            set(p, activity.clone(), &mut pace.nonce)?;
            ack = Some(Instant::now() + Duration::from_secs(3));
            last = activity;
            pace.next = Some(Instant::now() + GAP);
        }
        match p.read(&mut frame[got..]) {
            Ok(0) => return None,
            Ok(n) => got += n,
            Err(e) if e.raw_os_error() == Some(232) || e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::park_timeout(Duration::from_millis(50));
                continue;
            }
            _ => return None,
        }
        deadline.get_or_insert(at + SHORT);
        if got < 8 {
            continue;
        }
        let op = u32::from_le_bytes(frame[..4].try_into().ok()?);
        let len = u32::from_le_bytes(frame[4..8].try_into().ok()?) as usize;
        if len > LIMIT {
            return None;
        }
        frame.resize(8 + len, 0);
        if got < frame.len() {
            continue;
        }
        match op {
            3 => send(p, 4, &frame[8..])?,
            1 => {
                let msg: Value = serde_json::from_slice(&frame[8..]).ok()?;
                if msg["evt"] == "ERROR" {
                    return None;
                }
                if ready && msg["cmd"] == "SET_ACTIVITY" && msg["nonce"] == pace.nonce.to_string() {
                    ack = None;
                } else if !ready {
                    if msg["evt"] != "READY" || msg["cmd"] != "DISPATCH" {
                        return None;
                    }
                    ready = true;
                }
            }
            4 => (),
            _ => return None, // CLOSE or unsupported
        }
        frame.truncate(8);
        got = 0;
        if ready {
            deadline = None;
        }
    }
}
fn run<P: Read + Write>(state: &Mutex<State>, open: impl Fn(u8) -> Option<P>) {
    let mut pace = Pace::default();
    let mut index = 0;
    let mut retry = Instant::now();
    loop {
        let on = {
            let Ok(mut s) = state.lock() else { return };
            if s.stop {
                return;
            }
            if !s.on || s.clear {
                retry = Instant::now();
                pace.retry = 0;
            }
            s.clear = false;
            s.on
        };
        if !on {
            thread::park();
            continue;
        }
        if let Some(delay) = retry.checked_duration_since(Instant::now()) {
            thread::park_timeout(delay);
            continue;
        }
        let began = Instant::now();
        for _ in 0..10 {
            let i = index;
            index = (index + 1) % 10;
            if let Some(mut p) = open(i) {
                let _ = session(&mut p, state, &mut pace);
                break;
            }
        }
        if began.elapsed() >= GAP {
            pace.retry = 0;
        }
        pace.retry = (pace.retry * 2).clamp(1, 60);
        retry = Instant::now() + Duration::from_secs(pace.retry);
    }
}
#[cfg(test)]
mod tests {
    use {
        super::*,
        std::io::{self, Cursor},
    };
    const READY: &[u8] = br#"{"cmd":"DISPATCH","evt":"READY"}"#;
    // Scripted, fragmented byte pipe. Never opens a Windows pipe.
    #[derive(Default)]
    struct Fake<'a> {
        switch: Option<&'a Mutex<State>>,
        input: Cursor<Vec<u8>>,
        out: Vec<u8>,
        hang: Option<std::sync::mpsc::Sender<()>>,
        stalled_write: bool,
    }
    impl Read for Fake<'_> {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            if self.input.position() as usize == self.input.get_ref().len()
                && let Some(s) = self.switch
            {
                s.lock().unwrap().on = false;
                return Err(io::ErrorKind::WouldBlock.into());
            }
            if let Some(tx) = &self.hang {
                let _ = tx.send(());
                return Err(io::Error::from_raw_os_error(232));
            }
            self.input.read(&mut b[..1])
        }
    }
    impl Write for Fake<'_> {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            if self.stalled_write {
                return Ok(0);
            }
            self.out.push(b[0]);
            Ok(1)
        }
        fn flush(&mut self) -> io::Result<()> {
            unreachable!()
        }
    }
    fn enabled() -> Mutex<State> {
        Mutex::new(State { on: true, ..Default::default() })
    }
    fn frames(mut b: &[u8]) -> Vec<(u32, Value)> {
        let mut result = Vec::new();
        while !b.is_empty() {
            let op = u32::from_le_bytes(b[..4].try_into().unwrap());
            let n = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
            result.push((op, serde_json::from_slice(&b[8..8 + n]).unwrap()));
            b = &b[8 + n..];
        }
        result
    }
    #[test]
    fn handshake_ping_close_and_reconnect_limit() {
        let mut p = Fake::default();
        for (op, b) in [(1, READY), (3, b"{}".as_slice()), (2, b"{}".as_slice())] {
            send(p.input.get_mut(), op, b).unwrap();
        }
        let mut pace = Pace::default();
        assert!(session(&mut p, &enabled(), &mut pace).is_none());
        let sent = frames(&p.out);
        assert_eq!(sent[0], (0, json!({"client_id":APP,"v":1})));
        assert_eq!(sent[1].1["args"]["activity"]["details"], "In the menus");
        assert_eq!(sent[2], (4, json!({})));
        p.out.clear();
        p.input.set_position(0);
        assert!(session(&mut p, &enabled(), &mut pace).is_none());
        assert_eq!(frames(&p.out).len(), 2);
    }
    #[test]
    fn invalid_incomplete_and_stalled() {
        for b in [
            vec![1, 0],
            vec![1, 0, 0, 0, 255, 255, 255, 255],
            vec![1, 0, 0, 0, 4, 0, 0, 0, 1],
            vec![1, 0, 0, 0, 1, 0, 0, 0, 0],
        ] {
            let mut p = Fake { input: Cursor::new(b), ..Default::default() };
            assert!(session(&mut p, &enabled(), &mut Pace::default()).is_none());
            assert_eq!(frames(&p.out).len(), 1);
        }
        assert!(send(&mut Fake { stalled_write: true, ..Default::default() }, 0, b"{}").is_none());
    }
    #[test]
    fn off_clears_and_hung_read_joins() {
        let s = enabled();
        let mut p = Fake { switch: Some(&s), ..Default::default() };
        send(p.input.get_mut(), 1, READY).unwrap();
        session(&mut p, &s, &mut Pace::default()).unwrap();
        assert_eq!(frames(&p.out)[2].1["args"]["activity"], Value::Null);
        let s = enabled();
        thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            let control = &s;
            let t = scope.spawn(move || run(control, |_| Some(Fake { hang: Some(tx.clone()), ..Default::default() })));
            rx.recv_timeout(Duration::from_secs(1)).unwrap();
            let at = Instant::now();
            s.lock().unwrap().stop = true;
            t.thread().unpark();
            t.join().unwrap();
            assert!(at.elapsed() < Duration::from_secs(2));
        });
    }
    #[test]
    fn privacy() {
        assert!(!configured(""));
        assert_eq!(activity(2, 0), json!({"details":"Playing online"}));
        assert_eq!(activity(1, 7), json!({"details":"Story mode","timestamps":{"start":7}}));
    }
    /// A real pipe, served slowly: waiting for an answer is not the end.
    #[cfg(windows)]
    #[test]
    fn a_slow_discord_on_a_real_pipe() {
        use std::os::windows::io::FromRawHandle;
        use windows_sys::Win32::System::Pipes::CreateNamedPipeW;
        let name = format!(r"\\.\pipe\sixm-test-{}", std::process::id());
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: a zero-ended name; both ways (3), bytes and waiting (0), one instance.
        let server = unsafe { CreateNamedPipeW(wide.as_ptr(), 3, 0, 1, 4096, 4096, 0, std::ptr::null()) };
        assert!(server as isize != -1);
        // SAFETY: the handle just made, owned from here.
        let server = unsafe { std::fs::File::from_raw_handle(server) };
        let mut ours = open(&name).unwrap();
        let s = enabled();
        thread::scope(|scope| {
            let state = &s;
            let client = scope.spawn(move || session(&mut ours, state, &mut Pace::default()));
            let next = || {
                let mut head = [0; 8];
                (&server).read_exact(&mut head).unwrap();
                let mut body = vec![0; u32::from_le_bytes(head[4..].try_into().unwrap()) as usize];
                (&server).read_exact(&mut body).unwrap();
                serde_json::from_slice::<Value>(&body).unwrap()
            };
            assert_eq!(next()["client_id"], APP);
            thread::sleep(Duration::from_millis(300));
            send(&mut &server, 1, READY).unwrap();
            let shown = next();
            assert!(shown["args"]["activity"]["details"].is_string());
            send(&mut &server, 1, json!({"cmd":"SET_ACTIVITY","nonce":shown["nonce"]}).to_string().as_bytes()).unwrap();
            thread::sleep(Duration::from_millis(300));
            assert!(!client.is_finished(), "a quiet Discord is not a closed one");
            s.lock().unwrap().on = false;
            assert_eq!(next()["args"]["activity"], Value::Null);
            assert!(client.join().unwrap().is_some());
        });
    }
}
