//! Native calls that cannot take the title down with them.
//!
//! A native given the wrong arguments (or one whose arguments nobody knows
//! yet) can fault. Without a guard the fault ends the title: its crash
//! reporter writes a dump and the process exits. Here a call runs through
//! [`call`], a trampoline in assembly that saves every register the calling
//! convention keeps (general and XMM) and notes its stack pointer in a
//! thread-local. A vectored handler, added last so larp's own handlers (the
//! write guards, the in-place reads) see their faults first, sends a thread
//! that faults inside a guarded call back to the trampoline's failure return
//! with that stack pointer. The frames the native had on the stack are
//! dropped as they are: nothing in them is ours to run destructors for.
//!
//! What a fault can leave behind is the title's, and only one piece of it is
//! known: the lock every handler enters first (`Script::native_lock`). A
//! faulted call leaves it held at the depth it reached; [`leave_lock`] takes
//! it back to the depth it had before the call. Anything else the native
//! had half done (an entity half made, a list half changed) stays half done:
//! the caller reports the fault, and keeps that native from being called
//! again in the run.

use std::cell::Cell;

std::arch::global_asm!(
    ".section .text,\"xr\"",
    ".p2align 4",
    ".globl larp_native_guarded",
    ".def larp_native_guarded; .scl 2; .type 32; .endef",
    ".seh_proc larp_native_guarded",
    // rcx: the handler, rdx: its call context, r8: where to note rsp.
    "larp_native_guarded:",
    "push rbx",
    ".seh_pushreg rbx",
    "push rbp",
    ".seh_pushreg rbp",
    "push rdi",
    ".seh_pushreg rdi",
    "push rsi",
    ".seh_pushreg rsi",
    "push r12",
    ".seh_pushreg r12",
    "push r13",
    ".seh_pushreg r13",
    "push r14",
    ".seh_pushreg r14",
    "push r15",
    ".seh_pushreg r15",
    "sub rsp, 0xC8",
    ".seh_stackalloc 0xC8",
    "movaps [rsp+0x20], xmm6",
    ".seh_savexmm xmm6, 0x20",
    "movaps [rsp+0x30], xmm7",
    ".seh_savexmm xmm7, 0x30",
    "movaps [rsp+0x40], xmm8",
    ".seh_savexmm xmm8, 0x40",
    "movaps [rsp+0x50], xmm9",
    ".seh_savexmm xmm9, 0x50",
    "movaps [rsp+0x60], xmm10",
    ".seh_savexmm xmm10, 0x60",
    "movaps [rsp+0x70], xmm11",
    ".seh_savexmm xmm11, 0x70",
    "movaps [rsp+0x80], xmm12",
    ".seh_savexmm xmm12, 0x80",
    "movaps [rsp+0x90], xmm13",
    ".seh_savexmm xmm13, 0x90",
    "movaps [rsp+0xA0], xmm14",
    ".seh_savexmm xmm14, 0xA0",
    "movaps [rsp+0xB0], xmm15",
    ".seh_savexmm xmm15, 0xB0",
    ".seh_endprologue",
    "mov [r8], rsp",
    "mov rax, rcx",
    "mov rcx, rdx",
    "call rax",
    "xor eax, eax",
    "jmp 2f",
    ".globl larp_native_guarded_fault",
    // The vectored handler lands here with rsp as noted above.
    "larp_native_guarded_fault:",
    "mov eax, 1",
    "2:",
    "movaps xmm6, [rsp+0x20]",
    "movaps xmm7, [rsp+0x30]",
    "movaps xmm8, [rsp+0x40]",
    "movaps xmm9, [rsp+0x50]",
    "movaps xmm10, [rsp+0x60]",
    "movaps xmm11, [rsp+0x70]",
    "movaps xmm12, [rsp+0x80]",
    "movaps xmm13, [rsp+0x90]",
    "movaps xmm14, [rsp+0xA0]",
    "movaps xmm15, [rsp+0xB0]",
    "add rsp, 0xC8",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop rsi",
    "pop rdi",
    "pop rbp",
    "pop rbx",
    "ret",
    ".seh_endproc",
);

unsafe extern "C" {
    /// Calls `handler(context)`; 0 when it returned, 1 when it faulted.
    fn larp_native_guarded(handler: usize, context: *mut u8, rsp: *mut u64) -> u32;
    static larp_native_guarded_fault: u8;
}

thread_local! {
    /// The trampoline's stack pointer while a guarded call runs on this
    /// thread; 0 outside one.
    static GUARDED_RSP: Cell<u64> = const { Cell::new(0) };
    /// The last fault caught on this thread: its code and address.
    static FAULT: Cell<(u32, u64)> = const { Cell::new((0, 0)) };
}

fn install() {
    use windows_sys::Win32::Foundation::{
        EXCEPTION_ACCESS_VIOLATION, EXCEPTION_ARRAY_BOUNDS_EXCEEDED, EXCEPTION_BREAKPOINT, EXCEPTION_DATATYPE_MISALIGNMENT,
        EXCEPTION_ILLEGAL_INSTRUCTION, EXCEPTION_IN_PAGE_ERROR, EXCEPTION_INT_DIVIDE_BY_ZERO, EXCEPTION_PRIV_INSTRUCTION,
        NTSTATUS, STATUS_FAIL_FAST_EXCEPTION, STATUS_STACK_BUFFER_OVERRUN,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn on_fault(info: *mut EXCEPTION_POINTERS) -> i32 {
        let rsp = GUARDED_RSP.with(Cell::get);
        if rsp == 0 {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        // SAFETY: the system passes the exception being dispatched and the
        // faulting thread's context; this is that thread.
        unsafe {
            let record = &*(*info).ExceptionRecord;
            let code = record.ExceptionCode;
            let ours = [
                EXCEPTION_ACCESS_VIOLATION,
                EXCEPTION_IN_PAGE_ERROR,
                EXCEPTION_ILLEGAL_INSTRUCTION,
                EXCEPTION_PRIV_INSTRUCTION,
                EXCEPTION_INT_DIVIDE_BY_ZERO,
                EXCEPTION_ARRAY_BOUNDS_EXCEEDED,
                EXCEPTION_DATATYPE_MISALIGNMENT,
                EXCEPTION_BREAKPOINT,
                STATUS_STACK_BUFFER_OVERRUN,
                STATUS_FAIL_FAST_EXCEPTION,
            ];
            if !ours.iter().any(|&c| c as NTSTATUS == code) {
                return EXCEPTION_CONTINUE_SEARCH;
            }
            FAULT.with(|f| f.set((code as u32, record.ExceptionAddress as u64)));
            GUARDED_RSP.with(|g| g.set(0));
            let context = &mut *(*info).ContextRecord;
            context.Rsp = rsp;
            context.Rip = std::ptr::addr_of!(larp_native_guarded_fault) as u64;
            EXCEPTION_CONTINUE_EXECUTION
        }
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: the handler moves only a thread that faulted inside a guarded
    // call, to that call's failure return.
    ONCE.call_once(|| unsafe {
        AddVectoredExceptionHandler(0, Some(on_fault));
    });
}

/// A fault a guarded call caught.
#[derive(Debug, Clone, Copy)]
pub struct Fault {
    pub code: u32,
    pub address: u64,
}

impl Fault {
    pub fn describe(&self, base: usize) -> String {
        let what = match self.code {
            0xC000_0005 => "access violation",
            0x8000_0003 => "breakpoint (an assert)",
            0xC000_001D => "illegal instruction",
            0xC000_0094 => "divide by zero",
            0xC000_0409 => "fail-fast",
            0xC000_0006 => "in-page error",
            _ => "fault",
        };
        let at = self.address as usize;
        let place = if at >= base && at < base + 0x1000_0000 { format!("title+{:#x}", at - base) } else { format!("{at:#x}") };
        format!("{what} ({:#x}) at {place}", self.code)
    }
}

/// Calls `handler(context)` under the guard. `Err` with the fault if it
/// faulted; each of `locks` (the title's recursive locks a native may
/// take, at most 8; all left by `unlock`) is then already back at its depth
/// before the call.
///
/// # Safety
/// `handler` is a native's handler and `context` its call context, on the
/// game thread with a script thread current. A fault is survived, not undone.
pub unsafe fn call(handler: usize, context: *mut u8, locks: &[usize], unlock: usize) -> Result<(), Fault> {
    install();
    let mut before = [0u32; 8];
    for (b, &l) in before.iter_mut().zip(locks) {
        *b = depth(l);
    }
    let faulted = GUARDED_RSP.with(|g| {
        // SAFETY: by the caller's contract; the cell is this thread's.
        let faulted = unsafe { larp_native_guarded(handler, context, g.as_ptr()) };
        g.set(0);
        faulted
    });
    if faulted == 0 {
        return Ok(());
    }
    // SAFETY: the title's locks and their leave function, on the thread
    // that holds them; the last taken left first.
    for (&l, &b) in locks.iter().zip(&before).rev() {
        unsafe { leave_lock(l, unlock, b) };
    }
    let (code, address) = FAULT.with(Cell::get);
    Err(Fault { code, address })
}

/// The native lock's depth held by this thread (0 if another or none holds it).
fn depth(lock: usize) -> u32 {
    if lock == 0 {
        return 0;
    }
    // SAFETY: the title's lock, a static of its image.
    unsafe {
        let word = (lock as *const u64).read_volatile();
        let me = windows_sys::Win32::System::Threading::GetCurrentThreadId();
        if (word >> 32) as u32 == me { ((lock + 0x10) as *const u32).read_volatile() } else { 0 }
    }
}

/// Leaves the native lock until this thread holds it at `depth` again (at
/// most 16 times).
///
/// # Safety
/// The title's lock and its leave function.
unsafe fn leave_lock(lock: usize, unlock: usize, depth_before: u32) {
    if lock == 0 || unlock == 0 {
        return;
    }
    let leave: extern "system" fn(usize) = unsafe { std::mem::transmute(unlock) };
    for _ in 0..16 {
        if depth(lock) <= depth_before {
            return;
        }
        leave(lock);
    }
}
