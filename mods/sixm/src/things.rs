//! Local observations only. A reference isn't evidence of ownership or wear.
use larp_mod_api::{Args, Guid, Mod, Result4, Tone, game, natives as n};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const UNKNOWN: &str = "couldn't read";
const STEP: Duration = Duration::from_millis(500);
type Lines = [String; 3];

fn describe(g: Option<Guid>) -> String {
    match g {
        None => UNKNOWN.into(),
        Some(Guid::NONE) => "None".into(),
        Some(g) => format!("{:016x},{:016x}", g.low, g.high),
    }
}

fn snapshot(ped: Guid, mut call: impl FnMut(u64, &Args) -> Option<Result4>) -> Lines {
    let who = Args::new().guid(ped);
    let carry = call(n::_GET_FIRST_ENTITY_PED_IS_CARRYING, &who).map(Result4::guid);
    let item = call(n::_GET_ITEM_INTERACTION_ENTITY_FROM_PED, &who.int(0)).map(Result4::guid);
    let hat = call(n::_GET_PED_LAST_DROPPED_HAT, &Args::new().guid(ped)).map(Result4::guid);
    let mut detail = |label: &str, value: Option<Guid>| {
        let mut line = format!("{label}: {}", describe(value));
        if let Some(object) = value.filter(|g| g.is_some()) {
            let args = Args::new().guid(object);
            let model = match call(n::GET_ENTITY_MODEL, &args) {
                Some(r) if r.0[0] != 0 => format!("0x{:016x}", r.0[0]),
                _ => UNKNOWN.into(),
            };
            let parent = describe(call(n::GET_ENTITY_ATTACHED_TO, &args).map(Result4::guid));
            line.push_str(&format!(" model {model} attached to {parent}"));
        }
        line
    };
    [detail("First carried", carry), detail("Interaction", item),
        format!("Last dropped hat: {}", describe(hat))]
}

pub(crate) fn player(m: &Mod) -> Option<Guid> {
    if m.call(n::GET_IS_LOADING_SCREEN_ACTIVE, &Args::new())?.bool() { return None; }
    let ped = game::player_ped(m)?;
    if !crate::world::exists(m, ped) || m.call(n::IS_ENTITY_DEAD, &Args::new().guid(ped))?.bool() {
        return None;
    }
    Some(ped)
}

struct Watch {
    ped: Guid,
    next: Instant,
    end: Instant,
    previous: Lines,
}

impl Watch {
    fn due(&mut self, now: Instant) -> bool {
        if now < self.next || now >= self.end { return false; }
        self.next = now + STEP;
        true
    }

    fn changes(&mut self, current: Lines) -> String {
        let old = std::mem::replace(&mut self.previous, current);
        self.previous.iter().zip(old.iter()).filter_map(|(a,b)| (a != b).then_some(a.as_str()))
            .collect::<Vec<_>>().join("\n")
    }
}

// Commands and sampling run on the game thread. Never hold a lock across a native.
static WATCH: Mutex<Option<Watch>> = Mutex::new(None);

pub fn stop() {
    *WATCH.lock().unwrap() = None;
}

fn duration(words: &[&str]) -> Result<Option<Duration>, String> {
    match words {
        [] => return Ok(None),
        ["watch", s] if s.bytes().all(|c| c.is_ascii_digit()) => {
            if let Ok(seconds @ 1..=60) = s.parse::<u64>() {
                return Ok(Some(Duration::from_secs(seconds)));
            }
        }
        _ => {}
    }
    Err("Use things or things watch <seconds from 1 to 60>".into())
}

pub fn command(m: &Mod, words: &[&str]) -> Result<String, String> {
    let span = duration(words)?;
    stop();
    let ped = player(m).ok_or("couldn't read your player; try again while alive in free play")?;
    let now = Instant::now();
    let previous = snapshot(ped, |h,a| m.call(h,a));
    let answer = previous.join("\n");
    if let Some(span) = span {
        *WATCH.lock().unwrap() = Some(Watch { ped, previous, next: now + STEP, end: now + span });
    }
    Ok(answer)
}

pub fn tick(m: &Mod) {
    let ped = {
        let mut slot = WATCH.lock().unwrap();
        let Some(w) = slot.as_mut() else { return };
        let now = Instant::now();
        if now >= w.end { *slot = None; return; }
        if !w.due(now) { return; }
        w.ped
    };
    if player(m) != Some(ped) {
        stop();
        crate::console::line(m, "Things watch stopped: player changed or couldn't read.", Tone::Warn);
        return;
    }
    let lines = snapshot(ped, |h,a| m.call(h,a));
    let changes = WATCH.lock().unwrap().as_mut().map(|w| w.changes(lines));
    if let Some(text) = changes.filter(|s| !s.is_empty()) {
        m.log(&format!("things: {}", text.replace('\n', "; ")));
        crate::console::line(m, &text, Tone::Value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded() {
        assert_eq!(duration(&[]), Ok(None));
        assert_eq!(duration(&["watch","60"]), Ok(Some(Duration::from_secs(60))));
        for bad in ["0", "61", "-1", "x", "+1", "1.1"] {
            assert!(duration(&["watch",bad]).is_err());
        }
        assert!(duration(&["watch","1","2"]).is_err());
        let now = Instant::now();
        let mut w = Watch { ped: Guid::NONE, next: now + STEP, end: now + STEP * 5,
            previous: ["a".into(),"b".into(),"c".into()] };
        assert!(!w.due(now));
        assert!(w.due(now + STEP * 3));
        assert!(!w.due(now + STEP * 3));
        assert!(!w.due(now + STEP * 5));
        let new = ["a".into(),"B".into(),"c".into()];
        assert_eq!(w.changes(new.clone()), "B");
        assert_eq!(w.changes(new), "");
    }

    #[test]
    fn independent_results_and_slots() {
        let mut calls = 0;
        let lines = snapshot(Guid { low: 7, high: 8 }, |h,a| {
            calls += 1;
            let expected: &[u64] = match h {
                n::_GET_ITEM_INTERACTION_ENTITY_FROM_PED => &[7,8,0],
                n::GET_ENTITY_MODEL | n::GET_ENTITY_ATTACHED_TO => &[9,10],
                _ => &[7,8],
            };
            assert_eq!(a.slots(), expected);
            match h {
                n::_GET_FIRST_ENTITY_PED_IS_CARRYING => None,
                n::_GET_ITEM_INTERACTION_ENTITY_FROM_PED => Some(Result4([9,10,0,0])),
                n::_GET_PED_LAST_DROPPED_HAT => Some(Result4([11,12,0,0])),
                n::GET_ENTITY_MODEL => Some(Result4([1 << 48,0,0,0])),
                n::GET_ENTITY_ATTACHED_TO => Some(Result4([0;4])),
                _ => panic!(),
            }
        });
        assert_eq!(calls, 5);
        assert!(lines[0].ends_with(UNKNOWN));
        assert!(lines[1].contains("0x0001000000000000 attached to None"));
        assert!(lines[2].ends_with("000000000000000b,000000000000000c"));
    }
}
