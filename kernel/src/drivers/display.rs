//! The boot source owns the only scanout mapping. The desktop publishes
//! completed rows into private RAM, then damaged spans reach the front buffer.
//! Cursor-only writes outside a frame remain immediate.
use super::{bochs::Bochs, clock::ticks};
mod benchmark;
use deados_bootinfo::Framebuffer;
use deados_kernel::{
    graphics::{
        adapter::{Adapter, BasicDisplay, Head, Miniport, Registry, Viewport},
        surface::{Format, Layout},
    },
    win32k::gdi::Pixels,
};

type Panel = deados_kernel::drivers::intel_display_protocol::Panel<super::intel_display::Io>;

enum Port {
    Intel(Panel),
    Firmware(BasicDisplay),
    Virtio(BasicDisplay),
    Vga(Bochs),
}

impl Miniport for Port {
    fn mirror(&mut self, enable: Option<bool>) -> deados_abi::ProjectionStatus {
        match self {
            Self::Intel(panel) => panel.mirror(enable),
            _ => deados_abi::ProjectionStatus::Unavailable,
        }
    }
    fn brightness(&mut self, brighter: Option<bool>) -> Option<u8> {
        match self {
            Self::Intel(panel) => panel.brightness(brighter),
            _ => None,
        }
    }
    fn set_blank(&mut self, blank: bool) -> Option<bool> {
        match self {
            Self::Intel(panel) => panel.set_blank(blank),
            _ => None,
        }
    }
    fn adapter(&self) -> Adapter {
        match self {
            Self::Virtio(port) => Adapter {
                kind: deados_kernel::graphics::adapter::Kind::VirtioGpu,
                ..port.adapter()
            },
            Self::Firmware(port) => port.adapter(),
            Self::Vga(port) => port.adapter(),
            Self::Intel(port) => port.adapter(),
        }
    }
    fn mode(&self, index: usize) -> Option<Layout> {
        match self {
            Self::Firmware(port) | Self::Virtio(port) => port.mode(index),
            Self::Vga(port) => port.mode(index),
            Self::Intel(port) => port.mode(index),
        }
    }
    fn target(&self, source: Layout) -> Layout {
        match self {
            Self::Firmware(port) | Self::Virtio(port) => port.target(source),
            Self::Vga(port) => port.target(source),
            Self::Intel(port) => port.target(source),
        }
    }
    fn program(&mut self, mode: Layout) -> bool {
        match self {
            Self::Firmware(port) | Self::Virtio(port) => port.program(mode),
            Self::Vga(port) => port.program(mode),
            Self::Intel(port) => port.program(mode),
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
    pub(crate) gpu: Option<super::virtgpu::Gpu>,
    blitter: Option<super::intel_bcs::Blitter>,
    /// Retained frames on the render engine, parked before the blitter runs.
    pub(crate) intel_frames: Option<super::intel_bcs::Frames>,
    blt_status: Option<&'static str>,
    blt_frames: u64,
    blt_full: Option<(u32, u32)>,
    pub(crate) panel_status: Option<&'static str>,
    pub(crate) inspection: Option<deados_kernel::drivers::intel_display_protocol::Inspection>,
    last_change_failed: bool,
    screen: u64,
    target: Framebuffer,
    viewport: Option<Viewport>,
    back: &'static mut [u32],
    // A completed direct scanout also retains its pixels. Only buffered
    // modes have a matching RAM image that may be indexed by desktop size.
    valid: bool,
    rows: [(u16, u16); ROWS],
    start: Option<u64>,
    stats: Statistics,
}

impl Display {
    pub(crate) fn mirror(&mut self, enable: Option<bool>) -> deados_abi::ProjectionStatus {
        self.head.mirror(enable)
    }

    pub(crate) fn set_blank(&mut self, blank: bool) -> Option<bool> {
        self.head.set_blank(blank)
    }

    pub(crate) fn brightness(&mut self, brighter: Option<bool>) -> Option<u8> {
        self.head.brightness(brighter)
    }

    /// SAFETY: init donates the sole validated, supervisor-only MMIO range
    /// and back buffer once. Retire boot diagnostics before the first write.
    pub(crate) unsafe fn claim(
        mode: Framebuffer,
        screen: u64,
        bochs: Option<Bochs>,
        panel: Option<Panel>,
        gpu: Option<super::virtgpu::Gpu>,
    ) -> Self {
        let boot = Layout::new(mode.width, mode.height, mode.pitch as usize, Format::Bgrx)
            .expect("validated boot geometry");
        let head = panel
            .and_then(|panel| Head::start(Port::Intel(panel), boot))
            .or_else(|| bochs.and_then(|vga| Head::start(Port::Vga(vga), boot)))
            .or_else(|| gpu.as_ref().and_then(|_| Head::start(Port::Virtio(BasicDisplay(boot)), boot)))
            .or_else(|| Head::start(Port::Firmware(BasicDisplay(boot)), boot))
            .expect("fixed boot plane");
        Self {
            head,
            gpu,
            blitter: None,
            intel_frames: None,
            blt_status: None,
            blt_frames: 0,
            blt_full: None,
            panel_status: None,
            inspection: None,
            last_change_failed: false,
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
    pub(crate) fn install_blitter(&mut self, result: Result<super::intel_bcs::Blitter, &'static str>) {
        let status = match result {
            Ok(blitter) => {
                self.blitter = Some(blitter);
                "BCS offscreen copy passed"
            }
            Err(reason) => reason,
        };
        super::bootlog::line(format_args!("deados: Gen6 BLT {status}"));
        self.blt_status = Some(status);
    }

    pub(crate) fn blitter_ready(&self) -> bool {
        self.blitter.is_some()
    }

    pub(crate) fn install_frames(&mut self, result: Result<super::intel_bcs::Frames, &'static str>) {
        match result {
            Ok(frames) => {
                self.intel_frames = Some(frames);
                super::bootlog::line(format_args!("deados: Intel frames ready (GGTT 384-512 MiB, render ring parked)"));
            }
            Err(reason) => super::bootlog::line(format_args!("deados: Intel frames unavailable: {reason}")),
        }
    }

    /// Give the render engine back before the copy engine or the tile
    /// renderer runs. A ring that does not park keeps the blitter from
    /// starting and is reported once by the blitter's ownership checks.
    pub(super) fn park_frames(&mut self) {
        if let Some(frames) = self.intel_frames.as_mut() {
            let _ = frames.park();
        }
    }

    fn retire_blitter(&mut self, reason: &'static str) {
        use core::fmt::Write;
        self.blitter = None;
        self.blt_status = Some(reason);
        let _ = writeln!(super::serial::Serial::emergency(),
            "deados: Gen6 BLT retired after {} frames: {reason}", self.blt_frames);
    }

    pub(crate) fn tile_renderer(&self) -> bool {
        self.online() && self.buffered() && self.blitter.is_some()
    }

    pub(crate) fn lab_frame(&self) -> Option<&[u8]> {
        if !self.valid || !self.online() || !self.buffered() {
            return None;
        }
        let (w, h) = self.dimensions();
        let pixels = self.back.get(..(w as usize).checked_mul(h as usize)?)?;
        // The initialized logical BGRX plane has no physical pitch padding.
        Some(unsafe { core::slice::from_raw_parts(pixels.as_ptr().cast(), core::mem::size_of_val(pixels)) })
    }
    pub(crate) fn adapters(&self) -> &Registry {
        self.head.registry()
    }
    pub(crate) fn standard_vga(&self) -> bool {
        self.online()
            && self
                .adapters()
                .enumerate()
                .any(|a| a.kind == deados_kernel::graphics::adapter::Kind::StandardVga)
    }

    pub(crate) fn resume_vga(&mut self) -> bool {
        self.valid = false;
        self.standard_vga() && self.head.resume_scanout()
    }

    pub(crate) fn online(&self) -> bool {
        self.adapters().path().is_some() && self.gpu.as_ref().is_none_or(|gpu| gpu.online())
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
        if self.gpu.as_ref().is_some_and(|gpu| !gpu.online()) {
            self.last_change_failed = true;
            return false;
        }
        // Both programming and rollback may clear VRAM.
        self.abort_frame();
        self.last_change_failed = !self.head.switch((width, height));
        if self.last_change_failed {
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

    pub(crate) fn virtio_gpu(&self) -> bool {
        self.gpu.is_some()
    }

    pub(crate) fn virgl(&self) -> bool {
        self.gpu.as_ref().is_some_and(|gpu| gpu.supports_triangles())
    }

    pub(crate) fn direct_ready(&self) -> bool {
        self.valid && self.buffered() && self.viewport.is_none() && self.start.is_none()
            && self.gpu.as_ref().is_some_and(|gpu| gpu.direct_ready())
    }

    /// The Intel frame engine can present into the panel plane: the
    /// desktop is retained 1:1 and the copy engine has verified, and still
    /// owns, a BGRX plane at GTT 0.
    pub(crate) fn frames_ready(&self) -> bool {
        self.valid && self.buffered() && self.viewport.is_none() && self.start.is_none()
            && self.gpu.is_none() && self.intel_frames.is_some() && self.blitter.is_some()
            && self.blt_frames != 0 && self.head.target().format() == Format::Bgrx
    }

    pub(crate) fn frame_size(&self, owner: u32, surface: u32)
        -> Result<(u32, u32), deados_kernel::graphics::device::Error> {
        use deados_kernel::graphics::device::Error;
        self.intel_frames.as_ref().ok_or(Error::Unsupported)?.surface_size(owner, surface)
    }

    /// Queue a frame's color for the client at `region` of the panel plane.
    pub(crate) fn present_frame(
        &mut self,
        memory: &mut deados_kernel::memory::PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        region: deados_kernel::graphics::virtio::Region,
    ) -> Result<(), deados_kernel::graphics::device::Error> {
        use deados_kernel::graphics::device::Error;
        let (width, height) = self.dimensions();
        if !self.frames_ready()
            || region.x.checked_add(region.width).is_none_or(|r| r > width)
            || region.y.checked_add(region.height).is_none_or(|b| b > height)
        {
            return Err(Error::Busy);
        }
        // The copy engine's plane starts at GTT 0 with the target pitch.
        let pitch = self.head.target().pitch() as u32;
        let address = region.y * pitch + region.x * 4;
        let frames = self.intel_frames.as_mut().ok_or(Error::Unsupported)?;
        frames.present(memory, owner, surface, address, pitch)
    }

    pub(crate) fn restore_client(
        &mut self,
        region: deados_kernel::graphics::virtio::Region,
        staged: Option<usize>,
        cursor: &mut deados_kernel::win32k::user::Cursor,
    ) -> Option<(&[u8], super::virtgpu::profile::Start)> {
        let (width, height) = self.dimensions();
        if region.x.checked_add(region.width)? > width || region.y.checked_add(region.height)? > height {
            return None;
        }
        if self.gpu.is_none() && staged.is_none() && self.frames_ready() {
            // The panel already shows the engine's copy. Only the desktop's
            // RAM image lags; the cursor's ink never covered the client.
            let start = super::virtgpu::profile::Start::now();
            let (w, h, data) = self.intel_frames.as_mut()?.presented().ok()?;
            if (w, h) != (region.width, region.height) {
                return None;
            }
            for (y, row) in data.chunks_exact(w as usize * 4).enumerate() {
                let at = (region.y as usize + y) * width as usize + region.x as usize;
                let back = &mut self.back[at..at + w as usize];
                for (pixel, p) in back.iter_mut().zip(row.chunks_exact(4)) {
                    *pixel = u32::from_le_bytes(p.try_into().unwrap()) & 0x00ff_ffff;
                }
            }
            return Some((data, start));
        }
        if !self.direct_ready() {
            return None;
        }
        let gpu = self.gpu.as_mut()?;
        let screen = gpu.screen as *mut u32;
        let data = gpu.restore_client(region, staged)?;
        let start = super::virtgpu::profile::Start::now();
        if staged.is_none() {
            // Until this point the actual scanout had newer pixels than
            // both the damage comparison buffer and the 2D transfer backing.
            for (y, row) in data.chunks_exact(region.width as usize * 4).enumerate() {
                let at = (region.y as usize + y) * width as usize + region.x as usize;
                let back = &mut self.back[at..at + region.width as usize];
                for (pixel, p) in back.iter_mut().zip(row.chunks_exact(4)) {
                    *pixel = u32::from_le_bytes(p.try_into().unwrap()) & 0x00ff_ffff;
                }
                // The GPU kept the ink on scanout while drawing a new
                // underlay. Save it before any cursor hide or movement.
                cursor.composite_row(region.y + y as u32, region.x as i32, back);
                for (i, &color) in back.iter().enumerate() {
                    // SAFETY: the unscaled, pinned BGRX plane covers the
                    // checked screen rectangle. Both GPU fences retired.
                    unsafe { screen.add(at + i).write_volatile(color) };
                }
            }
        }
        Some((data, start))
    }

    pub(crate) fn intel_panel(&self) -> bool {
        self.adapters().enumerate().next().is_some_and(|adapter| {
            adapter.kind == deados_kernel::graphics::adapter::Kind::IntelGen6
        })
    }

    pub(crate) fn output(&self) -> Framebuffer {
        let target = self.head.target();
        let (width, height) = target.dimensions();
        Framebuffer {
            width,
            height,
            pitch: target.pitch() as u32,
            ..self.target
        }
    }

    pub(crate) fn diagnostics(&self) -> deados_abi::DisplayDiagnostics {
        use deados_kernel::drivers::intel_display_protocol::PAGES;
        let (w, h) = self.dimensions();
        let output = self.output();
        let viewport = self
            .viewport
            .map_or([w, h], |v| [v.x(w) - v.x(0), v.y(h) - v.y(0)]);
        let mut probe = [0; 64];
        if let Some(reason) = self.panel_status {
            let n = reason.len().min(probe.len() - 1);
            probe[..n].copy_from_slice(&reason.as_bytes()[..n]);
            if let Some(sample) = self.inspection {
                let note = self.blt_status.unwrap_or_else(|| sample.scratch.description()).as_bytes();
                if n + 1 + note.len() < probe.len() {
                    probe[n] = b'\n';
                    probe[n + 1..n + 1 + note.len()].copy_from_slice(note);
                }
            }
        }
        let sample = self.inspection.unwrap_or_default();
        deados_abi::DisplayDiagnostics {
            firmware: [self.target.width, self.target.height, self.target.pitch],
            output: if self.online() {
                [output.width, output.height, output.pitch]
            } else {
                [0; 3]
            },
            desktop: [w, h],
            viewport,
            pipe: sample.pipe,
            panel: sample.panel,
            linear_pages: sample.linear_pages,
            required_pages: if self.inspection.is_some() { PAGES } else { 0 },
            last_change_failed: u32::from(self.last_change_failed),
            probe,
        }
    }

    pub(crate) fn fixed_target(&self) -> Option<(u32, u32)> {
        let adapter = self.adapters().enumerate().next()?;
        (self.gpu.is_some() || adapter.kind == deados_kernel::graphics::adapter::Kind::BasicDisplay)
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
        let screen = self.gpu.as_ref().map_or(self.screen, |gpu| gpu.screen);
        (screen + u64::from(y) * pitch + u64::from(x) * 4) as *mut u32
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
        let mut dst = self.address(x, y);
        let mut slice = pixels;
        const RGB: u32 = 0x00ff_ffff;
        if !self.target.rgb {
            // Pair adjacent BGRX pixels into 64-bit aligned MMIO writes.
            if !slice.is_empty() && (dst as usize) & 7 != 0 {
                // SAFETY: 1:1 scanout uses the validated active pitch.
                unsafe { dst.write_volatile(slice[0] & RGB) };
                dst = unsafe { dst.add(1) };
                slice = &slice[1..];
            }
            let mut dst64 = dst.cast::<u64>();
            let mut pairs = slice.chunks_exact(2);
            for pair in &mut pairs {
                let word = u64::from(pair[0] & RGB) | (u64::from(pair[1] & RGB) << 32);
                // SAFETY: dst64 is 8-byte aligned and bounded by the validated span.
                unsafe {
                    dst64.write_volatile(word);
                    dst64 = dst64.add(1);
                }
            }
            if let Some(&last) = pairs.remainder().first() {
                // SAFETY: trailing single pixel within validated span.
                unsafe { dst64.cast::<u32>().write_volatile(last & RGB) };
            }
        } else {
            if !slice.is_empty() && (dst as usize) & 7 != 0 {
                let c = self.target.convert(slice[0] & RGB);
                // SAFETY: 1:1 scanout uses the validated active pitch.
                unsafe { dst.write_volatile(c) };
                dst = unsafe { dst.add(1) };
                slice = &slice[1..];
            }
            let mut dst64 = dst.cast::<u64>();
            let mut pairs = slice.chunks_exact(2);
            for pair in &mut pairs {
                let c0 = self.target.convert(pair[0] & RGB);
                let c1 = self.target.convert(pair[1] & RGB);
                let word = u64::from(c0) | (u64::from(c1) << 32);
                // SAFETY: dst64 is 8-byte aligned and bounded by the validated span.
                unsafe {
                    dst64.write_volatile(word);
                    dst64 = dst64.add(1);
                }
            }
            if let Some(&last) = pairs.remainder().first() {
                let c = self.target.convert(last & RGB);
                // SAFETY: trailing single pixel within validated span.
                unsafe { dst64.cast::<u32>().write_volatile(c) };
            }
        }
        pixels.len() as u64
    }
    fn damage(&mut self, x: u32, y: u32, width: u32) {
        if width != 0 && let Some(gpu) = self.gpu.as_mut() {
            // Filter neighbors and borders may extend beyond the source span.
            gpu.damage(self.viewport.is_none().then_some(
                deados_kernel::graphics::virtio::Region { x, y, width, height: 1 },
            ));
        }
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
            self.damage(x, y, count as u32);
            self.stats.pixels += self.scanout(x, y, &pixels[..count]);
            return;
        }
        if let Some(changed) = deados_kernel::graphics::present::update_row(
            &mut self.back[row..row + count],
            &pixels[..count],
            self.valid,
        ) {
            self.damage(x + changed.start as u32, y, changed.len() as u32);
            self.stats.pixels += self.scanout(
                x + changed.start as u32,
                y,
                &self.back[row + changed.start..row + changed.end],
            );
        }
    }
    pub(crate) fn clear(&mut self, bgrx: u32) {
        if !self.online() {
            return;
        }
        self.clear_borders();
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.damage(None);
        }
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
            self.flush_writes();
            self.valid = self.online();
            return;
        }
        let chunk = [bgrx; 256];
        for y in 0..h {
            let mut x = 0;
            while x < w {
                let n = (w - x).min(chunk.len() as u32);
                self.write_pixels(x, y, &chunk[..n as usize]);
                x += n;
            }
        }
        self.flush_writes();
        self.valid = self.online();
    }

    pub(crate) fn shutdown(&mut self, memory: &mut deados_kernel::memory::PhysicalMemory<'_>) -> bool {
        use core::fmt::Write;
        self.clear(0);
        self.park_frames();
        let stopped = self.gpu.take().is_none_or(|gpu| gpu.stop(memory));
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
        stopped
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
        if self.valid && self.buffered() {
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
    fn flush_writes(&mut self) {
        if self.start.is_none() && let Some(gpu) = self.gpu.as_mut() {
            gpu.flush();
        }
    }
    fn finish_frame(&mut self) {
        let Some(start) = self.start.take() else {
            return;
        };
        if !self.online() {
            return;
        }
        if self.buffered() {
            let (w, h) = self.dimensions();
            if self.viewport.is_none() && self.blitter.is_some() {
                self.park_frames();
            }
            if self.viewport.is_none() && let Some(blitter) = self.blitter.as_mut() {
                let rows = &mut self.rows[..h as usize];
                match blitter.present(self.head.target(), self.back, rows) {
                    Ok(Some(copied)) => {
                        if self.blt_full != Some((w, h))
                            && copied == (0..h as usize)
                            && rows.iter().all(|&span| span == (0, w as u16))
                        {
                            use core::fmt::Write;
                            self.blt_full = Some((w, h));
                            let _ = writeln!(super::serial::Serial::emergency(),
                                "deados: Gen6 BLT full desktop fenced {w}x{h}");
                        }
                        rows[copied.clone()].fill(EMPTY);
                        self.blt_frames += 1;
                        if self.blt_frames == 1 {
                            use core::fmt::Write;
                            self.blt_status = Some("BCS desktop copy active");
                            let _ = writeln!(super::serial::Serial::emergency(),
                                "deados: Gen6 BLT first desktop fence {w}x{h} rows={}", copied.len());
                        }
                    }
                    Ok(None) => {}
                    Err(reason) => self.retire_blitter(reason),
                }
            }
            for y in 0..h {
                let (left, right) = core::mem::replace(&mut self.rows[y as usize], EMPTY);
                if left >= right {
                    continue;
                }
                self.damage(left.into(), y, (right - left).into());
                let offset = (y * w) as usize;
                let pixels = &self.back[offset + left as usize..offset + right as usize];
                self.stats.pixels += self.scanout(u32::from(left), y, pixels);
            }
        }
        self.flush_writes();
        self.valid = self.online();
        let elapsed = ticks().saturating_sub(start);
        self.stats.frames += 1;
        self.stats.elapsed = self.stats.elapsed.saturating_add(elapsed);
        self.stats.longest = self.stats.longest.max(elapsed);
    }
}
