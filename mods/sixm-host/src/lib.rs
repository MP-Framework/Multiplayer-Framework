//! A mod host that needs nothing of larp but to be loaded: it finds the
//! mapped title, hooks its script update, and runs the DLLs in the `sixm`
//! folder beside itself with `larp_mod_api`, as our larp does.

#[path = "runtime/guard.rs"]
mod guard;
#[path = "runtime/mods.rs"]
mod mods;
#[path = "runtime/world.rs"]
mod world;
mod host;

/// What `mods` asks of larp's native trace, which a stock larp has none of.
mod scripttrace {
    pub(crate) fn started(_hash: u32, _id: u32) {}
    pub(crate) fn set_blocked(_native: u64, _on: bool) -> Result<(), String> {
        Err("blocking natives needs our larp".into())
    }
    pub(crate) fn blocked_list() -> String {
        String::new()
    }
}

mod hooks {
    use std::sync::atomic::{AtomicU32, Ordering};

    pub(crate) static TLS_INDEX: AtomicU32 = AtomicU32::new(0);

    /// The title's static TLS block on this thread.
    pub(crate) fn title_tls_block() -> usize {
        let array: usize;
        // SAFETY: reads the TEB's pointer to the calling thread's TLS array.
        unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
        let index = TLS_INDEX.load(Ordering::Relaxed) as usize;
        // SAFETY: the array has a slot for every TLS index of the process.
        unsafe { ((array + index * 8) as *const usize).read() }
    }
}

#[unsafe(no_mangle)]
extern "system" fn DllMain(module: usize, reason: u32, _: usize) -> i32 {
    if reason == 1 {
        // Nothing may be waited for here: the work is a thread's.
        std::thread::spawn(move || host::run(module));
    }
    1
}

/// Diagnostic export: the real table supplied to larp_mod_main, not a
/// relabelled older ABI. Kept separate from the runner's own API crate.
#[unsafe(no_mangle)]
pub extern "C" fn sixm_host_abi_version() -> u32 { mods::api().version }

#[unsafe(no_mangle)]
pub extern "C" fn sixm_host_api_size() -> u32 { mods::api().size }

#[cfg(test)]
mod tests {
    #[test]
    fn neo_bridge_supplies_the_complete_sixm_v4_table() {
        assert_eq!(super::sixm_host_abi_version(), 4);
        assert_eq!(super::sixm_host_api_size() as usize, std::mem::size_of::<larp_mod_api::Api>());
        assert_eq!(std::mem::offset_of!(larp_mod_api::Api, typed) + 8,
            super::sixm_host_api_size() as usize);
        assert!(larp_mod_api::Mod::new(super::mods::api(), "abi-smoke").is_some());
        // A v3 header or a truncated v4 table must still be refused.
        for legacy in [true, false] {
            let mut copy = Box::new(unsafe { std::ptr::read(super::mods::api()) });
            if legacy { copy.version = 3; } else { copy.size -= 8; }
            assert!(larp_mod_api::Mod::new(Box::leak(copy), "abi-smoke").is_none());
        }
    }
}
