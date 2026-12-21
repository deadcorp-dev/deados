//! SD Association Physical Layer 6.00 sections 4-5 and Host Controller
//! 3.00 section 2. Native SD memory, one-bit bus, default speed.

/// One standard register set in BAR0 (Host Controller appendix C.3.3).
pub fn supported(vendor: u16, device: u16, subsystem: u32, slot_info: u32) -> bool {
    matches!(
        (vendor, device, subsystem),
        (0x197b, 0x2391, 0x161c_103c) | (0x1b36, 7, 0x1100_1af4)
    ) && slot_info & 0x77 == 0
}

/// Divided clock mode. Versions 1 and 2 require power-of-two divisors.
pub fn clock(version: u8, caps: u32, limit_khz: u32) -> Option<u16> {
    let mhz = (caps >> 8) & if version < 2 { 63 } else { 255 };
    if version > 2 || mhz < 10 || limit_khz == 0 {
        return None;
    }
    let divisor = (mhz * 1000).div_ceil(limit_khz);
    if divisor == 1 {
        return Some(0);
    }
    let n = if version < 2 {
        divisor.next_power_of_two() / 2
    } else {
        divisor.div_ceil(2)
    };
    if n > 1023 || (version < 2 && n > 128) {
        return None;
    }
    Some(((n & 255) << 8 | (n >> 8) << 6) as u16)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card {
    pub sectors: u64,
    pub block_addressed: bool,
}

impl Card {
    /// SDHCI stores CSD bits 127:8 in the low 120 bits of the R2 response.
    /// Reject mismatches between the OCR capacity bit and CSD structure.
    pub fn from_response(response: u128, block_addressed: bool) -> Option<Self> {
        let csd = response << 8;
        let len = (csd >> 80) & 15;
        let sectors = match (csd >> 126, block_addressed) {
            (0, false) if (9..=11).contains(&len) => {
                let size = ((csd >> 62) & 4095) as u64 + 1;
                let mult = (csd >> 47) & 7;
                let sectors = size << (mult + 2 + len - 9);
                if sectors > 1 << 22 {
                    return None;
                }
                sectors
            }
            (1, true) if len == 9 => (((csd >> 48) & 0x3f_ffff) as u64 + 1) * 1024,
            _ => return None,
        };
        Some(Self {
            sectors,
            block_addressed,
        })
    }

    pub fn address(self, sector: u64) -> Option<u32> {
        if sector >= self.sectors {
            return None;
        }
        u32::try_from(if self.block_addressed {
            sector
        } else {
            sector.checked_mul(512)?
        })
        .ok()
    }
}

/// Do not reuse a loan even if a replacement has the same capacity and
/// arrives between polls. Ejected and failed cards stay offline until an edge.
#[derive(Default)]
pub struct Slot {
    serial: u64,
    inserted: bool,
    pub connection: u64,
}

impl Slot {
    pub fn update(&mut self, present: bool, changed: bool) {
        if !present {
            self.connection = 0;
        } else if changed || !self.inserted {
            self.serial = self.serial.checked_add(1).expect("SD generation exhausted");
            self.connection = self.serial;
        }
        self.inserted = present;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_slot_standard_function_only() {
        assert!(supported(0x197b, 0x2391, 0x161c103c, 0));
        assert!(supported(0x1b36, 7, 0x11001af4, 0));
        assert!(!supported(0x197b, 0x2392, 0x161c103c, 0));
        assert!(!supported(0x197b, 0x2391, 0, 0));
        assert!(!supported(0x197b, 0x2391, 0x161c103c, 1));
        assert!(!supported(0x197b, 0x2391, 0x161c103c, 0x10));
    }

    #[test]
    fn clock_limits_and_register_split() {
        assert_eq!(clock(1, 52 << 8, 400), Some(0x8000));
        assert_eq!(clock(1, 52 << 8, 25000), Some(0x0200));
        assert_eq!(clock(2, 200 << 8, 400), Some(0xfa00));
        assert_eq!(clock(2, 240 << 8, 400), Some(0x2c40));
        assert_eq!(clock(1, 0, 400), None);
        assert_eq!(clock(1, 50 << 8, 100), None);
    }

    #[test]
    fn byte_and_block_address_limits() {
        let sd = (10u128 << 80) | (1023 << 62) | (5 << 47);
        let card = Card::from_response(sd >> 8, false).unwrap();
        assert_eq!(card.sectors, 262144);
        assert_eq!(card.address(1), Some(512));
        assert_eq!(card.address(262144), None);
        assert_eq!(Card::from_response(sd >> 8, true), None);
        let xc = (1u128 << 126) | (9 << 80) | (0x3f_ffff << 48);
        let card = Card::from_response(xc >> 8, true).unwrap();
        assert_eq!(card.sectors, 1 << 32);
        assert_eq!(card.address(0xffff_ffff), Some(u32::MAX));
        assert_eq!(card.address(1 << 32), None);
        assert_eq!(Card::from_response(xc >> 8, false), None);
        assert_eq!(Card::from_response(0, false), None);
        assert_eq!(Card::from_response(u128::MAX, true), None);
    }

    #[test]
    fn eject_and_fast_replacement_invalidate_the_old_loan() {
        let mut slot = Slot::default();
        slot.update(true, false);
        assert_eq!(slot.connection, 1);
        slot.connection = 0;
        slot.update(true, false);
        assert_eq!(slot.connection, 0);
        slot.update(false, true);
        slot.update(true, true);
        assert_eq!(slot.connection, 2);
        slot.update(true, true);
        assert_eq!(slot.connection, 3);
    }
}
