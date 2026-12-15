//! Firmware mode numbers are opaque. The menu exposes distinct dimensions
//! only, with a conservative fallback if a panel provides no useful timing.
use crate::Result;
use deados_bootinfo::Framebuffer;

pub type Size = (u32, u32);

/// VESA E-EDID 1.3/1.4 base block, first detailed timing descriptor.
/// Interlaced timings describe fields rather than full progressive frames.
pub fn preferred(data: &[u8]) -> Option<Size> {
    let b = data.get(..128)?;
    if b[..8] != [0, 255, 255, 255, 255, 255, 255, 0]
        || b[18] != 1
        || !matches!(b[19], 3 | 4)
        || (b[19] == 3 && b[24] & 2 == 0)
        || b[54..56] == [0, 0]
        || b[71] & 128 != 0
        || b.iter().fold(0u8, |sum, v| sum.wrapping_add(*v)) != 0
    {
        return None;
    }
    let pixels = |i: usize| u32::from(b[i]) | (u32::from(b[i + 2] & 0xf0) << 4);
    let size = (pixels(56), pixels(59));
    (size.0 >= 640 && size.1 >= 480).then_some(size)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Mode {
    pub id: u32,
    pub size: Size,
}

pub const LAPTOP: Size = (1366, 768);

/// Insert the laptop desktop in resolution order without inventing a
/// firmware mode ID. Automatic boot stays on a physical mode.
pub struct Choices<'a> {
    modes: &'a [Mode],
    fallback: Option<usize>,
    pub laptop: usize,
    pub initial: usize,
}

impl Choices<'_> {
    pub fn len(&self) -> usize {
        self.modes.len() + usize::from(self.fallback.is_some())
    }
    pub fn physical(&self, index: usize) -> usize {
        index + usize::from(self.fallback.is_some() && index >= self.laptop)
    }
    pub fn resolve(&self, choice: usize) -> (usize, Size) {
        if let Some(output) = self.fallback {
            if choice == self.laptop {
                return (output, LAPTOP);
            }
        }
        let index = choice - usize::from(self.fallback.is_some() && choice > self.laptop);
        (index, self.modes[index].size)
    }
}

pub struct Modes {
    entries: [Mode; 256],
    len: usize,
}

impl Modes {
    pub fn new() -> Self {
        Self {
            entries: [Mode::default(); 256],
            len: 0,
        }
    }
    pub fn add(&mut self, id: u32, size: Size) {
        if self.len == self.entries.len()
            || !(640..=8192).contains(&size.0)
            || !(480..=8192).contains(&size.1)
        {
            return;
        }
        let Err(i) = self.list().binary_search_by_key(&size, |m| m.size) else {
            return;
        };
        self.entries.copy_within(i..self.len, i + 1);
        self.entries[i] = Mode { id, size };
        self.len += 1;
    }
    pub fn list(&self) -> &[Mode] {
        &self.entries[..self.len]
    }
    pub fn initial(&self, panel: Option<Size>, current: Option<Size>) -> Option<usize> {
        let find = |s| self.list().iter().position(|m| m.size == s);
        if let Some(size) = panel {
            if let Some(i) = find(size) {
                return Some(i);
            }
            // Keep the aspect ratio when firmware omits an odd panel width.
            if let Some((i, _)) = self.list().iter().enumerate().rev().find(|(_, m)| {
                let (w, h) = m.size;
                w <= size.0 && h <= size.1 && (w * size.1).abs_diff(h * size.0) * 100 <= h * size.0
            }) {
                return Some(i);
            }
        }
        current
            .and_then(find)
            .or_else(|| find((1366, 768)))
            .or_else(|| self.safe())
    }
    pub fn choices(&self, panel: Option<Size>, current: Option<Size>) -> Option<Choices<'_>> {
        let initial = self.initial(panel, current)?;
        let modes = self.list();
        let laptop = modes.partition_point(|mode| mode.size < LAPTOP);
        let fallback = if modes.get(laptop).is_some_and(|mode| mode.size == LAPTOP) {
            None
        } else {
            // Prefer a real panel timing, then a smaller widescreen target.
            panel
                .and_then(|size| modes.iter().position(|m| m.size == size))
                .or_else(|| self.initial(Some(LAPTOP), current))
        };
        let mut choices = Choices {
            modes,
            fallback,
            laptop,
            initial,
        };
        choices.initial = choices.physical(initial);
        Some(choices)
    }
    fn safe(&self) -> Option<usize> {
        self.list()
            .iter()
            .enumerate()
            .min_by_key(|(_, m)| m.size.0.abs_diff(1024) + m.size.1.abs_diff(768))
            .map(|(i, _)| i)
    }
    /// Discover a known working menu surface, preferring a small mode. Never
    /// retain a stale framebuffer pointer across a firmware mode change.
    pub fn start(
        &self,
        mut set: impl FnMut(Mode) -> Option<Framebuffer>,
    ) -> Result<(usize, Framebuffer)> {
        let first = self.safe().ok_or("no compatible graphics mode")?;
        core::iter::once(first)
            .chain((0..self.len).filter(|&i| i != first))
            .find_map(|i| set(self.entries[i]).map(|frame| (i, frame)))
            .ok_or("no usable framebuffer")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edid_requires_a_valid_progressive_preferred_descriptor() {
        let mut b = [0u8; 128];
        b[1..7].fill(255);
        b[18..20].copy_from_slice(&[1, 4]);
        b[54] = 1;
        b[56..62].copy_from_slice(&[0x56, 0, 0x50, 0, 0, 0x30]);
        let fix = |b: &mut [u8; 128]| b[127] = b[..127].iter().fold(0u8, |v, n| v.wrapping_sub(*n));
        fix(&mut b);
        assert_eq!(preferred(&b), Some((1366, 768)));
        assert_eq!(preferred(&b[..127]), None);
        b[56] = 0;
        assert_eq!(preferred(&b), None);
        b[71] = 128;
        fix(&mut b);
        assert_eq!(preferred(&b), None);
    }
    #[test]
    fn laptop_shortcut_uses_only_advertised_outputs() {
        let mut modes = Modes::new();
        assert!(modes.choices(None, None).is_none());
        modes.add(7, (1024, 768));
        let c = modes.choices(None, None).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c.resolve(c.initial), (0, (1024, 768)));
        assert_eq!(c.resolve(c.laptop), (0, LAPTOP));
        modes.add(8, (1280, 720));
        modes.add(9, (1600, 900));
        let c = modes.choices(None, Some((1600, 900))).unwrap();
        assert_eq!(c.resolve(c.laptop), (1, LAPTOP));
        assert_eq!(c.resolve(c.initial), (2, (1600, 900)));
        for (i, m) in modes.list().iter().enumerate() {
            assert_eq!(c.resolve(c.physical(i)), (i, m.size));
        }
        modes.add(11, LAPTOP);
        let c = modes.choices(Some(LAPTOP), None).unwrap();
        assert_eq!(c.len(), 4);
        assert_eq!(c.laptop, c.initial);
        assert_eq!(c.resolve(c.laptop), (2, LAPTOP));
    }
    #[test]
    fn exact_panel_then_matching_widescreen_then_current() {
        let mut m = Modes::new();
        assert_eq!(m.initial(None, None), None);
        for size in [(1280, 720), (1360, 768), (1024, 768), (1280, 720), (0, 0)] {
            m.add(1, size)
        }
        assert_eq!(m.list().len(), 3);
        assert_eq!(m.initial(Some((1366, 768)), Some((1024, 768))), Some(2));
        m.add(9, (1366, 768));
        assert_eq!(m.initial(Some((1366, 768)), None), Some(3));
        assert_eq!(m.initial(None, Some((1280, 720))), Some(1));
        assert_eq!(m.initial(Some((1024, 768)), None), Some(0));
        assert!(m.start(|_| None).is_err());
        let (i, _) = m
            .start(|mode| {
                (mode.id == 9).then_some(Framebuffer {
                    address: 0xe0000000,
                    width: 1366,
                    height: 768,
                    pitch: 5632,
                    rgb: false,
                })
            })
            .unwrap();
        assert_eq!(i, 3);
    }
}
