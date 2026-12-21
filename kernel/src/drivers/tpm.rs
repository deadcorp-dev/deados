//! EliteBook 8460p PNP TPM 1.2, limited to boot-time RNG seeding.
use super::{
    clock::{Clock, ticks},
    hal::{BootMmio, MmioMapping},
};
use deados_kernel::drivers::tpm_random::{self, Fifo};
use deados_protection::drbg::Generator;

struct Locality {
    mapping: MmioMapping,
    start: u64,
    limit: u64,
}
impl Fifo for Locality {
    fn read(&mut self, offset: u64) -> u8 {
        let address = self.mapping.register_address(offset, 1).unwrap();
        // SAFETY: single boot owner, checked TIS locality zero byte register.
        unsafe { (address as *const u8).read_volatile() }
    }
    fn write(&mut self, offset: u64, byte: u8) {
        let address = self.mapping.register_address(offset, 1).unwrap();
        // SAFETY: as above. Only locality, status and FIFO are writable.
        unsafe { (address as *mut u8).write_volatile(byte) };
    }
    fn expired(&self) -> bool {
        ticks().wrapping_sub(self.start) >= self.limit
    }
}

pub(crate) fn seed(
    boot: &deados_bootinfo::BootInfo<'_>,
    mapper: &mut BootMmio,
) -> Option<Generator> {
    // SAFETY: called only for the matched 161C board on the boot BSP.
    // The live firmware assigns FED40000-FED44FFF to the TPM.
    let mapping = unsafe { mapper.map(boot, 0xfed40000, 4096) }.ok()?;
    // SAFETY: TIS table 9, locality zero device and vendor ID.
    if unsafe { mapping.read32(0xf00) } != Some(0x000b_15d1) {
        return None;
    }
    let limit = Clock::calibrate_tsc().ok()?.checked_mul(3)?;
    tpm_random::seed(&mut Locality {
        mapping,
        start: ticks(),
        limit,
    })
}
