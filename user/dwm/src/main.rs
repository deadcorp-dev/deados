//! The boot-selected compositor has one thread and one private reservation.
#![no_std]
#![no_main]
extern crate deados_startup;

use deados_abi::compositor::*;
use deados_bindings::{ExitProcess, VirtualAlloc};

#[link(name = "deados_runtime", kind = "raw-dylib")]
unsafe extern "system" {
    fn DeadOSCompositor(command: u64, buffer: *mut u32, argument: u64) -> u64;
}

fn service(command: u64, buffer: *mut u32, argument: u64) -> u64 {
    // SAFETY: the provider forwards the address as a scalar. The session
    // validates every range and retains no user pointers across waits.
    unsafe { DeadOSCompositor(command, buffer, argument) }
}

const BLOCK: usize = 64 * 1024 / size_of::<u32>();
const LIMIT: usize = (INPUT_WORDS + OUTPUT_WORDS).next_multiple_of(BLOCK);

struct Buffer {
    base: *mut u32,
    committed: usize,
}

impl Buffer {
    fn grow(&mut self, words: usize) -> bool {
        if words > LIMIT {
            return false;
        }
        if words <= self.committed {
            return true;
        }
        let end = words.next_multiple_of(BLOCK);
        let at = self.base.wrapping_add(self.committed).cast();
        // SAFETY: commit only the next aligned portion of our reservation.
        if unsafe { VirtualAlloc(at, (end - self.committed) * 4, 0x1000, 4) } != at {
            return false;
        }
        self.committed = end;
        true
    }

    fn storage(&mut self) -> &mut [u32] {
        // SAFETY: the committed prefix is zero-initialized or written by
        // ACQUIRE. Only this thread can access the private allocation.
        unsafe { core::slice::from_raw_parts_mut(self.base, self.committed) }
    }
}

fn run() -> u32 {
    if service(WAIT, core::ptr::null_mut(), 0) != 1 {
        return 5;
    }
    // SAFETY: reserve private storage for the process lifetime.
    let base = unsafe { VirtualAlloc(core::ptr::null_mut(), LIMIT * 4, 0x2000, 4).cast() };
    let mut buffer = Buffer { base, committed: 0 };
    if base.is_null() || !buffer.grow(BLOCK) {
        return 8;
    }
    loop {
        let words = service(ACQUIRE, base, buffer.committed as u64) as usize;
        if words > INPUT_WORDS {
            return 13;
        }
        if words > buffer.committed {
            if !buffer.grow(words) {
                return 8;
            }
            continue;
        }
        if words != 0 {
            let Some(extra) = deados_dwm::scratch_words(&buffer.storage()[..words]) else {
                return 13;
            };
            if !buffer.grow(words + extra) {
                return 8;
            }
            let (snapshot, scratch) = buffer.storage().split_at_mut(words);
            let Some((fence, pixels)) = deados_dwm::compose(snapshot, scratch) else {
                return 13;
            };
            let feedback = service(PRESENT, pixels.as_ptr().cast_mut(), fence);
            if feedback != 0 && feedback != fence {
                return 31;
            }
        }
        if service(WAIT, core::ptr::null_mut(), 0) != 1 {
            return 5;
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let status = run();
    unsafe { ExitProcess(status) }
}
