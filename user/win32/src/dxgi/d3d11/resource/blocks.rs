//! Block-compressed resources retain the original DDS-compatible rows.
//! Only shader-readable textures also allocate decoded texels,
//! after the last aligned compressed slice. No mapped pointer or byte
//! copy can reach the decoded region.
use super::*;
use deados_softgl::BlockFormat;

#[derive(Clone, Copy)]
pub(in crate::dxgi) enum Compression {
    Rgba8(BlockFormat),
    Bc4,
    Bc5,
    Bc4Signed,
    Bc5Signed,
}

impl Compression {
    // D3D12 currently requires a typed resource and a matching view.
    // D3D10/11 also use compression() for typeless storage.
    pub(in crate::dxgi) fn typed(format: u32) -> Option<Self> {
        if typeless(format) {
            None
        } else {
            compression(format)
        }
    }

    pub(in crate::dxgi) fn bytes(self) -> usize {
        match self {
            Self::Rgba8(fmt) => fmt.bytes(),
            Self::Bc4 | Self::Bc4Signed => 8,
            Self::Bc5 | Self::Bc5Signed => 16,
        }
    }

    // The caller slices one whole physical block, even at a mip edge.
    pub(in crate::dxgi) fn decode(self, bytes: &[u8]) -> [u32; 16] {
        match self {
            Self::Rgba8(fmt) => fmt.decode(bytes).unwrap().map(u32::from_le_bytes),
            Self::Bc4 => unorm::bc4(bytes.try_into().unwrap()),
            Self::Bc5 => unorm::bc5(bytes.try_into().unwrap(), unorm::bc4),
            Self::Bc4Signed => unorm::bc4_snorm(bytes.try_into().unwrap()),
            Self::Bc5Signed => unorm::bc5(bytes.try_into().unwrap(), unorm::bc4_snorm),
        }
    }
}

pub(super) fn compression(format: u32) -> Option<Compression> {
    match linear_format(format) {
        71 => Some(Compression::Rgba8(BlockFormat::Bc1)),
        74 => Some(Compression::Rgba8(BlockFormat::Bc2)),
        77 => Some(Compression::Rgba8(BlockFormat::Bc3)),
        BC4_UNORM if format == BC4_SNORM => Some(Compression::Bc4Signed),
        BC5_UNORM if format == BC5_SNORM => Some(Compression::Bc5Signed),
        BC4_UNORM => Some(Compression::Bc4),
        BC5_UNORM => Some(Compression::Bc5),
        _ => None,
    }
}

// These SDK flags have the same values for D3D10 and D3D11.
// Expose only operations that have resource and view implementations.
pub(in crate::dxgi::d3d11) unsafe extern "system" fn format_support(
    device: *mut Device,
    format: u32,
    out: *mut u32,
) -> i32 {
    if out.is_null() {
        return ARG;
    }
    if legacy_bgr(unsafe { (*device).api }, format) {
        unsafe { out.write(0) };
        return 0x80004005u32 as i32; // E_FAIL on native D3D10
    }
    const BUFFER: u32 = 1;
    const IA_VERTEX_BUFFER: u32 = 2;
    const IA_INDEX_BUFFER: u32 = 4;
    const TEXTURE1D: u32 = 0x10;
    const TEXTURE2D: u32 = 0x20;
    const TEXTURE3D: u32 = 0x40;
    const TEXTURECUBE: u32 = 0x80;
    const LOAD: u32 = 0x100;
    const SAMPLE: u32 = 0x200;
    const COMPARE: u32 = 0x400;
    const MIP: u32 = 0x1000;
    const MIP_AUTOGEN: u32 = 0x2000;
    const TARGET: u32 = 0x4000;
    const BLEND: u32 = 0x8000;
    const DEPTH: u32 = 0x10000;
    const LOCK: u32 = 0x20000;
    const RESOLVE: u32 = 0x40000;
    const MULTISAMPLE_TARGET: u32 = 0x200000;
    const MULTISAMPLE_LOAD: u32 = 0x400000;
    let texture = TEXTURE2D | TEXTURECUBE | LOAD | SAMPLE | MIP | LOCK;
    let color = texture | TARGET | BLEND | MULTISAMPLE_TARGET | MULTISAMPLE_LOAD | RESOLVE;
    let mut buffer = 0;
    if supports_vertex_format(format) {
        buffer |= BUFFER | IA_VERTEX_BUFFER | LOAD;
    }
    if supports_index_format(format) {
        buffer |= BUFFER | IA_INDEX_BUFFER;
    }
    let flags = match format {
        _ if typeless(format) => TEXTURE2D | TEXTURECUBE | MIP | LOCK,
        28 | 29 | BGRA | 91 => color | MIP_AUTOGEN,
        A8_UNORM | R8_UNORM | RG8_UNORM | R16_FLOAT | RG16_FLOAT | RG16_UNORM | RGBA16_FLOAT
        | RGBA16_UNORM | RGB10A2 | RG11B10_FLOAT => color | MIP_AUTOGEN,
        D16 | D32 | D24S8 => TEXTURE2D | TEXTURECUBE | DEPTH | MULTISAMPLE_TARGET,
        R16_UNORM | R32_FLOAT => color | COMPARE | MIP_AUTOGEN,
        R24_UNORM_X8_TYPELESS => texture | COMPARE | MULTISAMPLE_LOAD,
        _ if compression(format).is_some() => texture,
        _ if buffer != 0 => 0,
        _ => return UNSUPPORTED,
    };
    let volume = if volume_format(format) { TEXTURE3D } else { 0 };
    let line = if flags & TEXTURE2D != 0 && compression(format).is_none() {
        TEXTURE1D
    } else {
        0
    };
    unsafe { out.write(flags | buffer | volume | line) }
    0
}

impl TextureDesc {
    pub(in crate::dxgi::d3d11) fn compressed(self) -> bool {
        compression(self.format).is_some()
    }

    pub(super) fn decoded(self) -> bool {
        self.bind & 8 != 0 && self.compressed()
    }

    // Two views of the same typeless block may require different palettes
    // and even different interpolation modes. Only these resources need a
    // second decoded chain. A typed SNORM texture uses its sole chain.
    fn alternate(self) -> Option<u32> {
        match self.format {
            BC4_TYPELESS => Some(BC4_SNORM),
            BC5_TYPELESS => Some(BC5_SNORM),
            _ => None,
        }
    }

    // Validate before computing native-width offsets. With up to 8192
    // texels per axis, 16 samples and 512 slices even a legal shape can
    // overflow a 32-bit process. Include every decoded BC palette.
    pub(super) fn fits(self, depth: u32, slices: u32) -> bool {
        let block = compression(self.format);
        let copies = if self.decoded() {
            1 + u64::from(self.alternate().is_some())
        } else {
            0
        };
        let mut bytes = 0u64;
        for i in 0..self.mips {
            let t = self.level(i);
            let w = u64::from(t.width);
            let h = u64::from(t.height);
            let plane =
                (w * h * u64::from(t.samples) * u64::from(t.sample_bytes())).next_multiple_of(4);
            let n = if let Some(b) = block {
                let raw = w.div_ceil(4) * h.div_ceil(4) * b.bytes() as u64;
                raw.next_multiple_of(16) + copies * plane.next_multiple_of(16)
            } else {
                (plane * u64::from((depth >> i).max(1))).next_multiple_of(16)
            };
            bytes += n * u64::from(slices);
            if bytes > 512 << 20 {
                return false;
            }
        }
        true
    }

    fn chain_bytes(self) -> usize {
        self.offset_words(self.mips) * 4 * self.slices as usize
    }

    pub(super) fn decoded_offset(self, view: u32) -> usize {
        if self.alternate() == Some(view) {
            self.chain_bytes()
        } else {
            0
        }
    }

    // Only called after dimensions, mip and slice counts are bounded.
    pub(super) fn offset_bytes(self, mip: u32) -> usize {
        let Some(fmt) = compression(self.format) else {
            return self.offset_words(mip) * 4;
        };
        (0..mip)
            .map(|i| {
                let level = self.level(i);
                let columns = level.width.div_ceil(4) as usize;
                let rows = level.height.div_ceil(4) as usize;
                (columns * rows * fmt.bytes()).next_multiple_of(16)
            })
            .sum()
    }
}

impl Desc {
    pub(super) fn block_side(self) -> u32 {
        if matches!(self, Self::Texture(t) if t.compressed()) {
            4
        } else {
            1
        }
    }

    pub(super) fn row_bytes(self, width: u32) -> u32 {
        width.div_ceil(self.block_side()) * self.unit()
    }

    pub(super) fn rows(self, height: u32) -> u32 {
        height.div_ceil(self.block_side())
    }

    pub(super) fn byte_offset(self, x: u32, y: u32) -> usize {
        let side = self.block_side();
        ((y / side) * self.pitch() + (x / side) * self.unit()) as usize
    }

    pub(super) fn raw_bytes(self) -> usize {
        match self {
            Self::Buffer(b) => b.bytes as usize,
            Self::Volume(t) => t.offset_bytes(t.mips),
            Self::Line(t) | Self::Texture(t) => t.offset_bytes(t.mips) * t.slices as usize,
        }
    }

    pub(super) fn bytes(self) -> usize {
        let extra = match self {
            Self::Texture(t) if t.decoded() => {
                t.chain_bytes() * (1 + usize::from(t.alternate().is_some()))
            }
            _ => 0,
        };
        self.raw_bytes() + extra
    }
}

impl Resource {
    /// Only call with a live, validated resource and no simultaneous
    /// access to the affected subresource. A partial write starts on a
    /// block boundary. The last block can straddle the logical mip edge.
    pub(super) unsafe fn decode(&self, index: u32, area: Option<Region>) {
        let Desc::Texture(t) = self.desc else { return };
        if !t.decoded() {
            return;
        }
        unsafe {
            self.decode_view(t, t.format, index, area);
            if let Some(format) = t.alternate() {
                self.decode_view(t, format, index, area);
            }
        }
    }

    unsafe fn decode_view(&self, t: TextureDesc, format: u32, index: u32, area: Option<Region>) {
        let fmt = compression(format).unwrap();
        let mip = index % t.mips;
        let slice = (index / t.mips) as usize;
        let level = t.level(mip);
        let desc = Desc::Texture(level);
        let region = area.unwrap_or_else(|| desc.full());
        let src = slice * t.offset_bytes(t.mips) + t.offset_bytes(mip);
        let dest = slice * t.offset_words(t.mips) + t.offset_words(mip);
        // Both offsets refer to disjoint aligned chains in the same
        // allocation. Borrow exactly one level from each, skipping padding.
        let (bytes, pixels) = unsafe {
            let from = self.bytes.add(src);
            let to = self
                .bytes
                .add(self.desc.raw_bytes() + t.decoded_offset(format))
                .cast::<u32>()
                .add(dest);
            (
                core::slice::from_raw_parts(
                    from,
                    (desc.pitch() * desc.rows(level.height)) as usize,
                ),
                core::slice::from_raw_parts_mut(to, (level.width * level.height) as usize),
            )
        };
        for y in (region.top..region.bottom).step_by(4) {
            for x in (region.left..region.right).step_by(4) {
                let start = desc.byte_offset(x, y);
                let block = fmt.decode(&bytes[start..start + fmt.bytes()]);
                let width = 4.min(level.width - x) as usize;
                for j in 0..4.min(level.height - y) {
                    let at = ((y + j) * level.width + x) as usize;
                    let row = 4 * j as usize;
                    pixels[at..at + width].copy_from_slice(&block[row..row + width]);
                }
            }
        }
    }
}
