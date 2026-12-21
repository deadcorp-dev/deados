//! Sandy Bridge display-only miniport. Reuse an already running LVDS link.
//! Intel SNB PRM vol. 3 pt. 2, pp. 10, 99, 125-128, 137-139 and 167-173.
//! Source size uses the panel fitter. Backlight changes only the active duty.
use crate::graphics::{
    adapter::{Adapter, BasicDisplay, Kind, Miniport},
    intel_blt::scratch::Survey,
    surface::{Format, Layout},
};

pub mod mirror;

use deados_abi::ProjectionStatus;

pub const PANEL: (u32, u32) = (1366, 768);
const STRIDE: u32 = (PANEL.0 * 4 + 63) & !63;
pub const BYTES: u64 = STRIDE as u64 * PANEL.1 as u64;
const ENABLE: u32 = 1 << 31;
const RUNNING: u32 = 3 << 30;
const LVDS: u32 = 0xe1180;
// SNB PRM vol. 3 part 2 pp. 56-57 and part 3 pp. 54-55.
const CPU_PWM: u32 = 0x48250;
const CPU_DUTY: u32 = 0x48254;
const PCH_PWM: u32 = 0xc8250;
const PCH_PERIOD_DUTY: u32 = 0xc8254;
const GTT: u32 = 0x200000;
const HTOTAL: u32 = 0x60000;
const VTOTAL: u32 = 0x6000c;
const SOURCE: u32 = 0x6001c;
const POSITION: u32 = 0x68070;
const WINDOW: u32 = 0x68074;
const FITTER: u32 = 0x68080;
const LINE: u32 = 0x70000;
const PIPE: u32 = 0x70008;
const PLANE: u32 = 0x70180;
const OFFSET: u32 = 0x70184;
const PITCH: u32 = 0x70188;
const SURFACE: u32 = 0x7019c;
const LIVE: u32 = 0x701ac;

pub trait Registers {
    fn read(&self, reg: u32) -> u32;
    fn write(&mut self, reg: u32, value: u32);
    fn ticks(&self) -> u64;
}

/// Read-only observations from the firmware handoff, retained even if
/// the mode probe subsequently declines ownership. No PTEs leave here.
#[derive(Clone, Copy, Default)]
pub struct Inspection {
    pub pipe: u32,
    pub panel: [u32; 2],
    pub linear_pages: u32,
    pub scratch: Survey,
}

pub const PAGES: u32 = BYTES.div_ceil(4096) as u32;

/// Locked mobile host bridge configuration observed on the HP board.
/// The GTT sits immediately below the 32 MiB graphics allocation.
pub fn graphics_base(ggc: u16, data: u32, table: u32, limit: u32) -> Option<u32> {
    let base = data & 0xfff0_0000;
    (ggc & 0x3f9 == 0x209
        && data == base | 1
        && table == data.checked_sub(2 << 20)?
        && limit == data.checked_add(32 << 20)?)
    .then_some(base)
}

fn linear_pages(regs: &impl Registers, stolen: u32) -> u32 {
    // Bits 11:4 extend the PFN. Only ignore the cache attributes.
    for i in 0..PAGES {
        let Some(address) = stolen.checked_add(i * 4096) else {
            return i;
        };
        if regs.read(GTT + i * 4) & !0xe != address | 1 {
            return i;
        }
    }
    PAGES
}

fn lvds(regs: &impl Registers) -> Option<u32> {
    match regs.read(LVDS) >> 29 {
        4 => Some(0),
        5 => Some(0x1000),
        _ => None,
    }
}

fn active_size(regs: &impl Registers, p: u32) -> [u32; 2] {
    [
        (regs.read(HTOTAL + p) & 0xfff) + 1,
        (regs.read(VTOTAL + p) & 0xfff) + 1,
    ]
}

pub fn inspect(regs: &impl Registers, stolen: u32) -> Inspection {
    let mut result = Inspection {
        linear_pages: linear_pages(regs, stolen),
        scratch: Survey::read(|page| regs.read(GTT + page * 4)),
        ..Inspection::default()
    };
    if let Some(p) = lvds(regs)
        && regs.read(PIPE + p) & RUNNING == RUNNING
    {
        result.pipe = 1 + (p >> 12);
        result.panel = active_size(regs, p);
    }
    result
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Image {
    source: u32,
    pitch: u32,
    position: u32,
    window: u32,
}

fn source((w, h): (u32, u32)) -> u32 {
    ((w - 1) << 16) | (h - 1)
}

pub struct Panel<R> {
    regs: R,
    pipe: u32,
    boot: Layout,
    saved: Image,
    stolen: u32,
    timeout: u64,
    confirmed: Option<Image>,
    mirror: mirror::Mirror,
    // Register, original full dword and period, only for our own blank.
    dimmed: Option<(u32, u32, u32)>,
}

impl<R: Registers> Panel<R> {
    pub fn probe(regs: R, boot: Layout, stolen: u32, hz: u64) -> Result<Self, &'static str> {
        if boot.format() != Format::Bgrx
            || boot.dimensions() == PANEL
            || boot.bytes() as u64 > BYTES
            || boot.pitch() % 64 != 0
            || hz < 1000
            || stolen == 0
            || stolen & 0xfffff != 0
            || u64::from(stolen) + BYTES > 1 << 32
        {
            return Err("unsupported boot surface");
        }
        let pipe = lvds(&regs).ok_or("no active LVDS port")?;
        let saved = Image {
            source: regs.read(SOURCE + pipe),
            pitch: regs.read(PITCH + pipe),
            position: regs.read(POSITION + pipe / 2),
            window: regs.read(WINDOW + pipe / 2),
        };
        if saved.source != source(boot.dimensions()) || saved.pitch as usize != boot.pitch() {
            return Err("firmware plane mismatch");
        }
        if (saved.window >> 16) == 0
            || (saved.window & 0xffff) == 0
            || (saved.position >> 16) + (saved.window >> 16) > PANEL.0
            || (saved.position & 0xffff) + (saved.window & 0xffff) > PANEL.1
        {
            return Err("invalid fitter window");
        }
        let panel = Self {
            regs,
            pipe,
            boot,
            saved,
            stolen,
            timeout: hz / 20,
            confirmed: Some(saved),
            mirror: mirror::Mirror::default(),
            dimmed: None,
        };
        panel.validate()?;
        if panel.fault() || !panel.wait(400..750) || !panel.wait(1..160) {
            return Err("display fault or stopped scanline");
        }
        Ok(panel)
    }

    fn validate(&self) -> Result<(), &'static str> {
        let p = self.pipe;
        let r = |reg| self.regs.read(reg);
        if lvds(&self.regs) != Some(p)
            || r(PIPE + p) & (RUNNING | 7 << 21) != RUNNING
            || r(PIPE + (p ^ 0x1000)) & RUNNING != 0
            || r(0x41000) & ENABLE == 0
        {
            return Err("not a single progressive LVDS pipe");
        }
        if active_size(&self.regs, p) != [PANEL.0, PANEL.1] {
            return Err("panel timing is not 1366x768");
        }
        if r(FITTER + p / 2) & ENABLE == 0 {
            return Err("panel fitter inactive");
        }
        // Linear BGRX8888, no rotation, tiling, async flips or panning.
        if r(PLANE + p) & (ENABLE | 15 << 26 | 1 << 15 | 1 << 10 | 1 << 9) != ENABLE | 6 << 26
            || r(OFFSET + p) != 0
            || r(SURFACE + p) != 0
            || r(LIVE + p) != 0
        {
            return Err("unsupported primary plane");
        }
        if r(0x43208) & ENABLE != 0 {
            return Err("framebuffer compression active");
        }
        if r(0x72180 + p) & ENABLE != 0 {
            return Err("sprite plane active");
        }
        if [0x45108, 0x4510c, 0x45110]
            .iter()
            .any(|&a| r(a) & ENABLE != 0)
        {
            return Err("low power watermarks active");
        }
        // Never install PTEs. Require the complete padded front buffer to
        // map consecutive preallocated graphics pages, including the tail
        // beyond the firmware-visible rectangle. Bits 11:4 extend the PFN.
        if linear_pages(&self.regs, self.stolen) != PAGES {
            return Err("incomplete linear graphics mapping");
        }
        Ok(())
    }

    fn fault(&self) -> bool {
        // Sticky GTT fault status. Never clear another owner's diagnostics.
        self.regs.read(0x44040) & (1 << (self.pipe >> 12)) != 0
    }

    fn backlight(&self) -> Option<(u32, u32, u32)> {
        if self.confirmed.is_none()
            || lvds(&self.regs) != Some(self.pipe)
            || self.regs.read(PIPE + self.pipe) & RUNNING != RUNNING
            || self.fault()
        {
            return None;
        }
        let control = self.regs.read(PCH_PWM);
        let timing = self.regs.read(PCH_PERIOD_DUTY);
        let period = timing >> 16;
        // The 161C uses active-high PWM. Leave polarity, enable, pipe
        // selection, period and the choice of CPU/PCH control untouched.
        if control & (ENABLE | 1 << 29) != ENABLE || period < 100 {
            return None;
        }
        let (register, value) = if control & (1 << 30) != 0 {
            (PCH_PERIOD_DUTY, timing)
        } else {
            let cpu = self.regs.read(CPU_PWM);
            if cpu & (ENABLE | 1 << 29 | 1 << 25) != ENABLE | ((self.pipe >> 12) << 29) {
                return None;
            }
            (CPU_DUTY, self.regs.read(CPU_DUTY))
        };
        ((value & 0xffff) <= period).then_some((register, value, period))
    }

    fn wait(&self, lines: core::ops::Range<u32>) -> bool {
        let start = self.regs.ticks();
        for _ in 0..2_000_000 {
            let line = self.regs.read(LINE + self.pipe) & 0x1fff;
            if self.regs.ticks().wrapping_sub(start) >= self.timeout {
                break;
            }
            if lines.contains(&line) {
                return true;
            }
            core::hint::spin_loop();
        }
        false
    }

    fn apply(&mut self, image: Image) -> bool {
        let p = self.pipe;
        if self.validate().is_err() {
            return false;
        }
        // A pre-write timeout leaves the old image intact. Let Head
        // republish it without arming another update on a stalled pipe.
        if self.confirmed == Some(image) && self.matches(image) {
            return true;
        }
        if (image != self.saved && self.fault()) || !self.wait(1..160) {
            return false;
        }
        self.confirmed = None;
        // Stage early in active scan. SURF arms stride, WIN_SZ arms
        // position. All changes latch at the next start of vertical blank.
        self.regs.write(PITCH + p, image.pitch);
        self.regs.write(SURFACE + p, 0);
        self.regs.write(POSITION + p / 2, image.position);
        self.regs.write(WINDOW + p / 2, image.window);
        self.regs.write(SOURCE + p, image.source);
        if !self.wait(400..750) || !self.wait(1..160) {
            return false;
        }
        if !self.matches(image) || self.validate().is_err() || (image != self.saved && self.fault())
        {
            return false;
        }
        self.confirmed = Some(image);
        true
    }

    fn matches(&self, image: Image) -> bool {
        let p = self.pipe;
        self.regs.read(SOURCE + p) == image.source
            && self.regs.read(PITCH + p) == image.pitch
            && self.regs.read(POSITION + p / 2) == image.position
            && self.regs.read(WINDOW + p / 2) == image.window
    }
}

impl<R: Registers> Miniport for Panel<R> {
    fn mirror(&mut self, enable: Option<bool>) -> ProjectionStatus {
        self.project(enable)
    }

    fn set_blank(&mut self, blank: bool) -> Option<bool> {
        // Do not leave an external copy visible while the laptop is asleep.
        if blank && self.project(Some(false)) == ProjectionStatus::StopFailed {
            return Some(false);
        }
        if !blank && self.dimmed.is_none() {
            return Some(true);
        }
        let Some(current @ (reg, value, period)) = self.backlight() else {
            return Some(false);
        };
        let next = if blank {
            if value & 0xffff == 0 {
                // A zero inherited from firmware is never ours to restore.
                return Some(self.dimmed.is_some());
            }
            value & 0xffff_0000
        } else {
            let (original, saved, frequency) = self.dimmed?;
            if value & 0xffff != 0 {
                // Firmware has already relit the panel. Keep its new level.
                self.dimmed = None;
                return Some(true);
            }
            if original != reg || period != frequency || value != saved & 0xffff_0000 {
                return Some(false);
            }
            saved
        };
        if self.backlight() != Some(current) {
            return Some(false);
        }
        if blank {
            // Retain recovery state even if the first readback fails.
            self.dimmed = Some(current);
        }
        self.regs.write(reg, next);
        let confirmed = self.backlight() == Some((reg, next, period));
        if confirmed && !blank {
            self.dimmed = None;
        }
        Some(confirmed)
    }

    fn brightness(&mut self, brighter: Option<bool>) -> Option<u8> {
        let (reg, before, period) = self.backlight()?;
        if self.dimmed.is_some() || before & 0xffff == 0 {
            return None;
        }
        let percent = |value: u32| (((value & 0xffff) * 100 + period / 2) / period) as u8;
        let old = percent(before);
        let next = match brighter {
            Some(true) if old < 100 => (old + 5).min(100),
            Some(false) if old > 5 => (old - 5).max(5),
            _ => return Some(old),
        };
        let duty = (u32::from(next) * period + 50) / 100;
        let value = (before & 0xffff_0000) | duty;
        // Both registers require a full dword write. Do not overwrite
        // firmware changes or claim a level the panel did not latch.
        if self.backlight()? != (reg, before, period) {
            return None;
        }
        self.regs.write(reg, value);
        (self.backlight()? == (reg, value, period)).then_some(percent(value))
    }
    fn adapter(&self) -> Adapter {
        Adapter {
            kind: Kind::IntelGen6,
            framebuffer_bytes: BYTES,
        }
    }
    fn mode(&self, index: usize) -> Option<Layout> {
        let m = BasicDisplay(self.boot).mode(index)?;
        if m.dimensions() == PANEL {
            Layout::new(PANEL.0, PANEL.1, STRIDE as usize, Format::Bgrx).ok()
        } else {
            Some(m)
        }
    }
    fn target(&self, mode: Layout) -> Layout {
        if mode.dimensions() == PANEL {
            mode
        } else {
            self.boot
        }
    }
    fn program(&mut self, mode: Layout) -> bool {
        // Both readers must agree on pitch. A rejected switch can still
        // re-confirm the previous mode without changing either pipe.
        if self.mirror.owns_pipe() {
            return mode == self.boot && self.matches(self.saved) && !self.fault();
        }
        if mode == self.boot {
            return self.apply(self.saved);
        }
        if mode.dimensions() != PANEL
            || mode.pitch() != STRIDE as usize
            || mode.format() != Format::Bgrx
        {
            return false;
        }
        self.apply(Image {
            source: source(PANEL),
            pitch: STRIDE,
            position: 0,
            window: PANEL.0 << 16 | PANEL.1,
        })
    }
}

#[cfg(test)]
mod tests;
