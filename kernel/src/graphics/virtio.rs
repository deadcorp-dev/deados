//! Virtio 1.2 sections 4.1 and 5.7. Modern PCI, one 2D resource on scanout 0.
//! All wire words are little endian on the x86-64 target.
pub const BAR_BYTES: u64 = 16 * 1024;
#[cfg(any(test, feature = "virgl-profile"))]
pub mod cadence;
mod control;
pub mod frames;
mod scene;
pub use control::{CHAINS, Control, Request};
pub use scene::Transfers;
pub mod virgl;

/// Version 3 of the private graphics log. Keep each event independent so
/// host measurements can still refer to exact serial byte offsets. The
/// matching reader is packed_fields in scripts/verify_compositor.py.
pub struct TraceFields<'a>(pub &'a [u64]);

impl core::fmt::Display for TraceFields<'_> {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // Five payload bits and a continuation bit, low group first.
        // Reserve room for a full u64 (13 characters) per iteration.
        let mut buf = [0; 96];
        let mut n = 0;
        let mut sum = 0u64;
        for &word in self.0 {
            if n + 13 > buf.len() {
                out.write_str(core::str::from_utf8(&buf[..n]).map_err(|_| core::fmt::Error)?)?;
                n = 0;
            }
            let mut value = word;
            loop {
                let mut digit = (value & 31) as u8;
                value >>= 5;
                if value != 0 {
                    digit |= 32;
                }
                buf[n] = b'0' + digit;
                n += 1;
                sum += u64::from(digit) + 1;
                if value == 0 {
                    break;
                }
            }
        }
        out.write_str(core::str::from_utf8(&buf[..n]).map_err(|_| core::fmt::Error)?)?;
        // A single lost or altered digit changes the check character.
        write!(out, "{}!", char::from(34 + (sum % 89) as u8))
    }
}

#[derive(Debug, PartialEq)]
pub struct Registers {
    pub common: u32,
    pub notify: u32,
    pub length: u32,
    pub multiplier: u32,
    /// Optional aligned offset of virtio_gpu_config.num_capsets.
    pub capsets: Option<u32>,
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
        let mut device = None;
        while next != 0 {
            let at = u16::from(next);
            let bit = 1u64 << (at / 4);
            if at < 0x40 || at % 4 != 0 || seen & bit != 0 {
                return None;
            }
            seen |= bit;
            let [id, link, len, kind] = read(at).to_le_bytes();
            next = link;
            // Computing is optional. A missing device configuration
            // capability must not disable the existing display transport.
            if id == 9
                && kind == 4
                && len >= 16
                && at + u16::from(len) <= 256
                && read(at + 4) as u8 == 2
                && read(at + 12) >= 16
            {
                let offset = read(at + 8);
                if offset % 4 == 0 && offset <= BAR_BYTES as u32 - 16 {
                    device = Some(offset);
                }
            }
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
            capsets: device
                .filter(|&d| {
                    (d + 16 <= common || d >= end) && (d + 16 <= notify || d >= notify + length)
                })
                .map(|d| d + 12),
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
/// Two chains share one page. Leave room for a growing VirGL v2 reply.
pub const REPLY_WORDS: usize = 448;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Virgl2 {
    version: u32,
    size: usize,
}

impl Virgl2 {
    fn info(data: &[u32]) -> Option<Self> {
        let &[2, version, bytes, _] = data else {
            return None;
        };
        let size = HEADER + (bytes / 4) as usize;
        (bytes % 4 == 0 && size > HEADER && size <= REPLY_WORDS).then_some(Self { version, size })
    }
}

// virgl_caps_v1 has a version, four format masks, one flags word
// and eleven 32-bit limits. It fits in the display response area.
const VIRGL_WORDS: usize = HEADER + 1 + 4 * 16 + 1 + 11;
const _: () = assert!(VIRGL_WORDS <= DISPLAY_WORDS);
pub const REQUEST_WORDS: usize = HEADER + 8;
const FENCE: u32 = 1;
const RESOURCE: u32 = 1;
const B8G8R8X8_UNORM: u32 = 2;

#[derive(Clone, Copy, Debug)]
pub enum Command {
    DisplayInfo,
    VirglCaps,
    CapsetInfo(u32),
    VirglCaps2(Virgl2),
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
        match self {
            Self::DisplayInfo => DISPLAY_WORDS,
            Self::VirglCaps => VIRGL_WORDS,
            Self::CapsetInfo(_) => HEADER + 4,
            Self::VirglCaps2(caps) => caps.size,
            _ => HEADER,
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
            Self::CapsetInfo(index) => {
                payload[..2].copy_from_slice(&[index, 0]);
                (0x108, 2)
            }
            Self::VirglCaps2(caps) => {
                payload[..2].copy_from_slice(&[2, caps.version]);
                (0x109, 2)
            }
            Self::VirglCaps => {
                // VIRTIO_GPU_CMD_GET_CAPSET, CAPSET_VIRGL, version 1.
                payload[..2].copy_from_slice(&[1, 1]);
                (0x109, 2)
            }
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
        if matches!(
            self,
            Self::VirglCaps | Self::CapsetInfo(_) | Self::VirglCaps2(_)
        ) {
            let code = if matches!(self, Self::CapsetInfo(_)) {
                0x1102
            } else {
                0x1103
            };
            // A fenced error for the optional capability query disables it.
            // Malformed replies still invalidate the queue.
            return match response.len() {
                n if n == self.response_words() => response[0] == code && fenced(fence, response),
                HEADER => {
                    matches!(response[0], 0x1200 | 0x1201 | 0x1205) && fenced(fence, response)
                }
                _ => false,
            };
        }
        completed(matches!(self, Self::DisplayInfo), fence, response)
    }
}

pub fn completed(info: bool, fence: u64, response: &[u32]) -> bool {
    response.len() == if info { DISPLAY_WORDS } else { HEADER }
        && response[0] == if info { 0x1101 } else { 0x1100 }
        && fenced(fence, response)
        && (!info || response[HEADER + 4] != 0)
}

fn fenced(fence: u64, response: &[u32]) -> bool {
    response[1] & FENCE != 0 && response[2] == fence as u32 && response[3] == (fence >> 32) as u32
}
