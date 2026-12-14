//! Session-only trial. The tick hands off a latest value, not a queue. Only the
//! worker touches the exclusive device; authority is the existing drive epoch.
use super::*;
use sixm_egui::egui;
use std::{
    ffi::c_void,
    sync::atomic::AtomicI32,
    thread::{self, JoinHandle},
};

// How long a push lasts without a new one (matches direct.c). The game often
// needs 30 to 60 ms a frame; shorter than that would start from zero each time.
const EFFECT: u64 = 100;
const BUDGET: u64 = 200;
const GUARD: u64 = 20;
const CHECK: i32 = 500;
const START: i32 = 1000;
const CAP: i32 = 2500;
const WAITING: u8 = 1;
const RUNNING: u8 = 2;
const FAILED: u8 = 3;
const SPRING: u8 = 4;
const RESTORE: u8 = 5;
static MODE: AtomicU8 = AtomicU8::new(0);
static OWNER: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static LOST_FOCUS: AtomicBool = AtomicBool::new(false);
static PAUSE: AtomicU64 = AtomicU64::new(0);
static SLOT: Mutex<Option<Packet>> = Mutex::new(None);
static LIMIT_REQUEST: AtomicI32 = AtomicI32::new(START);
static CLOSED: AtomicBool = AtomicBool::new(false);
static SENT: AtomicI32 = AtomicI32::new(0);
static WHY: AtomicU8 = AtomicU8::new(0);
const RESTLESS: u8 = 1;
const NO_MOVE: u8 = 2;
const UNCLEAR: u8 = 3;
const DISAGREE: u8 = 4;
const SILENT: u8 = 5;
const RUNAWAY: u8 = 6;
const DISTURBED: u8 = 7;
const EARLY: u8 = 8;
const TOUCHED: u8 = 9;

/// Why the trial ended by itself, for the player and the local log.
fn fail<T>(why: u8) -> Option<T> {
    WHY.store(why, SeqCst);
    #[cfg(test)]
    tests::LAST.set(why);
    None
}
fn reason(why: u8) -> &'static str {
    match why {
        RESTLESS => {
            "The wheel didn't come to rest in the middle. Take your hands off it and test again."
        }
        NO_MOVE => {
            "The wheel didn't move in the test, so its direction is unknown. Force feedback stays off."
        }
        UNCLEAR => "The wheel moved both ways in the test. Take your hands off it and test again.",
        DISAGREE => {
            "The wheel didn't follow every pull. Take your hands off it and test again. Force feedback stays off."
        }
        EARLY => "The wheel moved before it was pulled. Take your hands off it and test again.",
        TOUCHED => "You said the wheel was touched in the test. Test it again with your hands off.",
        SILENT => "There was no answer after the pulls. Force feedback stays off.",
        RUNAWAY => {
            "The wheel ran away from the centre, so its force was switched off. Test it again before using it."
        }
        DISTURBED => {
            "The test was disturbed: a pedal, the car or the wheel moved too much. Test again."
        }
        _ => {
            "Force feedback is off. Check that the wheel supports it, its own spring, the connection, and that you are parked in a car."
        }
    }
}

/// For the local test log: the mode, how far opening the motor came, the
/// driver's answer about it, its last error, and the push sent last.
pub(in crate::rig) fn facts() -> ([u32; 5], i32) {
    let mut note = [0; 3];
    // SAFETY: three numbers into our own buffer.
    unsafe { sixm_motor_note(note.as_mut_ptr()) };
    let mode = u32::from(MODE.load(SeqCst));
    let why = u32::from(WHY.load(SeqCst));
    ([mode, note[0], note[1], note[2], why], SENT.load(SeqCst))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    epoch: u64,
    window: usize,
    car: Car,
    source: (u64, [u64; 3]),
    guid: [u8; 16],
    slot: usize,
}
#[derive(Clone, Copy)]
struct Packet {
    pause: u64,
    id: Key,
    oldest: u64,
    at: u64,
    angle: f32,
    speed: f32,
    released: bool,
    keys: u8,
}
impl Packet {
    fn parked(self) -> bool {
        self.released && self.speed == 0.
    }
    fn fresh(self, now: u64) -> bool {
        self.oldest > 0
            && self.oldest <= self.at
            && self.at <= now
            && now - self.oldest + EFFECT + GUARD < BUDGET
            && (-1.0..=1.).contains(&self.angle)
            && self.speed.is_finite()
            && self.speed >= 0.
    }
    fn continues(self, last: Self, t: u64) -> bool {
        self.id == last.id && self.fresh(t) && last.fresh(t)
    }
    fn live(self) -> bool {
        MODE.load(SeqCst) == RUNNING
            && PAUSE.load(SeqCst) == self.pause
            && ENABLED.load(SeqCst)
            && EPOCH.load(SeqCst) == self.id.epoch
            && WINDOW.load(SeqCst) == self.id.window
            && direct::foreground(self.id.window)
            && !crate::game_input::blocked()
            && !escape()
    }
}

fn escape() -> bool {
    // SAFETY: read only; an additional emergency stop independent of tick progress.
    let pressed =
        unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x1b) < 0 };
    if pressed {
        cancel(&MODE);
    }
    pressed
}
fn now() -> u64 {
    ms(Instant::now())
}

pub(super) fn stop() {
    cancel(&MODE);
}
fn cancel(mode: &AtomicU8) {
    let _ = mode.fetch_update(SeqCst, SeqCst, |m| {
        (!matches!(m, RESTORE | SPRING)).then_some(0)
    });
}
pub(super) fn unload() {
    CLOSED.store(true, SeqCst);
    let mut owner = OWNER.lock().unwrap_or_else(|e| e.into_inner());
    stop();
    if let Some(handle) = owner.take() {
        let _ = handle.join();
    }
}

pub(crate) fn show(ui: &mut egui::Ui) {
    ui.separator();
    ui.label("Force feedback • trial, off until you test it here");
    ui.small("Secure the wheel. Set a low driver limit, and take your hands off it for the test. The driver spring may return when SixM releases the wheel. Keep your wheel's off switch in reach. Esc stops it. If the wheel starts to shake, hold it, press Esc and choose a lower strength.");
    ui.small("Close setup without Esc, park in the driver's seat, release the pedals and centre the wheel. Press Ctrl+Shift+J and take your hands off: the wheel gets several gentle pulls to both sides, and SixM measures them. When it stays still, press Ctrl+Shift+Y if it moved by itself, or Ctrl+Shift+N if you touched it. If unsure, press Esc.");
    ui.small("It only pulls above about 45 km/h (28 mph). If the wheel swings far out at that speed or stays at its end, it stops until the next test.");
    let Ok(mut owner) = OWNER.try_lock() else {
        return;
    };
    if CLOSED.load(SeqCst) {
        return;
    }
    if owner.as_ref().is_some_and(|h| h.is_finished()) {
        if let Some(h) = owner.take() {
            let _ = h.join();
        }
    }
    if owner.is_some() {
        ui.label("Menus pause centring. After confirmation it resumes with certified driving. Esc cancels.");
        if ui.button("Cancel wheel forces").clicked() {
            stop();
        }
        return;
    }
    match MODE.load(SeqCst) {
        RESTORE => {
            ui.label(
                "Could not verify spring restoration. Check the driver and restart before testing.",
            );
            return;
        }
        SPRING => {
            ui.label("Wheel spring unknown or still on. Centring disabled.");
        }
        _ => {}
    }
    if MODE.load(SeqCst) == FAILED {
        ui.label(reason(WHY.load(SeqCst)));
    }
    let mut pct = LIMIT_REQUEST.load(SeqCst) / 100;
    ui.add(egui::Slider::new(&mut pct, 5..=25).text("Centring strength (%)"));
    LIMIT_REQUEST.store(pct.clamp(5, 25) * 100, SeqCst);
    if ui
        .button("Prepare direction test (5%, next 30 seconds)")
        .clicked()
    {
        let Ok(settings) = SETTINGS.try_lock() else {
            return;
        };
        let Some(binding) = settings.as_ref().and_then(|p| p.bindings[0].as_ref()) else {
            return;
        };
        let signature = binding.id.layout.clone();
        let Ok(mut slot) = SLOT.try_lock() else {
            return;
        };
        *slot = None;
        LOST_FOCUS.store(false, SeqCst);
        WHY.store(0, SeqCst);
        MODE.store(WAITING, SeqCst);
        let prepared = now();
        *owner = thread::Builder::new()
            .name("wheel-output".into())
            .spawn(move || {
                let _guard = Latch;
                let _ = run(prepared, &signature);
            })
            .ok();
        if owner.is_none() {
            MODE.store(FAILED, SeqCst);
        }
    }
}

struct Latch;
impl Drop for Latch {
    fn drop(&mut self) {
        for old in [RUNNING, WAITING] {
            let _ = MODE.compare_exchange(old, FAILED, SeqCst, SeqCst);
        }
    }
}

pub(super) fn interested() -> bool {
    matches!(MODE.load(SeqCst), WAITING | RUNNING)
}
pub(super) fn publish(
    m: &Mod,
    d: &Drive,
    s: Sample,
    car: Car,
    at: u64,
    window: usize,
) -> Option<()> {
    LOST_FOCUS.store(false, SeqCst);
    let steering = &d.controls.0[0];
    let guid = u128::from_str_radix(steering.id.local.strip_prefix("di:")?, 16)
        .ok()?
        .to_le_bytes();
    let curve = &steering.curve;
    let delta = s.raw[0] - curve.rest?;
    let right = curve.full? - curve.rest?;
    let angle = if delta * right >= 0. {
        delta / right
    } else {
        -delta / (curve.left? - curve.rest?)
    };
    let speed = m
        .call(n::GET_ENTITY_SPEED, &Args::new().guid(car.vehicle))?
        .float();
    let keys = if m.key_down(0x11) && m.key_down(0x10) {
        m.key_down(0x4a) as u8 | ((m.key_down(0x59) as u8) << 1) | ((m.key_down(0x4e) as u8) << 2)
    } else {
        0
    };
    let p = Packet {
        pause: PAUSE.load(SeqCst),
        id: Key {
            epoch: d.epoch,
            window,
            car,
            source: s.source,
            guid,
            slot: s.slot,
        },
        oldest: at.min(ms(s.at)).min(OBSERVED.load(SeqCst)),
        at,
        angle: angle.clamp(-1., 1.),
        released: s.values[1] == 0. && s.values[2] == 0.,
        speed,
        keys,
    };
    if escape() {
        stop();
        return None;
    }
    if !p.fresh(now()) {
        return None;
    }
    if let Ok(mut slot) = SLOT.try_lock() {
        *slot = Some(p);
    }
    Some(())
}
pub(super) fn suspend(status: u8, window: usize) {
    if escape() {
        return;
    }
    if !direct::foreground(window) {
        LOST_FOCUS.store(true, SeqCst);
    } else if status == DEVICE && !LOST_FOCUS.load(SeqCst) {
        // A foreground read failure is not a menu transition.
        stop();
    }
    invalid();
}
pub(super) fn invalid() {
    PAUSE.fetch_add(1, SeqCst);
    if let Ok(mut slot) = SLOT.try_lock() {
        *slot = None;
    }
}

trait Motor {
    fn ready(&mut self) -> bool;
    fn current(&self, p: Packet) -> bool;
    fn once(&mut self, value: i32) -> bool;
    fn quiet(&mut self) -> bool;
}
type Ptr = *mut c_void;
unsafe extern "C" {
    fn sixm_di_start() -> Ptr;
    fn sixm_di_notice(ctx: Ptr) -> i32;
    fn sixm_di_finish(ctx: Ptr);
    #[cfg(test)]
    fn sixm_motor_cleanup_ok(hr: i32, lost: i32) -> i32;
    fn sixm_motor_open(
        window: Ptr,
        id: *const u8,
        slot: u32,
        signature: *const u32,
        count: u32,
        fault: *mut i32,
    ) -> Ptr;
    fn sixm_motor_note(out: *mut u32);
    fn sixm_motor_ready(m: Ptr) -> i32;
    fn sixm_motor_once(m: Ptr, value: i32) -> i32;
    fn sixm_motor_stop(m: Ptr) -> i32;
    fn sixm_motor_close(m: Ptr) -> i32;
    #[cfg(test)]
    fn sixm_motor_allowed(state: u32) -> i32;
}
fn report(fault: i32) {
    if fault != 0 {
        MODE.store(
            match fault {
                1 => SPRING,
                2 => RESTORE,
                _ => FAILED,
            },
            SeqCst,
        );
    }
}
// Independent of the nonexclusive reader, including while it is out of
// focus. Any HID topology event invalidates proof, even a same-GUID swap.
// Registration failure is not evidence of uninterrupted device presence.
struct Watch(Ptr);
impl Watch {
    fn start() -> Option<Self> {
        // SAFETY: private worker-owned SDK context, no device acquisition.
        let raw = unsafe { sixm_di_start() };
        if raw.is_null() {
            return None;
        }
        let watch = Self(raw);
        // SAFETY: register before accepting the test chord.
        if unsafe { sixm_di_notice(raw) } != 1 {
            return None;
        }
        Some(watch)
    }
    fn intact(&self) -> bool {
        // SAFETY: poll our registration only; consumed events permanently cancel.
        let change = unsafe { sixm_di_notice(self.0) };
        continuity(&MODE, change)
    }
}
fn continuity(state: &AtomicU8, notice: i32) -> bool {
    if notice != 0 {
        cancel(state);
        return false;
    }
    matches!(state.load(SeqCst), RUNNING | WAITING)
}
impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: unregister and drain the callback before dropping this worker.
        unsafe { sixm_di_finish(self.0) }
    }
}
struct DirectMotor(Ptr);
impl DirectMotor {
    fn open(key: Key, sig: &[u32]) -> Option<Self> {
        if key.slot >= 64 || sig.is_empty() || sig.len() > 480 {
            return None;
        }
        // SAFETY: both borrowed buffers remain valid throughout synchronous open.
        let mut fault = 3;
        let h = unsafe {
            sixm_motor_open(
                key.window as Ptr,
                key.guid.as_ptr(),
                key.slot as u32,
                sig.as_ptr(),
                sig.len() as u32,
                &mut fault,
            )
        };
        if h.is_null() {
            report(fault);
            None
        } else {
            Some(Self(h))
        }
    }
}
// SAFETY: non-null exclusive SDK handle stays on the creating thread until Drop.
impl Motor for DirectMotor {
    fn current(&self, p: Packet) -> bool {
        latest().is_some_and(|q| q.at == p.at && q.id == p.id && q.oldest == p.oldest)
    }
    fn ready(&mut self) -> bool {
        match unsafe { sixm_motor_ready(self.0) } {
            1 => true,
            -2 => {
                invalid();
                false
            }
            -1 => {
                report(1);
                false
            }
            _ => {
                report(3);
                false
            }
        }
    }
    fn once(&mut self, v: i32) -> bool {
        match unsafe { sixm_motor_once(self.0, v) } {
            1 => {
                SENT.store(v, SeqCst);
                true
            }
            -2 => {
                invalid();
                false
            }
            _ => {
                report(3);
                false
            }
        }
    }
    fn quiet(&mut self) -> bool {
        SENT.store(0, SeqCst);
        unsafe { sixm_motor_stop(self.0) != 0 }
    }
}
impl Drop for DirectMotor {
    fn drop(&mut self) {
        SENT.store(0, SeqCst);
        // SAFETY: exactly one close on the creating worker, even on early failures.
        report(unsafe { sixm_motor_close(self.0) });
    }
}

#[derive(Default)]
struct Ramp {
    since: Option<u64>,
    last: u64,
    value: i32,
}
impl Ramp {
    fn apply(&mut self, t: u64, target: i32, limit: i32) -> i32 {
        let limit = limit.clamp(0, CAP);
        let start = *self.since.get_or_insert(t);
        let ceiling = limit * (t.saturating_sub(start).min(1000) as i32) / 1000;
        let step = 2 * limit * (t.saturating_sub(self.last).min(150) as i32) / 150;
        self.value = target
            .clamp(-ceiling, ceiling)
            .clamp(self.value - step, self.value + step);
        self.last = t;
        self.value
    }
}
/// No push at or below this speed, in m/s. Slower than this a wheel turned far
/// round is normal driving, so a runaway could not be told from it.
const FLOOR: f32 = 12.;
fn centre(angle: f32, speed: f32, limit: i32) -> i32 {
    let part = ((speed - FLOOR) / 13.).clamp(0., 1.);
    (-angle * part * limit.clamp(0, CAP) as f32) as i32
}

// One call per new input. No retry on a delayed result. A driver blocking
// inside SetParameters cannot be interrupted or timed out by DirectInput.
fn dispatch(
    m: &mut impl Motor,
    p: Packet,
    command: impl FnOnce(u64) -> Option<i32>,
    clock: impl Fn() -> u64,
    live: impl Fn() -> bool,
) -> Option<(u64, i32)> {
    let before = clock();
    if !live() || !p.fresh(before) || !m.ready() || !live() || !m.current(p) {
        return None;
    }
    let after = clock();
    if !p.fresh(after) || after.checked_sub(before)? >= EFFECT {
        return None;
    }
    let v = command(after)?;
    if !(-CAP..=CAP).contains(&v) {
        return None;
    }
    let ok = m.once(v);
    let returned = clock();
    if !ok || !live() || !p.fresh(returned) || returned.saturating_sub(after) >= EFFECT {
        let _ = m.quiet();
        return None;
    }
    Some((returned, v))
}

fn reset_gap(prev: u64, sent: Option<u64>, now: u64) -> bool {
    now.saturating_sub(prev) >= EFFECT || sent.is_some_and(|s| now.saturating_sub(s) >= EFFECT)
}
fn next(
    ramp: &mut Ramp,
    sent: Option<u64>,
    wake: u64,
    at: u64,
    goal: i32,
    limit: i32,
) -> Option<i32> {
    if at.checked_sub(wake)? >= EFFECT || at.checked_sub(sent.unwrap_or(wake))? >= EFFECT {
        return None;
    }
    Some(ramp.apply(at, goal, limit))
}
fn latest() -> Option<Packet> {
    *SLOT.lock().ok()?
}
fn run(prepared: u64, signature: &[u32]) -> Option<()> {
    let watch = Watch::start()?;
    let mut released = false;
    let first = loop {
        thread::sleep(Duration::from_millis(4));
        if !watch.intact()
            || MODE.load(SeqCst) != WAITING
            || escape()
            || now().saturating_sub(prepared) > 30_000
        {
            return None;
        }
        let Some(p) = latest() else { continue };
        if !p.fresh(now()) {
            return None;
        }
        if released && p.keys == 1 && p.parked() && p.angle.abs() < 0.08 {
            break p;
        }
        released = p.keys == 0;
    };
    MODE.compare_exchange(WAITING, RUNNING, SeqCst, SeqCst)
        .ok()?;
    // This owner captures one immutable profile signature. Reconfiguration
    // cancels MODE; a sign is never persisted or shared with another worker.
    let mut proof = None;
    let mut offer = first;
    loop {
        lease(offer, signature, &mut proof, &watch)?;
        let direction = proof?;
        let floor = now();
        loop {
            thread::sleep(Duration::from_millis(4));
            if !watch.intact() || MODE.load(SeqCst) != RUNNING || escape() {
                return None;
            }
            let Some(next) = latest() else { continue };
            if !direction.matches(next.id) {
                return None;
            }
            if next.oldest > floor && next.fresh(now()) && next.live() {
                offer = next;
                break;
            }
        }
    }
}
#[derive(Clone, Copy)]
struct Direction {
    wheel: [u8; 16],
    slot: usize,
    sign: i32,
}
impl Direction {
    fn matches(self, key: Key) -> bool {
        self.wheel == key.guid && self.slot == key.slot
    }
}
fn lease(
    first: Packet,
    signature: &[u32],
    proof: &mut Option<Direction>,
    watch: &Watch,
) -> Option<()> {
    if !watch.intact() || !first.live() || !first.fresh(now()) || latest()?.id != first.id {
        return None;
    }
    let mut motor = DirectMotor::open(first.id, signature)?;
    let opened = now();
    if !watch.intact() || !first.live() || !first.fresh(opened) {
        return None;
    }
    let mut last = first;
    let mut prev = opened;
    let mut floor = opened;
    let mut sent = None;
    let mut trial = proof.is_none().then(|| Trial::new(opened, seed()));
    let mut runaway = Runaway::default();
    let mut sign = proof.map_or(1, |d| d.sign);
    let mut ramp = Ramp::default();
    let limit = LIMIT_REQUEST.load(SeqCst).clamp(CHECK, CAP);
    loop {
        thread::sleep(Duration::from_millis(4));
        if !watch.intact() || MODE.load(SeqCst) != RUNNING || escape() {
            return None;
        }
        let Some(p) = latest() else { return Some(()) };
        let t = now();
        if !direct::foreground(first.id.window) {
            LOST_FOCUS.store(true, SeqCst);
        }
        if p.pause == last.pause
            && p.id.epoch == last.id.epoch
            && (p.id.source != last.id.source || !last.fresh(t) || !p.fresh(t))
        {
            return None;
        }
        if !p.live() || !p.continues(last, t) || p.pause != last.pause {
            return Some(());
        }
        if reset_gap(prev, sent, t) {
            ramp = Ramp::default();
            sent = None;
        }
        prev = t;
        if trial.is_some() && (!p.parked() || p.angle.abs() > 0.25) {
            return fail(DISTURBED);
        }
        if p.at <= last.at || p.oldest <= last.oldest || p.oldest <= floor {
            continue;
        }
        last = p;
        let (push, max) = if let Some(now) = trial.as_mut() {
            match now.tick(t, p)? {
                Act::Wait => continue,
                Act::Stop => {
                    if !motor.quiet() {
                        return None;
                    }
                    ramp = Ramp::default();
                    sent = None;
                    continue;
                }
                Act::Push(way) => (way * CHECK, CHECK),
                Act::Arm(found) => {
                    sign = found;
                    *proof = Some(Direction {
                        wheel: first.id.guid,
                        slot: first.id.slot,
                        sign,
                    });
                    trial = None;
                    continue;
                }
            }
        } else {
            if p.speed <= FLOOR {
                if ramp.since.is_some() && !motor.quiet() {
                    return None;
                }
                ramp = Ramp::default();
                sent = None;
                runaway = Runaway::default();
                continue;
            }
            if runaway.trips(t, p.angle, SENT.load(SeqCst)) {
                let _ = motor.quiet();
                return fail(RUNAWAY);
            }
            (centre(p.angle, p.speed, limit) * sign, limit)
        };
        let Some((returned, value)) = dispatch(
            &mut motor,
            p,
            |at| {
                if trial.as_ref().is_some_and(|now| !now.room(at)) {
                    return None;
                }
                let v = next(&mut ramp, sent, t, at, push, max)?;
                sent = Some(at);
                Some(v)
            },
            now,
            || watch.intact() && p.live(),
        ) else {
            // Late/superseded readiness is not a queued request. Require a
            // sample taken AFTER the call, never reuse even the newest in-flight one.
            if !watch.intact() || MODE.load(SeqCst) != RUNNING || escape() {
                return None;
            }
            if !p.live() {
                return Some(());
            }
            if !motor.quiet() {
                return None;
            }
            floor = now();
            if !p.fresh(floor) {
                return None;
            }
            ramp = Ramp::default();
            sent = None;
            continue;
        };
        // Charge transport time against the next slew allowance, never as extra credit.
        ramp.last = returned;
        if value != 0
            && let Some(now) = trial.as_mut()
        {
            now.pushed(returned);
        }
    }
}
/// Before a pull: the wheel near the centre and at rest. All angles here are
/// parts of half the wheel's turn.
#[derive(Clone, Copy)]
struct Still {
    began: u64,
    from: u64,
    low: f32,
    high: f32,
    reach: f32,
    rest: u64,
}
impl Still {
    const WAIT: u64 = 10_000;
    fn new(t: u64, reach: f32, rest: u64) -> Self {
        Self {
            began: t,
            from: t,
            low: f32::MAX,
            high: f32::MIN,
            reach,
            rest,
        }
    }
    fn rests(&mut self, t: u64, angle: f32) -> Option<bool> {
        if t.checked_sub(self.began)? > Self::WAIT {
            return fail(RESTLESS);
        }
        self.low = self.low.min(angle);
        self.high = self.high.max(angle);
        if self.high - self.low > PLAY || angle.abs() >= self.reach {
            (self.from, self.low, self.high) = (t, angle, angle);
        }
        Some(t.saturating_sub(self.from) >= self.rest)
    }
}

/// So much may the value wander without the wheel having moved.
const PLAY: f32 = 0.004;
/// Less than this is no answer to a pull; CLEAR ends the pull early.
const LEAST: f32 = 0.008;
const CLEAR: f32 = 0.012;
/// So far it may roll on after a pull. A hand goes further.
const COAST: f32 = 0.05;
/// A push grows from zero. One this young, in ms, can't have moved a wheel.
const YOUNG: u64 = 60;

/// What the wheel did in one pull, from where it rested before.
#[derive(Clone, Copy)]
struct Pulse {
    start: u64,
    base: f32,
    left: f32,
    right: f32,
    pushed: Option<u64>,
}
impl Pulse {
    fn new(start: u64, base: f32) -> Self {
        Self {
            start,
            base,
            left: 0.,
            right: 0.,
            pushed: None,
        }
    }
    /// `sampled` is when the wheel was read. Moved before our push could have
    /// done it: somebody else did.
    fn add(&mut self, sampled: u64, angle: f32) -> Option<()> {
        self.left = self.left.max(self.base - angle);
        self.right = self.right.max(angle - self.base);
        let ours = self.pushed.is_some_and(|at| sampled > at + YOUNG);
        if !ours && self.left.max(self.right) > PLAY {
            return fail(EARLY);
        }
        Some(())
    }
    fn clear(&self) -> bool {
        self.left.max(self.right) >= CLEAR
    }
    /// -1 left, 1 right, and nothing unless it went one way only.
    fn went(&self) -> Option<i32> {
        if self.left.max(self.right) < LEAST {
            return fail(NO_MOVE);
        }
        if self.left.min(self.right) >= PLAY {
            return fail(UNCLEAR);
        }
        Some(if self.left > self.right { -1 } else { 1 })
    }
}

/// The direction test: pulls to both sides in a random order, each from rest.
/// What it finds is how the motor moves the steering value itself, the one the
/// centring works with. So left and right mixed up in the setup, or a wrong
/// answer, can't turn the centring round.
struct Trial {
    seed: u64,
    order: [i32; PULLS],
    done: usize,
    /// How the pulls went so far: 1 as asked, -1 the other way round.
    found: i32,
    sign: i32,
    step: Step,
}
const PULLS: usize = 6;
enum Step {
    /// Waiting for rest; after a pull, where it ended and which way it went.
    Rest(Still, Option<(f32, i32)>),
    Pull(Pulse),
    Ask(u64, bool),
}
#[derive(Debug, PartialEq)]
enum Act {
    Wait,
    Push(i32),
    Stop,
    Arm(i32),
}

fn seed() -> u64 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(now())
}
/// As many pulls to the left as to the right, so it stays near the centre.
fn order(seed: &mut u64) -> [i32; PULLS] {
    let mut list = [-1, 1, -1, 1, -1, 1];
    for i in (1..PULLS).rev() {
        list.swap(i, (draw(seed) % (i as u64 + 1)) as usize);
    }
    list
}
/// SplitMix64, only to be unpredictable for a hand.
fn draw(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = (*seed ^ (*seed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl Trial {
    fn new(t: u64, mut seed: u64) -> Self {
        let order = order(&mut seed);
        let still = Still::new(t, 0.08, 600 + draw(&mut seed) % 400);
        Self {
            seed,
            order,
            done: 0,
            found: 0,
            sign: 1,
            step: Step::Rest(still, None),
        }
    }
    fn room(&self, at: u64) -> bool {
        matches!(&self.step, Step::Pull(pulse) if test_room(pulse.start, at))
    }
    fn pushed(&mut self, at: u64) {
        if let Step::Pull(pulse) = &mut self.step {
            pulse.pushed.get_or_insert(at);
        }
    }
    fn tick(&mut self, t: u64, p: Packet) -> Option<Act> {
        match &mut self.step {
            Step::Rest(still, after) => {
                if after.is_some_and(|(end, way)| (p.angle - end) * way as f32 > COAST) {
                    return fail(UNCLEAR);
                }
                if still.rests(t, p.angle)? {
                    self.step = Step::Pull(Pulse::new(t, p.angle));
                }
                Some(Act::Wait)
            }
            Step::Pull(pulse) => {
                pulse.add(p.oldest, p.angle)?;
                if !pulse.clear() && test_room(pulse.start, t) {
                    return Some(Act::Push(self.order[self.done] * self.sign));
                }
                let way = pulse.went()?;
                let found = way * self.order[self.done];
                if self.found == 0 {
                    self.found = found;
                }
                if found != self.found {
                    return fail(DISAGREE);
                }
                self.done += 1;
                if self.done == PULLS && self.found == 1 {
                    self.step = Step::Ask(t, false);
                    return Some(Act::Stop);
                }
                if self.done == PULLS {
                    // This motor works the other way round. Turned round, it
                    // has to follow a whole new series.
                    (self.done, self.found, self.sign) = (0, 1, -1);
                    self.order = order(&mut self.seed);
                }
                let rest = 600 + draw(&mut self.seed) % 400;
                self.step = Step::Rest(Still::new(t, 0.2, rest), Some((p.angle, way)));
                Some(Act::Stop)
            }
            Step::Ask(start, up) => {
                if t.checked_sub(*start)? > 20_000 {
                    return fail(SILENT);
                }
                match (*up, p.keys) {
                    (true, 2) => Some(Act::Arm(self.sign)),
                    (true, 4) => fail(TOUCHED),
                    (_, keys) => {
                        *up = keys == 0;
                        Some(Act::Wait)
                    }
                }
            }
        }
    }
}

/// The last resort while driving. The steering value alone can't tell the
/// motor's push from the driver's hands, so this looks for what a wheel running
/// away does: far out in one go, or staying at its end, with any push of ours
/// on it. A wrong push grows with the angle, so it ends at one of the two. At
/// the speeds where this is normal driving there is no push (FLOOR).
#[derive(Default)]
struct Runaway {
    go: Option<Go>,
    end: Option<u64>,
}
struct Go {
    at: u64,
    angle: f32,
    peak: f32,
    grew: u64,
}
impl Runaway {
    fn trips(&mut self, t: u64, angle: f32, sent: i32) -> bool {
        let out = angle.abs();
        let pushed = sent != 0;
        let at_end = out >= 0.9 && pushed;
        self.end = at_end.then(|| self.end.unwrap_or(t));
        if self.end.is_some_and(|e| t.saturating_sub(e) >= 400) {
            return true;
        }
        match &mut self.go {
            // Still on its way out, on the same side and without a rest.
            Some(go)
                if go.angle.signum() == angle.signum()
                    && out >= go.peak - 0.01
                    && t.saturating_sub(go.grew) <= 300 =>
            {
                if out >= go.peak + 0.01 {
                    (go.peak, go.grew) = (out, t);
                }
                pushed && out - go.angle.abs() >= 0.5 && t.saturating_sub(go.at) >= 150
            }
            _ => {
                self.go = Some(Go {
                    at: t,
                    angle,
                    peak: out,
                    grew: t,
                });
                false
            }
        }
    }
}

fn test_room(start: u64, now: u64) -> bool {
    now.checked_sub(start)
        .is_some_and(|age| age < 1400 - EFFECT - GUARD)
}
#[cfg(test)]
mod tests {
    use super::*;
    thread_local! {
        /// The last reason on this test's own thread.
        pub(super) static LAST: Cell<u8> = const { Cell::new(0) };
    }
    fn send(
        m: &mut impl Motor,
        p: Packet,
        v: i32,
        clock: impl Fn() -> u64,
        live: impl Fn() -> bool,
    ) -> Option<()> {
        dispatch(m, p, |_| Some(v), clock, live).map(|_| ())
    }
    #[test]
    fn slow_ready_cannot_bridge_effect_gap_or_buy_slew() {
        let mut f = Fake::default();
        let mut r = Ramp::default();
        r.apply(100, CAP, CAP);
        let t = Cell::new(190);
        let p = Packet {
            oldest: 170,
            at: 180,
            ..packet()
        };
        assert!(
            dispatch(
                &mut f,
                p,
                |at| next(&mut r, Some(100), 190, at, CAP, CAP),
                || {
                    let x = t.get();
                    t.set(x + 10);
                    x
                },
                || true
            )
            .is_none()
        );
        assert!(f.calls.is_empty());
        r.since = Some(0);
        r.last = 1100;
        assert_eq!(next(&mut r, Some(1080), 1100, 1101, CAP, CAP), Some(33));
        assert!(next(&mut r, None, 1101, 1201, CAP, CAP).is_none());
    }
    #[test]
    fn a_pressed_pedal_is_not_parked() {
        let p = Packet {
            released: false,
            keys: 2,
            ..packet()
        };
        assert!(!p.parked());
    }
    #[test]
    fn escape_cancels_pending_and_confirmed_without_erasing_restore_fault() {
        for initial in [WAITING, RUNNING, RESTORE] {
            let state = AtomicU8::new(initial);
            cancel(&state);
            assert_eq!(
                state.load(SeqCst),
                if initial == RESTORE { RESTORE } else { 0 }
            );
        }
    }
    #[test]
    fn menu_or_car_keeps_sign_not_torque_or_device_handoff() {
        let p = packet();
        let proof = Direction {
            wheel: p.id.guid,
            slot: p.id.slot,
            sign: -1,
        };
        let new_car = Key {
            epoch: 42,
            car: Car {
                model: 9,
                ..p.id.car
            },
            ..p.id
        };
        assert!(proof.matches(new_car));
        assert!(!Packet { id: new_car, ..p }.continues(p, 121));
        assert!(!proof.matches(Key { slot: 1, ..p.id }));
        assert!(!proof.matches(Key {
            guid: [9; 16],
            ..p.id
        }));
    }
    #[test]
    fn a_slow_frame_goes_on_and_an_expired_push_restarts_at_zero() {
        let mut r = Ramp::default();
        r.apply(0, CAP, CAP);
        assert_eq!(r.apply(1000, CAP, CAP), CAP);
        assert!(!reset_gap(1056, Some(1000), 1060));
        assert!(reset_gap(1116, Some(1000), 1120));
        if reset_gap(1000, Some(1000), 1120) {
            r = Ramp::default();
        }
        assert_eq!(next(&mut r, None, 1120, 1120, CAP, CAP), Some(0));
        assert_eq!(next(&mut r, Some(1120), 1140, 1140, CAP, CAP), Some(50));
    }
    #[test]
    fn unknown_or_disabled_sdk_safety_never_enables() {
        let ok = 0x10 | 0x40 | 0x100 | 0x400;
        // SAFETY: pure SDK flag predicate; no objects or hardware.
        unsafe {
            assert_ne!(sixm_motor_allowed(ok), 0);
            for bit in [0x10, 0x40, 0x100, 0x400] {
                assert_eq!(sixm_motor_allowed(ok & !bit), 0)
            }
            for bit in [4, 0x20, 0x80, 0x200, 0x800, 0x80000000] {
                assert_eq!(sixm_motor_allowed(ok | bit), 0)
            }
        }
    }
    #[test]
    fn cleanup_fault_needs_positively_observed_focus_loss() {
        // SAFETY: pure HRESULT classifier, no hardware.
        unsafe {
            assert_eq!(sixm_motor_cleanup_ok(0, 0), 1);
            assert_eq!(sixm_motor_cleanup_ok(0x80040205u32 as i32, 0), 0);
            assert_eq!(sixm_motor_cleanup_ok(0x80040205u32 as i32, 1), 1);
            assert_eq!(sixm_motor_cleanup_ok(0x80004005u32 as i32, 1), 0);
        }
    }
    #[test]
    fn hid_event_cannot_be_hidden_by_same_id_after_focus() {
        for event in [1, -1] {
            let mode = AtomicU8::new(RUNNING);
            assert!(continuity(&mode, 0));
            assert!(!continuity(&mode, event));
            assert!(!continuity(&mode, 0));
        }
    }
    #[test]
    fn readiness_cannot_cross_direction_cutoff() {
        let mut f = Fake::default();
        let time = Cell::new(1379);
        let p = Packet {
            at: 1379,
            oldest: 1378,
            ..packet()
        };
        assert!(test_room(100, 1379));
        assert!(
            dispatch(
                &mut f,
                p,
                |at| test_room(100, at).then_some(CHECK),
                || {
                    let t = time.get();
                    time.set(t + 1);
                    t
                },
                || true
            )
            .is_none()
        );
        assert!(f.calls.is_empty());
    }
    fn packet() -> Packet {
        Packet {
            pause: 0,
            id: Key {
                epoch: 7,
                window: 1,
                car: Car {
                    ped: Guid { low: 1, high: 0 },
                    vehicle: Guid { low: 2, high: 0 },
                    model: 3,
                },
                source: (1, [1, 2, 2]),
                guid: [1; 16],
                slot: 0,
            },
            at: 120,
            oldest: 100,
            angle: 0.,
            speed: 0.,
            released: true,
            keys: 0,
        }
    }
    #[derive(Default)]
    struct Fake {
        calls: Vec<i32>,
        stops: usize,
        unsupported: bool,
        superseded: bool,
    }
    impl Motor for Fake {
        fn current(&self, _p: Packet) -> bool {
            !self.superseded
        }
        fn ready(&mut self) -> bool {
            !self.unsupported
        }
        fn once(&mut self, v: i32) -> bool {
            self.calls.push(v);
            true
        }
        fn quiet(&mut self) -> bool {
            self.stops += 1;
            true
        }
    }
    #[test]
    fn cap_ramp_direction_and_speed() {
        assert_eq!(START, 1000);
        assert_eq!(CHECK, 500);
        assert_eq!(centre(1., 0., START), 0);
        assert_eq!(centre(-1., 18.5, START), 500);
        assert_eq!(centre(-1., FLOOR, CAP), 0);
        assert_eq!(centre(1., 50., 99999), -2500);
        for cap in [CHECK, START, CAP] {
            let mut r = Ramp::default();
            for t in 0..=1000 {
                assert_eq!(r.apply(t, 99999, cap), (t as i32 * cap) / 1000);
            }
            assert!(r.apply(1149, -99999, cap) > -cap);
            assert_eq!(r.apply(1151, -99999, cap), -cap);
        }
    }
    #[test]
    fn dispatch_uses_oldest_time_and_never_retries() {
        let mut f = Fake::default();
        let p = packet();
        assert!(send(&mut f, p, 500, || 179, || true).is_some());
        assert!(send(&mut f, p, 500, || 180, || true).is_none());
        let time = Cell::new(178);
        assert!(
            send(
                &mut f,
                p,
                500,
                || {
                    let t = time.get();
                    time.set(t + 1);
                    t
                },
                || true
            )
            .is_none()
        );
        assert_eq!(f.calls, [500, 500]);
        assert_eq!(f.stops, 1);
        let time = Cell::new(179);
        assert!(
            send(
                &mut f,
                p,
                500,
                || {
                    let t = time.get();
                    time.set(t + 1);
                    t
                },
                || true
            )
            .is_none()
        );
        assert_eq!(f.calls.len(), 2);
    }
    #[test]
    fn bad_samples_revocation_and_driver_failure_are_silent() {
        let mut f = Fake::default();
        let p = packet();
        for speed in [f32::NAN, f32::INFINITY, -1.] {
            assert!(send(&mut f, Packet { speed, ..p }, 500, || 120, || true).is_none());
        }
        assert!(send(&mut f, p, 500, || 120, || false).is_none());
        assert!(send(&mut f, p, 2501, || 120, || true).is_none());
        f.superseded = true;
        assert!(send(&mut f, p, 500, || 120, || true).is_none());
        f.superseded = false;
        f.unsupported = true;
        assert!(send(&mut f, p, 500, || 120, || true).is_none());
        assert!(f.calls.is_empty());
    }
    /// A pretend wheel: `motor` is 1, or -1 for one that turns the other way
    /// round, and `hand` adds a hand's own movement for a time and a push.
    fn series(seed: u64, motor: f32, hand: impl Fn(u64, i32) -> f32, key: u8) -> (u8, Option<i32>) {
        let mut trial = Trial::new(1000, seed);
        let (mut angle, mut speed, mut push, mut on) = (0.01f32, 0f32, 0, 0);
        let mut asked = 0;
        for t in (1000..90_000u64).step_by(30) {
            let grown = if push == 0 {
                0.
            } else {
                (t - on) as f32 / 1000.
            };
            speed = speed * 0.8 + push as f32 * motor * grown * 0.012;
            angle += speed + hand(t, push);
            let ask = matches!(trial.step, Step::Ask(..));
            asked += u32::from(ask);
            let p = Packet {
                at: t,
                oldest: t - 5,
                angle,
                keys: if asked > 2 { key } else { 0 },
                ..packet()
            };
            match trial.tick(t, p) {
                None => return (LAST.get(), None),
                Some(Act::Arm(sign)) => return (0, Some(sign)),
                Some(Act::Push(way)) => {
                    if push == 0 {
                        on = t;
                    }
                    push = way;
                    trial.pushed(t);
                }
                Some(_) => push = 0,
            }
        }
        panic!("the test never ended");
    }
    #[test]
    fn the_direction_test_finds_how_the_motor_turns() {
        for seed in 0..200 {
            assert_eq!(series(seed, 1., |_, _| 0., 2), (0, Some(1)));
            // The other way round, or left and right mixed up in the setup:
            // both only mean that the value goes against the push. The answer
            // can't change the direction, it can only call the test off.
            assert_eq!(series(seed, -1., |_, _| 0., 2), (0, Some(-1)));
            assert_eq!(series(seed, 1., |_, _| 0., 4), (TOUCHED, None));
            assert_eq!(series(seed, -1., |_, _| 0., 4), (TOUCHED, None));
            // Nothing moves.
            assert_eq!(series(seed, 0., |_, _| 0., 2), (NO_MOVE, None));
            // A hand that turns steadily, or back and forth on its own.
            let (why, armed) = series(seed, 1., |_, _| 0.002, 2);
            assert!(armed.is_none() && why != 0);
            let wobble = |t: u64, _| if t % 1400 < 700 { 0.0015 } else { -0.0015 };
            assert_eq!(series(seed, -1., wobble, 2).1, None);
            // A hand that always pulls left as soon as the wheel is pulled.
            let left = |_, push: i32| if push == 0 { 0. } else { -0.004 };
            assert_eq!(series(seed, 0., left, 2).1, None);
            // It holds one way through a pause.
            let late = |t: u64, _| if t > 4000 { 0.003 } else { 0. };
            assert_eq!(series(seed, 1., late, 2).1, None);
        }
    }
    #[test]
    fn movement_before_the_push_is_not_ours() {
        let mut pulse = Pulse::new(100, 0.01);
        assert!(pulse.add(110, 0.012).is_some());
        assert!(pulse.add(120, 0.02).is_none());
        let mut pulse = Pulse::new(100, 0.01);
        pulse.pushed = Some(130);
        assert!(pulse.add(130 + YOUNG, 0.02).is_none());
        let mut pulse = Pulse::new(100, 0.01);
        pulse.pushed = Some(130);
        assert!(pulse.add(131 + YOUNG, 0.02).is_some());
    }
    #[test]
    fn every_order_has_both_sides_and_they_differ() {
        let mut seen = std::collections::HashSet::new();
        for mut seed in 0..2000 {
            let list = order(&mut seed);
            assert_eq!(list.iter().sum::<i32>(), 0);
            seen.insert(list);
        }
        assert_eq!(seen.len(), 20);
    }
    #[test]
    fn a_pull_needs_one_clear_movement() {
        let pull = |angles: &[f32]| {
            let mut pulse = Pulse::new(0, 0.03);
            pulse.pushed = Some(1);
            angles.iter().for_each(|a| pulse.add(1000, *a).unwrap());
            pulse
        };
        assert!(pull(&[0.03, 0.028, 0.032]).went().is_none());
        assert!(pull(&[0.045, 0.01]).went().is_none());
        assert_eq!(pull(&[0.029, 0.02, 0.018]).went(), Some(-1));
        assert_eq!(pull(&[0.031, 0.045]).went(), Some(1));
        assert!(!pull(&[0.04]).clear());
        assert!(pull(&[0.045]).clear());
    }
    #[test]
    fn the_wheel_must_rest_in_the_middle_first() {
        let mut still = Still::new(100, 0.08, 600);
        for t in (100..690).step_by(30) {
            assert_eq!(still.rests(t, 0.01), Some(false));
        }
        assert_eq!(still.rests(700, 0.02), Some(false));
        assert_eq!(still.rests(1290, 0.02), Some(false));
        assert_eq!(still.rests(1300, 0.021), Some(true));
        let mut held = Still::new(100, 0.08, 600);
        for t in (100..10_100).step_by(50) {
            assert_eq!(held.rests(t, 0.1), Some(false));
        }
        assert!(held.rests(10_101, 0.1).is_none());
    }
    /// Nobody's hands on the wheel and a force that pushes outwards: at every
    /// speed and strength it is let go, or there is no push at all.
    #[test]
    fn a_wheel_that_runs_away_is_let_go() {
        for limit in [CHECK, START, CAP] {
            for speed in [2., 10., 12., 12.5, 13., 15., 20., 30., 60.] {
                let mut runaway = Runaway::default();
                let (mut angle, mut turning) = (0.25f32, 0.);
                let mut pushed = false;
                let tripped = (0..20_000).any(|i| {
                    let sent = -centre(angle, speed, limit);
                    pushed |= sent != 0;
                    turning += sent as f32 / 10_000. * 6. * 0.03;
                    angle = (angle + turning * 0.03).min(1.);
                    runaway.trips(1000 + i * 30, angle, sent)
                });
                assert_eq!(tripped, pushed, "{limit} at {speed}");
                assert_eq!(pushed, speed > FLOOR, "{limit} at {speed}");
            }
        }
    }
    #[test]
    fn normal_driving_is_not_a_runaway() {
        // A long bend on a fast road: slowly out, held, back.
        let mut r = Runaway::default();
        for i in 0..300u64 {
            let angle = 0.35 * (i as f32 / 60.).min(1.) * (5. - i as f32 / 60.).min(1.);
            assert!(!r.trips(1000 + i * 30, angle, centre(angle, 30., CAP)));
        }
        // Tight corners in town and parking at full lock: no push there.
        assert_eq!(centre(1., 10., CAP), 0);
    }
    #[test]
    fn no_epoch_device_window_or_seat_handoff() {
        let p = packet();
        let k = p.id;
        for id in [
            Key { epoch: 8, ..k },
            Key { window: 2, ..k },
            Key {
                car: Car {
                    vehicle: Guid::NONE,
                    ..k.car
                },
                ..k
            },
            Key {
                source: (1, [2, 2, 2]),
                ..k
            },
            Key { guid: [3; 16], ..k },
        ] {
            assert!(!Packet { id, ..p }.continues(p, 120));
        }
        assert!(
            !Packet {
                at: 250,
                oldest: 250,
                ..p
            }
            .continues(p, 250)
        );
        assert!(
            Packet {
                at: 130,
                oldest: 125,
                ..p
            }
            .continues(p, 130)
        );
    }
}
