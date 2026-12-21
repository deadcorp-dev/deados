//! HP 161C Sandy Bridge LVDS. Retain the firmware's PLLs, link training,
//! panel power, PWM frequency and global page table. Never relocate a PCI BAR.
use super::{
    clock::{Clock, ticks},
    hal::{BootMmio, MmioMapping},
    pci::{Bar, Inventory, Record},
};
use deados_bootinfo::{BootInfo, Framebuffer};
use deados_kernel::{
    drivers::intel_display_protocol::{
        BYTES, Inspection, PANEL, Panel, Registers, graphics_base, inspect, mirror,
    },
    graphics::surface::{Format, Layout},
};

pub(crate) const MMIO: u64 = 4 << 20;
#[derive(Clone, Copy)]
pub(crate) struct Candidate {
    pub(crate) pci: Record,
    pub(crate) base: u64,
    pub(crate) stolen: u32,
    mirror: bool,
}

impl Candidate {
    pub(crate) fn find(
        boot: &BootInfo<'_>,
        mode: Framebuffer,
        inventory: &Inventory,
    ) -> Result<Self, &'static str> {
        let pci = inventory
            .find(0x8086, 0x0126, 0x0300)
            .ok_or("no matching GPU")?;
        let host = inventory
            .find(0x8086, 0x0104, 0x0600)
            .ok_or("unsupported Intel host bridge")?;
        let gpu = inventory.function(pci);
        let bridge = inventory.function(host);
        let onboard = |r: Record, device| {
            let a = r.address;
            (a.segment, a.bus, a.device, a.function) == (0, 0, device, 0)
        };
        if !onboard(pci, 2) || !onboard(host, 0) || gpu.read(0x2c) != 0x161c_103c {
            return Err("unsupported Intel board");
        }
        if gpu.command() & 2 == 0 {
            return Err("Intel memory decoding disabled");
        }
        if (mode.width, mode.height) == PANEL {
            return Err("firmware already supplies 1366 x 768");
        }
        if mode.rgb || mode.bytes() > BYTES || mode.pitch % 64 != 0 {
            return Err("unsupported firmware format, size or pitch");
        }
        let Bar::Memory {
            base,
            wide: true,
            prefetch: false,
        } = pci.bars[0].ok_or("missing Intel register BAR")?
        else {
            return Err("unsupported Intel register BAR");
        };
        let Bar::Memory {
            base: lfb,
            wide: true,
            prefetch: true,
        } = pci.bars[2].ok_or("missing graphics aperture")?
        else {
            return Err("unsupported graphics aperture");
        };
        if base == 0
            || base % MMIO != 0
            || base > (1 << 32) - MMIO
            || lfb != mode.address
            || lfb == 0
            || lfb % (128 << 20) != 0
            || lfb > (1 << 32) - BYTES
            || (base < lfb + BYTES && lfb < base + MMIO)
        {
            return Err("firmware and Intel apertures do not match");
        }
        // Mobile processor datasheet vol. 2, GGC/BDSM/BGSM/TOLUD. Require
        // the locked 32 MiB preallocation and 2 MiB GTT of this board.
        let stolen = graphics_base(
            bridge
                .read16(0x50)
                .ok_or("unavailable graphics configuration")?,
            bridge.read(0xb0),
            bridge.read(0xb4),
            bridge.read(0xbc),
        )
        .ok_or("unsupported graphics memory reservation")?;
        let start = u64::from(stolen);
        let end = start + BYTES;
        if boot
            .regions()
            .any(|r| matches!(r.kind, 1 | 3 | 4 | 5) && r.overlaps(start, end))
            || boot.modules().any(|m| m.start < end && start < m.end)
        {
            return Err("reserved graphics memory overlaps boot data");
        }
        let mirror = pci.revision == 9
            && inventory
                .find(0x8086, 0x1c4f, 0x0601)
                .is_some_and(|lpc| onboard(lpc, 31));
        Ok(Self {
            pci,
            base,
            stolen,
            mirror,
        })
    }

    /// SAFETY: the boot lane has reserved the GTTMMADR and front buffer
    /// resources for this device. Probe performs no graphics writes.
    pub(crate) unsafe fn start(
        self,
        boot: &BootInfo<'_>,
        mapper: &mut BootMmio,
        mode: Framebuffer,
        inspection: &mut Option<Inspection>,
    ) -> Result<(Panel<Io>, u64), &'static str> {
        let regs = unsafe { mapper.map(boot, self.base, MMIO) }?;
        let layout = Layout::new(mode.width, mode.height, mode.pitch as usize, Format::Bgrx)
            .map_err(|_| "invalid boot plane")?;
        let address = regs.virtual_start();
        let regs = Io(regs);
        *inspection = Some(inspect(&regs, self.stolen));
        Panel::probe(regs, layout, self.stolen, Clock::calibrate_tsc()?).map(|mut panel| {
            if self.mirror {
                panel.allow_mirror();
            }
            (panel, address)
        })
    }
}

pub(crate) struct Io(MmioMapping);
impl Registers for Io {
    fn read(&self, reg: u32) -> u32 {
        // SAFETY: the private protocol reads documented display dwords
        // and bounded GGTT entries through the owned low BAR.
        unsafe {
            self.0
                .read32(u64::from(reg))
                .expect("Intel display register")
        }
    }
    fn write(&mut self, reg: u32, value: u32) {
        // SAFETY: restrict writes to panel fitting and duty, plus the
        // second display path. Never retime or power-cycle LVDS.
        assert!(
            matches!(
                reg,
                0x6001c
                    | 0x6101c
                    | 0x70188
                    | 0x71188
                    | 0x7019c
                    | 0x7119c
                    | 0x68070
                    | 0x68870
                    | 0x68074
                    | 0x68874
                    | 0x48254
                    | 0xc8254
            ) || mirror::writable(reg)
        );
        unsafe {
            self.0
                .write32(u64::from(reg), value)
                .expect("Intel display register")
        };
    }
    fn ticks(&self) -> u64 {
        ticks()
    }
}

/// Checkpoint only, before AP startup. Keep the CPU mapping exclusive and
/// release every page even when the offline image or data check fails.
pub(crate) fn check_copy(
    memory: &mut deados_kernel::memory::PhysicalMemory<'_>,
    inspection: Option<Inspection>,
) -> &'static str {
    use crate::arch::physical;
    use deados_kernel::graphics::intel_blt::scratch::{self, Backing};
    let slot = match inspection {
        Some(i) => i.scratch.rehearsal(),
        None => scratch::Survey::read(|_| 0).rehearsal(),
    };
    let Some(slot) = slot else {
        return "skipped (no GGTT test space)";
    };
    let before = memory.statistics().free_pages;
    let Ok(run) = memory.allocate_run32(scratch::PAGES) else {
        return "skipped (no resident run)";
    };
    let start = run.address();
    let passed = if start <= physical::WINDOW_BYTES - scratch::BYTES as u64 {
        let ptr = physical::window::<Backing>(start);
        // SAFETY: the allocator owns all six aligned pages. Zeroing initializes
        // every integer field. No PTE or DMA address is ever published.
        unsafe {
            ptr.write_bytes(0, 1);
            let result = scratch::rehearse(&mut *ptr, start, slot);
            ptr.write_bytes(0, 1);
            result.is_some()
        }
    } else {
        false
    };
    memory
        .release_run(run)
        .expect("unpublished Intel copy pages");
    assert_eq!(before, memory.statistics().free_pages);
    if passed {
        "passed (shadow GGTT, CPU only)"
    } else {
        "failed (CPU only)"
    }
}

/// Boot checkpoint only. Keep both render layouts off the kernel stack.
/// The private translation table is never installed in the GPU.
pub(crate) fn check_render(
    memory: &mut deados_kernel::memory::PhysicalMemory<'_>,
) -> Result<(), &'static str> {
    use crate::arch::physical;
    use deados_kernel::graphics::intel_3d::ring::{self, Backing, Canvas, Error};
    let before = memory.statistics().free_pages;
    let bytes = core::mem::size_of::<Canvas>();
    let run = memory.allocate_run32(bytes / 4096).map_err(|_| "allocation")?;
    let start = run.address();
    let result = if start <= physical::WINDOW_BYTES - bytes as u64 {
        let ptr = physical::window::<Canvas>(start);
        // SAFETY: the aligned run fits both integer-only layouts. Their
        // exclusive borrows never overlap and neither escapes the checkpoint.
        unsafe {
            ptr.write_bytes(0, 1);
            let result = ring::rehearse(&mut *ptr.cast::<Backing>(), start)
                .and_then(|_| ring::rehearse_canvas(&mut *ptr, start));
            ptr.write_bytes(0, 1);
            result.map_err(|e| match e {
                Error::Placement => "placement",
                Error::Translation => "translation",
                Error::Ring => "ring",
                Error::Packet => "packet",
                Error::State => "state",
                Error::Shader => "shader",
                Error::Guard => "guard",
                Error::Readback => "readback",
                Error::Overlap => "batch overlap",
                Error::Depth => "depth layout",
                Error::Busy => "engine busy",
                Error::Setup => "ring setup",
                Error::Ownership => "ring ownership",
                Error::Timeout => "completion timeout",
                Error::Shutdown => "ring shutdown",
                Error::Fault => "render page fault",
            })
        }
    } else {
        Err("physical window")
    };
    memory.release_run(run).expect("unpublished Intel render pages");
    assert_eq!(before, memory.statistics().free_pages);
    result
}
