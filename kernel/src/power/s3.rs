//! ACPI 6.6 sections 5.2 and 16. Only the legacy QEMU i440FX/PIIX4
//! SeaBIOS profile. Do not infer firmware methods from a sleep type.
use crate::drivers::acpi::Physical;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Profile {
    pub facs: u32,
    pub status: u16,
    pub control: u16,
    pub sleep_type: u16,
}

const S3: &[u8] = b"\x08_S3_\x12\x06\x04\x01\x01\x00\x00";
const OEM: &[u8] = b"BOCHS BXPC    ";

impl Profile {
    pub fn discover(fadt: &[u8], memory: &impl Physical) -> Option<Self> {
        if fadt.len() != 116
            || fadt[8] != 1
            || &fadt[10..24] != OEM
            || fadt[52] != 0xf1
            || u32::from_le_bytes(fadt[4..8].try_into().ok()?) != 116
            || fadt.iter().copied().fold(0u8, u8::wrapping_add) != 0
        {
            return None;
        }
        let status = super::buttons::fixed_button(fadt, false)?;
        let facs = u32::from_le_bytes(fadt[36..40].try_into().ok()?);
        let dsdt = u32::from_le_bytes(fadt[40..44].try_into().ok()?);
        if facs < 0x100000 || facs % 64 != 0 || facs.checked_add(64)? != dsdt {
            return None;
        }
        let mut block = [0; 64];
        memory.read(u64::from(facs), &mut block).ok()?;
        // Version zero FACS. No pending vector, lock or extended handoff.
        if &block[..8] != b"FACS\x40\0\0\0" || block[12..].iter().any(|&b| b != 0) {
            return None;
        }
        let base = u64::from(dsdt);
        memory.read(base, &mut block[..36]).ok()?;
        let length = u32::from_le_bytes(block[4..8].try_into().ok()?) as usize;
        if &block[..4] != b"DSDT"
            || !(36..=65536).contains(&length)
            || block[8] != 1
            || &block[10..24] != OEM
        {
            return None;
        }
        // Match the exact literal once, across read boundaries. Reject
        // sleep hooks even if their AML body would appear trivial.
        let mut sum = 0u8;
        let mut names = 0;
        let mut exact = false;
        let mut window = [0; S3.len()];
        for offset in (0..length).step_by(block.len()) {
            let n = (length - offset).min(block.len());
            memory.read(base + offset as u64, &mut block[..n]).ok()?;
            for &byte in &block[..n] {
                sum = sum.wrapping_add(byte);
                window.rotate_left(1);
                window[S3.len() - 1] = byte;
                match &window[S3.len() - 4..] {
                    b"_S3_" => names += 1,
                    b"_PTS" | b"_WAK" | b"_GTS" | b"_BFS" | b"_TTS" | b"_SST" => return None,
                    _ => {}
                }
                exact |= window == S3;
            }
        }
        (exact && names == 1 && sum == 0).then_some(Self {
            facs,
            status,
            control: status + 4,
            sleep_type: 1 << 10,
        })
    }

    /// Keep SCI_EN and unrelated PM1 bits. Never replay SLP_EN.
    pub fn command(&self, control: u16) -> Option<u16> {
        (control & 0x2001 == 1).then_some((control & !0x3c00) | self.sleep_type)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::acpi::Error;

    struct Memory([u8; 192]);
    const BASE: u32 = 0x3ffe0000;
    impl Physical for Memory {
        fn read(&self, address: u64, out: &mut [u8]) -> Result<(), Error> {
            let at = usize::try_from(address.checked_sub(BASE as u64).ok_or(Error::Read)?)
                .map_err(|_| Error::Read)?;
            out.copy_from_slice(
                self.0
                    .get(at..)
                    .and_then(|b| b.get(..out.len()))
                    .ok_or(Error::Read)?,
            );
            Ok(())
        }
    }

    fn checksum(table: &mut [u8]) {
        table[9] = 0;
        table[9] = table.iter().copied().fold(0u8, u8::wrapping_sub);
    }

    fn fixture() -> ([u8; 116], Memory) {
        let mut f = [0; 116];
        f[..4].copy_from_slice(b"FACP");
        f[4] = 116;
        f[8] = 1;
        f[10..24].copy_from_slice(OEM);
        for (offset, value) in [
            (36, BASE),
            (40, BASE + 64),
            (48, 0xb2),
            (56, 0x600),
            (64, 0x604),
        ] {
            f[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        f[46] = 9;
        f[52] = 0xf1;
        f[88..90].copy_from_slice(&[4, 2]);
        checksum(&mut f);
        let mut m = Memory([0; 192]);
        m.0[..8].copy_from_slice(b"FACS\x40\0\0\0");
        let d = &mut m.0[64..];
        d[..4].copy_from_slice(b"DSDT");
        d[4] = 128;
        d[8] = 1;
        d[10..24].copy_from_slice(OEM);
        d[61..61 + S3.len()].copy_from_slice(S3);
        checksum(d);
        (f, m)
    }

    #[test]
    fn legacy_sleep_preserves_unrelated_pm_bits_and_requires_sci() {
        let (f, m) = fixture();
        let profile = Profile::discover(&f, &m).unwrap();
        assert_eq!(profile.facs, BASE);
        assert_eq!(profile.control, 0x604);
        assert_eq!(profile.command(0x1c03), Some(0x403));
        assert_eq!(profile.command(0), None);
        assert_eq!(profile.command(0x2001), None);
    }

    #[test]
    fn reject_corrupt_or_unowned_firmware_and_sleep_hooks() {
        let (f, mut m) = fixture();
        for index in [0, 4, 12, 24, 64, 73, 125] {
            m.0[index] ^= 1;
            assert_eq!(Profile::discover(&f, &m), None);
            m.0[index] ^= 1;
        }
        for name in [b"_PTS", b"_WAK", b"_S3_", b"_TTS"] {
            m.0[150..154].copy_from_slice(name);
            checksum(&mut m.0[64..]);
            assert_eq!(Profile::discover(&f, &m), None);
        }
        let (mut f, m) = fixture();
        for index in [8, 10, 36, 40, 52, 64, 89] {
            f[index] ^= 1;
            checksum(&mut f);
            assert_eq!(Profile::discover(&f, &m), None);
            f[index] ^= 1;
        }
    }
}
