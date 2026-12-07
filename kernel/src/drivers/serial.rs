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
        for byte in text.bytes() {
            if byte == b'\n' {
                self.byte(b'\r')?;
            }
            self.byte(byte)?;
        }
        Ok(())
    }
}
