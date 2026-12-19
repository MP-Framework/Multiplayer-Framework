//! One known fault of the title that is survived instead of ending the game.
//!
//! The title resets a target-scan buffer of the player ped's component in
//! `sub_1409B2AA0` (title RVA 0x9B2AA0). The buffer's list pointer (`buf+0x18`)
//! is sometimes a pool slot that was reserved and never committed, and the
//! reset's first use of it, the virtual call's `mov rax, [rcx]` at
//! title+0x9B2AEA, faults on the read. The bytes around it:
//!
//! ```text
//! 9B2AE1  48 8B 4E 18     mov  rcx, [rsi+18h]   ; L = buf->list (rsi = buf)
//! 9B2AE5  48 85 C9        test rcx, rcx
//! 9B2AE8  74 25           jz   9B2B0F
//! 9B2AEA  48 8B 01        mov  rax, [rcx]       ; the fault
//! 9B2AED  FF 50 30        call [rax+30h]
//! ...                                           ; b37 = 0, deleting dtor, buf->list = 0
//! 9B2B0F  48 B8 01..01    mov  rax, 101010101010101h   ; the tail, where L == 0 goes
//! ```
//!
//! A vectored handler, added last so larp's own handlers see their faults
//! first, takes that exact fault: it clears `buf->list` (the slot is leaked)
//! and `buf->b37` as the skipped block would, and resumes at 0x9B2B0F, the
//! place the `jz` takes when there is no list. The tail reads only rsi (buf)
//! and rsp (the frame after `sub rsp, 20h`), both the same as on that path;
//! rax and rcx it sets itself. Any other fault goes on untouched.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use windows_sys::Win32::System::Diagnostics::Debug::CONTEXT;

/// The faulting `mov rax, [rcx]`.
pub(crate) const FAULT_RVA: u64 = 0x9B_2AEA;
/// Where the `jz` goes when there is no list.
pub(crate) const RESUME_RVA: u64 = 0x9B_2B0F;
/// `mov rax, [rcx]; call [rax+30h]`, little-endian in the low six bytes.
const FAULT_BYTES: u64 = 0x30_50FF_018B_48;
/// `mov rax, imm64`.
const RESUME_BYTES: u64 = 0xB8_48;
const LIST: u64 = 0x18;
const ACTIVE: u64 = 0x37;

const ACCESS_VIOLATION: i32 = 0xC000_0005_u32 as i32;

static BASE: AtomicUsize = AtomicUsize::new(0);
static CAUGHT: AtomicU64 = AtomicU64::new(0);

/// How many times the fault was survived this run.
pub fn caught() -> u64 {
    CAUGHT.load(Ordering::Relaxed)
}

/// The fault as the handler sees it: the record's code and parameters, and
/// the faulting thread's registers.
pub(crate) struct Fault<'a> {
    pub code: i32,
    /// `ExceptionInformation[..NumberParameters]`: for an access violation,
    /// [0] is 0 for a read and [1] the address.
    pub params: &'a [usize],
    pub context: &'a CONTEXT,
}

/// The buffer (rsi) when this is exactly the title's bad target-scan list:
/// a read fault at title+[`FAULT_RVA`] on the expected bytes, at the address
/// in rcx, with rcx still the buffer's list. `read` reads 8 bytes (`None`
/// when it can't).
pub(crate) fn target_scan_buffer(base: u64, f: &Fault, read: impl Fn(u64) -> Option<u64>) -> Option<u64> {
    let c = f.context;
    if base == 0 || f.code != ACCESS_VIOLATION || f.params.len() < 2 || f.params[0] != 0 {
        return None;
    }
    if c.Rip != base + FAULT_RVA || f.params[1] as u64 != c.Rcx || c.Rcx == 0 {
        return None;
    }
    if read(c.Rip)? & 0xFFFF_FFFF_FFFF != FAULT_BYTES || read(base + RESUME_RVA)? & 0xFFFF != RESUME_BYTES {
        return None;
    }
    (read(c.Rsi + LIST)? == c.Rcx).then_some(c.Rsi)
}

/// Registers the handler for the title mapped at `base`, once; nothing with
/// `SIXM_TARGET_SCAN_GUARD=0`.
pub fn install(base: usize) {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn on_fault(info: *mut EXCEPTION_POINTERS) -> i32 {
        let base = BASE.load(Ordering::Relaxed) as u64;
        // SAFETY: the system passes the exception being dispatched and the
        // faulting thread's context; this is that thread.
        unsafe {
            let record = &*(*info).ExceptionRecord;
            let context = &mut *(*info).ContextRecord;
            let n = (record.NumberParameters as usize).min(record.ExceptionInformation.len());
            let fault = Fault { code: record.ExceptionCode, params: &record.ExceptionInformation[..n], context };
            // Only reached past the RIP and bytes checks: the code is the
            // title's own and buf+0x18 was read by the instruction before.
            let Some(buf) = target_scan_buffer(base, &fault, |a| Some((a as *const u64).read_unaligned())) else {
                return EXCEPTION_CONTINUE_SEARCH;
            };
            ((buf + LIST) as *mut u64).write_volatile(0);
            ((buf + ACTIVE) as *mut u8).write_volatile(0);
            context.Rip = base + RESUME_RVA;
            CAUGHT.fetch_add(1, Ordering::Relaxed);
            EXCEPTION_CONTINUE_EXECUTION
        }
    }
    if std::env::var("SIXM_TARGET_SCAN_GUARD").as_deref() == Ok("0") {
        tracing::info!("host: target-scan guard off (SIXM_TARGET_SCAN_GUARD=0)");
        return;
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        BASE.store(base, Ordering::Relaxed);
        // SAFETY: the handler acts only on the one fault it matches exactly.
        unsafe { AddVectoredExceptionHandler(0, Some(on_fault)) };
        // The handler runs on the title's threads mid-fault: the log is written from here.
        std::thread::spawn(|| {
            let mut said = 0;
            loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
                let n = caught();
                if n != said {
                    said = n;
                    tracing::warn!("title fault guarded: target-scan list at title+{FAULT_RVA:#x} ({n} so far)");
                }
            }
        });
        tracing::info!("host: target-scan guard on at title+{FAULT_RVA:#x}");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x1_4000_0000;
    const BUF: u64 = 0x2_5F0B_1F70;
    const LIST_AT: u64 = 0x2_D09C_0000;

    fn context(rip: u64, rcx: u64, rsi: u64) -> CONTEXT {
        // SAFETY: CONTEXT is plain data; all zero is a valid value.
        let mut c: CONTEXT = unsafe { std::mem::zeroed() };
        c.Rip = rip;
        c.Rcx = rcx;
        c.Rsi = rsi;
        c
    }

    /// The title's memory as the crash had it.
    fn memory(list: u64) -> impl Fn(u64) -> Option<u64> {
        move |a| match a {
            a if a == BASE + FAULT_RVA => Some(0x46C6_3050_FF01_8B48),
            a if a == BASE + RESUME_RVA => Some(0x0101_0101_0101_B848),
            a if a == BUF + LIST => Some(list),
            _ => None,
        }
    }

    #[test]
    fn the_exact_crash_is_matched() {
        let c = context(BASE + FAULT_RVA, LIST_AT, BUF);
        let f = Fault { code: ACCESS_VIOLATION, params: &[0, LIST_AT as usize], context: &c };
        assert_eq!(target_scan_buffer(BASE, &f, memory(LIST_AT)), Some(BUF));
    }

    #[test]
    fn another_rip_a_write_or_another_list_goes_on() {
        let ok = context(BASE + FAULT_RVA, LIST_AT, BUF);
        let read = [0, LIST_AT as usize];
        // Another instruction.
        let c = context(BASE + FAULT_RVA + 3, LIST_AT, BUF);
        assert_eq!(target_scan_buffer(BASE, &Fault { code: ACCESS_VIOLATION, params: &read, context: &c }, memory(LIST_AT)), None);
        // A write fault.
        let f = Fault { code: ACCESS_VIOLATION, params: &[1, LIST_AT as usize], context: &ok };
        assert_eq!(target_scan_buffer(BASE, &f, memory(LIST_AT)), None);
        // rcx no longer the buffer's list.
        let f = Fault { code: ACCESS_VIOLATION, params: &read, context: &ok };
        assert_eq!(target_scan_buffer(BASE, &f, memory(LIST_AT + 0x1000)), None);
        // The fault at another address than rcx.
        let f = Fault { code: ACCESS_VIOLATION, params: &[0, (LIST_AT + 8) as usize], context: &ok };
        assert_eq!(target_scan_buffer(BASE, &f, memory(LIST_AT)), None);
        // Another exception, or no base yet.
        let f = Fault { code: 0xC000_001D_u32 as i32, params: &read, context: &ok };
        assert_eq!(target_scan_buffer(BASE, &f, memory(LIST_AT)), None);
        let f = Fault { code: ACCESS_VIOLATION, params: &read, context: &ok };
        assert_eq!(target_scan_buffer(0, &f, memory(LIST_AT)), None);
        // Another build: the bytes differ.
        let other = |a| if a == BASE + FAULT_RVA { Some(0x9090_9090_9090_9090) } else { memory(LIST_AT)(a) };
        assert_eq!(target_scan_buffer(BASE, &f, other), None);
    }
}
