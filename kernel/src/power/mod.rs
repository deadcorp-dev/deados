//! Shutdown authorization and firmware-derived sleep state. Platform writes
//! and the final process/device teardown are outside this safe policy owner.
use crate::security::{Privilege, Token};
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
pub mod aml;
pub mod battery;
pub mod buttons;
mod execution;
pub mod firmware;
pub mod s3;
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
    /// The catalog owner has validated the complete FADT and DSDT.
    pub fn from_fadt(fadt: &[u8], namespace: &aml::Namespace<'_>) -> Result<Self, Error> {
        if fadt.len() < 90 || !fadt.starts_with(b"FACP") {
            return Err(Error::Firmware);
        }
        let [type_a, type_b] = namespace.sleep_types(5).ok_or(Error::Unsupported)?;
        let word = |at| u32::from_le_bytes(fadt[at..at + 4].try_into().unwrap());
        let a = word(64);
        let b = word(68);
        let smi = word(48);
        if a == 0 || a > 65535 || b > 65535 || smi > 65535 || fadt[89] < 2 {
            return Err(Error::Unsupported);
        }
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
}
