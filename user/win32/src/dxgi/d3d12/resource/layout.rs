//! Buffer footprints have aligned pitches and include whole physical
//! blocks. The shader sees logical mip sizes and a separate decoded chain.
use super::*;
use crate::dxgi::d3d11::{Compression, flat_color_bytes};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::dxgi::d3d12) struct Mips {
    pub first: u32,
    pub count: u32,
}

impl Mips {
    pub const BASE: Self = Self::one(0);

    pub const fn one(first: u32) -> Self {
        Self { first, count: 1 }
    }

    pub fn all(desc: &ResourceDesc) -> Self {
        Self {
            first: 0,
            // The one-mip D24S8 image has two independent states even
            // though the rasterizer uses one packed allocation.
            count: u32::from(desc.levels) * planes(desc.format),
        }
    }

    pub fn indices(self) -> core::ops::Range<u32> {
        self.first..self.first + self.count
    }

    pub fn subset(self, first: u32, count: u32) -> Option<Self> {
        (first < self.count && count != 0 && count <= self.count - first).then(|| Self {
            first: self.first + first,
            count,
        })
    }
}

// One storage unit is either a texel or a 4 by 4 block. Keep bytes and
// dimensions at full width until the backing allocation has been checked.
#[derive(Clone, Copy)]
pub(super) struct Unit {
    pub side: u32,
    pub bytes: u64,
}

impl Unit {
    pub fn new(format: u32) -> Option<Self> {
        if let Some(bc) = Compression::typed(format) {
            return Some(Self {
                side: 4,
                bytes: bc.bytes() as u64,
            });
        }
        let bytes = match format {
            D16 => 2,
            D32 | D24S8 => 4,
            _ => flat_color_bytes(format)? as u64,
        };
        Some(Self { side: 1, bytes })
    }

    // These typeless transfer formats do not authorize typed texture
    // creation or shader sampling.
    pub fn transfer(format: u32) -> Option<Self> {
        match format {
            R32_TYPELESS => Some(Self { side: 1, bytes: 4 }),
            R8_TYPELESS => Some(Self { side: 1, bytes: 1 }),
            _ => Self::new(format),
        }
    }

    pub fn row_bytes(self, width: u64) -> u64 {
        width.div_ceil(u64::from(self.side)) * self.bytes
    }
}

const R32_TYPELESS: u32 = 39;
const R8_TYPELESS: u32 = 60;

// A copy exposes the selected component at the original dimensions.
// Both packed components share offset zero and a four-byte texel.
pub(super) fn transfer(d: &ResourceDesc, index: u32) -> ResourceDesc {
    if d.format == D24S8 {
        ResourceDesc {
            format: if index == 0 {
                R32_TYPELESS
            } else {
                R8_TYPELESS
            },
            ..*d
        }
    } else {
        level(d, index)
    }
}

pub(super) fn level(d: &ResourceDesc, index: u32) -> ResourceDesc {
    ResourceDesc {
        width: (d.width >> index).max(1),
        height: (d.height >> index).max(1),
        levels: 1,
        ..*d
    }
}

pub(super) fn row_bytes(d: &ResourceDesc) -> u64 {
    if d.dimension == BUFFER {
        d.width
    } else {
        Unit::new(d.format).unwrap().row_bytes(d.width)
    }
}

pub(super) fn rows(d: &ResourceDesc) -> u32 {
    if Compression::typed(d.format).is_some() {
        d.height.div_ceil(4)
    } else {
        d.height
    }
}

// Match the DXBC sampler's 16-byte alignment between levels. The last
// row ends at its last byte, including for one-byte textures.
pub(super) fn chain_bytes(d: &ResourceDesc) -> u64 {
    let mut end = 0u64;
    for i in 0..u32::from(d.levels) {
        let mip = level(d, i);
        end = end.next_multiple_of(16) + row_bytes(&mip) * u64::from(rows(&mip));
    }
    end
}

pub(super) fn offset(d: &ResourceDesc, index: u32) -> usize {
    chain_bytes(&ResourceDesc {
        levels: index as u16,
        ..*d
    })
    .next_multiple_of(16) as usize
}

// The decoder writes a four-byte word per logical texel for every
// supported block format. Use this description only for byte offsets.
// The sampler still needs the original signedness and transfer function.
pub(super) fn decoded_layout(desc: &ResourceDesc) -> ResourceDesc {
    if Compression::typed(desc.format).is_some() {
        ResourceDesc {
            format: 28,
            ..*desc
        }
    } else {
        *desc
    }
}

impl Resource {
    // Compressed storage is authoritative for copies. Decode only on
    // shader use and discard the cached result on the next write.
    pub(in crate::dxgi::d3d12) fn prepare(&mut self) -> bool {
        let Some(bc) = Compression::typed(self.desc.format) else {
            return self.resolve();
        };
        if !self.decoded.is_empty() {
            return true;
        }
        let desc = decoded_layout(&self.desc);
        let words = chain_bytes(&desc) as usize / 4;
        if self.decoded.try_reserve_exact(words).is_err() {
            return false;
        }
        self.decoded.resize(words, 0);
        for i in Mips::all(&desc).indices() {
            let d = level(&desc, i);
            let (w, h) = (d.width as usize, d.height as usize);
            let dst = &mut self.decoded[offset(&desc, i) / 4..][..w * h];
            let across = w.div_ceil(4);
            let len = across * h.div_ceil(4) * bc.bytes();
            // The validated physical rows contain even the final partial
            // block. Source bytes and the decoded allocation are disjoint.
            let data =
                unsafe { core::slice::from_raw_parts(self.memory.add(offset(&self.desc, i)), len) };
            for (j, block) in data.chunks_exact(bc.bytes()).enumerate() {
                let x = j % across * 4;
                let y = j / across * 4;
                let colors = bc.decode(block);
                for dy in 0..4.min(h - y) {
                    let at = (y + dy) * w + x;
                    let width = 4.min(w - x);
                    dst[at..at + width].copy_from_slice(&colors[dy * 4..dy * 4 + width]);
                }
            }
        }
        true
    }

    pub(in crate::dxgi::d3d12) fn input(&self, mips: Mips) -> (ResourceDesc, &[u32]) {
        let desc = decoded_layout(&self.desc);
        let start = offset(&desc, mips.first);
        let mut view = level(&desc, mips.first);
        view.levels = mips.count as u16;
        let words = (chain_bytes(&view) as usize).div_ceil(4);
        let storage = if desc.format != self.desc.format {
            self.decoded.as_slice()
        } else {
            self.pixels()
        };
        view.format = self.desc.format;
        (view, &storage[start / 4..][..words])
    }
}
