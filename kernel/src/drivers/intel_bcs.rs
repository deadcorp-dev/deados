//! Native Gen6 copy engine and RCS checkpoint for the HP 161c.
//! The pool owns all pages for the rest of the boot, even on failure.
use super::{
    clock::{Clock, ticks},
    hal::{DmaBuffer, DmaPool},
    pci::Function,
};
use deados_kernel::{
    graphics::{
        intel_blt::scratch::{
            BYTES, Backing, Probe,
            engine::{self, Bus, Engine},
        },
        surface::{Layout, Rect},
    },
    memory::PhysicalMemory,
};

mod frames;
mod render;

pub(crate) use frames::Frames;

struct Port {
    registers: u64,
    ram: DmaBuffer<[u8; engine::DMA_BYTES]>,
}

pub(crate) struct Blitter(Engine<Port>, render::Render);

impl Blitter {
    /// SAFETY: the display owner has validated the single linear LVDS
    /// plane and donated exclusive BCS, RCS and upper GGTT access at this
    /// permanent 4 MiB register mapping. No other GT driver may run.
    pub(crate) unsafe fn start(
        registers: u64,
        pci: Function,
        stolen: u32,
        pool: &mut DmaPool,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<Self, &'static str> {
        if pci.command() & 6 != 6 || pci.read(8) & 255 != 9 || pci.read(0x2c) != 0x161c103c {
            return Err("BCS PCI profile mismatch");
        }
        let features = core::arch::x86_64::__cpuid(1);
        if features.edx & (1 << 19) == 0 || features.ebx >> 8 & 255 != 8 {
            return Err("BCS cache line unsupported");
        }
        let hz = Clock::calibrate_tsc()?;
        let port = Port {
            registers,
            ram: pool.allocate(memory, 32)?,
        };
        let address = port.ram.bus_address();
        let mut engine = Engine::start(port, address, stolen, hz)?;
        // Publish both engines only after RCS has returned the shared
        // mappings to BCS. A failed startup leaves the display on the CPU.
        super::bootlog::line(format_args!("deados: Gen6 RCS starting offscreen test"));
        let render = render::run(&mut engine, pool, memory).inspect_err(|reason| {
            super::bootlog::line(format_args!("deados: Gen6 RCS failed: {reason}"));
        })?;
        super::bootlog::line(format_args!(
            "deados: Gen6 RCS passed 3 offscreen scenes, BCS restored"
        ));
        Ok(Self(engine, render))
    }

    pub(crate) fn retire(&mut self, pid: u32) {
        self.1.retire(pid);
    }

    pub(crate) fn draw(
        &mut self,
        pid: u32,
        case: deados_kernel::graphics::intel_3d::Case,
        rgb: &mut [u8],
    ) -> Option<Result<u32, &'static str>> {
        // A discarded tile yields no frame. Only a transport or verification
        // fault retires the shared blitter in the display owner.
        self.1.draw(&mut self.0, pid, case, rgb).transpose()
    }

    pub(crate) fn sequence(&self) -> u64 {
        self.0.sequence()
    }

    pub(crate) fn present(
        &mut self,
        layout: Layout,
        pixels: &[u32],
        rows: &[(u16, u16)],
    ) -> Result<Option<core::ops::Range<usize>>, &'static str> {
        self.0.present(layout, pixels, rows)
    }
}

impl Port {
    fn data(&self) -> *mut u8 {
        self.ram.as_ptr().cast()
    }

    // Only the six UC pages require explicit writeback/invalidation.
    fn flush(&self, offset: usize, length: usize) {
        assert!(offset % 64 == 0 && offset + length <= BYTES);
        flush_lines(&self.ram, offset, length);
    }
}

// Both owners use boot-pinned DMA and check the cache-line geometry at startup.
fn flush_lines<T>(dma: &DmaBuffer<T>, offset: usize, length: usize) {
    let size = core::mem::size_of::<T>();
    assert!(offset % 64 == 0 && length <= size && offset <= size - length);
    let data = dma.as_ptr().cast::<u8>();
    for at in (offset..offset + length).step_by(64) {
        // SAFETY: boot validated CLFLUSH and the 64-byte line size.
        // Every line is inside supervisor-only pinned physical RAM.
        unsafe {
            core::arch::asm!("clflush [{}]",in(reg) data.add(at),options(nostack,preserves_flags))
        }
    }
    unsafe { core::arch::asm!("mfence", options(nostack, preserves_flags)) }
}

impl Bus for Port {
    fn read(&self, reg: u32) -> u32 {
        assert!(reg % 4 == 0 && reg < 0x400000);
        // SAFETY: the protocol addresses only documented 32-bit GT
        // registers and the GGTT alias in our permanent BAR mapping.
        unsafe { ((self.registers + u64::from(reg)) as *const u32).read_volatile() }
    }
    fn write(&mut self, reg: u32, value: u32) {
        assert!(
            matches!(
                reg,
                0xa18c
                    | 0x101008
                    // Render ring head, tail, base, control, MI_MODE,
                    // INSTPM and status. Only the RCS owner writes.
                    | 0x2030
                    | 0x2034
                    | 0x2038
                    | 0x203c
                    | 0x209c
                    | 0x20c0
                    | 0x4080
                    | 0x22030
                    | 0x22034
                    | 0x22038
                    | 0x2203c
                    | 0x2209c
                    | 0x220c0
                    | 0x24080
            ) || (reg % 4 == 0 && (0x240000..0x260000).contains(&reg))
        );
        // SAFETY: this write set excludes display registers, scanout
        // PTEs, the entire CPU graphics aperture and the frame backend's
        // translations from 384 MiB.
        unsafe { ((self.registers + u64::from(reg)) as *mut u32).write_volatile(value) }
    }
    fn ticks(&self) -> u64 {
        ticks()
    }
    fn initialize(&mut self, plan: &Probe) -> bool {
        // SAFETY: the page-aligned run is zeroed and still unpublished.
        let ok = unsafe { plan.prepare(&mut *self.data().cast::<Backing>()).is_some() };
        self.flush(0, BYTES);
        ok
    }
    fn span(&mut self, scanned: u32, invalid: u32, aligned: usize) {
        super::bootlog::line(format_args!(
            "deados: Gen6 BLT GGTT scanned={scanned} nonpresent={invalid} longest_aligned={aligned}"
        ));
    }
    fn windows(&mut self, primary: usize, extras: usize, pages: usize, split: bool) {
        super::bootlog::line(format_args!(
            "deados: Gen6 BLT primary_pages={primary} extra_windows={extras} pages_per_window={pages} split={split}"
        ));
    }
    fn stage(&mut self, offset: usize, pixels: &[u32], width: usize, rect: Rect) {
        let count = (rect.right - rect.left) as usize;
        // SAFETY: the engine is idle and the ring disabled. The protocol
        // clipped the source and checked the packed strip capacity.
        // This staging area never aliases the CPU compositor's back buffer.
        unsafe {
            assert!(offset == BYTES - 8192 || (BYTES..engine::DMA_BYTES).contains(&offset));
            let upload = self.data().add(offset).cast::<u32>();
            for (row, y) in (rect.top as usize..rect.bottom as usize).enumerate() {
                let first = y * width + rect.left as usize;
                assert!((row + 1) * count <= (engine::DMA_BYTES - offset) / 4);
                core::ptr::copy_nonoverlapping(
                    pixels[first..first + count].as_ptr(),
                    upload.add(row * count),
                    count,
                );
            }
        }
        // Reused probe pages retain UC graphics mappings. Flush only the
        // staged byte span (rounded up to 64-byte cache lines).
        if offset < BYTES {
            let staged = count * (rect.bottom - rect.top) as usize * 4;
            let len = ((staged + 63) & !63).min(BYTES - offset);
            if len != 0 {
                self.flush(offset, len);
            }
        }
    }
    fn publish(&mut self, words: &[u32]) {
        assert!((24..=engine::MAX_WORDS).contains(&words.len()));
        // SAFETY: ring is disabled and idle. The bounded packet and
        // completion store lie in separate pinned pages.
        unsafe {
            core::ptr::copy_nonoverlapping(
                words.as_ptr(),
                self.data().add(engine::RING_OFFSET).cast(),
                words.len(),
            );
            self.data()
                .add(engine::FENCE_OFFSET)
                .cast::<u64>()
                .write_volatile(0);
        }
        self.flush(engine::RING_OFFSET, words.len() * 4);
        self.flush(engine::FENCE_OFFSET, 8);
    }
    fn cookie(&self) -> u64 {
        self.flush(engine::FENCE_OFFSET, 8);
        // SAFETY: reads a naturally aligned hardware-written QWord.
        unsafe {
            self.data()
                .add(engine::FENCE_OFFSET)
                .cast::<u64>()
                .read_volatile()
        }
    }
    fn verify(&self, plan: &Probe) -> bool {
        self.flush(0, BYTES);
        // SAFETY: only after matched completion, idle and ring disable.
        unsafe { plan.matches_completion(&*self.data().cast::<Backing>()) }
    }
}
