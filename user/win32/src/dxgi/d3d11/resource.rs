use super::*;
mod blocks;
mod color;
pub(super) mod float;
mod multisample;
pub(super) mod packed;
pub(in crate::dxgi) use blocks::Compression;
pub(super) use blocks::format_support;
pub(super) use color::*;
pub(super) use multisample::{CENTER_PATTERN, quality_levels, resolve_subresource};
mod subresource;
mod ten;
pub(super) mod unorm;
pub(super) use ten::{
    buffer_desc10, buffer10, map_buffer10, map_texture10, unmap_buffer10, unmap_texture10,
};
mod view;
mod volume;
use alloc::alloc::alloc_zeroed;
pub(super) use view::*;

// Uncompressed inputs shared with D3D12. Both the resource layout and
// the borrowed DXBC texture view must agree on these formats.
pub(in crate::dxgi) fn flat_color_bytes(format: u32) -> Option<usize> {
    Some(match format {
        R16_UNORM | R16_FLOAT => 2,
        RG16_UNORM | RG16_FLOAT | R32_FLOAT | RGB10A2 | RG11B10_FLOAT | 29 | 91 => 4,
        RGBA16_UNORM | RGBA16_FLOAT => 8,
        _ => packed::Color8::view(format)?.bytes(),
    })
}

const RESOURCE: Guid = guid(0xdc8e63f3_d12b_4952_b47b_5e45026a862d);
const BUFFER: Guid = guid(0x48570b85_d1ee_4fcd_a250_eb350722b037);
const TEXTURE1D: Guid = guid(0xf8fb5c27_c6b3_4f75_a4c8_439af2ef564c);
const VOLUME: Guid = guid(0x037e866e_f56d_4357_a8af_9dabbe6e250e);
const TEXTURE: Guid = guid(0x6f15aaf2_d208_4e89_9ab4_489535d34f9c);
const RGBA16_TYPELESS: u32 = 9;
pub(super) const RGBA16_FLOAT: u32 = 10;
pub(super) const RGBA16_UNORM: u32 = 11;
const RGB10A2_TYPELESS: u32 = 23;
pub(super) const RGB10A2: u32 = 24;
pub(super) const RG11B10_FLOAT: u32 = 26;
pub(super) const BGRA: u32 = 87;
const RG16_TYPELESS: u32 = 33;
pub(super) const RG16_FLOAT: u32 = 34;
pub(super) const RG16_UNORM: u32 = 35;
const R32_TYPELESS: u32 = 39;
pub(super) const D32: u32 = 40;
pub(super) const R32_FLOAT: u32 = 41;
const R24G8_TYPELESS: u32 = 44;
pub(super) const D24S8: u32 = 45;
pub(super) const R24_UNORM_X8_TYPELESS: u32 = 46;
const RG8_TYPELESS: u32 = 48;
pub(super) const RG8_UNORM: u32 = 49;
const R16_TYPELESS: u32 = 53;
pub(super) const R16_FLOAT: u32 = 54;
pub(super) const D16: u32 = 55;
pub(super) const R16_UNORM: u32 = 56;
const R8_TYPELESS: u32 = 60;
pub(super) const R8_UNORM: u32 = 61;
pub(super) const A8_UNORM: u32 = 65;
const BC4_TYPELESS: u32 = 79;
pub(super) const BC4_UNORM: u32 = 80;
pub(super) const BC4_SNORM: u32 = 81;
const BC5_TYPELESS: u32 = 82;
pub(super) const BC5_UNORM: u32 = 83;
pub(super) const BC5_SNORM: u32 = 84;
const WRITE: u32 = 0x10000;
const READ: u32 = 0x20000;
const DEFAULT: u32 = 0;
const IMMUTABLE: u32 = 1;
const DYNAMIC: u32 = 2;
const STAGING: u32 = 3;
const DRAWINDIRECT_ARGS: u32 = 0x10;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct BufferDesc {
    bytes: u32,
    usage: u32,
    bind: u32,
    cpu: u32,
    misc: u32,
    stride: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Texture1DDesc {
    width: u32,
    mips: u32,
    slices: u32,
    format: u32,
    usage: u32,
    bind: u32,
    cpu: u32,
    misc: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct TextureDesc {
    pub width: u32,
    pub height: u32,
    pub mips: u32,
    pub slices: u32,
    pub format: u32,
    pub samples: u32,
    pub quality: u32,
    pub usage: u32,
    pub bind: u32,
    pub cpu: u32,
    pub misc: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct VolumeDesc {
    width: u32,
    height: u32,
    depth: u32,
    mips: u32,
    format: u32,
    usage: u32,
    bind: u32,
    cpu: u32,
    misc: u32,
}

#[repr(C)]
pub(super) struct Data {
    bytes: *mut u8,
    pitch: u32,
    slice: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Region {
    left: u32,
    top: u32,
    front: u32,
    right: u32,
    bottom: u32,
    back: u32,
}
const _: () = {
    assert!(size_of::<BufferDesc>() == 24 && core::mem::offset_of!(BufferDesc, stride) == 20);
    assert!(size_of::<Texture1DDesc>() == 32 && align_of::<Texture1DDesc>() == 4);
    assert!(core::mem::offset_of!(Texture1DDesc, format) == 12);
    assert!(core::mem::offset_of!(Texture1DDesc, usage) == 16);
    assert!(core::mem::offset_of!(Texture1DDesc, misc) == 28);
    assert!(size_of::<TextureDesc>() == 44 && core::mem::offset_of!(TextureDesc, usage) == 28);
    assert!(core::mem::offset_of!(TextureDesc, samples) == 20);
    assert!(core::mem::offset_of!(TextureDesc, quality) == 24);
    assert!(core::mem::offset_of!(TextureDesc, slices) == 12);
    let p = size_of::<usize>();
    assert!(size_of::<Data>() == p + 8 && core::mem::offset_of!(Data, pitch) == p);
    assert!(core::mem::offset_of!(Data, slice) == p + 4);
    assert!(size_of::<VolumeDesc>() == 36 && align_of::<VolumeDesc>() == 4);
    assert!(core::mem::offset_of!(VolumeDesc, depth) == 8);
    assert!(core::mem::offset_of!(VolumeDesc, usage) == 20);
    assert!(size_of::<Region>() == 24);
};

#[derive(Clone, Copy)]
enum Desc {
    Buffer(BufferDesc),
    // Keep distinct resource identities even when a 2D mip has one row.
    // The internal layout of each 1D subresource is a single sample row.
    Line(TextureDesc),
    Texture(TextureDesc),
    Volume(VolumeDesc),
}

impl VolumeDesc {
    fn full_count(self) -> u32 {
        u32::BITS - self.width.max(self.height).max(self.depth).leading_zeros()
    }

    fn level(self, i: u32) -> Self {
        Self {
            width: (self.width >> i).max(1),
            height: (self.height >> i).max(1),
            depth: (self.depth >> i).max(1),
            mips: self.mips - i,
            ..self
        }
    }

    // Each mip is one subresource. Its W planes start on word boundaries
    // so the output merger can borrow a single plane, even for R8.
    fn plane(self) -> TextureDesc {
        TextureDesc {
            width: self.width,
            height: self.height,
            mips: self.mips,
            slices: 1,
            format: self.format,
            samples: 1,
            quality: 0,
            usage: self.usage,
            bind: self.bind,
            cpu: self.cpu,
            misc: self.misc,
        }
    }

    fn offset_bytes(self, mip: u32) -> usize {
        self.plane().volume_offset_words(mip, self.depth) * 4
    }
}

const TEXTURE_CUBE: u32 = 4;
impl TextureDesc {
    pub(super) fn cube(self) -> bool {
        self.misc & TEXTURE_CUBE != 0
    }
    // Samples of a pixel are contiguous. Row pitch, views and copies all
    // use this same storage order, with padding only between subresources.
    fn sample_count(self) -> usize {
        self.width as usize * self.height as usize * self.samples as usize
    }

    // Views and CPU transfers must agree on the size of one sample.
    // Compressed textures use this for the decoded word per texel only.
    fn sample_bytes(self) -> u32 {
        match linear_format(self.format) {
            A8_UNORM | R8_UNORM => 1,
            D16 | RG8_UNORM => 2,
            RGBA16_FLOAT => 8,
            _ => 4,
        }
    }

    pub(super) fn words(self) -> usize {
        (self.sample_count() * self.sample_bytes() as usize).div_ceil(4)
    }

    pub(super) fn volume_offset_words(self, mip: u32, depth: u32) -> usize {
        // Allocation validation bounds the entire volume before any
        // offsets are computed at native pointer width.
        (0..mip)
            .map(|i| {
                let plane = self.level(i);
                let words = plane.words() * (depth >> i).max(1) as usize;
                words.next_multiple_of(4)
            })
            .sum()
    }

    fn full_count(self) -> u32 {
        u32::BITS - self.width.max(self.height).leading_zeros()
    }
    pub(super) fn level(self, i: u32) -> Self {
        Self {
            width: (self.width >> i).max(1),
            height: (self.height >> i).max(1),
            mips: self.mips - i,
            ..self
        }
    }
    // Decoded texels and uncompressed input preserve 16-byte alignment at
    // each subresource. The validated 8192 limit bounds the complete chain.
    pub(super) fn offset_words(self, level: u32) -> usize {
        (0..level)
            .map(|i| {
                let t = self.level(i);
                t.words().next_multiple_of(4)
            })
            .sum()
    }
}
impl Desc {
    fn sampling(self) -> (u32, u32) {
        match self {
            Self::Buffer(_) | Self::Line(_) | Self::Volume(_) => (1, 0),
            Self::Texture(t) => (t.samples, t.quality),
        }
    }

    fn subresources(self) -> u32 {
        match self {
            Self::Line(t) | Self::Texture(t) => t.mips * t.slices,
            Self::Volume(t) => t.mips,
            _ => 1,
        }
    }
    fn level(self, index: u32) -> Option<(Self, usize)> {
        if index >= self.subresources() {
            return None;
        }
        Some(match self {
            Self::Buffer(_) => (self, 0),
            Self::Volume(t) => (Self::Volume(t.level(index)), t.offset_bytes(index)),
            Self::Line(t) | Self::Texture(t) => {
                // D3D11CalcSubresource orders complete mip chains by slice.
                let mip = index % t.mips;
                let slice = index / t.mips;
                let base = slice as usize * t.offset_bytes(t.mips) + t.offset_bytes(mip);
                let sub = t.level(mip);
                if matches!(self, Self::Line(_)) {
                    (Self::Line(sub), base)
                } else {
                    (Self::Texture(sub), base)
                }
            }
        })
    }
    fn layout_matches(self, other: Self) -> bool {
        self.shape() == other.shape()
            && self.sampling() == other.sampling()
            && match (self, other) {
                (Self::Line(a), Self::Line(b)) | (Self::Texture(a), Self::Texture(b)) => {
                    a.mips == b.mips && a.slices == b.slices
                }
                (Self::Volume(a), Self::Volume(b)) => a.depth == b.depth && a.mips == b.mips,
                (Self::Buffer(_), Self::Buffer(_)) => true,
                _ => false,
            }
    }

    fn shape(self) -> (u32, u32, u32) {
        match self {
            Self::Buffer(b) => (b.bytes, 1, 0),
            Self::Volume(t) => (t.width, t.height, linear_format(t.format)),
            Self::Line(t) | Self::Texture(t) => (t.width, t.height, linear_format(t.format)),
        }
    }
    fn access(self) -> (u32, u32, u32) {
        match self {
            Self::Buffer(b) => (b.usage, b.bind, b.cpu),
            Self::Volume(t) => (t.usage, t.bind, t.cpu),
            Self::Line(t) | Self::Texture(t) => (t.usage, t.bind, t.cpu),
        }
    }
    fn unit(self) -> u32 {
        match self {
            Self::Buffer(_) => 1,
            Self::Volume(t) => t.plane().sample_bytes(),
            Self::Line(t) => t.sample_bytes(),
            Self::Texture(t) => blocks::compression(t.format)
                .map_or_else(|| t.sample_bytes() * t.samples, |fmt| fmt.bytes() as u32),
        }
    }
    fn pitch(self) -> u32 {
        self.row_bytes(self.shape().0)
    }
    fn depth(self) -> u32 {
        match self {
            Self::Volume(t) => t.depth,
            _ => 1,
        }
    }
    fn slice_pitch(self) -> u32 {
        match self {
            Self::Volume(t) => (t.plane().words() * 4) as u32,
            _ => self.pitch() * self.rows(self.shape().1),
        }
    }
    fn full(self) -> Region {
        let (right, bottom, _) = self.shape();
        Region {
            left: 0,
            top: 0,
            front: 0,
            right,
            bottom,
            back: self.depth(),
        }
    }
    fn validate(self, initial: Option<&Data>, feature_level: u32) -> Result<(), i32> {
        let (usage, bind, cpu) = self.access();
        match self {
            Self::Buffer(b) => {
                if b.bytes == 0
                    || feature_level < 0xb000 && b.misc & DRAWINDIRECT_ARGS != 0
                    || bind & 4 != 0 && (bind != 4 || b.bytes % 16 != 0 || b.bytes > 65536)
                {
                    return Err(ARG);
                }
                if b.bytes > 64 << 20 {
                    return Err(UNSUPPORTED);
                }
                if bind & 0x10 != 0 && (usage != DEFAULT || b.bytes % 4 != 0) {
                    return Err(ARG);
                }
                if b.misc == 0x20 {
                    if b.bytes % 4 != 0 {
                        return Err(ARG);
                    }
                    // Raw SRV/UAV buffers may also supply vertex and index
                    // data after the compute output has been unbound.
                    if b.stride != 0 || usage != DEFAULT || bind & 0x88 == 0 || bind & !0x8b != 0 {
                        return Err(UNSUPPORTED);
                    }
                } else if b.misc == 0x40 {
                    if b.stride == 0 || b.bytes % b.stride != 0 {
                        return Err(ARG);
                    }
                    if !matches!(b.stride, 4 | 8 | 12 | 16)
                        || usage != DEFAULT
                        || !matches!(bind, 8 | 128 | 136)
                    {
                        return Err(UNSUPPORTED);
                    }
                } else if b.misc != 0 || b.stride != 0 || bind & !0x1f != 0 {
                    return Err(UNSUPPORTED);
                }
            }
            Self::Volume(t) => {
                if [t.width, t.height, t.depth]
                    .into_iter()
                    .any(|n| !(1..=2048).contains(&n))
                    || t.mips == 0
                    || t.mips > t.full_count()
                    || bind & 0x40 != 0
                    || bind & 0x20 != 0 && usage != DEFAULT
                {
                    return Err(ARG);
                }
                if !volume_format(t.format)
                    || !t.plane().fits(t.depth, 1)
                    || bind & !0x28 != 0
                    || t.misc != 0
                        && (t.misc != 1
                            || bind != 0x28
                            || !t.width.is_power_of_two()
                            || !t.height.is_power_of_two()
                            || !t.depth.is_power_of_two())
                    || usage == DYNAMIC && t.mips != 1
                {
                    return Err(UNSUPPORTED);
                }
            }
            Self::Line(t) | Self::Texture(t) => {
                if matches!(self, Self::Line(_)) && (t.cube() || t.compressed()) {
                    return Err(ARG);
                }
                if t.width == 0 || t.height == 0 || t.width > 8192 || t.height > 8192 {
                    return Err(ARG);
                }
                let depth = bind & 0x40 != 0;
                let family = linear_format(t.format);
                if t.mips == 0 || t.mips > t.full_count() || !(1..=512).contains(&t.slices) {
                    return Err(ARG);
                }
                // R16_TYPELESS and R32_TYPELESS can back color or depth. The
                // texture cannot request both output bindings. A typed
                // depth format cannot be reinterpreted as a shader input.
                if depth_format(t.format) && bind & 0x28 != 0
                    || depth
                        && (scalar_view(t.format)
                            || matches!(
                                family,
                                R8_UNORM | RG8_UNORM | RG11B10_FLOAT | RG16_FLOAT | RGBA16_FLOAT
                            )
                            || bind & 0x20 != 0)
                {
                    return Err(ARG);
                }
                // WARP permits unbound D16_UNORM and D32_FLOAT staging copies for
                // single-sample depth readback. It cannot be used as a DSV.
                let depth_readback = matches!(t.format, D16 | D32)
                    && usage == STAGING
                    && bind == 0
                    && cpu == READ
                    && t.samples == 1;
                if (depth || family == D24S8) && bind & !0x48 != 0
                    || depth && (!depth_format(family) || usage != DEFAULT || initial.is_some())
                    || depth_format(t.format) && !depth && !depth_readback
                {
                    return Err(UNSUPPORTED);
                }
                if t.cube() {
                    if t.width != t.height || t.samples != 1 || t.slices < 6 || cpu != 0 {
                        return Err(ARG);
                    }
                    if t.slices != 6 && feature_level < 0xa100 {
                        return Err(ARG);
                    }
                }
                let misc = t.misc & !TEXTURE_CUBE;
                multisample::validate(t, initial.is_some())?;
                let compressed = t.compressed();
                if compressed && ((t.width | t.height) & 3 != 0 || bind & !8 != 0 || misc != 0) {
                    return Err(ARG);
                }
                if !compressed && !renderable(t.format)
                    || !t.fits(1, t.slices)
                    || (t.mips > 1 || t.slices > 1) && usage == DYNAMIC
                    || misc != 0
                        && (misc != 1
                            || bind != 0x28
                            || usage != DEFAULT
                            || !t.width.is_power_of_two()
                            || !t.height.is_power_of_two())
                    || !depth && bind & !0x28 != 0
                {
                    return Err(UNSUPPORTED);
                }
                if bind & 0x20 != 0 && usage != DEFAULT {
                    return Err(ARG);
                }
            }
        }
        let valid = match usage {
            DEFAULT => cpu == 0,
            IMMUTABLE => cpu == 0 && initial.is_some(),
            DYNAMIC => cpu == WRITE && bind != 0,
            STAGING => bind == 0 && cpu != 0 && cpu & !(READ | WRITE) == 0,
            _ => false,
        };
        if !valid {
            return Err(ARG);
        }
        Ok(())
    }
}

pub(super) struct InputStream {
    pub stream: alloc::sync::Arc<deados_softgl::stream::Stream>,
    pub first: u32,
    pub end: u32,
}

struct PendingStream {
    stream: alloc::sync::Arc<deados_softgl::stream::Stream>,
    first: usize,
}

#[repr(C)]
pub(super) struct Resource {
    table: *const Method,
    refs: AtomicU64,
    device: *mut Device,
    desc: Desc,
    bytes: *mut u8,
    layout: Layout,
    mapped: bool,
    mapped_level: u32,
    priority: AtomicU32,
    // Byte offset for stream-output append and DrawAuto. Belongs to
    // this allocation even while it is unbound or bound as input.
    pub(super) filled: u32,
    pending: core::cell::Cell<Option<PendingStream>>,
    // A retired depthless surface, owned by a discard-chain buffer.
    // Its old contents are never a source of observable pixels.
    pub(super) swap_color: core::cell::Cell<Option<pipeline::Surface>>,
}
impl Interface for Resource {
    unsafe fn refs(this: *mut Self) -> *const AtomicU64 {
        unsafe { &raw const (*this).refs }
    }
    unsafe fn supports(this: *mut Self, id: Guid) -> bool {
        let (table, desc) = unsafe { ((*this).table, (*this).desc) };
        if table != RESOURCE_TABLE.as_ptr() {
            return ten::supports(desc, id);
        }
        matches!(id, RESOURCE | CHILD)
            || id
                == match desc {
                    Desc::Buffer(_) => BUFFER,
                    Desc::Line(_) => TEXTURE1D,
                    Desc::Texture(_) => TEXTURE,
                    Desc::Volume(_) => VOLUME,
                }
    }
    unsafe fn device(this: *mut Self) -> *mut Device {
        unsafe { (*this).device }
    }
    unsafe fn destroy(this: *mut Self) {
        unsafe {
            (*this).pending.take();
            (*this).swap_color.take();
            dealloc((*this).bytes, (*this).layout);
            dealloc(this.cast(), Layout::new::<Self>());
        }
    }
}

impl Resource {
    pub(super) fn has_bind(&self, flag: u32) -> bool {
        matches!(self.desc,Desc::Buffer(b) if b.bind & flag != 0)
    }
    pub(super) fn publish_stream(&self, stream: deados_softgl::stream::Stream) {
        debug_assert_eq!(stream.words() * 4, self.layout.size());
        self.pending.set(Some(PendingStream {
            stream: alloc::sync::Arc::new(stream),
            first: 0,
        }));
    }

    // Only complete destinations can be replaced without merging old
    // contents. A source view pins the old generation even after a
    // subsequent update, release or dispatch replaces the parent.
    fn share_stream(&self, source: &Self, offset: u32) -> bool {
        let Desc::Buffer(b) = self.desc else {
            return false;
        };
        if offset % 4 != 0
            || b.bytes % 4 != 0
            || !(b.stride == 4 || b.usage == STAGING || b.usage == DEFAULT && b.bind & 3 != 0)
        {
            return false;
        }
        let Some(view) = source.pending.take() else {
            return false;
        };
        let first = view.first + offset as usize / 4;
        debug_assert!(first + b.bytes as usize / 4 <= view.stream.words());
        self.pending.set(Some(PendingStream {
            stream: view.stream.clone(),
            first,
        }));
        source.pending.set(Some(view));
        true
    }

    fn merge_stream(&self, source: &Self, src: u32, dst: u32, len: u32) -> bool {
        if (src | dst | len) % 4 != 0 {
            return false;
        }
        let Some(old) = self.pending.take() else {
            return false;
        };
        let next = source.pending.take().and_then(|input| {
            let result = old.stream.copy_range(
                old.first,
                self.layout.size() / 4,
                dst as usize / 4,
                &input.stream,
                input.first + src as usize / 4,
                len as usize / 4,
            );
            source.pending.set(Some(input));
            result
        });
        if let Some(next) = next {
            self.publish_stream(next);
            true
        } else {
            self.pending.set(Some(old));
            false
        }
    }

    fn resolve_stream(&self) {
        if let Some(view) = self.pending.take() {
            let out = unsafe {
                core::slice::from_raw_parts_mut(self.bytes.cast::<u32>(), self.layout.size() / 4)
            };
            view.stream.resolve_range(view.first, out);
        }
    }

    pub(super) fn input_stream(&self, bind: u32) -> Option<InputStream> {
        if self.mapped || !self.has_bind(bind) {
            return None;
        }
        let view = self.pending.take()?;
        let result = Some(InputStream {
            stream: view.stream.clone(),
            first: view.first as u32,
            end: (view.first + self.layout.size() / 4) as u32,
        });
        self.pending.set(Some(view));
        result
    }

    /// Both SRVs may refer to the same generation. For a partial UAV
    /// hold the old backing until both reads and the edit are accepted.
    pub(super) fn combine_streams(
        &self,
        (a, first): (&Self, usize),
        (b, start): (&Self, usize),
        at: usize,
        n: usize,
        ops: &deados_softgl::stream::Program,
    ) -> Option<()> {
        let extent = self.layout.size() / 4;
        if at.checked_add(n)? > extent {
            return None;
        }
        let left = a.input_stream(8);
        let right = b.input_stream(8);
        let x = a.compute_input(left.as_ref(), first, n)?;
        let y = b.compute_input(right.as_ref(), start, n)?;
        let job = if n == extent {
            deados_softgl::stream::Stream::combine(
                crate::graphics_api::coverage::stream_call,
                ops,
                n,
                x,
                y,
            )?
        } else {
            let old = self.pending.take()?;
            let result = old
                .stream
                .combine_range(old.first, extent, at, n, x, y, ops);
            self.pending.set(Some(old));
            result?
        };
        self.publish_stream(job);
        Some(())
    }

    fn compute_input<'a>(
        &'a self,
        view: Option<&'a InputStream>,
        first: usize,
        n: usize,
    ) -> Option<deados_softgl::stream::Input<'a>> {
        use deados_softgl::stream::Input;
        if self.mapped || !self.has_bind(8) || first.checked_add(n)? > self.layout.size() / 4 {
            return None;
        }
        if let Some(view) = view {
            return Some(Input::Resident(&view.stream, view.first as usize + first));
        }
        // SAFETY: both SRVs reference unmapped, aligned word buffers.
        // No pending stream supersedes the captured CPU contents.
        Some(Input::Host(unsafe {
            core::slice::from_raw_parts(self.bytes.cast::<u32>().add(first), n)
        }))
    }

    /// Both views have been validated as disjoint, unmapped word buffers.
    /// Keep a partial UAV's old generation live until the merge succeeds.
    pub(super) fn dispatch_stream(
        &self,
        first: usize,
        dst: &Self,
        at: usize,
        n: usize,
        ops: &deados_softgl::stream::Program,
    ) -> Option<()> {
        let extent = dst.layout.size() / 4;
        if first.checked_add(n)? > self.layout.size() / 4 || at.checked_add(n)? > extent {
            return None;
        }
        let old = if n == extent {
            None
        } else {
            Some(dst.pending.take()?)
        };
        let result = if let Some(view) = &old
            && let Some(input) = self.pending.take()
        {
            let result = view.stream.transform_range(
                view.first,
                extent,
                at,
                &input.stream,
                input.first + first,
                n,
                Some(ops),
            );
            self.pending.set(Some(input));
            result
        } else {
            self.submit_stream(first, n, ops).and_then(|job| {
                if let Some(view) = &old {
                    view.stream.copy_range(view.first, extent, at, &job, 0, n)
                } else {
                    Some(job)
                }
            })
        };
        if let Some(job) = result {
            dst.publish_stream(job);
            Some(())
        } else {
            if old.is_some() {
                dst.pending.set(old);
            }
            None
        }
    }

    fn submit_stream(
        &self,
        first: usize,
        n: usize,
        ops: &deados_softgl::stream::Program,
    ) -> Option<deados_softgl::stream::Stream> {
        if let Some(input) = self.pending.take() {
            let result = input.stream.derive_range(ops, input.first + first, n);
            self.pending.set(Some(input));
            return result;
        }
        // SAFETY: the view and allocation bounds were checked above. This
        // buffer has no outstanding CPU map or newer device generation.
        let words = unsafe { core::slice::from_raw_parts(self.bytes.cast::<u32>().add(first), n) };
        deados_softgl::stream::Stream::upload(
            crate::graphics_api::coverage::stream_call,
            words,
            ops,
        )
    }

    pub(super) unsafe fn buffer_bytes(&self) -> Option<&[u8]> {
        if self.mapped || !matches!(self.desc, Desc::Buffer(_)) {
            return None;
        }
        self.resolve_stream();
        Some(unsafe { core::slice::from_raw_parts(self.bytes, self.layout.size()) })
    }
    // Caller holds the sole output binding and excludes all readers.
    pub(super) unsafe fn stream_storage<'a>(r: *mut Self) -> Option<(&'a mut [u8], &'a mut u32)> {
        unsafe {
            if (*r).mapped || !(*r).has_bind(0x10) {
                return None;
            }
            // Metadata and reference counts remain accessible to other
            // threads. Only the stream bytes and cursor are context-owned.
            (*r).resolve_stream();
            let bytes = core::slice::from_raw_parts_mut((*r).bytes, (*r).layout.size());
            Some((bytes, &mut (*r).filled))
        }
    }
    pub(super) fn copy_target(&self) -> Option<TextureDesc> {
        let Desc::Texture(t) = self.desc else {
            return None;
        };
        (t.usage == DEFAULT
            && t.mips == 1
            && t.slices == 1
            && t.samples == 1
            && Color8::view(t.format).is_some())
        .then_some(t)
    }

    pub(super) fn only_copy_pin(&self) -> bool {
        self.refs.load(Ordering::Acquire) == PIN
    }

    // Each pending subresource has its own single-sample color surface.
    // Restrict arrays and mip chains to lossless 32-bit color encodings.
    pub(super) fn color_level(&self, index: u32) -> Option<(TextureDesc, usize)> {
        let (Desc::Texture(t), base) = self.desc.level(index)? else {
            return None;
        };
        (t.usage == DEFAULT
            && t.samples == 1
            && (self.copy_target().is_some() || matches!(t.format, 28 | BGRA)))
        .then_some((t, base))
    }

    // SAFETY: the context holds a validated, unmapped color level.
    pub(super) unsafe fn level_pixels(&self, index: u32) -> &[u32] {
        let (t, base) = self.color_level(index).unwrap();
        unsafe { core::slice::from_raw_parts(self.bytes.add(base).cast::<u32>(), t.words()) }
    }

    // SAFETY: the context owns this unmapped subresource. No shader or
    // rasterizer can borrow pixels until resolve.
    pub(super) unsafe fn store_color(&self, index: u32, color: &[u32]) {
        let (t, base) = self.color_level(index).unwrap();
        let pixels = unsafe {
            core::slice::from_raw_parts_mut(self.bytes.add(base).cast::<u32>(), t.words())
        };
        Color8::view(t.format).unwrap().store_bgra(pixels, color);
    }

    // SAFETY: the chain owns distinct, equally sized unmapped textures.
    // Immediate-context commands are serialized and no pixel slices
    // survive present. Leave the COM identities and references in place.
    pub(super) unsafe fn rotate(back: *mut Self, next: *mut Self) {
        unsafe {
            ptr::swap(&raw mut (*back).bytes, &raw mut (*next).bytes);
            (*back).swap_color.swap(&(*next).swap_color);
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.mapped || self.refs.load(Ordering::Acquire) != 1
    }
    pub(super) unsafe fn pixels(&self) -> &[u32] {
        unsafe { core::slice::from_raw_parts(self.bytes.cast(), self.layout.size() / 4) }
    }
    // Callers validate the destination box, source pitches and disjoint
    // subresources. Client data spans the final row, excluding its padding.
    unsafe fn write_rows(&self, level: u32, area: Region, src: *const u8, pitch: u32, slice: u32) {
        if let Desc::Buffer(b) = self.desc {
            if area.left == 0 && area.right == b.bytes {
                self.pending.take();
            } else {
                if area.left % 4 == 0
                    && area.right % 4 == 0
                    && let Some(view) = self.pending.take()
                {
                    let len = (area.right - area.left) as usize;
                    let mut data = alloc::vec::Vec::new();
                    if data.try_reserve_exact(len).is_ok() {
                        // The caller validated a single buffer row. Client
                        // bytes need not be aligned for a typed word load.
                        data.extend_from_slice(unsafe { core::slice::from_raw_parts(src, len) });
                        if let Some(next) = view.stream.patch(
                            view.first,
                            b.bytes as usize / 4,
                            area.left as usize / 4,
                            alloc::sync::Arc::new(data),
                        ) {
                            self.publish_stream(next);
                            return;
                        }
                    }
                    self.pending.set(Some(view));
                }
                self.resolve_stream();
            }
        }
        let (desc, base) = self.desc.level(level).unwrap();
        let size = desc.row_bytes(area.right - area.left) as usize;
        let start = base + desc.byte_offset(area.left, area.top);
        for z in area.front..area.back {
            let from = (z - area.front) as usize * slice as usize;
            let to = start + z as usize * desc.slice_pitch() as usize;
            for row in 0..desc.rows(area.bottom - area.top) as usize {
                unsafe {
                    ptr::copy_nonoverlapping(
                        src.add(from + row * pitch as usize),
                        self.bytes.add(to + row * desc.pitch() as usize),
                        size,
                    );
                }
            }
        }
        unsafe { self.decode(level, Some(area)) };
    }
}

unsafe fn create(d: *mut Device, desc: Desc, initial: *const Data, out: *mut *mut Resource) -> i32 {
    unsafe {
        if !out.is_null() {
            out.write(ptr::null_mut());
        }
        if let Err(hr) = desc.validate(initial.as_ref(), (*d).level) {
            return hr;
        }
        if !initial.is_null() {
            for j in 0..desc.subresources() {
                let (sub, _) = desc.level(j).unwrap();
                let i = &*initial.add(j as usize);
                if i.bytes.is_null()
                    || !matches!(sub, Desc::Buffer(_) | Desc::Line(_))
                        && (i.pitch < sub.pitch()
                            || !sub.full().valid_pitches(
                                sub,
                                i.pitch,
                                if sub.depth() > 1 { i.slice } else { 0 },
                            ))
                {
                    return ARG;
                }
            }
        }
        if out.is_null() {
            return 1;
        }
        let Ok(layout) = Layout::from_size_align(desc.bytes(), 16) else {
            return MEMORY;
        };
        let bytes = alloc_zeroed(layout);
        if bytes.is_null() {
            return MEMORY;
        }
        let resource = allocate(Resource {
            table: match ((*d).api, desc) {
                (Api::Eleven, _) => RESOURCE_TABLE.as_ptr(),
                (_, Desc::Buffer(_)) => TEN_BUFFER_TABLE.as_ptr(),
                (_, Desc::Line(_) | Desc::Texture(_) | Desc::Volume(_)) => {
                    TEN_TEXTURE_TABLE.as_ptr()
                }
            },
            refs: AtomicU64::new(1),
            device: d,
            desc,
            bytes,
            layout,
            mapped: false,
            mapped_level: 0,
            priority: AtomicU32::new(0x78000000),
            filled: 0,
            pending: Default::default(),
            swap_color: Default::default(),
        });
        if resource.is_null() {
            dealloc(bytes, layout);
            return MEMORY;
        }
        if !initial.is_null() {
            for j in 0..desc.subresources() {
                let (sub, _) = desc.level(j).unwrap();
                let i = &*initial.add(j as usize);
                // Only volume subresources with multiple planes require
                // the caller to supply a slice pitch.
                let pitch = if matches!(sub, Desc::Buffer(_) | Desc::Line(_)) {
                    0
                } else {
                    i.pitch
                };
                let slice = if sub.depth() > 1 { i.slice } else { 0 };
                (*resource).write_rows(j, sub.full(), i.bytes, pitch, slice);
            }
        }
        add(d);
        out.write(resource);
        0
    }
}
pub(super) unsafe extern "system" fn buffer(
    d: *mut Device,
    b: *const BufferDesc,
    i: *const Data,
    out: *mut *mut Resource,
) -> i32 {
    if b.is_null() {
        return ARG;
    }
    unsafe { create(d, Desc::Buffer(b.read()), i, out) }
}
pub(super) unsafe extern "system" fn texture1d(
    d: *mut Device,
    t: *const Texture1DDesc,
    i: *const Data,
    out: *mut *mut Resource,
) -> i32 {
    let Some(&t) = (unsafe { t.as_ref() }) else {
        return ARG;
    };
    let mut desc = TextureDesc {
        width: t.width,
        height: 1,
        mips: t.mips,
        slices: t.slices,
        format: t.format,
        samples: 1,
        quality: 0,
        usage: t.usage,
        bind: t.bind,
        cpu: t.cpu,
        misc: t.misc,
    };
    if desc.mips == 0 {
        desc.mips = desc.full_count();
    }
    unsafe { create(d, Desc::Line(desc), i, out) }
}
pub(super) unsafe extern "system" fn texture(
    d: *mut Device,
    t: *const TextureDesc,
    i: *const Data,
    out: *mut *mut Resource,
) -> i32 {
    if t.is_null() {
        return ARG;
    }
    let mut desc = unsafe { t.read() };
    if desc.mips == 0 && desc.samples == 1 {
        desc.mips = desc.full_count();
    }
    unsafe { create(d, Desc::Texture(desc), i, out) }
}
pub(super) unsafe extern "system" fn volume(
    d: *mut Device,
    t: *const VolumeDesc,
    i: *const Data,
    out: *mut *mut Resource,
) -> i32 {
    let Some(mut desc) = (unsafe { t.as_ref().copied() }) else {
        return ARG;
    };
    if desc.mips == 0 {
        desc.mips = desc.full_count();
    }
    unsafe { create(d, Desc::Volume(desc), i, out) }
}

pub(super) unsafe extern "system" fn resource_device(r: *mut Resource, out: *mut *mut Device) {
    unsafe { owner((*r).device, out) }
}
pub(super) unsafe extern "system" fn dimension(r: *mut Resource, out: *mut u32) {
    unsafe {
        out.write(match (*r).desc {
            Desc::Buffer(_) => 1,
            Desc::Line(_) => 2,
            Desc::Texture(_) => 3,
            Desc::Volume(_) => 4,
        })
    }
}
pub(super) unsafe extern "system" fn set_priority(r: *mut Resource, value: u32) {
    unsafe { (*r).priority.store(value, Ordering::Relaxed) }
}
pub(super) unsafe extern "system" fn priority(r: *mut Resource) -> u32 {
    unsafe { (*r).priority.load(Ordering::Relaxed) }
}
pub(super) unsafe extern "system" fn description(r: *mut Resource, out: *mut c_void) {
    unsafe {
        match (*r).desc {
            Desc::Buffer(b) => out.cast::<BufferDesc>().write(b),
            Desc::Line(t) => out.cast::<Texture1DDesc>().write(Texture1DDesc {
                width: t.width,
                mips: t.mips,
                slices: t.slices,
                format: t.format,
                usage: t.usage,
                bind: t.bind,
                cpu: t.cpu,
                misc: t.misc,
            }),
            Desc::Texture(t) => out.cast::<TextureDesc>().write(t),
            Desc::Volume(t) => out.cast::<VolumeDesc>().write(t),
        }
    }
}

pub(super) unsafe fn owned(d: *mut Device, r: *mut Resource) -> bool {
    unsafe {
        if r.is_null() {
            return false;
        }
        let table = r.cast::<*const Method>().read();
        (table == RESOURCE_TABLE.as_ptr()
            || table == TEN_BUFFER_TABLE.as_ptr()
            || table == TEN_TEXTURE_TABLE.as_ptr())
            && (*r).device == d
    }
}

pub(super) unsafe extern "system" fn map(
    ctx: *mut Immediate,
    r: *mut Resource,
    index: u32,
    kind: u32,
    flags: u32,
    out: *mut Data,
) -> i32 {
    unsafe {
        let d = (*ctx).device;
        if reason(d) != 0 {
            return reason(d);
        }
        if out.is_null() || !owned(d, r) || (*r).mapped {
            return ARG;
        }
        let (usage, _, cpu) = (*r).desc.access();
        let allowed = match (usage, kind) {
            (STAGING, 1) => cpu & READ != 0,
            (STAGING, 2) => cpu & WRITE != 0,
            (STAGING, 3) => cpu == READ | WRITE,
            (DYNAMIC, 4) => true,
            _ => false,
        };
        if !allowed || flags != 0 {
            return ARG;
        }
        let Some((sub, base)) = (*r).desc.level(index) else {
            return ARG;
        };
        resolve_draws(ctx);
        if reason(d) != 0 {
            return reason(d);
        }
        if kind == 4 {
            // WRITE_DISCARD replaces all buffer contents.
            (*r).pending.take();
        } else {
            (*r).resolve_stream();
        }
        (*r).mapped_level = index;
        (*r).mapped = true;
        out.write(Data {
            bytes: (*r).bytes.add(base),
            pitch: sub.pitch(),
            slice: sub.slice_pitch(),
        });
        0
    }
}
pub(super) unsafe extern "system" fn unmap(ctx: *mut Immediate, r: *mut Resource, index: u32) {
    unsafe {
        if !owned((*ctx).device, r) || !(*r).mapped || index != (*r).mapped_level {
            fault(ctx);
        } else {
            (*r).mapped = false;
            (*r).decode(index, None);
        }
    }
}

impl Region {
    fn valid_pitches(self, desc: Desc, pitch: u32, slice: u32) -> bool {
        let rows = desc.rows(self.bottom - self.top);
        let bytes = desc.row_bytes(self.right - self.left);
        // Only the bytes through the last texel must fit in a plane.
        let plane = u64::from(rows - 1) * u64::from(pitch) + u64::from(bytes);
        let planes = self.back - self.front;
        (rows == 1 || pitch >= bytes)
            && (planes == 1 || u64::from(slice) >= plane)
            && u64::from(planes - 1) * u64::from(slice) + plane <= isize::MAX as u64
    }

    fn within(self, desc: Desc) -> bool {
        let (w, h, _) = desc.shape();
        self.left < self.right
            && self.top < self.bottom
            && self.right <= w
            && self.bottom <= h
            && self.front < self.back
            && self.back <= desc.depth()
            && (desc.block_side() == 1
                || subresource::block_bounds(
                    [self.left, self.top, self.right, self.bottom],
                    [w, h],
                ))
    }
}

pub(super) unsafe extern "system" fn update(
    ctx: *mut Immediate,
    r: *mut Resource,
    index: u32,
    area: *const Region,
    src: *const u8,
    pitch: u32,
    slice: u32,
) {
    unsafe {
        if (*ctx).state.skip_command() {
            return;
        }
        if !owned((*ctx).device, r)
            || src.is_null()
            || (*r).mapped
            || (*r).desc.access().0 != DEFAULT
        {
            return fault(ctx);
        }
        let Some((desc, _)) = (*r).desc.level(index) else {
            return fault(ctx);
        };
        let a = area.as_ref().copied().unwrap_or(desc.full());
        if desc.sampling().0 != 1
            || !a.within(desc)
            || desc.access().1 & 0x40 != 0
            || desc.access().1 == 4 && !area.is_null()
        {
            return fault(ctx);
        }
        if !a.valid_pitches(desc, pitch, slice) {
            return fault(ctx);
        }
        // Vertex and index data are already captured. Texture writes
        // and changes to pixel constants can affect pending results.
        if !matches!((*r).desc, Desc::Buffer(_)) || (*r).has_bind(4) {
            resolve_draws(ctx);
        }
        (*r).write_rows(index, a, src, pitch, slice);
    }
}

pub(super) unsafe extern "system" fn copy_region(
    ctx: *mut Immediate,
    dst: *mut Resource,
    di: u32,
    x: u32,
    y: u32,
    z: u32,
    src: *mut Resource,
    si: u32,
    area: *const Region,
) {
    unsafe {
        if (*ctx).state.skip_command() {
            return;
        }
        let d = (*ctx).device;
        if !owned(d, dst)
            || !owned(d, src)
            || dst == src && di == si
            || (*dst).mapped
            || (*src).mapped
            || (*dst).desc.access().0 == IMMUTABLE
        {
            return fault(ctx);
        }
        let Some((from, base)) = (*src).desc.level(si) else {
            return fault(ctx);
        };
        let Some((to, _)) = (*dst).desc.level(di) else {
            return fault(ctx);
        };
        // The SDK defines an empty box as a no-op on any of the three axes.
        // Leave even unsubmitted draws alone in this case.
        if area
            .as_ref()
            .is_some_and(|b| b.left >= b.right || b.top >= b.bottom || b.front >= b.back)
        {
            return;
        }
        let (width, height, format) = to.shape();
        if from.sampling() != to.sampling()
            || core::mem::discriminant(&from) != core::mem::discriminant(&to)
        {
            return fault(ctx);
        }
        // R16 and R32 share layout keys with depth. Only a depth
        // binding or multisampling requires a whole-subresource copy.
        if ((from.access().1 | to.access().1) & 0x40 != 0 || from.sampling().0 > 1)
            && (!area.is_null() || x != 0 || y != 0 || to.shape() != from.shape())
        {
            return fault(ctx);
        }
        let a = area.as_ref().copied().unwrap_or(from.full());
        if !a.within(from) || format != from.shape().2 {
            return fault(ctx);
        }
        let w = a.right - a.left;
        let h = a.bottom - a.top;
        let depth = a.back - a.front;
        if w > width
            || h > height
            || x > width - w
            || y > height - h
            || depth > to.depth()
            || z > to.depth() - depth
        {
            return fault(ctx);
        }
        if to.block_side() == 4 && !subresource::block_bounds([x, y, x + w, y + h], [width, height])
        {
            return fault(ctx);
        }
        if let Some(ok) = (*ctx).batch.copy_color(
            &(*ctx).state,
            src,
            dst,
            [si, di],
            [a.left, a.top, w, h],
            [x, y],
        ) {
            if !ok {
                fault(ctx);
            }
            return;
        }
        resolve_draws(ctx);
        if reason(d) != 0 {
            return;
        }
        if matches!(to, Desc::Buffer(_)) {
            let replaced = if w == width {
                (*dst).share_stream(&*src, a.left)
            } else {
                (*dst).merge_stream(&*src, a.left, x, w)
            };
            if replaced {
                return;
            }
        }
        (*src).resolve_stream();
        let start = (*src).bytes.add(
            base + a.front as usize * from.slice_pitch() as usize + from.byte_offset(a.left, a.top),
        );
        let dest = Region {
            left: x,
            top: y,
            front: z,
            right: x + w,
            bottom: y + h,
            back: z + depth,
        };
        (*dst).write_rows(di, dest, start, from.pitch(), from.slice_pitch());
    }
}

pub(super) unsafe extern "system" fn copy(
    ctx: *mut Immediate,
    dst: *mut Resource,
    src: *mut Resource,
) {
    unsafe {
        if (*ctx).state.skip_command() {
            return;
        }
        let d = (*ctx).device;
        if !owned(d, dst) || !owned(d, src) || !(*dst).desc.layout_matches((*src).desc) {
            return fault(ctx);
        }
        if dst == src || (*dst).mapped || (*src).mapped || (*dst).desc.access().0 == IMMUTABLE {
            return fault(ctx);
        }
        let (w, h, _) = (*src).desc.shape();
        let levels = (*src).desc.subresources();
        if levels > 1
            && (*ctx)
                .batch
                .share_levels(src, dst, levels, |index| {
                    // Matching color layouts have identical byte offsets. Never
                    // borrow the stale CPU shadow of a retained subresource.
                    let (t, offset) = (*src).color_level(index).unwrap();
                    ptr::copy_nonoverlapping(
                        (*src).bytes.add(offset),
                        (*dst).bytes.add(offset),
                        t.words() * 4,
                    );
                })
                .is_some()
        {
            return;
        }
        if levels == 1
            && let Some(ok) =
                (*ctx)
                    .batch
                    .copy_color(&(*ctx).state, src, dst, [0, 0], [0, 0, w, h], [0, 0])
        {
            if !ok {
                fault(ctx);
            }
            return;
        }
        resolve_draws(ctx);
        if reason(d) != 0 {
            return;
        }
        if (*dst).share_stream(&*src, 0) {
            return;
        }
        (*src).resolve_stream();
        (*dst).pending.take();
        ptr::copy_nonoverlapping((*src).bytes, (*dst).bytes, (*src).desc.raw_bytes());
        if let Desc::Texture(t) = (*dst).desc
            && t.decoded()
        {
            for index in 0..(*dst).desc.subresources() {
                (*dst).decode(index, None)
            }
        }
    }
}
