//! ACPI 6.6 section 10 control-method battery readings. Capacity and
//! last full charge must use the same unit (mWh or mAh).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub ac: Option<bool>,
    pub battery: Option<Battery>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Battery {
    Absent,
    Present {
        charging: bool,
        critical: bool,
        percent: Option<u8>,
    },
}

impl Battery {
    pub fn from_status(state: u32, remaining: u32, full: u32) -> Option<Self> {
        // ACPI forbids simultaneous charge and discharge.
        if state & 3 == 3 || state & !15 != 0 {
            return None;
        }
        let percent = if remaining == u32::MAX || full == u32::MAX || full == 0 {
            None
        } else {
            Some((u64::from(remaining) * 100 / u64::from(full)).min(100) as u8)
        };
        Some(Self::Present {
            charging: state & 2 != 0,
            critical: state & 4 != 0,
            percent,
        })
    }
}

impl Reading {
    /// The low three SYSTEM_POWER_STATUS bytes. Keep the high byte clear
    /// so the private service return cannot be confused with an NT error.
    pub fn packed(self) -> u32 {
        let line = self.ac.map_or(255, u8::from);
        let (flags, percent) = match self.battery {
            None => (255, 255),
            Some(Battery::Absent) => (128, 255),
            Some(Battery::Present {
                charging,
                critical,
                percent,
            }) => {
                let level = match percent {
                    _ if critical => 4,
                    Some(0..=4) => 4,
                    Some(5..=32) => 2,
                    Some(67..=100) => 1,
                    _ => 0,
                };
                (level | if charging { 8 } else { 0 }, percent.unwrap_or(255))
            }
        };
        u32::from_le_bytes([line, flags, percent, 0])
    }
}

pub(super) fn dsdt_address(fadt: &[u8]) -> Option<u64> {
    if fadt.len() < 148 {
        return None;
    }
    let mut address = u64::from_le_bytes(fadt[140..148].try_into().unwrap());
    if address == 0 {
        address = u64::from(u32::from_le_bytes(fadt[40..44].try_into().unwrap()));
    }
    (address != 0).then_some(address)
}

pub(super) const DEVICE: core::ops::Range<usize> = 0x6934..0x857f;
pub(super) const EC_HASH: u64 = 0xfc41c768bc0834b4;

/// HP 161C, 68SCF F.22. Check the entire EC0 Device object (including
/// PNP0C09, _CRS, ECRM and the field declarations). The rest of the DSDT
/// contains boot-specific addresses. No AML methods are executed.
pub fn elitebook(fadt: &[u8], memory: &impl crate::drivers::acpi::Physical) -> bool {
    const OEM: &[u8] = b"HPQOEM161C    ";
    if fadt.len() < 148 || &fadt[..4] != b"FACP" || &fadt[10..24] != OEM {
        return false;
    }
    let Some(address) = dsdt_address(fadt) else {
        return false;
    };
    let mut bytes = [0; 256];
    if memory.read(address, &mut bytes[..36]).is_err()
        || &bytes[..4] != b"DSDT"
        || &bytes[10..24] != OEM
    {
        return false;
    }
    let length = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    if !(DEVICE.end..=1 << 20).contains(&length) || address.checked_add(length as u64).is_none() {
        return false;
    }
    let mut sum = 0u8;
    // FNV-1a is a layout fingerprint, not firmware authentication.
    let mut hash = 0xcbf29ce484222325u64;
    for at in (0..length).step_by(bytes.len()) {
        let count = bytes.len().min(length - at);
        if memory
            .read(address + at as u64, &mut bytes[..count])
            .is_err()
        {
            return false;
        }
        for (i, &byte) in bytes[..count].iter().enumerate() {
            sum = sum.wrapping_add(byte);
            if DEVICE.contains(&(at + i)) {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            }
        }
    }
    sum == 0 && hash == EC_HASH
}

/// ACPI section 12.3.1. The caller supplies one bounded deadline for a
/// whole sample and serializes access. No EC memory writes or event queries.
pub trait Ports {
    fn status(&mut self) -> u8;
    fn read_command(&mut self);
    fn address(&mut self, offset: u8);
    fn data(&mut self) -> u8;
    fn expired(&self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Busy,
    Timeout,
    Changed,
}

fn byte(ec: &mut impl Ports, offset: u8) -> Result<u8, Error> {
    const OBF: u8 = 1;
    const IBF: u8 = 2;
    // Never consume an unsolicited output byte.
    if ec.expired() || ec.status() & (IBF | OBF) != 0 {
        return Err(Error::Busy);
    }
    ec.read_command();
    while ec.status() & IBF != 0 {
        if ec.expired() {
            return Err(Error::Timeout);
        }
        core::hint::spin_loop();
    }
    if ec.status() & OBF != 0 || ec.expired() {
        return Err(Error::Timeout);
    }
    ec.address(offset);
    while ec.status() & (OBF | IBF) != OBF {
        if ec.expired() {
            return Err(Error::Timeout);
        }
        core::hint::spin_loop();
    }
    Ok(ec.data())
}

/// Only the admitted F.22 GFRM profile may request the fan counter.
/// The target and thermal zone selector are separate registers.
pub fn fan_counter(ec: &mut impl Ports) -> Result<u8, Error> {
    byte(ec, 0x2e)
}

fn word(ec: &mut impl Ports, at: u8) -> Result<u32, Error> {
    let high = byte(ec, at + 1)?;
    let low = byte(ec, at)?;
    if high != byte(ec, at + 1)? {
        return Err(Error::Changed);
    }
    Ok(match u16::from_le_bytes([low, high]) {
        u16::MAX => u32::MAX,
        n => u32::from(n),
    })
}

/// F.22 EC0.ECRM ByteAcc fields. ADP and BATP share a byte. Only use
/// BFC, BST and BRC when BSEL already names the sole installed battery.
pub fn sample(ec: &mut impl Ports) -> Result<Reading, Error> {
    sample_with(ec, |source| Ok((source & 1 != 0, (source >> 4) & 3)))
}

/// Supply one coherent EC source byte to the ACPI method owner. A
/// firmware override affects the charging consistency check as well.
pub fn sample_with(
    ec: &mut impl Ports,
    interpret: impl FnOnce(u8) -> Result<(bool, u8), Error>,
) -> Result<Reading, Error> {
    let source = byte(ec, 0x84)?;
    let (online, present) = interpret(source)?;
    let battery = match present {
        0 => Some(Battery::Absent),
        packs @ (1 | 2) if byte(ec, 0x86)? & 15 == packs - 1 => {
            let state = byte(ec, 0x99)? & 15;
            let full = word(ec, 0x8d)?;
            let remaining = word(ec, 0xa1)?;
            if byte(ec, 0x99)? & 15 != state || byte(ec, 0x86)? & 15 != packs - 1 {
                return Err(Error::Changed);
            }
            // Only AC can charge. Reject inconsistent readings during
            // an adapter transition and retry on the next refresh.
            if (online && state & 1 != 0) || (!online && state & 2 != 0) {
                return Err(Error::Changed);
            }
            Battery::from_status(u32::from(state), remaining, full)
        }
        _ => None,
    };
    if byte(ec, 0x84)? != source {
        return Err(Error::Changed);
    }
    Ok(Reading {
        ac: Some(online),
        battery,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Mock {
        source: u8,
        slot: u8,
        state: u8,
        pending: Option<u8>,
        command: bool,
        reads: usize,
        busy: bool,
        stall: bool,
        change: bool,
    }

    impl Ports for Mock {
        fn status(&mut self) -> u8 {
            if self.busy || (self.stall && self.command) {
                2
            } else {
                u8::from(self.pending.is_some())
            }
        }
        fn read_command(&mut self) {
            assert!(!self.command && self.pending.is_none());
            self.command = true;
        }
        fn address(&mut self, offset: u8) {
            assert!(self.command);
            self.command = false;
            self.pending = Some(offset);
        }
        fn data(&mut self) -> u8 {
            self.reads += 1;
            match self.pending.take().unwrap() {
                0x2e => 96,
                0x84 if self.change && self.reads > 1 => 1,
                0x84 => self.source,
                0x86 => self.slot,
                0x99 => self.state,
                0x8d => 0x88,
                0x8e => 0x13, // full 5000
                0xa1 => 0x74,
                0xa2 => 0x0e, // remaining 3700
                _ => panic!("unexpected register"),
            }
        }
        fn expired(&self) -> bool {
            self.stall && self.command
        }
    }

    #[test]
    fn adapter_pack_and_removal() {
        let mut ec = Mock {
            source: 1,
            ..Default::default()
        };
        assert_eq!(sample(&mut ec).unwrap().packed(), 0xff8001);
        assert_eq!(ec.reads, 2);
        ec.source = 0x11;
        ec.state = 2;
        assert_eq!(
            sample(&mut ec).unwrap().packed().to_le_bytes(),
            [1, 9, 74, 0]
        );
        ec.source = 0x10;
        assert_eq!(sample(&mut ec), Err(Error::Changed));
        ec.state = 1;
        assert_eq!(
            sample(&mut ec).unwrap().packed().to_le_bytes(),
            [0, 1, 74, 0]
        );
        ec.source = 0x20;
        assert_eq!(sample(&mut ec).unwrap().battery, None);
        ec.slot = 1;
        assert_eq!(
            sample(&mut ec).unwrap().packed().to_le_bytes(),
            [0, 1, 74, 0]
        );
        ec.source = 0x30;
        assert_eq!(sample(&mut ec).unwrap().battery, None);
        ec.source = 0x11;
        ec.slot = 0;
        ec.state = 2;
        ec.change = true;
        ec.reads = 0;
        assert_eq!(sample(&mut ec), Err(Error::Changed));
    }

    #[test]
    fn tachometer_uses_one_read_and_never_steals_a_response() {
        let mut ec = Mock::default();
        assert_eq!(fan_counter(&mut ec), Ok(96));
        assert_eq!(ec.reads, 1);
        ec.pending = Some(0x84);
        assert_eq!(fan_counter(&mut ec), Err(Error::Busy));
        assert_eq!(ec.pending, Some(0x84));
        ec.pending = None;
        ec.stall = true;
        assert_eq!(fan_counter(&mut ec), Err(Error::Timeout));
        assert_eq!(ec.reads, 1);
    }

    #[test]
    fn busy_output_and_command_timeout() {
        let mut ec = Mock {
            busy: true,
            ..Default::default()
        };
        assert_eq!(sample(&mut ec), Err(Error::Busy));
        ec.busy = false;
        ec.pending = Some(0x84);
        assert_eq!(sample(&mut ec), Err(Error::Busy));
        assert_eq!(ec.reads, 0);
        ec.pending = None;
        ec.stall = true;
        assert_eq!(sample(&mut ec), Err(Error::Timeout));
        assert!(ec.command && ec.pending.is_none());
    }

    #[test]
    fn firmware_override_precedes_charge_validation_and_failure_is_retryable() {
        let mut ec = Mock {
            source: 0x11,
            state: 1,
            ..Default::default()
        };
        assert_eq!(sample(&mut ec), Err(Error::Changed));
        let reading = sample_with(&mut ec, |raw| {
            assert_eq!(raw, 0x11);
            Ok((false, 1))
        })
        .unwrap();
        assert_eq!(reading.packed().to_le_bytes(), [0, 1, 74, 0]);
        assert_eq!(sample_with(&mut ec, |_| Err(Error::Busy)), Err(Error::Busy));
        assert!(ec.pending.is_none() && !ec.command);
        ec.state = 2;
        assert!(sample(&mut ec).is_ok());
    }

    #[test]
    fn thresholds_and_independent_supply() {
        let sample = |state, n, full| {
            Reading {
                ac: Some(true),
                battery: Battery::from_status(state, n, full),
            }
            .packed()
            .to_le_bytes()
        };
        for (n, flag) in [
            (0, 4),
            (4, 4),
            (5, 2),
            (32, 2),
            (33, 0),
            (66, 0),
            (67, 1),
            (100, 1),
        ] {
            assert_eq!(sample(0, n, 100), [1, flag, n as u8, 0]);
        }
        assert_eq!(sample(2, 3700, 5000), [1, 9, 74, 0]);
        assert_eq!(sample(5, 400, 5000), [1, 4, 8, 0]);
        assert_eq!(sample(0, 105, 100), [1, 1, 100, 0]);
        assert_eq!(sample(2, u32::MAX, 5000), [1, 8, 255, 0]);
        assert_eq!(sample(3, 300, 500), [1, 255, 255, 0]);
        assert_eq!(sample(1, 200, 0), [1, 0, 255, 0]);
        assert_eq!(Reading::default().packed(), 0xffffff);
        assert_eq!(
            Reading {
                ac: Some(false),
                battery: Some(Battery::Absent)
            }
            .packed()
            .to_le_bytes(),
            [0, 128, 255, 0]
        );
    }
}
