//! Firmware capture, fixed power events and final shutdown writes.
//! No fixed emulator ACPI port is assumed.
mod controls;
mod elitebook;
pub(crate) use elitebook::Power as EliteBookPower;
pub(crate) mod s3;
pub(crate) use controls::Controls;
use core::arch::asm;
use deados_bootinfo::BootInfo;
use deados_kernel::{
    drivers::acpi::{self, Catalog},
    power::{Action, SleepState, aml::{self, Namespace}},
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
    lid: Option<aml::Lid>,
    pub(crate) elitebook: Option<EliteBookPower>,
}
impl Tables {
    const IDS: [[u8; 4]; 4] = [*b"FACP", *b"APIC", *b"HPET", *b"MCFG"];

    pub(crate) const fn new() -> Self {
        Self {
            bytes: [[0; 4096]; 4],
            sizes: [0; 4],
            lid: None,
            elitebook: None,
        }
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

// Single boot owner. Keep AML backing storage separate from the public
// table copies. AML bodies borrow only the immutable kernel copies.
pub(crate) struct Blocks {
    dsdt: [u8; 1 << 20],
    ssdt: [u8; 16384],
}
impl Blocks {
    pub(crate) const fn new() -> Self {
        Self {
            dsdt: [0; 1 << 20],
            ssdt: [0; 16384],
        }
    }
}

pub(crate) fn discover(
    boot: &BootInfo<'_>,
    tables: &mut Tables,
    blocks: &'static mut Blocks,
    candidate: bool,
    retained: &[deados_kernel::memory::Range; 2],
) -> Result<(SleepState, Option<Namespace<'static>>), &'static str> {
    let mut catalog = Catalog::empty();
    let physical = Firmware(boot);
    catalog
        .load(&physical, boot.acpi_rsdp().ok_or("missing RSDP")?)
        .map_err(|_| "ACPI catalog admission")?;
    tables.capture(&catalog, &physical);
    let fadt = tables
        .find(u32::from_le_bytes(*b"FACP"))
        .filter(|f| f.len() >= 90)
        .ok_or("FADT")?;
    let extended = fadt
        .get(140..148)
        .map(|p| u64::from_le_bytes(p.try_into().unwrap()))
        .unwrap_or(0);
    let addr = if extended != 0 {
        extended
    } else {
        u64::from(u32::from_le_bytes(fadt[40..44].try_into().unwrap()))
    };
    let size =
        aml::capture(&physical, addr, &mut blocks.dsdt, *b"DSDT").map_err(|_| "DSDT capture")?;
    let ns = Namespace::dsdt(&blocks.dsdt[..size]).map_err(|_| "DSDT namespace")?;
    let sleep = SleepState::from_fadt(fadt, &ns).map_err(|_| "FADT/DSDT sleep admission")?;
    use core::fmt::Write;
    let mut serial = crate::drivers::serial::Serial::emergency();
    let _ = writeln!(
        serial,
        "deados: DSDT S3={:?} PTS/WAK={:?}",
        ns.sleep_types(3),
        ns.methods()
    );
    // Describe the first unresolved boundary on the physical laptop.
    // The dry run has no hardware bindings or persistent stores.
    if &blocks.dsdt[10..24] == b"HPQOEM161C    " {
        tables.elitebook = EliteBookPower::discover(
            fadt,
            &blocks.dsdt[..size],
            &ns,
            &physical,
            &catalog,
            retained,
        );
        if tables.elitebook.is_some() {
            let _ = writeln!(
                serial,
                "deados: F.22 S3 SMI requests (simulation only) {:?}",
                aml::probe_smi(&ns)
            );
        }
        if let Err(aml::Error::Unbound(name)) = ns.check_s3() {
            let _ = writeln!(
                serial,
                "deados: S3 AML needs {} field={:?}",
                core::str::from_utf8(&name).unwrap_or("?"),
                ns.field(name)
            );
        }
    }
    tables.lid = ns.lid().ok().flatten();
    if !candidate || ns.sleep_types(3) != Some([1, 1]) {
        return Ok((sleep, None));
    }
    // A bad supplemental table disables deep sleep only. Preserve fixed
    // events and S5 from the independently validated DSDT.
    let result = load_hooks(ns, &catalog, &physical, &mut blocks.ssdt);
    if let Err(error) = &result {
        let _ = writeln!(serial, "deados: S3 AML refused {error:?}");
    }
    Ok((sleep, result.ok()))
}

fn load_hooks<'a>(
    mut ns: Namespace<'a>,
    catalog: &Catalog,
    physical: &impl acpi::Physical,
    mut storage: &'a mut [u8],
) -> Result<Namespace<'a>, aml::Error> {
    for table in catalog.tables().iter().filter(|t| t.signature == *b"SSDT") {
        let size = aml::capture(physical, table.physical, storage, *b"SSDT")?;
        if size != table.length as usize {
            return Err(aml::Error::Table);
        }
        let (block, tail) = storage.split_at_mut(size);
        ns = ns.extend(block)?;
        storage = tail;
    }
    ns.check_s3()?;
    Ok(ns)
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
