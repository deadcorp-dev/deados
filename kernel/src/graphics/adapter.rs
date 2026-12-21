//! Boot-local adapter identities and the active source-to-target path.
//! Only the display owner holds an aperture. Enumeration never returns its base.
use super::surface::{Format, Layout};
use deados_abi::ProjectionStatus;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub enum Kind {
    BasicDisplay = 1,
    StandardVga = 2,
    BasicRender = 3,
    IntelGen6 = 4,
    VirtioGpu = 5,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Adapter {
    pub kind: Kind,
    pub framebuffer_bytes: u64,
}

impl Adapter {
    pub fn luid(self) -> u64 {
        // Reserved graphics namespace. Stable over mode changes and restart.
        0x4746_5800_0000_0000 | self.kind as u64
    }

    pub fn software_render(self) -> bool {
        self.kind == Kind::BasicRender
    }
}

#[derive(Default)]
pub struct Registry {
    entries: [Option<Adapter>; 3],
    path: Option<Path>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Path {
    pub adapter: u64,
    pub source: u32,
    pub target: u32,
    pub primary: Layout,
}

impl Registry {
    pub fn capacity(&self) -> usize {
        self.entries.len()
    }

    pub fn enumerate(&self) -> impl Iterator<Item = Adapter> + '_ {
        self.entries.iter().flatten().copied()
    }

    pub fn register(&mut self, adapter: Adapter) -> bool {
        if adapter.software_render() != (adapter.framebuffer_bytes == 0)
            || self.enumerate().any(|a| a.luid() == adapter.luid())
        {
            return false;
        }
        let Some(slot) = self.entries.iter_mut().find(|e| e.is_none()) else {
            return false;
        };
        *slot = Some(adapter);
        true
    }

    pub fn path(&self) -> Option<Path> {
        self.path
    }

    pub fn shutdown(&mut self) {
        *self = Self::default();
    }
}

pub trait Miniport {
    fn adapter(&self) -> Adapter;
    fn mirror(&mut self, _enable: Option<bool>) -> ProjectionStatus {
        ProjectionStatus::Unavailable
    }
    /// Read or step an owned panel backlight, returning its confirmed percent.
    fn brightness(&mut self, _step: Option<bool>) -> Option<u8> {
        None
    }
    /// None means no controllable panel. Some(false) requests a retry.
    fn set_blank(&mut self, _blank: bool) -> Option<bool> {
        None
    }
    fn mode(&self, index: usize) -> Option<Layout>;
    /// The desktop can live in RAM at a different size from scanout.
    fn target(&self, source: Layout) -> Layout {
        source
    }
    /// Success requires readback of geometry, stride and format.
    fn program(&mut self, mode: Layout) -> bool;
}

/// A fixed firmware target with a software-scaled desktop source. The
/// boot size always comes first, including its original pitch.
pub struct BasicDisplay(pub Layout);

const DESKTOPS: &[(u32, u32)] = &[
    (800, 600),
    (960, 540),
    (1024, 576),
    (1024, 768),
    (1152, 648),
    (1280, 720),
    (1280, 800),
    (1280, 960),
    (1280, 1024),
    (1360, 768),
    (1366, 768),
    (1440, 900),
    (1600, 900),
    (1680, 1050),
    (1920, 1080),
];

/// Allow bounded downscaling even on firmware limited to 1024 x 768.
/// Larger desktops still require a sufficiently large physical target.
fn fits_desktop((w, h): (u32, u32), (tw, th): (u32, u32)) -> bool {
    (w <= tw && h <= th) || (w <= 1366 && h <= 768)
}

/// Center a scaled source in the firmware target. Map both edges of
/// each damaged interval with the same rounding to avoid gaps and seams.
#[derive(Clone, Copy, Debug)]
pub struct Viewport {
    source: (u32, u32),
    origin: (u32, u32),
    size: (u32, u32),
}

impl Viewport {
    pub fn new(source: Layout, target: Layout) -> Option<Self> {
        let (w, h) = source.dimensions();
        let (tw, th) = target.dimensions();
        if !fits_desktop((w, h), (tw, th)) {
            return None;
        }
        let width = tw.min((th * w + h / 2) / h);
        let height = th.min((tw * h + w / 2) / w);
        if width == 0 || height == 0 {
            return None;
        }
        Some(Self {
            source: (w, h),
            origin: ((tw - width) / 2, (th - height) / 2),
            size: (width, height),
        })
    }

    pub fn downscales(self) -> bool {
        self.size.0 < self.source.0 || self.size.1 < self.source.1
    }

    /// Bilinear sampling at target pixel centers keeps thin glyphs visible
    /// when a source column or row would otherwise disappear. Round damage
    /// outwards so either neighbor updates each shared sample.
    pub fn filter_span(
        self,
        pixels: &[u32],
        x: u32,
        y: u32,
        count: u32,
        mut put: impl FnMut(u32, u32, u32),
    ) -> u64 {
        #[inline]
        fn sample(i: u32, source: u32, size: u32) -> (usize, usize, u32) {
            // Downscaled sources are bounded by 1366 x 768. Preserve eight
            // fractional bits until the filter is applied.
            let fixed = ((2 * i + 1) * source - size) * 128 / size;
            let a = fixed >> 8;
            (a as usize, (a + 1).min(source - 1) as usize, fixed & 255)
        }
        #[inline]
        fn blend(a: u32, b: u32, fraction: u32) -> u32 {
            let inv = 256 - fraction;
            let rb = (((a & 0xff00ff) * inv + (b & 0xff00ff) * fraction) >> 8) & 0xff00ff;
            let g = (((a & 0x00ff00) * inv + (b & 0x00ff00) * fraction) >> 8) & 0x00ff00;
            rb | g
        }
        let (w, h) = self.source;
        let (tw, th) = self.size;
        let left = x * tw / w;
        let right = ((x + count) * tw).div_ceil(w);
        let top = y * th / h;
        let bottom = ((y + 1) * th).div_ceil(h);
        if left >= right || top >= bottom {
            return 0;
        }
        // Step fixed = ((2 * col + 1) * w - tw) * 128 / tw with exact integer DDA
        // instead of executing a division per pixel.
        let num0 = ((2 * left + 1) * w - tw) * 128;
        let init_q = num0 / tw;
        let init_rem = num0 % tw;
        let step = 256 * w;
        let step_q = step / tw;
        let step_rem = step % tw;
        let max_col = (w - 1) as usize;
        let ox = self.origin.0;
        let oy = self.origin.1;
        for row in top..bottom {
            let (a, b, fy) = sample(row, h, th);
            let above = &pixels[a * w as usize..][..w as usize];
            let below = &pixels[b * w as usize..][..w as usize];
            let mut q = init_q;
            let mut rem = init_rem;
            let dy = oy + row;
            if fy == 0 || a == b {
                for col in left..right {
                    let i = (q >> 8) as usize;
                    let j = (i + 1).min(max_col);
                    let fx = q & 255;
                    let color = if fx == 0 {
                        above[i] & 0x00ff_ffff
                    } else {
                        blend(above[i], above[j], fx)
                    };
                    put(ox + col, dy, color);
                    q += step_q;
                    rem += step_rem;
                    if rem >= tw {
                        rem -= tw;
                        q += 1;
                    }
                }
            } else {
                for col in left..right {
                    let i = (q >> 8) as usize;
                    let j = (i + 1).min(max_col);
                    let fx = q & 255;
                    let color = if fx == 0 {
                        blend(above[i], below[i], fy)
                    } else {
                        blend(
                            blend(above[i], above[j], fx),
                            blend(below[i], below[j], fx),
                            fy,
                        )
                    };
                    put(ox + col, dy, color);
                    q += step_q;
                    rem += step_rem;
                    if rem >= tw {
                        rem -= tw;
                        q += 1;
                    }
                }
            }
        }
        u64::from((right - left) * (bottom - top))
    }

    // When shrinking, the last source edge before the limit must still
    // address a visible pixel. Some intervals collapse to zero width.
    #[inline]
    fn edge(edge: u32, size: u32, source: u32) -> u32 {
        if size < source {
            edge * size / source
        } else {
            (edge * size).div_ceil(source)
        }
    }

    #[inline]
    pub fn x(self, edge: u32) -> u32 {
        self.origin.0 + Self::edge(edge, self.size.0, self.source.0)
    }
    #[inline]
    pub fn y(self, edge: u32) -> u32 {
        self.origin.1 + Self::edge(edge, self.size.1, self.source.1)
    }
}

impl Miniport for BasicDisplay {
    fn adapter(&self) -> Adapter {
        Adapter {
            kind: Kind::BasicDisplay,
            framebuffer_bytes: self.0.bytes() as u64,
        }
    }
    fn mode(&self, index: usize) -> Option<Layout> {
        if index == 0 {
            return Some(self.0);
        }
        let (tw, th) = self.0.dimensions();
        let (w, h) = DESKTOPS
            .iter()
            .copied()
            .filter(|&(w, h)| fits_desktop((w, h), (tw, th)) && (w, h) != (tw, th))
            .nth(index - 1)?;
        Layout::new(w, h, w as usize * 4, Format::Bgrx).ok()
    }
    fn target(&self, _: Layout) -> Layout {
        self.0
    }
    fn program(&mut self, mode: Layout) -> bool {
        mode == self.0
    }
}

/// A miniport has exclusive ownership of the boot source. The registry
/// publishes a path only after successful programming or rollback.
pub struct Head<M> {
    port: M,
    boot: Layout,
    current: Layout,
    registry: Registry,
}

impl<M: Miniport> Head<M> {
    pub fn start(port: M, boot: Layout) -> Option<Self> {
        let adapter = port.adapter();
        let mut head = Self {
            port,
            boot,
            current: boot,
            registry: Registry::default(),
        };
        if !head.registry.register(adapter) || head.layout(boot.dimensions()) != Some(boot) {
            return None;
        }
        head.registry.register(Adapter {
            kind: Kind::BasicRender,
            framebuffer_bytes: 0,
        });
        head.publish(boot);
        Some(head)
    }

    fn publish(&mut self, mode: Layout) {
        self.current = mode;
        self.registry.path = Some(Path {
            adapter: self.port.adapter().luid(),
            source: 0,
            target: 0,
            primary: mode,
        });
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn mirror(&mut self, enable: Option<bool>) -> ProjectionStatus {
        if self.registry.path.is_none() {
            return ProjectionStatus::Unavailable;
        }
        self.port.mirror(enable)
    }

    pub fn brightness(&mut self, brighter: Option<bool>) -> Option<u8> {
        self.registry.path?;
        self.port.brightness(brighter)
    }

    pub fn set_blank(&mut self, blank: bool) -> Option<bool> {
        self.registry.path?;
        self.port.set_blank(blank)
    }

    pub fn current(&self) -> Layout {
        self.current
    }

    pub fn target(&self) -> Layout {
        self.port.target(self.current)
    }

    pub fn mode(&self, index: usize) -> Option<Layout> {
        // A stopped miniport must be started again before programming.
        self.registry.enumerate().next()?;
        let layout = self.port.mode(index)?;
        let target = self.port.target(layout);
        (layout.format() == Format::Bgrx
            && target.format() == Format::Bgrx
            && target.bytes() as u64 <= self.port.adapter().framebuffer_bytes
            && (layout == target || Viewport::new(layout, target).is_some()))
        .then_some(layout)
    }

    pub fn layout(&self, size: (u32, u32)) -> Option<Layout> {
        (0..)
            .map_while(|i| self.mode(i))
            .find(|m| m.dimensions() == size)
    }

    /// A borrowed boot framebuffer cannot be reprogrammed during handoff.
    pub fn switch_source(&mut self, size: (u32, u32)) -> bool {
        let Some(mode) = self.layout(size) else {
            return false;
        };
        if self.registry.path.is_none() || self.port.target(mode) != self.target() {
            return false;
        }
        self.publish(mode);
        true
    }

    pub fn switch(&mut self, size: (u32, u32)) -> bool {
        let Some(mode) = self.layout(size) else {
            return false;
        };
        let target = self.port.target(mode);
        let previous = self.target();
        if self.registry.path.is_some() && target == previous {
            self.publish(mode);
            return true;
        }
        self.registry.path = None;
        if self.port.program(target) {
            self.publish(mode);
            return true;
        }
        if self.port.program(previous) {
            self.publish(self.current);
        }
        // On double failure block MMIO. A later switch may reestablish it.
        false
    }

    /// S3 loses the device state even when the requested size is unchanged.
    pub fn resume_scanout(&mut self) -> bool {
        if self.registry.path.is_none() {
            return false;
        }
        let target = self.target();
        self.registry.path = None;
        if !self.port.program(target) {
            return false;
        }
        self.publish(self.current);
        true
    }

    pub fn stop(&mut self) -> bool {
        let stopped = self.port.mirror(Some(false)) != ProjectionStatus::StopFailed;
        let visible = self.set_blank(false) != Some(false);
        let restored = self.switch(self.boot.dimensions());
        self.registry.shutdown();
        restored && visible && stopped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mode(width: u32) -> Layout {
        Layout::new(width, 600, width as usize * 4, Format::Bgrx).unwrap()
    }
    struct Port(u32);
    impl Miniport for Port {
        fn adapter(&self) -> Adapter {
            Adapter {
                kind: Kind::StandardVga,
                framebuffer_bytes: mode(1024).bytes() as u64,
            }
        }
        fn mode(&self, i: usize) -> Option<Layout> {
            [mode(800), mode(1024), mode(1280)].get(i).copied()
        }
        fn program(&mut self, _: Layout) -> bool {
            let ready = self.0 == 0;
            self.0 = self.0.saturating_sub(1);
            ready
        }
    }

    #[test]
    fn resume_reprograms_unchanged_scanout_and_retires_failed_path() {
        let mut head = Head::start(Port(0), mode(800)).unwrap();
        assert!(head.switch((1024, 600)));
        assert!(head.resume_scanout());
        assert_eq!(head.registry.path().unwrap().primary, mode(1024));
        head.port.0 = 1;
        assert!(!head.resume_scanout());
        assert!(head.registry.path().is_none());
        assert!(!head.resume_scanout());
    }

    #[test]
    fn firmware_padded_pitch_and_renderer_registration() {
        let padded = Layout::new(800, 600, 4096, Format::Bgrx).unwrap();
        let mut h = Head::start(BasicDisplay(padded), padded).unwrap();
        let display = h.port.adapter();
        assert_eq!(h.registry.enumerate().count(), 2);
        assert!(h.registry.enumerate().nth(1).unwrap().software_render());
        assert!(!h.registry.register(display));
        assert!(!h.switch((1024, 600)));
        assert_eq!(h.registry.path().unwrap().primary, padded);
        assert!(h.stop());
        assert_eq!(h.registry.enumerate().count(), 0);
        assert!(!h.switch((800, 600)));
        assert!(h.registry.path().is_none());
        let h = Head::start(BasicDisplay(padded), padded).unwrap();
        assert_eq!(h.registry.path().unwrap().adapter, display.luid());
        assert!(Head::start(BasicDisplay(padded), mode(800)).is_none());
    }

    #[test]
    fn laptop_firmware_preserves_target_and_maps_every_source_pixel() {
        let panel = Layout::new(1366, 768, 5632, Format::Bgrx).unwrap();
        let mut head = Head::start(BasicDisplay(panel), panel).unwrap();
        assert_eq!(head.mode(0), Some(panel));
        assert!(head.switch((1280, 720)));
        let v = Viewport::new(head.current(), panel).unwrap();
        assert_eq!((v.x(0), v.y(0), v.x(1280), v.y(720)), (0, 0, 1365, 768));
        assert!((0..1280).all(|x| v.x(x + 1) > v.x(x)));
        assert!((0..720).all(|y| v.y(y + 1) > v.y(y)));
        assert!(!head.switch((1600, 900)));
        assert_eq!(head.current().dimensions(), (1280, 720));
        assert!(head.switch((1024, 768)));
        let v = Viewport::new(head.current(), panel).unwrap();
        assert_eq!((v.x(0), v.x(1024), v.y(768)), (171, 1195, 768));
        assert!(head.switch((1366, 768)));
        assert_eq!(head.current(), panel);
        assert!(head.stop());
    }

    #[test]
    fn widescreen_desktop_can_exceed_fixed_aperture() {
        for (width, height) in [(1024, 768), (1280, 720), (1360, 768), (1366, 768)] {
            let target = Layout::new(width, height, width as usize * 4, Format::Bgrx).unwrap();
            let mut head = Head::start(BasicDisplay(target), target).unwrap();
            assert!(head.switch_source((1366, 768)));
            assert_eq!(head.target(), target);
            let v = Viewport::new(head.current(), target).unwrap();
            let modes = (0..).map_while(|i| head.mode(i));
            assert_eq!(modes.filter(|m| m.dimensions() == (1366, 768)).count(), 1);
            assert!(v.x(1366) <= width && v.y(768) <= height);
            for x in 0..1366 {
                assert!(v.x(x) <= v.x(x + 1));
                assert!(v.x(x) < width);
            }
            for y in 0..768 {
                assert!(v.y(y) <= v.y(y + 1));
                assert!(v.y(y) < height);
            }
            if width == 1024 {
                assert_eq!((v.x(0), v.y(0), v.x(1366), v.y(768)), (0, 96, 1024, 672));
            }
            assert!(head.stop());
            assert_eq!(head.current(), target);
        }
    }

    #[test]
    fn filtered_damage_matches_full_redraw_including_edges() {
        let src = Layout::new(8, 6, 32, Format::Bgrx).unwrap();
        let dst = Layout::new(6, 6, 32, Format::Bgrx).unwrap();
        let v = Viewport::new(src, dst).unwrap();
        assert!(v.downscales());
        let mut pixels = [0; 48];
        let mut updated = [0x123456; 48];
        for y in 0..6 {
            v.filter_span(&pixels, 0, y, 8, |x, y, c| {
                updated[(y * 8 + x) as usize] = c
            });
        }
        for i in 0..48 {
            pixels[i] = if i % 2 == 0 { 0xffffff } else { 0xff00 };
            v.filter_span(&pixels, i as u32 % 8, i as u32 / 8, 1, |x, y, c| {
                updated[(y * 8 + x) as usize] = c;
            });
            let mut reference = [0x123456; 48];
            for y in 0..6 {
                v.filter_span(&pixels, 0, y, 8, |x, y, c| {
                    reference[(y * 8 + x) as usize] = c
                });
            }
            assert_eq!(updated, reference);
        }
        assert!(updated[0] != 0xffffff && updated[0] != 0xff00);
        for row in updated.chunks_exact(8) {
            assert_eq!(&row[6..], &[0x123456; 2]);
        }
    }

    #[test]
    fn rollback_and_recovery_only_publish_confirmed_paths() {
        let mut h = Head::start(Port(1), mode(800)).unwrap();
        assert!(h.mode(2).is_none());
        assert!(!h.switch_source((1024, 600)));
        assert!(!h.switch((1280, 600)));
        assert!(!h.switch((1024, 600)));
        assert_eq!(h.registry.path().unwrap().primary, mode(800));
        h.port.0 = 2;
        assert!(!h.switch((1024, 600)));
        assert_eq!(h.registry.path(), None);
        assert!(h.switch((1024, 600)));
        assert_eq!(h.current(), mode(1024));
        assert!(h.stop());
        assert_eq!(h.current(), mode(800));
    }
}
