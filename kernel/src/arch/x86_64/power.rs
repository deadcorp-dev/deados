//! Firmware capture, fixed power events and final shutdown writes.
//! No fixed emulator ACPI port is assumed.
mod controls;
pub(crate) mod s3;
pub(crate) use controls::Controls;
use core::arch::asm;
use deados_bootinfo::BootInfo;
use deados_kernel::{
    drivers::acpi::{self, Catalog},
    power::{Action, SleepState},
};
pub(crate) struct Firmware<'a>(pub(crate) &'a BootInfo<'a>);
impl acpi::Physical for Firmware<'_> {
    fn read(&self, address: u64, out: &mut [u8]) -> Result<(), acpi::Error> {
        let end = address
            .checked_add(out.len() as u64)
            .ok_or(acpi::Error::Geometry)?;
        if end > 1 << 32
            || !self.0.regions().any(|r| {
                r.base <= address
                    && end <= r.end()
                    && (r.kind == 3
                        || r.kind == 4
                        || (r.kind == 2
                            && ((address >= 0xe0000 && end <= 0x100000)
                                || (r.length <= 1 << 20
                                    && self
                                        .0
                                        .regions()
                                        .any(|ram| ram.usable() && ram.end() == r.base)))))
            })
        {
            return Err(acpi::Error::Read);
        }
        // SAFETY: immutable firmware-owned ranges below 4 GiB in the kernel
        // window; capture precedes allocation, user execution and any firmware writer.
        unsafe {
            core::ptr::copy_nonoverlapping(
                super::physical::window::<u8>(address),
                out.as_mut_ptr(),
                out.len(),
            );
        }
        Ok(())
    }
}
// Only publish checked copies of platform description tables. No physical
// address or firmware mapping remains available to a user-mode request.
pub(crate) struct Tables {
    bytes: [[u8; 4096]; 4],
    sizes: [usize; 4],
}
impl Tables {
    const IDS: [[u8; 4]; 4] = [*b"FACP", *b"APIC", *b"HPET", *b"MCFG"];

    pub(crate) const fn new() -> Self {
        Self { bytes: [[0; 4096]; 4], sizes: [0; 4] }
    }

    fn capture(&mut self, catalog: &Catalog, firmware: &impl acpi::Physical) {
        for (i, id) in Self::IDS.iter().enumerate() {
            let Some(t) = catalog.tables().iter().find(|t| t.signature == *id) else { continue };
            let Some(buf) = self.bytes[i].get_mut(..t.length as usize) else { continue };
            if firmware.read(t.physical, buf).is_ok()
                && buf.starts_with(id)
                && buf.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)) == 0
            {
                self.sizes[i] = buf.len();
            }
        }
    }

    pub(crate) fn find(&self, id: u32) -> Option<&[u8]> {
        let i = Self::IDS.iter().position(|v| *v == id.to_le_bytes())?;
        (self.sizes[i] != 0).then(|| &self.bytes[i][..self.sizes[i]])
    }
}

pub(crate) fn discover(boot: &BootInfo<'_>, tables: &mut Tables) -> Result<SleepState, &'static str> {
    let mut catalog = Catalog::empty();
    let physical = Firmware(boot);
    catalog
        .load(&physical, boot.acpi_rsdp().ok_or("missing RSDP")?)
        .map_err(|_| "ACPI catalog admission")?;
    tables.capture(&catalog, &physical);
    SleepState::discover(&catalog, &physical).map_err(|_| "FADT/DSDT sleep admission")
}
fn read(port: u16) -> u16 {
    let value: u16;
    unsafe {
        asm!("in ax, dx",in("dx")port,out("ax")value,options(nomem,nostack));
    }
    value
}
fn write(port: u16, value: u16) {
    unsafe {
        asm!("out dx, ax",in("dx")port,in("ax")value,options(nomem,nostack));
    }
}
pub(crate) fn finish(action: Action, sleep: Option<SleepState>) -> ! {
    match action {
        Action::Restart => unsafe {
            super::out8(0x64, 0xfe);
            super::out8(0xcf9, 6);
        },
        Action::PowerOff => {
            if let Some(state) = sleep {
                if read(state.control_a) & 1 == 0 && state.smi_command != 0 && state.enable != 0 {
                    unsafe {
                        super::out8(state.smi_command, state.enable);
                    }
                    for _ in 0..2_000_000 {
                        if read(state.control_a) & 1 != 0 {
                            break;
                        }
                    }
                }
                for (port, kind) in [
                    (state.control_a, state.type_a),
                    (state.control_b, state.type_b),
                ] {
                    if port != 0 {
                        write(
                            port,
                            (read(port) & !0x3c00) | (u16::from(kind) << 10) | 0x2000,
                        );
                    }
                }
            }
        }
        Action::Halt => {}
    }
    super::stop(0x10)
}
