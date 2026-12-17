//! Fixed, local diagnostic profiles for the 6300. No user-supplied
//! register values. All runs start with a stopped controller.
use super::{
    Error, FATAL, HW_REV, IF_CONFIG, INT, INT_MASK, Registers,
    calibration::{prph, set},
    halted, idle_state, read, reset_processor, restore,
};

#[derive(Clone, Copy, Default)]
pub enum Profile {
    #[default]
    Baseline,
    Radio(u16),
    Power(u16),
    Calibration(u16),
}

impl Profile {
    pub fn standard(radio: u16) -> Result<Self, Error> {
        Self::from_test(2, radio)
    }

    pub fn from_test(test: u8, radio: u16) -> Result<Self, Error> {
        if radio & 0xff00 != 0x7700 || radio & 3 == 3 {
            return Err(Error::Radio);
        }
        match test {
            1 => Ok(Self::Baseline),
            2 => Ok(Self::Radio(radio)),
            3 => Ok(Self::Power(radio)),
            4 => Ok(Self::Calibration(radio)),
            _ => Err(Error::Layout),
        }
    }
}

// Caller verifies PCI ownership and revocation of bus mastering. Never
// reset over an active transfer or an unconfirmed earlier shutdown.
pub fn reset(io: &mut impl Registers) -> Result<(), Error> {
    idle_state(io)?;
    halted(io)?;
    if read(io, INT_MASK)? != 0 || read(io, HW_REV)? & 0xfff0 != 0x70 {
        return Err(Error::Busy);
    }
    reset_processor(io)?;
    if read(io, INT)? & FATAL != 0 {
        return Err(Error::Quiesce);
    }
    halted(io)
}

const IDENT: u32 = 0xff0f;
const APMG_PS: u32 = 0x300c;
const PCI_STATE: u32 = 0x3010;
const DISABLE_L1_ACTIVE: u32 = 1 << 11;
const EARLY_OFF_DISABLE: u32 = 1 << 22;
const SOURCE: u32 = 3 << 24;
const POWER_FIELDS: u32 = SOURCE | EARLY_OFF_DISABLE;

#[derive(Default)]
pub(super) struct Settings {
    interface: Option<u32>,
    power: Option<u32>,
    pci: Option<u32>,
}

impl Settings {
    // Program this after requesting the DMA clock and before publishing
    // the runtime RX ring. The scan loader still holds MAC access.
    pub(super) fn prepare_scan(&mut self, io: &mut impl Registers) -> Result<(), Error> {
        super::calibration::wait_access(io)?;
        let pci = prph(io, PCI_STATE)?;
        if pci & DISABLE_L1_ACTIVE == 0 {
            self.pci = Some(pci);
            set(io, PCI_STATE, pci | DISABLE_L1_ACTIVE);
            if prph(io, PCI_STATE)? & DISABLE_L1_ACTIVE == 0 {
                return Err(Error::Clock);
            }
        }
        Ok(())
    }

    pub(super) fn restore_scan(&self, io: &mut impl Registers) -> Result<(), Error> {
        if let Some(old) = self.pci {
            super::calibration::wait_access(io)?;
            let now = prph(io, PCI_STATE)?;
            set(
                io,
                PCI_STATE,
                (now & !DISABLE_L1_ACTIVE) | (old & DISABLE_L1_ACTIVE),
            );
            if (prph(io, PCI_STATE)? ^ old) & DISABLE_L1_ACTIVE != 0 {
                return Err(Error::Restore);
            }
        }
        Ok(())
    }

    pub(super) fn apply(&mut self, io: &mut impl Registers, profile: Profile) -> Result<(), Error> {
        let radio = match profile {
            Profile::Baseline => return Ok(()),
            Profile::Radio(r) | Profile::Power(r) | Profile::Calibration(r) => u32::from(r),
        };
        // Intel CSR_HW_IF_CONFIG_REG and EEPROM_RF_CFG fields.
        // NVM type/step/dash move into PHY type/step/dash, respectively.
        let identity = (read(io, HW_REV)? & 15)
            | (3 << 8)
            | ((radio & 3) << 10)
            | (((radio >> 2) & 3) << 14)
            | (((radio >> 4) & 3) << 12);
        let old = read(io, IF_CONFIG)?;
        self.interface = Some(old);
        io.write(IF_CONFIG, (old & !IDENT) | identity);
        if read(io, IF_CONFIG)? & IDENT != identity {
            return Err(Error::Radio);
        }
        if matches!(profile, Profile::Power(_) | Profile::Calibration(_)) {
            let old = prph(io, APMG_PS)?;
            if old & (1 << 26) != 0 {
                return Err(Error::Busy);
            }
            self.power = Some(old);
            // Select VMAIN and disable early power-off reset.
            set(io, APMG_PS, (old & !POWER_FIELDS) | EARLY_OFF_DISABLE);
            if prph(io, APMG_PS)? & POWER_FIELDS != EARLY_OFF_DISABLE {
                return Err(Error::Radio);
            }
        }
        Ok(())
    }

    pub(super) fn restore_power(&self, io: &mut impl Registers) -> Result<(), Error> {
        if let Some(old) = self.power {
            let now = prph(io, APMG_PS)?;
            if now & (1 << 26) != 0 {
                return Err(Error::Restore);
            }
            set(io, APMG_PS, (now & !POWER_FIELDS) | (old & POWER_FIELDS));
            if (prph(io, APMG_PS)? ^ old) & POWER_FIELDS != 0 {
                return Err(Error::Restore);
            }
        }
        Ok(())
    }

    pub(super) fn restore_interface(&self, io: &mut impl Registers) -> Result<(), Error> {
        if let Some(old) = self.interface {
            restore(io, IF_CONFIG, IDENT, old)?;
        }
        Ok(())
    }
}
