//! Position-independent guards for the b99f876b74d4a77f title. The failure
//! targets belong to the original functions, including their cleanup/unwind.

pub(super) const VEHICLE_AT: usize = 0x35F_43BA;
pub(super) const VEHICLE_BYTES: [u8; 16] = [
    0xF6, 0x40, 0x28, 4, 0x0F, 0x84, 0x4A, 0x21, 0, 0, 0x8A, 0x46, 0x31, 0x8A, 0x4E, 0x36,
];
pub(super) const SETUP_AT: usize = 0x153_7542;
pub(super) const SETUP_BYTES: [u8; 16] = [
    0xC5, 0xFA, 0x10, 0x8F, 0x6C, 6, 0, 0, 0xC5, 0xFA, 0x10, 0x97, 0x70, 6, 0, 0,
];
pub(super) const RECORD_AT: usize = 0x153_7562;
pub(super) const RECORD_BYTES: [u8; 16] = [
    0x48, 0x8B, 0x87, 0x90, 5, 0, 0, 0x8B, 0x40, 0x20, 0x83, 0xC0, 0xFD, 0x83, 0xF8, 2,
];
pub(super) const ARRAY_AT: usize = 0x153_73FA;
pub(super) const ARRAY_BYTES: [u8; 19] = [
    0x44, 0x8B, 0x44, 0x10, 0x20, 0x41, 0x83, 0xC0, 0xFD, 0x41, 0x83, 0xF8, 2, 0x0F, 0x83, 0xDA, 0,
    0, 0,
];
pub(super) const ARRAY_SCAN_AT: usize = 0x153_744C;
pub(super) const ARRAY_SCAN_BYTES: [u8; 18] = [
    0x48, 0x8B, 0x86, 0x98, 5, 0, 0, 0x01, 0xD1, 0x31, 0xD2, 0xC1, 0xE1, 3, 0x48, 0x8D, 0x0C, 0x89,
];

pub(super) fn jump(to: usize) -> [u8; 14] {
    let mut bytes = [0u8; 14];
    bytes[..2].copy_from_slice(&[0xFF, 0x25]);
    bytes[6..].copy_from_slice(&(to as u64).to_le_bytes());
    bytes
}

/// A short conditional branch to the absolute failure jump appended last.
fn finish(mut code: Vec<u8>, branches: &[usize], resume: usize, failure: usize) -> Vec<u8> {
    code.extend_from_slice(&jump(resume));
    for &displacement in branches {
        code[displacement] =
            u8::try_from(code.len() - displacement - 1).expect("short guard branch");
    }
    code.extend_from_slice(&jump(failure));
    code
}

pub(super) fn vehicle(resume: usize, failure: usize) -> Vec<u8> {
    finish(
        vec![
            0x48, 0x85, 0xC0, 0x74, 0, // test rax,rax; jz failure
            0xF6, 0x40, 0x28, 4, 0x74, 0, // original bit test; jz failure
            0x8A, 0x46, 0x31, 0x8A, 0x4E, 0x36, // original AL/CL loads
        ],
        &[4, 10],
        resume,
        failure,
    )
}

pub(super) fn setup(resume: usize, failure: usize) -> Vec<u8> {
    let mut code = vec![
        0x48, 0x83, 0xBF, 0x90, 5, 0, 0, 0, 0x74, 0, // cmp [rdi+590h],0; jz failure
        0x48, 0x83, 0xBF, 0x98, 5, 0, 0, 0, 0x74, 0, // cmp [rdi+598h],0; jz failure
    ];
    code.extend_from_slice(&SETUP_BYTES);
    finish(code, &[9, 19], resume, failure)
}

pub(super) fn record(resume: usize, failure: usize) -> Vec<u8> {
    let mut code = RECORD_BYTES[..7].to_vec(); // mov rax,[rdi+590h]
    code.extend_from_slice(&[0x48, 0x85, 0xC0, 0x74, 0]);
    // Replay load, subtract and compare. The original JAE at resume must
    // see the exact comparison flags, not the pointer test's flags.
    code.extend_from_slice(&RECORD_BYTES[7..]);
    finish(code, &[11], resume, failure)
}

pub(super) fn array(resume: usize, failure: usize) -> Vec<u8> {
    let mut code = vec![0x48, 0x85, 0xC0, 0x74, 0]; // test array base
    code.extend_from_slice(&ARRAY_BYTES[..13]); // indexed load, subtract, compare
    code.extend_from_slice(&[0x73, 0]); // original JAE, relocated to failure
    finish(code, &[4, 19], resume, failure)
}

/// The other branch of the same state machine scans the array for status 3.
/// Check it too so recovery cannot merely move the null read to that loop.
pub(super) fn array_scan(resume: usize, failure: usize) -> Vec<u8> {
    let mut code = ARRAY_SCAN_BYTES[..7].to_vec();
    code.extend_from_slice(&[0x48, 0x85, 0xC0, 0x74, 0]);
    code.extend_from_slice(&ARRAY_SCAN_BYTES[7..]);
    finish(code, &[11], resume, failure)
}

#[cfg(all(test, target_arch = "x86_64", target_os = "windows"))]
mod tests {
    use super::*;
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualAlloc(at: *const c_void, len: usize, kind: u32, protect: u32) -> *mut u8;
        fn VirtualFree(at: *mut u8, size: usize, kind: u32) -> i32;
        fn FlushInstructionCache(process: isize, at: *const u8, len: usize) -> i32;
    }

    struct Harness(*mut u8);
    impl Drop for Harness {
        fn drop(&mut self) {
            unsafe {
                VirtualFree(self.0, 0, 0x8000);
            }
        }
    }
    impl Harness {
        fn new(
            wrapper: &[u8],
            valid: &[u8],
            fail: &[u8],
            make: impl FnOnce(usize, usize) -> Vec<u8>,
        ) -> Self {
            unsafe {
                let p = VirtualAlloc(std::ptr::null(), 512, 0x3000, 0x40);
                assert!(!p.is_null());
                let h = Self(p);
                let stub = make(p.add(64) as usize, p.add(128) as usize);
                for (offset, bytes) in [
                    (0, wrapper),
                    (wrapper.len(), jump(p.add(192) as usize).as_slice()),
                    (64, valid),
                    (128, fail),
                    (192, &stub),
                ] {
                    assert!(offset + bytes.len() <= 512);
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), p.add(offset), bytes.len());
                }
                assert_ne!(FlushInstructionCache(-1, p, 512), 0);
                h
            }
        }
        unsafe fn call(&self, a: usize, b: usize) -> u64 {
            let f: extern "system" fn(usize, usize) -> u64 = unsafe { std::mem::transmute(self.0) };
            f(a, b)
        }
    }

    #[test]
    fn vehicle_null_disabled_and_valid_paths() {
        // Save RSI; supply RAX=arg1, RSI=arg2. Return the original AL/CL loads.
        let h = Harness::new(
            &[0x56, 0x48, 0x89, 0xC8, 0x48, 0x89, 0xD6],
            &[
                0x0F, 0xB6, 0xC0, 0x0F, 0xB6, 0xC9, 0xC1, 0xE1, 8, 0x09, 0xC8, 0x5E, 0xC3,
            ],
            &[0xB8, 0, 0, 1, 0, 0x5E, 0xC3],
            vehicle,
        );
        unsafe {
            assert_eq!(h.call(0, 0), 0x10000);
            let mut object = [0u8; 0x29];
            assert_eq!(h.call(object.as_ptr() as usize, 0), 0x10000);
            let mut entity = [0u8; 0x37];
            entity[0x31] = 0xA5;
            entity[0x36] = 0x5A;
            object[0x28] = 4;
            assert_eq!(
                h.call(object.as_ptr() as usize, entity.as_ptr() as usize),
                0x5AA5
            );
            object[0x28] = 0xFB;
            assert_eq!(h.call(object.as_ptr() as usize, 0), 0x10000);
        }
    }

    #[test]
    fn setup_rejects_partial_allocations_and_replays_both_float_loads() {
        // Save RDI; supply the state object. Valid returns both float bit patterns.
        let h = Harness::new(
            &[0x57, 0x48, 0x89, 0xCF],
            &[
                0xC5, 0xF9, 0x7E, 0xC8, 0xC5, 0xF9, 0x7E, 0xD2, 0x48, 0xC1, 0xE2, 32, 0x48, 0x09,
                0xD0, 0x5F, 0xC3,
            ],
            &[0xB8, 0, 0, 1, 0, 0x5F, 0xC3],
            setup,
        );
        let mut state = [0u64; 0x690 / 8];
        // +66Ch straddles a qword; write the values explicitly.
        unsafe {
            let p = state.as_mut_ptr().cast::<u8>();
            p.add(0x66C).cast::<u32>().write_unaligned(0x3F800000);
            p.add(0x670).cast::<u32>().write_unaligned(0x40000000);
            for (a, b) in [(0, 0), (1, 0), (0, 1)] {
                state[0x590 / 8] = a;
                state[0x598 / 8] = b;
                assert_eq!(h.call(state.as_ptr() as usize, 0), 0x10000);
            }
            state[0x590 / 8] = 1;
            state[0x598 / 8] = 1;
            assert_eq!(h.call(state.as_ptr() as usize, 0), 0x400000003F800000);
        }
    }

    #[test]
    fn record_preserves_unsigned_comparison_flags() {
        // SBB returns -1 iff the original comparison sets carry (status 3/4).
        let h = Harness::new(
            &[0x57, 0x48, 0x89, 0xCF],
            &[0x19, 0xC0, 0x5F, 0xC3],
            &[0xB8, 0, 0, 1, 0, 0x5F, 0xC3],
            record,
        );
        let mut state = [0u64; 0x600 / 8];
        let mut item = [0u32; 10];
        unsafe {
            assert_eq!(h.call(state.as_ptr() as usize, 0), 0x10000);
            state[0x590 / 8] = item.as_ptr() as u64;
            for status in [0, 1, 2, 3, 4, 5, u32::MAX] {
                item[8] = status;
                assert_eq!(
                    h.call(state.as_ptr() as usize, 0),
                    if status == 3 || status == 4 {
                        u32::MAX as u64
                    } else {
                        0
                    }
                );
            }
        }
    }

    #[test]
    fn array_checks_base_and_preserves_indexed_record_semantics() {
        // Supply RAX=base,RDX=record offset; return status-3 on the valid branch.
        let h = Harness::new(
            &[0x48, 0x89, 0xC8],
            &[0x44, 0x89, 0xC0, 0xC3],
            &[0xB8, 0, 0, 1, 0, 0xC3],
            array,
        );
        let mut items = [0u32; 20];
        unsafe {
            assert_eq!(h.call(0, 0), 0x10000);
            items[8] = 3;
            items[18] = 4;
            assert_eq!(h.call(items.as_ptr() as usize, 0), 0);
            assert_eq!(h.call(items.as_ptr() as usize, 40), 1);
            for status in [0, 1, 2, 5, u32::MAX] {
                items[8] = status;
                assert_eq!(h.call(items.as_ptr() as usize, 0), 0x10000);
            }
        }
    }

    #[test]
    fn second_array_loop_checks_base_and_preserves_record_extent() {
        let h = Harness::new(
            &[0x56, 0x48, 0x89, 0xCE, 0xB9, 1, 0, 0, 0],
            &[0x48, 0x89, 0xC8, 0x5E, 0xC3],
            &[0xB8, 0, 0, 1, 0, 0x5E, 0xC3],
            array_scan,
        );
        let mut state = [0u64; 0x600 / 8];
        unsafe {
            assert_eq!(h.call(state.as_ptr() as usize, 0), 0x10000);
            state[0x598 / 8] = 1;
            assert_eq!(h.call(state.as_ptr() as usize, 0), 40);
            assert_eq!(h.call(state.as_ptr() as usize, 2), 120);
        }
    }
}
