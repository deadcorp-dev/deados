//! Single boot-processor COM1 owner, with bounded transmitter polling.
//! Registers: [PC16550D data sheet](https://pdos.csail.mit.edu/6.828/2018/readings/hardware/PC16550D.pdf).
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
            // Both bits are set when the FIFOs are on. Older parts have none.
            let fifo = in8(0x3fa) & 0xc0 == 0xc0;
            DEPTH.store(if fifo { 16 } else { 1 }, Ordering::Relaxed);
            ROOM.store(0, Ordering::Relaxed);
        }
        Self
    }
    pub(crate) fn emergency() -> Self {
        Self
    }
    fn byte(&mut self, value: u8) -> fmt::Result {
        for _ in 0..100_000 {
            let room = ROOM.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
            // SAFETY: this is the sole processor's serial owner, or fatal panic.
            if room.is_ok() {
                unsafe {
                    out8(0x3f8, value);
                }
                return Ok(());
            }
            // The bit means that the whole FIFO is empty. A processor that
            // reports a fatal error may interleave with the owner; only one
            // of them counts the space.
            if unsafe { in8(0x3fd) } & 0x20 != 0 {
                let depth = DEPTH.load(Ordering::Relaxed);
                let _ = ROOM.compare_exchange(0, depth, Ordering::Relaxed, Ordering::Relaxed);
                continue;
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

use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
/// Bytes the transmitter takes once it is empty, and how many of them are
/// left. The FIFO only drains, so the count stays valid between messages.
static DEPTH: AtomicU8 = AtomicU8::new(1);
static ROOM: AtomicU8 = AtomicU8::new(0);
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
