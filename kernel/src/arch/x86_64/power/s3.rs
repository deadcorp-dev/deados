//! Opt-in SeaBIOS S3. Restrict the hardware contract to one PIIX4 guest
//! with optional polled HDA and no active storage. Firmware owns the reset.
use super::{Firmware, read, write};
use crate::{
    arch::{faults, interrupts, physical, smp},
    drivers::{display::Display, pci, serial::Serial},
};
use core::{
    arch::{asm, global_asm},
    fmt::Write,
};
use deados_bootinfo::BootInfo;
use deados_kernel::{
    drivers::acpi::{Catalog, Physical, madt::Topology},
    power::{
        buttons::{PWRBTN_EN, PWRBTN_STS},
        s3::Profile,
    },
};

global_asm!(include_str!("s3.S"), options(raw));
unsafe extern "C" {
    fn s3_enter(port: u16, command: u16) -> u32;
    fn s3_return();
}

pub(crate) struct Resume {
    profile: Profile,
    pages: smp::WakePages,
    vga: pci::Function,
    bars: [u32; 2],
    command: u16,
    audio: Option<deados_kernel::io::pnp::DeviceId>,
}

pub(crate) fn prepare(
    pages: smp::WakePages,
    boot: &BootInfo<'_>,
    start: u64,
    end: u64,
    pci: &pci::Inventory,
    devices: &crate::io::Devices,
    display: &Display,
    legacy_only: bool,
) -> Option<Resume> {
    if !legacy_only
        || boot.firmware() != deados_bootinfo::Firmware::Bios
        || !display.standard_vga()
        || !devices.interrupts.as_ref()?.quiescent()
        || pci.dropped != 0
        || devices.external.iter().any(Option::is_some)
    {
        return None;
    }
    let mut audio = None;
    for p in pci.records() {
        match (p.vendor, p.device_id) {
            (0x8086, 0x1237 | 0x7000 | 0x7010 | 0x7113) | (0x1234, 0x1111) => {}
            (0x8086, 0x2668) if audio.is_none() => {
                let (id, owner) = devices.audio.as_ref()?;
                if devices.manager.device(*id).ok()?.pci?.address != p.address || !owner.s3_ready()
                {
                    return None;
                }
                audio = Some(*id);
            }
            _ => return None,
        }
    }
    if audio.is_some() != devices.audio.is_some() {
        return None;
    }
    pci.find(0x8086, 0x1237, 0x0600)?;
    pci.find(0x8086, 0x7113, 0x0680)?;
    let vga = pci.function(pci.find(0x1234, 0x1111, 0x0300)?);
    let bars = [vga.read(0x10), vga.read(0x18)];
    let command = vga.command();
    if command & 3 != 3 || command == u16::MAX || bars[0] & !15 == 0 {
        return None;
    }
    let firmware = Firmware(boot);
    let mut catalog = Catalog::empty();
    catalog.load(&firmware, boot.acpi_rsdp()?).ok()?;
    let topology = Topology::discover(&catalog, &firmware, 0).ok()?;
    if topology.processors().len() != smp::online_count() as usize {
        return None;
    }
    let table = catalog.tables().iter().find(|t| t.signature == *b"FACP")?;
    let mut fadt = [0; 116];
    if table.length as usize != fadt.len() {
        return None;
    }
    firmware.read(table.physical, &mut fadt).ok()?;
    let profile = Profile::discover(&fadt, &firmware)?;
    let addr = u64::from(profile.facs);
    if !boot
        .regions()
        .any(|r| matches!(r.kind, 2 | 4) && r.base <= addr && addr + 64 <= r.end())
        || boot
            .regions()
            .any(|r| r.usable() && r.overlaps(addr, addr + 64))
        || boot.modules().any(|m| m.start < addr + 64 && m.end > addr)
        || start < addr + 64 && end > addr
    {
        return None;
    }
    // SAFETY: the retained BSP page is disjoint from all SIPI pages.
    // Only the FACS handoff can reach this permanent long mode entry.
    if !unsafe { pages.prepare(s3_return as *const () as u64) } {
        return None;
    }
    Some(Resume {
        profile,
        pages,
        vga,
        bars,
        command,
        audio,
    })
}

const WAKE: u16 = 1 << 15;
const SLP_EN: u16 = 1 << 13;
// EFER, STAR, LSTAR, CSTAR, SFMASK and FS/GS bases for user transitions.
const MSRS: [u32; 8] = [
    0xc0000080, 0xc0000081, 0xc0000082, 0xc0000083, 0xc0000084, 0xc0000100, 0xc0000101, 0xc0000102,
];

impl Resume {
    pub(crate) fn matches_devices(&self, devices: &crate::io::Devices) -> bool {
        self.audio == devices.audio.as_ref().map(|(id, _)| *id)
    }

    pub(crate) fn enter(&mut self, devices: &mut crate::io::Devices) -> bool {
        if !self.matches_devices(devices) {
            return false;
        }
        let Some((id, controller)) = devices.audio.as_mut() else {
            return self.enter_firmware();
        };
        let (woke, result) = controller.sleep(|| self.enter_firmware());
        if let Err(reason) = result {
            // The mapping may no longer be valid. Retire the driver without
            // accessing MMIO again. Its DMA pages stay pinned by the pool.
            let _ = writeln!(Serial::emergency(), "deados: S3 HDA offline {reason}");
            let _ = devices.manager.stop(*id, || Err(0xc0000185));
            devices.audio = None;
        }
        woke
    }

    fn enter_firmware(&mut self) -> bool {
        let p = self.profile;
        let old = read(p.control);
        let Some(command) = p.command(old) else {
            return false;
        };
        let flags: u64;
        unsafe {
            asm!("pushfq","pop {}",out(reg)flags);
        }
        if flags & (1 << 9) != 0
            || physical::current_root() != physical::boot_root()
            || !self.pages.ready()
            || !self.vga_ready()
        {
            return false;
        }
        let lapic = smp::save_lapic();
        let registers = MSRS.map(smp::read_msr);
        // SAFETY: boot admitted exactly this 64-byte, aligned FACS in
        // reserved memory. Only the BSP owns the legacy waking vector.
        let vector = physical::window::<u32>(u64::from(p.facs) + 12);
        unsafe {
            if vector.read_volatile() != 0 {
                return false;
            }
            vector.write_volatile(self.pages.vector());
            if vector.read_volatile() != self.pages.vector() {
                vector.write_volatile(0);
                return false;
            }
        }
        smp::quiesce();
        write(p.status, WAKE);
        write(p.control, command);
        let ready =
            read(p.status) & (WAKE | PWRBTN_STS) == 0 && read(p.status + 2) & PWRBTN_EN != 0;
        // SAFETY: interrupt-disabled single BSP, frozen user contexts, no
        // outstanding device transfers. Firmware returns via the low page.
        let woke = ready && unsafe { s3_enter(p.control, command | SLP_EN) } == 1;
        unsafe {
            vector.write_volatile(0);
        }
        if !woke {
            write(p.control, old);
            self.pages.restart();
            return false;
        }
        // SAFETY: the bootstrap root was retired by s3_return. Reinstall
        // the permanent tables and syscall MSRs before dispatch or IRQs.
        unsafe {
            faults::install();
            for (reg, value) in MSRS.into_iter().zip(registers) {
                smp::write_msr(reg, value);
            }
            interrupts::initialize();
        }
        let mut serial = Serial::initialize();
        let status = read(p.status);
        let _ = writeln!(serial, "deados: S3 firmware return PM1_STS={status:#x}");
        assert!(smp::resume_lapic(lapic), "S3 LAPIC restore");
        self.pages.restart();
        assert!(self.restore_vga(), "S3 VGA aperture restore");
        write(p.status, WAKE | (status & PWRBTN_STS));
        write(p.control, old & !0x3c00);
        write(p.status + 2, read(p.status + 2) | PWRBTN_EN);
        true
    }

    fn restore_vga(&self) -> bool {
        if self.vga.read(0) != 0x11111234 {
            return false;
        }
        // QEMU resets the framebuffer and MMIO BARs on S3. Keep all
        // decoding off until both original assignments read back.
        self.vga.set_command(0);
        if self.vga.command() & 7 != 0 {
            return false;
        }
        for (reg, bar) in [0x10, 0x18].into_iter().zip(self.bars) {
            // SAFETY: sole stopped BSP, verified standard VGA function.
            unsafe { self.vga.write32(reg, bar) };
            if self.vga.read(reg) != bar {
                return false;
            }
        }
        self.vga.set_command(self.command);
        self.vga_ready()
    }

    fn vga_ready(&self) -> bool {
        self.vga.read(0) == 0x11111234
            && self.vga.read(0x10) == self.bars[0]
            && self.vga.read(0x18) == self.bars[1]
            && self.vga.command() == self.command
    }
}
