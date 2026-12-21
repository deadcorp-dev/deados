//! Sole owner of i8042 ports. Protocol sequencing is independently testable.
use crate::{
    arch::{in8, out8},
    drivers::{
        bootlog,
        clock::{Clock, ticks},
    },
};
use deados_kernel::drivers::input::{
    Decoder, Event,
    ps2::{self, Bus},
};

struct Ports {
    hz: u64,
    start: u64,
    polls: u32,
}
impl Ports {
    fn new() -> Self {
        let hz = Clock::calibrate_tsc().unwrap_or(0);
        if hz == 0 {
            bootlog::line(format_args!(
                "deados: i8042 calibration unavailable; using bounded poll fallback"
            ));
        }
        Self {
            hz,
            start: 0,
            polls: 0,
        }
    }
}
impl Bus for Ports {
    fn status(&mut self) -> u8 {
        unsafe { in8(0x64) }
    }
    fn read_data(&mut self) -> u8 {
        unsafe { in8(0x60) }
    }
    fn write_command(&mut self, value: u8) {
        // The protocol owner admitted the input buffer before writing.
        unsafe { out8(0x64, value) }
    }
    fn write_data(&mut self, value: u8) {
        unsafe { out8(0x60, value) }
    }
    fn begin_wait(&mut self) {
        self.start = ticks();
        self.polls = 0;
    }
    fn expired(&mut self) -> bool {
        self.polls += 1;
        // Bounded even if firmware has no usable PIT/TSC calibration or the
        // sampled TSC stops advancing. Real controllers may respond slowly.
        if self.polls >= 2_000_000
            || (self.hz != 0 && ticks().wrapping_sub(self.start) >= self.hz / 2)
        {
            return true;
        }
        core::hint::spin_loop();
        false
    }
    fn settle(&mut self) {
        if self.hz == 0 {
            // Status reads have no side effects; keep the fallback bounded.
            for _ in 0..16 {
                let _ = self.status();
            }
            return;
        }
        let start = ticks();
        let delay = self.hz.div_ceil(125_000); // 8 us (IBM Type 1: at least 7 us)
        for _ in 0..100_000 {
            if ticks().wrapping_sub(start) >= delay {
                break;
            }
            core::hint::spin_loop();
        }
    }
}

pub(crate) struct Controller {
    ports: Ports,
    keyboard: bool,
    mouse: Option<ps2::MouseFormat>,
    decoder: Decoder,
}
impl Controller {
    /// PnP donates exclusive ports before this call. Publish only successfully
    /// configured channels; failed channels are inhibited by the protocol.
    pub(crate) fn initialize(elitebook: bool) -> Result<Self, u32> {
        let mut ports = Ports::new();
        let probe_pad = elitebook && ports.hz >= 1000;
        let result = ps2::start(&mut ports, probe_pad).map_err(|error| {
            bootlog::line(format_args!("deados: i8042 controller failed: {error:?}"));
            0xc0000185u32
        })?;
        bootlog::line(format_args!("deados: i8042 config={:#04x}", result.config));
        for (name, channel) in [
            ("keyboard", result.keyboard),
            ("mouse", result.mouse.map(|_| ())),
        ] {
            match channel {
                Ok(()) => bootlog::line(format_args!("deados: i8042 {name} started")),
                Err(error) => bootlog::line(format_args!("deados: i8042 {name} failed: {error:?}")),
            }
        }
        let keyboard = result.keyboard.is_ok();
        let mouse = result.mouse.ok();
        if let Some(ps2::MouseFormat::Synaptics { stick }) = mouse {
            bootlog::line(format_args!(
                "deados: i8042 Synaptics AUX3 absolute W mode, AUX0 stick={stick}"
            ));
        } else if probe_pad {
            bootlog::line(format_args!(
                "deados: i8042 Synaptics unavailable, legacy AUX"
            ));
        }
        if !keyboard && mouse.is_none() {
            return Err(0xc0000185);
        }
        Ok(Self {
            ports,
            keyboard,
            mouse,
            decoder: Decoder::new(mouse.unwrap_or_default()),
        })
    }

    pub(crate) fn channels(&self) -> (bool, bool) {
        (self.keyboard, self.mouse.is_some())
    }

    pub(crate) fn has_wheel(&self) -> bool {
        matches!(
            self.mouse,
            Some(ps2::MouseFormat::Wheel | ps2::MouseFormat::Synaptics { .. })
        )
    }

    pub(crate) fn stop(&mut self) -> Result<(), ps2::Failure> {
        self.keyboard = false;
        self.decoder = Decoder::default();
        ps2::stop(&mut self.ports, self.mouse.take())
    }

    pub(crate) fn next(&mut self) -> Option<Event> {
        if let Some(event) = self.decoder.pending() {
            return Some(event);
        }
        for _ in 0..32 {
            let status = self.ports.status();
            if status == 0xff || status & 1 == 0 {
                return None;
            }
            self.ports.settle();
            let byte = self.ports.read_data();
            if if status & 0x20 != 0 {
                self.mouse.is_none()
            } else {
                !self.keyboard
            } {
                continue;
            }
            let ms = if matches!(self.mouse, Some(ps2::MouseFormat::Synaptics { .. }))
                && status & 0x20 != 0
            {
                ticks() / (self.ports.hz / 1000)
            } else {
                0
            };
            if let Some(event) = self.decoder.feed_at(status, byte, ms) {
                return Some(event);
            }
        }
        None
    }
}
