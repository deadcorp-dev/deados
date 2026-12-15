//! The boot source owns the only scanout mapping. The desktop publishes
//! completed rows into private RAM, then damaged spans reach the front buffer.
//! Cursor-only writes outside a frame remain immediate.
use super::{bochs::Bochs, clock::ticks};
use deados_bootinfo::Framebuffer;
use deados_kernel::{
    graphics::{
        adapter::{Adapter, BasicDisplay, Head, Miniport, Registry, Viewport},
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
    fn target(&self, source: Layout) -> Layout {
        match self {
            Self::Firmware(port) => port.target(source),
            Self::Vga(port) => port.target(source),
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
// All downscaled sources must have retained RAM for filter neighbors.
const _: () = assert!(CAPACITY >= 1366 * 768 && ROWS >= 768);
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
    target: Framebuffer,
    viewport: Option<Viewport>,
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
            .expect("validated boot geometry");
        let head = bochs
            .and_then(|vga| Head::start(Port::Vga(vga), boot))
            .or_else(|| Head::start(Port::Firmware(BasicDisplay(boot)), boot))
            .expect("fixed boot plane");
        Self {
            head,
            screen,
            target: mode,
            viewport: None,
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
        self.abort_frame();
        if !self.head.switch((width, height)) {
            return false;
        }
        self.update_viewport();
        self.clear_borders();
        true
    }

    /// Keep the boot console's scanout intact until start_scanout retires it.
    /// Only switch the source here, never program a different hardware mode.
    pub(crate) fn boot_desktop(&mut self, size: (u32, u32)) -> bool {
        if !self.head.switch_source(size) {
            return false;
        }
        self.update_viewport();
        true
    }

    fn update_viewport(&mut self) {
        let source = self.head.current();
        let target = self.head.target();
        self.viewport =
            (source != target).then(|| Viewport::new(source, target).expect("admitted source"));
    }

    fn clear_borders(&self) {
        let Some(viewport) = self.viewport else {
            return;
        };
        let (w, h) = self.dimensions();
        let (tw, th) = self.head.target().dimensions();
        for y in 0..th {
            let row = self.address(0, y);
            let (left, right) = if y < viewport.y(0) || y >= viewport.y(h) {
                (tw, tw)
            } else {
                (viewport.x(0), viewport.x(w))
            };
            for x in (0..left).chain(right..tw) {
                // SAFETY: only the visible portion of the physical row.
                unsafe { row.add(x as usize).write_volatile(0) }
            }
        }
    }

    pub(crate) fn fixed_target(&self) -> Option<(u32, u32)> {
        let adapter = self.adapters().enumerate().next()?;
        (adapter.kind == deados_kernel::graphics::adapter::Kind::BasicDisplay)
            .then_some((self.target.width, self.target.height))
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
        let pitch = self.head.target().pitch() as u64;
        (self.screen + u64::from(y) * pitch + u64::from(x) * 4) as *mut u32
    }

    /// The caller bounds this span in the active desktop. On fixed hardware
    /// scale only the changed pixels, never the framebuffer row padding.
    fn scanout(&self, x: u32, y: u32, pixels: &[u32]) -> u64 {
        if let Some(v) = self.viewport {
            if v.downscales() {
                return v.filter_span(self.back, x, y, pixels.len() as u32, |col, row, color| {
                    // SAFETY: outward-rounded damage is clipped to the viewport.
                    unsafe {
                        self.address(col, row)
                            .write_volatile(self.target.convert(color))
                    }
                });
            }
            let end = v.x(x + pixels.len() as u32);
            let top = v.y(y);
            let bottom = v.y(y + 1);
            let mut left = v.x(x);
            for (i, &pixel) in pixels.iter().enumerate() {
                let right = v.x(x + i as u32 + 1);
                let color = self.target.convert(pixel & 0x00ff_ffff);
                for row in top..bottom {
                    let start = self.address(left, row);
                    for i in 0..right - left {
                        // SAFETY: both edges are within the physical target.
                        unsafe { start.add(i as usize).write_volatile(color) }
                    }
                }
                left = right;
            }
            return u64::from((end - v.x(x)) * (bottom - top));
        }
        let dst = self.address(x, y);
        for (i, &pixel) in pixels.iter().enumerate() {
            // SAFETY: 1:1 scanout uses the validated active pitch.
            unsafe {
                dst.add(i)
                    .write_volatile(self.target.convert(pixel & 0x00ff_ffff))
            }
        }
        pixels.len() as u64
    }
    fn write_pixels(&mut self, x: u32, y: u32, pixels: &[u32]) {
        let (w, h) = self.dimensions();
        if x >= w || y >= h || !self.online() {
            return;
        }
        let count = pixels.len().min((w - x) as usize);
        let row = (y * w + x) as usize;
        let buffered = self.buffered();
        if buffered && self.start.is_some() {
            if let Some(changed) = deados_kernel::graphics::present::update_row(
                &mut self.back[row..row + count],
                &pixels[..count],
                self.valid,
            ) {
                let span = &mut self.rows[y as usize];
                span.0 = span.0.min((x as usize + changed.start) as u16);
                span.1 = span.1.max((x as usize + changed.end) as u16);
            }
            return;
        }
        if !buffered {
            self.stats.pixels += self.scanout(x, y, &pixels[..count]);
            return;
        }
        for (i, &pixel) in pixels[..count].iter().enumerate() {
            let new = pixel & 0x00ff_ffff;
            if self.valid && self.back[row + i] == new {
                continue;
            }
            self.back[row + i] = new;
            self.stats.pixels += self.scanout(x + i as u32, y, core::slice::from_ref(&new));
        }
    }
    pub(crate) fn clear(&mut self, bgrx: u32) {
        if !self.online() {
            return;
        }
        self.clear_borders();
        let (w, h) = self.dimensions();
        if self.viewport.is_some_and(Viewport::downscales) {
            // A solid fill has no interpolation or neighbor dependencies.
            self.back[..(w * h) as usize].fill(bgrx & 0x00ff_ffff);
            let v = self.viewport.unwrap();
            let color = self.target.convert(bgrx & 0x00ff_ffff);
            for y in v.y(0)..v.y(h) {
                for x in v.x(0)..v.x(w) {
                    // SAFETY: inside the owned visible mode.
                    unsafe { self.address(x, y).write_volatile(color) }
                }
            }
            self.valid = true;
            return;
        }
        let row = [bgrx; 8192];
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
        let (x, y) = self.viewport.map_or((x, y), |v| (v.x(x), v.y(y)));
        // SAFETY: inside the owned visible mode.
        Some(
            self.target
                .convert(unsafe { self.address(x, y).read_volatile() })
                & 0x00ff_ffff,
        )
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
                let pixels = &self.back[offset + left as usize..offset + right as usize];
                self.stats.pixels += self.scanout(u32::from(left), y, pixels);
            }
        }
        let elapsed = ticks().saturating_sub(start);
        self.stats.frames += 1;
        self.stats.elapsed = self.stats.elapsed.saturating_add(elapsed);
        self.stats.longest = self.stats.longest.max(elapsed);
    }
}
