//! Single boot-processor COM1 owner, with bounded transmitter polling.
use crate::arch::{in8, out8};
use core::fmt;
pub(crate) struct Serial;
impl Serial {
    pub(crate) fn initialize() -> Self {
        // SAFETY: init creates the only live COM1 owner with interrupts disabled.
        unsafe {
            out8(0x3f9, 0);
            out8(0x3fb, 0x80);
            out8(0x3f8, 1);
            out8(0x3f9, 0);
            out8(0x3fb, 3);
            out8(0x3fa, 0xc7);
            out8(0x3fc, 0x0b);
        }
        Self
    }
    pub(crate) fn emergency() -> Self {
        Self
    }
    fn byte(&mut self, value: u8) -> fmt::Result {
        for _ in 0..100_000 {
            // SAFETY: this is the sole processor's serial owner, or fatal panic.
            if unsafe { in8(0x3fd) } & 0x20 != 0 {
                unsafe {
                    out8(0x3f8, value);
                }
                return Ok(());
            }
            core::hint::spin_loop();
        }
        Err(fmt::Error)
    }
}
impl fmt::Write for Serial {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if ENABLED.load(Ordering::Relaxed) {
            let _ = with_log(|log| {
                for &byte in text.as_bytes() {
                    log.data[log.end as usize % CAPACITY] = byte;
                    log.end += 1;
                }
            });
        }
        for byte in text.bytes() {
            if byte == b'\n' {
                self.byte(b'\r')?;
            }
            self.byte(byte)?;
        }
        Ok(())
    }
}

use core::sync::atomic::{AtomicBool, Ordering};
const CAPACITY: usize = 65536;
struct Log {
    data: [u8; CAPACITY],
    end: u64,
}
static mut LOG: Log = Log {
    data: [0; CAPACITY],
    end: 0,
};
static ENABLED: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);

pub(crate) fn enable_log() {
    ENABLED.store(true, Ordering::Relaxed);
}

// Never spin in a panic or an interrupt that interrupted another writer.
fn with_log<T>(f: impl FnOnce(&mut Log) -> T) -> Option<T> {
    BUSY.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .ok()?;
    // SAFETY: the atomic guard excludes concurrent and reentrant access.
    let result = f(unsafe { &mut *(&raw mut LOG) });
    BUSY.store(false, Ordering::Release);
    Some(result)
}

pub(crate) fn read_log(cursor: u64, bytes: &mut [u8]) -> Option<(u64, usize)> {
    with_log(|log| {
        let start = cursor
            .max(log.end.saturating_sub(CAPACITY as u64))
            .min(log.end);
        let n = bytes.len().min((log.end - start) as usize);
        for (i, b) in bytes[..n].iter_mut().enumerate() {
            *b = log.data[(start as usize + i) % CAPACITY];
        }
        (start, n)
    })
}
