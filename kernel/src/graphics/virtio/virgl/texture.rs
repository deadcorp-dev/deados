//! VirGL v1 fixed-function modulation on fragment unit zero.
use super::{FLOAT4, Resource, Stream};
use deados_abi::graphics as op;

const IMAGES: [Resource; 4] = [
    Resource::Image,
    Resource::Image1,
    Resource::Image2,
    Resource::Image3,
];
pub const SLOTS: usize = IMAGES.len();
// A full square mip pyramid bounds every rectangular one.
pub const TEXTURE_BYTES: usize = (4 * op::TRIANGLE_TEXTURE_SIDE.pow(2) - 1) / 3 * 4;
pub const CHUNK_BYTES: usize = 64 * 1024;
pub(super) const RGBA: u32 = 67;
const FLOAT2: u32 = 29;
const SAMPLERS: u32 = 48;
const VIEW: u32 = 12 + SAMPLERS;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Texture {
    pub(super) width: u32,
    pub(super) height: u32,
    sampler: u32,
    slot: usize,
}

impl Texture {
    pub fn decode(word: u32) -> Option<Self> {
        let width = (word & 255) + u32::from(word & op::TEXTURE_WIDTH_256 != 0) * 256;
        let height = ((word >> 8) & 255) + u32::from(word & op::TEXTURE_HEIGHT_256 != 0) * 256;
        let range = 1..=op::TRIANGLE_TEXTURE_SIDE as u32;
        let sampler = (word >> 16) & 63;
        if !range.contains(&width)
            || !range.contains(&height)
            || word >> 24 != 0
            || sampler >= SAMPLERS
        {
            return None;
        }
        Some(Self {
            width,
            height,
            sampler,
            slot: 0,
        })
    }

    pub fn placed(self, slot: usize) -> Option<Self> {
        (slot < SLOTS).then_some(Self { slot, ..self })
    }

    pub fn resource(self) -> Resource {
        IMAGES[self.slot]
    }

    pub(super) fn view(self) -> u32 {
        VIEW + self.slot as u32
    }

    pub fn mipmapped(self) -> bool {
        self.sampler >> 4 != 0
    }

    pub fn last(self) -> u32 {
        if self.mipmapped() {
            self.width.max(self.height).ilog2()
        } else {
            0
        }
    }

    pub fn levels(self) -> impl Iterator<Item = (u32, u32)> {
        (0..=self.last()).map(move |i| ((self.width >> i).max(1), (self.height >> i).max(1)))
    }

    pub fn same_size(self, other: Self) -> bool {
        (self.width, self.height, self.last()) == (other.width, other.height, other.last())
    }

    pub fn bytes(self) -> usize {
        self.levels().map(|(w, h)| (w * h * 4) as usize).sum()
    }
}

/// A handle pins one immutable image, independently of the sampler.
/// Keep one slot available to ordinary pointer submissions even at quota.
#[derive(Clone, Copy)]
struct Image {
    owner: u32,
    id: u32,
    texture: Texture,
}

#[derive(Default)]
pub struct ImageHandles {
    entries: [Option<Image>; SLOTS - 1],
    serial: u32,
    pub created: u64,
    pub released: u64,
}

impl ImageHandles {
    /// Rebuilt devices must never recycle a name from a lost context.
    pub fn last_handle(&self) -> u32 {
        self.serial
    }

    pub fn resume_after(&mut self, serial: u32) {
        self.serial = self.serial.max(serial);
    }

    pub fn available(&self, owner: u32) -> bool {
        owner != 0
            && self.serial < 0x7fff_ffff
            && self.entries.iter().any(Option::is_none)
            && self
                .entries
                .iter()
                .flatten()
                .filter(|e| e.owner == owner)
                .count()
                < 2
    }

    /// Publish only after every level and the view are ready.
    pub fn publish(&mut self, owner: u32, texture: Texture) -> Option<u32> {
        if !self.available(owner) {
            return None;
        }
        let entry = self.entries.iter_mut().find(|e| e.is_none())?;
        self.serial += 1;
        let id = self.serial | 0x8000_0000;
        *entry = Some(Image { owner, id, texture });
        self.created += 1;
        Some(id)
    }

    pub fn resolve(&self, owner: u32, id: u32, sampler: Texture) -> Option<Texture> {
        let image = self
            .entries
            .iter()
            .flatten()
            .find(|e| e.owner == owner && e.id == id)?;
        if !image.texture.same_size(sampler) {
            return None;
        }
        sampler.placed(image.texture.slot)
    }

    pub fn victim(&self, order: &[usize; SLOTS]) -> Option<usize> {
        order.iter().rposition(|&slot| {
            !self
                .entries
                .iter()
                .flatten()
                .any(|e| e.texture.slot == slot)
        })
    }

    pub fn release(&mut self, owner: u32, id: Option<u32>) -> usize {
        let mut count = 0;
        for entry in &mut self.entries {
            if entry.is_some_and(|e| e.owner == owner && id.is_none_or(|id| e.id == id)) {
                *entry = None;
                self.released += 1;
                count += 1;
            }
        }
        count
    }
}

pub fn valid_uv(uv: &[u32]) -> bool {
    // Bound repeat addressing to finite binary32 values within +/- 2^16.
    uv.iter().all(|v| v & 0x7fff_ffff <= 0x4780_0000)
}

impl Stream<'_> {
    pub(super) fn texture_pipeline(&mut self) -> Option<()> {
        self.packet(
            1,
            5,
            &[9, 0, 0, 0, FLOAT4, 16, 0, 0, FLOAT4, 0, 0, 1, FLOAT2],
        )?;
        self.shader(10, 0, b"VERT\nDCL IN[0..2]\nDCL OUT[0], POSITION\nDCL OUT[1], GENERIC[0]\nDCL OUT[2], GENERIC[1]\nMOV OUT[0], IN[0]\nMOV OUT[1], IN[1]\nMOV OUT[2], IN[2]\nEND\n\0")?;
        self.shader(11, 1, b"FRAG\nDCL IN[0], GENERIC[0], PERSPECTIVE\nDCL IN[1], GENERIC[1], PERSPECTIVE\nDCL SAMP[0]\nDCL SVIEW[0], 2D, FLOAT\nDCL OUT[0], COLOR[0]\nDCL TEMP[0]\nTEX TEMP[0], IN[1], SAMP[0], 2D\nMUL OUT[0], IN[0], TEMP[0]\nEND\n\0")?;
        for i in 0..SAMPLERS {
            // Gallium repeat=0, clamp-to-edge=2. The private ABI stores
            // minification and whether magnification differs from it.
            let min = i & 1;
            let mag = min ^ ((i >> 3) & 1);
            let mip = [2, 0, 1][(i >> 4) as usize];
            let state = (i & 2) | ((i & 4) << 2) | (min << 9) | (mip << 11) | (mag << 13);
            // Clamping LOD to zero can force magnification even with a
            // minifying footprint. The view and mip mode bound level reads.
            let max_lod = 0x41000000; // 8.0
            self.packet(1, 7, &[12 + i, state, 0, 0, max_lod, 0, 0, 0, 0])?;
        }
        Some(())
    }

    pub(super) fn create_view(&mut self, t: Texture) -> Option<()> {
        let xyzw = 1 << 3 | 2 << 6 | 3 << 9;
        self.packet(
            1,
            6,
            &[t.view(), t.resource() as u32, RGBA, 0, t.last() << 8, xyzw],
        )
    }

    pub(super) fn upload(&mut self, t: Texture, level: u32, y: u32, bytes: &[u8]) -> Option<()> {
        if level > t.last() || bytes.is_empty() || bytes.len() > CHUNK_BYTES {
            return None;
        }
        let (width, height) = t.levels().nth(level as usize)?;
        let stride = width * 4;
        let rows = bytes.len() as u32 / stride;
        if bytes.len() as u32 % stride != 0 || y.checked_add(rows)? > height {
            return None;
        }
        let n = bytes.len() / 4;
        self.put(&[
            9 | ((11 + n) as u32) << 16,
            t.resource() as u32,
            level,
            0,
            stride,
            0,
            0,
            y,
            0,
            width,
            rows,
            1,
        ])?;
        let end = self.used.checked_add(n)?;
        for (word, pixel) in self
            .words
            .get_mut(self.used..end)?
            .iter_mut()
            .zip(bytes.chunks_exact(4))
        {
            *word = u32::from_le_bytes(pixel.try_into().ok()?);
        }
        self.used = end;
        Some(())
    }

    pub(super) fn bind_texture(&mut self, t: Texture) -> Option<()> {
        self.packet(2, 5, &[9])?;
        self.packet(31, 0, &[10, 0])?;
        self.packet(31, 0, &[11, 1])?;
        self.packet(10, 0, &[1, 0, t.view()])?;
        self.packet(18, 0, &[1, 0, 12 + t.sampler])
    }

    pub(super) fn unbind_texture(&mut self) -> Option<()> {
        // Drop all sampler references before replacing a resident image.
        self.packet(10, 0, &[1, 0, 0])?;
        self.packet(18, 0, &[1, 0, 0])?;
        self.packet(2, 5, &[6])?;
        self.packet(31, 0, &[7, 0])?;
        self.packet(31, 0, &[8, 1])
    }
}
