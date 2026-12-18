//! Virtio 1.2 sections 4.1 and 5.7. Modern PCI, one 2D resource on scanout 0.
//! All wire words are little endian on the x86-64 target.
pub const BAR_BYTES: u64 = 16 * 1024;
#[cfg(any(test, feature = "virgl-profile"))]
pub mod cadence;
mod control;
pub mod frames;
pub use control::{CHAINS, Control};
pub mod virgl;

#[derive(Debug, PartialEq)]
pub struct Registers {
    pub common: u32,
    pub notify: u32,
    pub length: u32,
    pub multiplier: u32,
}

#[cfg(test)]
mod tests;

impl Registers {
    /// QEMU virtio-vga exposes the modern transport in BAR 2. Reject a
    /// malformed capability chain before mapping or programming anything.
    pub fn parse(read: impl Fn(u16) -> u32) -> Option<Self> {
        let mut next = read(0x34) as u8;
        let mut seen = 0u64;
        let mut common = None;
        let mut notify = None;
        while next != 0 {
            let at = u16::from(next);
            let bit = 1u64 << (at / 4);
            if at < 0x40 || at % 4 != 0 || seen & bit != 0 {
                return None;
            }
            seen |= bit;
            let [id, link, len, kind] = read(at).to_le_bytes();
            next = link;
            if id != 9 || !matches!(kind, 1 | 2) {
                continue;
            }
            if at + u16::from(len) > 256
                || len < (if kind == 1 { 16 } else { 20 })
                || read(at + 4) as u8 != 2
            {
                return None;
            }
            let offset = read(at + 8);
            let size = read(at + 12);
            let end = offset.checked_add(size)?;
            if u64::from(end) > BAR_BYTES || offset % 2 != 0 {
                return None;
            }
            if kind == 1 {
                if common.is_some() || size < 56 || offset % 4 != 0 {
                    return None;
                }
                common = Some((offset, end));
            } else {
                let multiplier = read(at + 16);
                if notify.is_some()
                    || size < 2
                    || (multiplier != 0 && (multiplier < 2 || !multiplier.is_power_of_two()))
                {
                    return None;
                }
                notify = Some((offset, size, multiplier));
            }
        }
        let (common, end) = common?;
        let (notify, length, multiplier) = notify?;
        if common < notify + length && notify < end {
            return None;
        }
        Some(Self {
            common,
            notify,
            length,
            multiplier,
        })
    }

    pub fn doorbell(&self, index: u16) -> Option<u32> {
        let offset = u32::from(index).checked_mul(self.multiplier)?;
        (offset.checked_add(2)? <= self.length).then(|| self.notify + offset)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Region {
    pub fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }
    /// Combine spans already clipped to the target.
    pub fn include(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            width: (self.x + self.width).max(other.x + other.width) - x,
            height: (self.y + self.height).max(other.y + other.height) - y,
        }
    }
}

pub const HEADER: usize = 6;
pub const DISPLAY_WORDS: usize = HEADER + 16 * 6;
pub const REQUEST_WORDS: usize = HEADER + 8;
const FENCE: u32 = 1;
const RESOURCE: u32 = 1;
const B8G8R8X8_UNORM: u32 = 2;

#[derive(Clone, Copy, Debug)]
pub enum Command {
    DisplayInfo,
    Create,
    Attach(u64),
    Bind,
    Transfer(Region),
    Flush(Region),
    Disable,
    Detach,
    Unref,
}

impl Command {
    pub fn response_words(self) -> usize {
        if matches!(self, Self::DisplayInfo) {
            DISPLAY_WORDS
        } else {
            HEADER
        }
    }

    pub fn encode(
        self,
        width: u32,
        height: u32,
        fence: u64,
        words: &mut [u32; REQUEST_WORDS],
    ) -> Option<usize> {
        let bytes = width.checked_mul(height)?.checked_mul(4)?;
        if bytes == 0 || fence == 0 {
            return None;
        }
        let payload = &mut words[HEADER..];
        let (opcode, count) = match self {
            Self::DisplayInfo => (0x100, 0),
            Self::Create => {
                payload[..4].copy_from_slice(&[RESOURCE, B8G8R8X8_UNORM, width, height]);
                (0x101, 4)
            }
            Self::Attach(address) => {
                address.checked_add(u64::from(bytes))?;
                payload[..6].copy_from_slice(&[
                    RESOURCE,
                    1,
                    address as u32,
                    (address >> 32) as u32,
                    bytes,
                    0,
                ]);
                (0x106, 6)
            }
            Self::Transfer(r) | Self::Flush(r) => {
                if r.width == 0
                    || r.height == 0
                    || r.x.checked_add(r.width)? > width
                    || r.y.checked_add(r.height)? > height
                {
                    return None;
                }
                payload[..4].copy_from_slice(&[r.x, r.y, r.width, r.height]);
                if matches!(self, Self::Transfer(_)) {
                    let offset = (r.y * width + r.x) * 4;
                    payload[4..].copy_from_slice(&[offset, 0, RESOURCE, 0]);
                    (0x105, 8)
                } else {
                    payload[4..6].copy_from_slice(&[RESOURCE, 0]);
                    (0x104, 6)
                }
            }
            Self::Bind | Self::Disable => {
                let id = if matches!(self, Self::Bind) {
                    RESOURCE
                } else {
                    0
                };
                payload[..6].copy_from_slice(&[0, 0, width, height, 0, id]);
                (0x103, 6)
            }
            Self::Detach | Self::Unref => {
                payload[..2].copy_from_slice(&[RESOURCE, 0]);
                (
                    if matches!(self, Self::Detach) {
                        0x107
                    } else {
                        0x102
                    },
                    2,
                )
            }
        };
        words[..HEADER].copy_from_slice(&[opcode, FENCE, fence as u32, (fence >> 32) as u32, 0, 0]);
        Some(HEADER + count)
    }

    pub fn completed(self, fence: u64, response: &[u32]) -> bool {
        completed(matches!(self, Self::DisplayInfo), fence, response)
    }
}

pub fn completed(info: bool, fence: u64, response: &[u32]) -> bool {
    response.len() == if info { DISPLAY_WORDS } else { HEADER }
        && response[0] == if info { 0x1101 } else { 0x1100 }
        && response[1] & FENCE != 0
        && response[2] == fence as u32
        && response[3] == (fence >> 32) as u32
        && (!info || response[HEADER + 4] != 0)
}
