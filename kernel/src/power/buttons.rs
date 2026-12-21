//! Fixed ACPI power button and the EliteBook lid policy. No port I/O here.
use super::Manager;

/// ACPI 6.6, PM1_STS. Write only this bit to acknowledge a press.
pub const PWRBTN_STS: u16 = 1 << 8;
pub const PWRBTN_EN: u16 = 1 << 8;
const DISPLAY_IDLE_MS: u64 = 10 * 60 * 1000;

/// Check the already checksummed FADT against the two supported legacy
/// layouts. No PM1b, hardware-reduced ACPI or control-method buttons.
pub fn fixed_button(fadt: &[u8], elitebook: bool) -> Option<u16> {
    if fadt.len() < 116 || !fadt.starts_with(b"FACP") {
        return None;
    }
    let field = |at| u32::from_le_bytes(fadt[at..at + 4].try_into().unwrap());
    let base = if elitebook && &fadt[10..24] == b"HPQOEM161C    " && fadt[52] == 0xf0 {
        0x400
    } else if &fadt[10..16] == b"BOCHS " && matches!(fadt[52], 0xf1 | 2) {
        0x600
    } else {
        return None;
    };
    if field(112) & ((1 << 20) | (1 << 4)) != 0
        || fadt[46..48] != [9, 0]
        || field(48) != 0xb2
        || field(56) != base
        || field(60) != 0
        || field(64) != base + 4
        || field(68) != 0
        || fadt[88..90] != [4, 2]
    {
        return None;
    }
    // A nonempty extended descriptor takes precedence over the legacy
    // address. Refuse disagreements instead of guessing at a port.
    if fadt[8] >= 2 {
        for (at, width, address) in [
            (148, 32, base),
            (160, 0, 0),
            (172, 16, base + 4),
            (184, 0, 0),
        ] {
            let gas = fadt.get(at..at + 12)?;
            let addr = u64::from_le_bytes(gas[4..].try_into().unwrap());
            if addr != 0 && (addr != u64::from(address) || gas[..3] != [1, width, 0]) {
                return None;
            }
        }
    }
    Some(base as u16)
}

/// The EC layout check covers the indexed ports. Independently require
/// the exact F.22 PNP0C0D object, whose _LID returns EC0.CLID directly.
pub fn elitebook_lid(fadt: &[u8], memory: &impl crate::drivers::acpi::Physical) -> bool {
    const DEVICE: &[u8] =
        b"[\x821LID_\x08_HID\x0cA\xd0\x0c\r\x14!_LID\x00p\\/\x05_SB_PCI0LPCBEC0_CLID\x60\xa4\x60";
    const AT: u64 = 0xc1ae;
    let Some(address) = super::battery::dsdt_address(fadt) else {
        return false;
    };
    let mut device = [0; DEVICE.len()];
    let mut header = [0; 8];
    memory.read(address, &mut header).is_ok()
        && u64::from(u32::from_le_bytes(header[4..].try_into().unwrap()))
            >= AT + DEVICE.len() as u64
        && address
            .checked_add(AT)
            .is_some_and(|at| memory.read(at, &mut device).is_ok())
        && device == DEVICE
}

#[derive(Default)]
pub struct Buttons {
    previous_closed: bool,
    closed: bool,
    last_press: Option<u64>,
    last_status: bool,
}

impl Buttons {
    /// Debounce closing. Open immediately on a positive or unavailable
    /// reading so a failed lid sensor cannot leave the user in the dark.
    pub fn lid(&mut self, open: Option<bool>) -> Option<bool> {
        let closed = open == Some(false);
        let stable = closed && self.previous_closed;
        self.previous_closed = closed;
        if self.closed == stable {
            return None;
        }
        self.closed = stable;
        Some(stable)
    }

    pub fn press(&mut self, now: u64, status: bool) -> bool {
        let rising = status && !self.last_status;
        self.last_status = status;
        if !rising
            || self
                .last_press
                .is_some_and(|last| now.wrapping_sub(last) < 500)
        {
            return false;
        }
        self.last_press = Some(now);
        true
    }

    pub fn blank(&self, power: &Manager, now: u64) -> bool {
        self.closed || power.idle_milliseconds(now)[1] >= DISPLAY_IDLE_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn button_admission_rejects_reduced_acpi_control_methods_and_mismatched_registers() {
        let mut f = [0u8; 244];
        f[..4].copy_from_slice(b"FACP");
        f[8] = 3;
        f[10..24].copy_from_slice(b"HPQOEM161C    ");
        f[46] = 9;
        f[48] = 0xb2;
        f[52] = 0xf0;
        f[57] = 4;
        f[64] = 4;
        f[65] = 4;
        f[88..90].copy_from_slice(&[4, 2]);
        f[148..150].copy_from_slice(&[1, 32]);
        f[153] = 4;
        assert_eq!(fixed_button(&f, true), Some(0x400));
        assert_eq!(fixed_button(&f, false), None);
        for (offset, mask) in [
            (112, 16),
            (114, 16),
            (46, 1),
            (57, 1),
            (60, 1),
            (64, 2),
            (88, 1),
            (148, 1),
            (153, 2),
            (164, 1),
        ] {
            let mut bad = f;
            bad[offset] ^= mask;
            assert_eq!(fixed_button(&bad, true), None);
        }
        assert_eq!(fixed_button(&f[..175], true), None);
    }

    #[test]
    fn a_stuck_status_or_bounce_does_not_repeat_the_request() {
        let mut b = Buttons::default();
        assert!(b.press(20, true));
        assert!(!b.press(40, false));
        assert!(!b.press(100, true));
        assert!(!b.press(1200, true));
        assert!(!b.press(1300, false));
        assert!(b.press(1400, true));
    }

    #[test]
    fn display_holds_inhibit_idle_but_do_not_override_the_lid() {
        let mut p = Manager::default();
        let mut b = Buttons::default();
        let mut t = crate::power::ExecutionState::default();
        assert!(!b.blank(&p, DISPLAY_IDLE_MS - 1));
        assert!(b.blank(&p, DISPLAY_IDLE_MS));
        p.user_activity(DISPLAY_IDLE_MS);
        assert!(!b.blank(&p, DISPLAY_IDLE_MS));
        p.set_execution_state(&mut t, 0x80000002, DISPLAY_IDLE_MS)
            .unwrap();
        assert!(!b.blank(&p, 2 * DISPLAY_IDLE_MS));
        assert_eq!(b.lid(Some(false)), None);
        assert_eq!(b.lid(Some(true)), None);
        assert_eq!(b.lid(Some(false)), None);
        assert_eq!(b.lid(Some(false)), Some(true));
        assert!(b.blank(&p, 2 * DISPLAY_IDLE_MS));
        assert_eq!(b.lid(None), Some(false));
        assert!(!b.blank(&p, 2 * DISPLAY_IDLE_MS));
    }
}
