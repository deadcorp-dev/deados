//! Shutdown authorization and firmware-derived sleep state. Platform writes
//! and the final process/device teardown are outside this safe policy owner.
use crate::{
    drivers::acpi::{Catalog, Error as FirmwareError, Physical},
    security::{Privilege, Token},
};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Halt,
    Restart,
    PowerOff,
}
impl Action {
    pub fn from_raw(value: u64) -> Result<Self, Error> {
        match value {
            0 => Ok(Self::Halt),
            1 => Ok(Self::Restart),
            2 => Ok(Self::PowerOff),
            _ => Err(Error::Action),
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Action,
    Privilege,
    InProgress,
    Firmware,
    Unsupported,
}
pub mod battery;
pub mod buttons;
pub mod s3;
mod execution;
pub use execution::ExecutionState;

#[derive(Default)]
pub struct Manager {
    action: Option<Action>,
    idle: [execution::IdleTimer; 2],
}
impl Manager {
    pub fn begin<const G: usize>(&mut self, token: &Token<G>, action: Action) -> Result<(), Error> {
        if !token.privilege_enabled(Privilege::Shutdown) {
            return Err(Error::Privilege);
        }
        if self.action.is_some() {
            return Err(Error::InProgress);
        }
        self.action = Some(action);
        Ok(())
    }
    pub fn action(&self) -> Option<Action> {
        self.action
    }
}
#[derive(Clone, Copy, Debug)]
pub struct SleepState {
    pub control_a: u16,
    pub control_b: u16,
    pub type_a: u8,
    pub type_b: u8,
    pub smi_command: u16,
    pub enable: u8,
}
impl SleepState {
    /// Selected legacy PM1 control profile. The catalog checksums FADT; DSDT is
    /// checksummed here before a literal Name(_S5_, Package) is admitted. General
    /// AML evaluation and hardware-reduced ACPI are explicitly unsupported.
    pub fn discover(catalog: &Catalog, physical: &impl Physical) -> Result<Self, Error> {
        let table = catalog
            .tables()
            .iter()
            .find(|t| t.signature == *b"FACP")
            .ok_or(Error::Unsupported)?;
        if table.length < 90 {
            return Err(Error::Firmware);
        }
        let mut fadt = [0; 148];
        let count = (table.length as usize).min(fadt.len());
        physical
            .read(table.physical, &mut fadt[..count])
            .map_err(|_| Error::Firmware)?;
        let word = |at| u32::from_le_bytes(fadt[at..at + 4].try_into().unwrap());
        let a = word(64);
        let b = word(68);
        let smi = word(48);
        if a == 0 || a > 65535 || b > 65535 || smi > 65535 || fadt[89] < 2 {
            return Err(Error::Unsupported);
        }
        let mut dsdt = u64::from(word(40));
        if count >= 148 {
            let extended = u64::from_le_bytes(fadt[140..148].try_into().unwrap());
            if extended != 0 {
                dsdt = extended;
            }
        }
        let mut header = [0; 36];
        physical
            .read(dsdt, &mut header)
            .map_err(|_| Error::Firmware)?;
        let length = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        if &header[..4] != b"DSDT" || !(36..=1 << 20).contains(&length) {
            return Err(Error::Firmware);
        }
        let mut checksum = 0u8;
        let mut found = None;
        let mut previous = [0; 32];
        let mut bytes = [0; 288];
        let mut at = 0;
        while at < length {
            let count = (length - at).min(256);
            bytes[..32].copy_from_slice(&previous);
            physical
                .read(dsdt + at as u64, &mut bytes[32..32 + count])
                .map_err(|_| Error::Firmware)?;
            checksum = bytes[32..32 + count]
                .iter()
                .fold(checksum, |sum, b| sum.wrapping_add(*b));
            let view = &bytes[..32 + count];
            for index in 0..view.len().saturating_sub(6) {
                let name = if view[index..].starts_with(b"\x08_S5_") {
                    Some(index + 5)
                } else if view[index..].starts_with(b"\x08\\_S5_") {
                    Some(index + 6)
                } else {
                    None
                };
                if let Some(name) = name {
                    if let Some(value) = package(&view[name..]) {
                        if found.is_some_and(|old| old != value) {
                            return Err(Error::Unsupported);
                        }
                        found = Some(value);
                    }
                }
            }
            previous.copy_from_slice(&view[view.len() - 32..]);
            at += count;
        }
        if checksum != 0 {
            return Err(Error::Firmware);
        }
        let (type_a, type_b) = found.ok_or(Error::Unsupported)?;
        Ok(Self {
            control_a: a as u16,
            control_b: b as u16,
            type_a,
            type_b,
            smi_command: smi as u16,
            enable: fadt[52],
        })
    }
}
fn package(bytes: &[u8]) -> Option<(u8, u8)> {
    if *bytes.first()? != 0x12 {
        return None;
    }
    let lead = *bytes.get(1)?;
    let extra = (lead >> 6) as usize;
    let mut length = if extra == 0 {
        usize::from(lead & 63)
    } else {
        usize::from(lead & 15)
    };
    for i in 0..extra {
        length |= usize::from(*bytes.get(2 + i)?) << (4 + i * 8);
    }
    let body = bytes.get(2 + extra..1 + length)?;
    if *body.first()? < 2 {
        return None;
    }
    let mut body = &body[1..];
    fn integer(body: &mut &[u8]) -> Option<u8> {
        let (&op, tail) = body.split_first()?;
        let (value, tail) = match op {
            0 => (0, tail),
            1 => (1, tail),
            10 => (*tail.first()?, &tail[1..]),
            _ => return None,
        };
        if value > 7 {
            return None;
        }
        *body = tail;
        Some(value)
    }
    Some((integer(&mut body)?, integer(&mut body)?))
}
impl From<FirmwareError> for Error {
    fn from(_: FirmwareError) -> Self {
        Self::Firmware
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::security::Sid;
    #[test]
    fn shutdown_requires_an_assigned_enabled_privilege_and_is_one_way() {
        let mut token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let mut manager = Manager::default();
        assert!(token.adjust_privilege(Privilege::Shutdown, true).is_err());
        assert_eq!(
            manager.begin(&token, Action::PowerOff),
            Err(Error::Privilege)
        );
        token.set_privilege(Privilege::Shutdown, false);
        assert_eq!(
            manager.begin(&token, Action::PowerOff),
            Err(Error::Privilege)
        );
        assert_eq!(token.adjust_privilege(Privilege::Shutdown, true), Ok(false));
        assert_eq!(manager.begin(&token, Action::PowerOff), Ok(()));
        assert_eq!(
            manager.begin(&token, Action::Restart),
            Err(Error::InProgress)
        );
        assert_eq!(manager.action(), Some(Action::PowerOff));
    }
    #[test]
    fn aml_literal_rejects_truncation_invalid_integers_and_short_packages() {
        assert_eq!(package(&[0x12, 6, 2, 10, 5, 10, 6]), Some((5, 6)));
        assert_eq!(package(&[0x12, 4, 2, 0, 1]), Some((0, 1)));
        for bytes in [
            &[0x12, 6, 2, 10, 5][..],
            &[0x12, 4, 2, 10, 8],
            &[0x12, 2, 2],
        ] {
            assert_eq!(package(bytes), None);
        }
    }
}
