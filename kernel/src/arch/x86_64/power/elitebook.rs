//! The only runtime ACPI NVS accesses on the F.22 laptop are the FACS
//! Global Lock and a read-only snapshot of HPDF.SLPT and HPDF.DTCD.
use super::{Firmware, read, write};
use crate::arch::physical;
use core::sync::atomic::AtomicU32;
use deados_kernel::{
    drivers::acpi::{Catalog, Physical},
    memory::Range,
    power::{
        aml::{EcPower, Namespace, Thermal},
        battery::Error,
        firmware::{Layout, snapshot},
    },
};

pub(crate) struct Power {
    layout: Layout,
    methods: EcPower<'static>,
    pub(crate) thermal: Option<Thermal<'static>>,
}

impl Power {
    pub(super) fn discover(
        fadt: &[u8],
        dsdt: &'static [u8],
        ns: &Namespace<'static>,
        firmware: &Firmware<'_>,
        catalog: &Catalog,
        retained: &[Range; 2],
    ) -> Option<Self> {
        let boot = firmware.0;
        let methods = EcPower::parse(dsdt, ns).ok()?;
        let root = catalog.root()?.0;
        let dsdt_start = u64::from_le_bytes(fadt.get(140..148)?.try_into().ok()?);
        if dsdt_start == 0
            || dsdt_start != u64::from(u32::from_le_bytes(fadt[40..44].try_into().ok()?))
        {
            return None;
        }
        let layout = Layout::discover(fadt, methods.hp_region(), |start, end| {
            let overlaps = |a: u64, b: u64| a < end && start < b;
            // Accept only a single firmware NVS owner below 4 GiB.
            let mut owners = boot.regions().filter(|r| r.overlaps(start, end));
            owners
                .next()
                .is_some_and(|r| r.kind == 4 && r.base <= start && end <= r.end())
                && owners.next().is_none()
                && !retained.iter().any(|r| overlaps(r.start, r.end))
                && !boot.modules().any(|m| overlaps(m.start, m.end))
                && !boot
                    .framebuffer()
                    .is_some_and(|f| overlaps(f.address, f.end()))
                && !overlaps(root, root.saturating_add(4096))
                && !overlaps(dsdt_start, dsdt_start + dsdt.len() as u64)
                && !catalog
                    .tables()
                    .iter()
                    .any(|t| overlaps(t.physical, t.physical.saturating_add(u64::from(t.length))))
        })?;
        let mut header = [0; 8];
        let mut version = [0];
        firmware.read(layout.facs, &mut header).ok()?;
        firmware.read(layout.facs + 32, &mut version).ok()?;
        if &header != b"FACS\x40\0\0\0" || version != [1] {
            return None;
        }
        // Unsupported thermal AML must not disable adapter monitoring.
        let thermal = Thermal::parse(ns, &methods).ok();
        Some(Self {
            layout,
            methods,
            thermal,
        })
    }

    /// The caller has admitted the matching LPC controller and EC0
    /// fingerprint and serializes samples on the desktop BSP.
    pub(crate) fn source(&self, raw: u8) -> Result<(bool, u8), Error> {
        let port = self.layout.control;
        // SAFETY: the unique, aligned FACS was checked at boot. Only
        // atomic 32-bit accesses reach its lock at byte offset 16.
        let lock = unsafe { AtomicU32::from_ptr(physical::window(self.layout.facs + 16)) };
        let dtcd = snapshot(
            lock,
            read(port),
            || {
                // SAFETY: the checked FieldUnits are in the retained HPDF
                // allocation. DTCD is unaligned, so read four bytes under
                // one Global Lock. Firmware addresses never come from AML
                // method execution.
                let byte = |offset: u64| unsafe {
                    physical::window::<u8>(self.layout.hp_base + offset).read_volatile()
                };
                (
                    byte(0),
                    u32::from_le_bytes(core::array::from_fn(|i| byte(0x55 + i as u64))),
                )
            },
            |command| write(port, command),
        )?;
        self.methods.source(raw, dtcd).map_err(|_| Error::Changed)
    }
}
