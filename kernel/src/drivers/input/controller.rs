//! Sole owner of i8042 command/data ports and both PS/2 channels.
use crate::arch::{in8, out8};
use deados_kernel::drivers::input::{Decoder, Event};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Error {
    Timeout,
    Controller,
    Device,
}
pub(crate) struct Controller {
    decoder: Decoder,
}
impl Controller {
    /// Before USER input registration, stop both channels and discard firmware
    /// receive state. Afterwards this object owns every status/data read.
    pub(crate) fn initialize() -> Result<Self, Error> {
        Self::command(0xad)?;
        Self::command(0xa7)?;
        for _ in 0..64 {
            if Self::status() & 1 == 0 {
                break;
            }
            // SAFETY: initialization has sole ownership of the receive register.
            unsafe {
                in8(0x60);
            }
        }
        if Self::status() & 1 != 0 {
            return Err(Error::Controller);
        }
        Self::command(0x20)?;
        let config = Self::receive(false)?;
        Self::command(0x60)?;
        Self::data((config & !0x33) | 0x40)?; // polling, both clocks, set-1 translation
        Self::command(0xae)?;
        Self::command(0xa8)?;
        Self::device(false, 0xf6)?;
        Self::device(false, 0xf4)?;
        Self::device(true, 0xf6)?;
        Self::device(true, 0xf4)?;
        Ok(Self {
            decoder: Decoder::default(),
        })
    }
    fn status() -> u8 {
        // SAFETY: this controller is the only i8042 port owner.
        unsafe { in8(0x64) }
    }
    fn writable() -> Result<(), Error> {
        for _ in 0..100_000 {
            if Self::status() & 2 == 0 {
                return Ok(());
            }
            core::hint::spin_loop();
        }
        Err(Error::Timeout)
    }
    fn command(value: u8) -> Result<(), Error> {
        Self::writable()?;
        unsafe {
            out8(0x64, value);
        }
        Ok(())
    }
    fn data(value: u8) -> Result<(), Error> {
        Self::writable()?;
        unsafe {
            out8(0x60, value);
        }
        Ok(())
    }
    fn receive(auxiliary: bool) -> Result<u8, Error> {
        for _ in 0..100_000 {
            let status = Self::status();
            if status & 1 != 0 {
                let byte = unsafe { in8(0x60) };
                if status & 0xc0 != 0 {
                    return Err(Error::Controller);
                }
                if (status & 0x20 != 0) == auxiliary {
                    return Ok(byte);
                }
                // Input has not been published during device initialization.
            }
            core::hint::spin_loop();
        }
        Err(Error::Timeout)
    }
    fn device(auxiliary: bool, value: u8) -> Result<(), Error> {
        for _ in 0..3 {
            if auxiliary {
                Self::command(0xd4)?;
            }
            Self::data(value)?;
            match Self::receive(auxiliary)? {
                0xfa => return Ok(()),
                0xfe => continue,
                _ => return Err(Error::Device),
            }
        }
        Err(Error::Device)
    }
    pub(crate) fn stop(&mut self) -> Result<(), Error> {
        Self::device(false, 0xf5)?;
        Self::device(true, 0xf5)?;
        Self::command(0xad)?;
        Self::command(0xa7)
    }
    pub(crate) fn next(&mut self) -> Option<Event> {
        for _ in 0..32 {
            let status = Self::status();
            if status & 1 == 0 {
                return None;
            }
            let byte = unsafe { in8(0x60) };
            if let Some(event) = self.decoder.feed(status, byte) {
                return Some(event);
            }
        }
        None
    }
}
