//! Dedicated ACPI EC on the EliteBook 8460p. Access is serialized on the
//! desktop BSP. The firmware declares NoLock and no _GLK requirement.
use super::{clock::Clock, pci, serial::Serial};
use crate::arch::{
    in8, out8,
    power::{EliteBookPower, Firmware, Tables},
};
use core::fmt::Write;
use deados_bootinfo::BootInfo;
use deados_kernel::power::battery::{self, Error, Ports, Reading};

struct Ec<'a> {
    clock: &'a Clock,
    start: u64,
}

impl Ports for Ec<'_> {
    fn status(&mut self) -> u8 {
        unsafe { in8(0x66) }
    }
    fn read_command(&mut self) {
        unsafe { out8(0x66, 0x80) }
    }
    fn address(&mut self, offset: u8) {
        unsafe { out8(0x62, offset) }
    }
    fn data(&mut self) -> u8 {
        unsafe { in8(0x62) }
    }
    fn expired(&self) -> bool {
        self.clock.milliseconds().wrapping_sub(self.start) >= 20
    }
}

pub(crate) struct Monitor {
    firmware: Option<&'static EliteBookPower>,
    last: Option<u64>,
    reading: Reading,
    stopped: bool,
}

pub(crate) fn matches(inventory: &pci::Inventory) -> bool {
    inventory
        .find(0x8086, 0x1c4f, 0x0601)
        .is_some_and(|record| {
            let a = record.address;
            (a.segment, a.bus, a.device, a.function) == (0, 0, 31, 0)
                && inventory.function(record).read(0x2c) == 0x161c_103c
        })
}

impl Monitor {
    pub(crate) fn start(lpc: bool, tables: &'static Tables, boot: &BootInfo<'_>) -> Option<Self> {
        if !lpc {
            return None;
        }
        let fadt = tables.find(u32::from_le_bytes(*b"FACP"))?;
        if !battery::elitebook(fadt, &Firmware(boot)) {
            let _ = writeln!(
                Serial::emergency(),
                "deados: unsupported EliteBook EC layout"
            );
            return None;
        }
        let _ = writeln!(Serial::emergency(), "deados: EliteBook EC0 battery monitor");
        let firmware = tables.elitebook.as_ref();
        if firmware.is_some() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: EC0 GACS/GBAP with HPDF Global Lock"
            );
        }
        if let Some(thermal) = firmware.and_then(|power| power.thermal.as_ref()) {
            let _ = writeln!(
                Serial::emergency(),
                "deados: F.22 thermal wake probe (private zone mask) {:?}",
                thermal.probe_wake()
            );
        }
        Some(Self {
            firmware,
            last: None,
            reading: Reading::default(),
            stopped: false,
        })
    }

    /// Startup and successful resume invalidate even a recent cached
    /// power reading. Only try the optional fan read after a complete
    /// sample, with a separate deadline and the same EC transaction owner.
    pub(crate) fn refresh(&mut self, clock: &Clock) {
        self.last = None;
        if self.read(clock).ac.is_none() {
            return;
        }
        let Some(thermal) = self.firmware.and_then(|power| power.thermal.as_ref()) else {
            return;
        };
        let mut ec = Ec {
            clock,
            start: clock.milliseconds(),
        };
        match battery::fan_counter(&mut ec) {
            Ok(raw) => {
                let rpm = thermal.fan_rpm(raw);
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: EC0 fan FRDC={raw} GFRM rpm={rpm:?}"
                );
            }
            Err(error) => {
                if error == Error::Timeout {
                    self.stopped = true;
                    self.reading = Reading::default();
                }
                let _ = writeln!(Serial::emergency(), "deados: EC0 fan unavailable {error:?}");
            }
        }
    }

    pub(crate) fn read(&mut self, clock: &Clock) -> Reading {
        let start = clock.milliseconds();
        if self.stopped || self.last.is_some_and(|t| start.wrapping_sub(t) < 1000) {
            return self.reading;
        }
        let first = self.last.is_none();
        self.last = Some(start);
        let mut ec = Ec { clock, start };
        let sample = if let Some(power) = self.firmware {
            battery::sample_with(&mut ec, |raw| power.source(raw))
        } else {
            battery::sample(&mut ec)
        };
        // An incomplete transaction can leave an outstanding response.
        // Never start a second command over it.
        self.stopped = sample == Err(Error::Timeout);
        let reading = sample.unwrap_or_default();
        if first || self.stopped || reading != self.reading {
            let _ = writeln!(Serial::emergency(), "deados: EC0 power {sample:?}");
        }
        self.reading = reading;
        reading
    }
}
