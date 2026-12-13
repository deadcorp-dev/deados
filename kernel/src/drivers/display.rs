//! The boot source owns the only scanout mapping. The desktop publishes
//! completed rows into private RAM, then damaged spans reach the front buffer.
//! Cursor-only writes outside a frame remain immediate.
use super::{bochs::Bochs, clock::ticks};
use deados_bootinfo::Framebuffer;
use deados_kernel::{
    graphics::{
        adapter::{Adapter, BasicDisplay, Head, Miniport, Registry},
        surface::{Format, Layout},
    },
    win32k::gdi::Pixels,
};

enum Port {
    Firmware(BasicDisplay),
    Vga(Bochs),
}

impl Miniport for Port {
    fn adapter(&self) -> Adapter {
        match self {
            Self::Firmware(port) => port.adapter(),
            Self::Vga(port) => port.adapter(),
        }
    }
    fn mode(&self, index: usize) -> Option<Layout> {
        match self {
            Self::Firmware(port) => port.mode(index),
            Self::Vga(port) => port.mode(index),
        }
    }
    fn program(&mut self, mode: Layout) -> bool {
        match self {
            Self::Firmware(port) => port.program(mode),
            Self::Vga(port) => port.program(mode),
        }
    }
}

const CAPACITY: usize = deados_abi::compositor::OUTPUT_WORDS;
static mut BACK: [u32; CAPACITY] = [0; CAPACITY];
const EMPTY: (u16, u16) = (u16::MAX, 0);
const ROWS: usize = 2048;

#[derive(Default)]
struct Statistics {
    frames: u64,
    pixels: u64,
    elapsed: u64,
    longest: u64,
}

pub(crate) struct Display {
    head: Head<Port>,
    screen: u64,
    back: &'static mut [u32],
    valid: bool,
    rows: [(u16, u16); ROWS],
    start: Option<u64>,
    stats: Statistics,
}

impl Display {
    /// SAFETY: init donates the sole validated, supervisor-only MMIO range
    /// and back buffer once. Retire boot diagnostics before the first write.
    pub(crate) unsafe fn claim(mode: Framebuffer, screen: u64, bochs: Option<Bochs>) -> Self {
        let boot = Layout::new(mode.width, mode.height, mode.pitch as usize, Format::Bgrx)
            .expect("validated Multiboot2 BGRX mode");
        let head = bochs
            .and_then(|vga| Head::start(Port::Vga(vga), boot))
            .or_else(|| Head::start(Port::Firmware(BasicDisplay(boot)), boot))
            .expect("fixed boot plane");
        Self {
            head,
            screen,
            back: unsafe { &mut *(&raw mut BACK) },
            valid: false,
            rows: [EMPTY; ROWS],
            start: None,
            stats: Statistics::default(),
        }
    }
    pub(crate) fn adapters(&self) -> &Registry {
        self.head.registry()
    }
    pub(crate) fn online(&self) -> bool {
        self.adapters().path().is_some()
    }
    pub(crate) fn dimensions(&self) -> (u32, u32) {
        self.head.current().dimensions()
    }
    pub(crate) fn enum_mode(&self, index: usize) -> Option<(u32, u32)> {
        self.head.mode(index).map(Layout::dimensions)
    }
    pub(crate) fn supports(&self, width: u32, height: u32) -> bool {
        self.head.layout((width, height)).is_some()
    }
    pub(crate) fn change_mode(&mut self, width: u32, height: u32) -> bool {
        // Both programming and rollback may clear VRAM.
        self.valid = false;
        self.head.switch((width, height))
    }

    pub(crate) fn abort_frame(&mut self) {
        self.start = None;
        self.rows.fill(EMPTY);
        self.valid = false;
    }

    pub(crate) fn buffered(&self) -> bool {
        let (w, h) = self.dimensions();
        h as usize <= ROWS && w as usize * h as usize <= self.back.len()
    }
    fn address(&self, x: u32, y: u32) -> *mut u32 {
        (self.screen + u64::from(y) * self.head.current().pitch() as u64 + u64::from(x) * 4)
            as *mut u32
    }
    fn write_pixels(&mut self, x: u32, y: u32, pixels: &[u32]) {
        let (w, h) = self.dimensions();
        if x >= w || y >= h || !self.online() {
            return;
        }
        let count = pixels.len().min((w - x) as usize);
        let address = self.address(x, y);
        let row = (y * w + x) as usize;
        let buffered = self.buffered();
        if buffered && self.start.is_some() {
            if let Some(changed) = deados_kernel::graphics::present::update_row(
                &mut self.back[row..row + count], &pixels[..count], self.valid,
            ) {
                let span = &mut self.rows[y as usize];
                span.0 = span.0.min((x as usize + changed.start) as u16);
                span.1 = span.1.max((x as usize + changed.end) as u16);
            }
            return;
        }
        for (i, &pixel) in pixels[..count].iter().enumerate() {
            let new = pixel & 0x00ff_ffff;
            if buffered {
                if self.valid && self.back[row + i] == new {
                    continue;
                }
                self.back[row + i] = new;
            }
            // SAFETY: bounded by the validated mode and the mapped aperture.
            unsafe { address.add(i).write_volatile(new) }
            self.stats.pixels += 1;
        }
    }
    pub(crate) fn clear(&mut self, bgrx: u32) {
        let row = [bgrx; 8192];
        let (w, h) = self.dimensions();
        for y in 0..h {
            self.write_pixels(0, y, &row[..w as usize]);
        }
        self.valid = self.online() && self.buffered();
    }

    pub(crate) fn shutdown(&mut self) {
        use core::fmt::Write;
        self.clear(0);
        let restored = self.head.stop();
        let stats = &self.stats;
        let _ = writeln!(
            super::serial::Serial::emergency(),
            "deados: display frames={} mmio_pixels={} total_ticks={} max_ticks={} restored={restored}",
            stats.frames,
            stats.pixels,
            stats.elapsed,
            stats.longest
        );
    }
}
impl Pixels for Display {
    fn begin_frame(&mut self) {
        self.start = Some(ticks());
    }
    fn retains_frame(&self) -> bool {
        self.valid
    }
    fn dimensions(&self) -> (u32, u32) {
        self.dimensions()
    }
    fn read(&self, x: u32, y: u32) -> Option<u32> {
        let (w, h) = self.dimensions();
        if x >= w || y >= h || !self.online() {
            return None;
        }
        if self.valid {
            return Some(self.back[(y * w + x) as usize]);
        }
        // SAFETY: inside the owned visible mode.
        Some(unsafe { self.address(x, y).read_volatile() } & 0x00ff_ffff)
    }
    fn write(&mut self, x: u32, y: u32, bgrx: u32) {
        self.write_pixels(x, y, core::slice::from_ref(&bgrx));
    }
    fn write_row(&mut self, x: u32, y: u32, pixels: &[u32]) {
        self.write_pixels(x, y, pixels);
    }
    fn finish_frame(&mut self) {
        let Some(start) = self.start.take() else {
            return;
        };
        if !self.online() {
            return;
        }
        self.valid = self.buffered();
        if self.valid {
            let (w, h) = self.dimensions();
            for y in 0..h {
                let (left, right) = core::mem::replace(&mut self.rows[y as usize], EMPTY);
                if left >= right {
                    continue;
                }
                let offset = (y * w) as usize;
                let dst = self.address(u32::from(left), y);
                for (i, &pixel) in self.back[offset + left as usize..offset + right as usize]
                    .iter()
                    .enumerate()
                {
                    // SAFETY: spans are constructed only by checked writes.
                    unsafe { dst.add(i).write_volatile(pixel) }
                }
                self.stats.pixels += u64::from(right - left);
            }
        }
        let elapsed = ticks().saturating_sub(start);
        self.stats.frames += 1;
        self.stats.elapsed = self.stats.elapsed.saturating_add(elapsed);
        self.stats.longest = self.stats.longest.max(elapsed);
    }
}
