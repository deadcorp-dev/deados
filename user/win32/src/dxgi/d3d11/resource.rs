use super::*;
mod blocks;
mod color;
pub(super) mod float;
mod multisample;
pub(super) mod packed;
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
use alloc::alloc::alloc_zeroed;
pub(super) use view::*;

const RESOURCE: Guid = guid(0xdc8e63f3_d12b_4952_b47b_5e45026a862d);
const BUFFER: Guid = guid(0x48570b85_d1ee_4fcd_a250_eb350722b037);
const TEXTURE: Guid = guid(0x6f15aaf2_d208_4e89_9ab4_489535d34f9c);
const RGBA16_TYPELESS: u32 = 9;
pub(super) const RGBA16_FLOAT: u32 = 10;
const RGBA16_UNORM: u32 = 11;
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
    assert!(size_of::<TextureDesc>() == 44 && core::mem::offset_of!(TextureDesc, usage) == 28);
    assert!(core::mem::offset_of!(TextureDesc, samples) == 20);
    assert!(core::mem::offset_of!(TextureDesc, quality) == 24);
    assert!(core::mem::offset_of!(TextureDesc, slices) == 12);
    assert!(size_of::<Data>() == 16 && core::mem::offset_of!(Data, pitch) == 8);
    assert!(size_of::<Region>() == 24);
};

#[derive(Clone, Copy)]
enum Desc {
    Buffer(BufferDesc),
    Texture(TextureDesc),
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

    fn words(self) -> usize {
        (self.sample_count() * self.sample_bytes() as usize).div_ceil(4)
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
            Self::Buffer(_) => (1, 0),
            Self::Texture(t) => (t.samples, t.quality),
        }
    }

    fn subresources(self) -> u32 {
        match self {
            Self::Texture(t) => t.mips * t.slices,
            _ => 1,
        }
    }
    fn level(self, index: u32) -> Option<(Self, usize)> {
        if index >= self.subresources() {
            return None;
        }
        Some(match self {
            Self::Buffer(_) => (self, 0),
            Self::Texture(t) => {
                // D3D11CalcSubresource orders complete mip chains by slice.
                let mip = index % t.mips;
                let slice = index / t.mips;
                let base = slice as usize * t.offset_bytes(t.mips) + t.offset_bytes(mip);
                (Self::Texture(t.level(mip)), base)
            }
        })
    }
    fn layout_matches(self, other: Self) -> bool {
        self.shape() == other.shape()
            && self.sampling() == other.sampling()
            && match (self, other) {
                (Self::Texture(a), Self::Texture(b)) => a.mips == b.mips && a.slices == b.slices,
                (Self::Buffer(_), Self::Buffer(_)) => true,
                _ => false,
            }
    }

    fn shape(self) -> (u32, u32, u32) {
        match self {
            Self::Buffer(b) => (b.bytes, 1, 0),
            Self::Texture(t) => (t.width, t.height, linear_format(t.format)),
        }
    }
    fn access(self) -> (u32, u32, u32) {
        match self {
            Self::Buffer(b) => (b.usage, b.bind, b.cpu),
            Self::Texture(t) => (t.usage, t.bind, t.cpu),
        }
    }
    fn unit(self) -> u32 {
        match self {
            Self::Buffer(_) => 1,
            Self::Texture(t) => blocks::compression(t.format)
                .map_or_else(|| t.sample_bytes() * t.samples, |fmt| fmt.bytes() as u32),
        }
    }
    fn pitch(self) -> u32 {
        self.row_bytes(self.shape().0)
    }
    fn full(self) -> Region {
        let (right, bottom, _) = self.shape();
        Region {
            left: 0,
            top: 0,
            front: 0,
            right,
            bottom,
            back: 1,
        }
    }
    fn validate(self, initial: Option<&Data>, feature_level: u32) -> Result<(), i32> {
        let (usage, bind, cpu) = self.access();
        match self {
            Self::Buffer(b) => {
                if b.bytes == 0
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
            Self::Texture(t) => {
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
                if (depth || family == D24S8) && bind & !0x48 != 0
                    || depth && (!depth_format(family) || usage != DEFAULT || initial.is_some())
                    || depth_format(t.format) && !depth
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
                    || (t.mips > 1 || t.slices > 1) && usage == DYNAMIC
                    || self.bytes() > 512 << 20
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
        if !valid
            || initial.is_some_and(|i| {
                i.bytes.is_null() || matches!(self, Self::Texture(_)) && i.pitch < self.pitch()
            })
        {
            return Err(ARG);
        }
        Ok(())
    }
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
                    Desc::Texture(_) => TEXTURE,
                }
    }
    unsafe fn device(this: *mut Self) -> *mut Device {
        unsafe { (*this).device }
    }
    unsafe fn destroy(this: *mut Self) {
        unsafe {
            dealloc((*this).bytes, (*this).layout);
            dealloc(this.cast(), Layout::new::<Self>());
        }
    }
}

impl Resource {
    pub(super) fn has_bind(&self, flag: u32) -> bool {
        matches!(self.desc,Desc::Buffer(b) if b.bind & flag != 0)
    }
    pub(super) unsafe fn buffer_bytes(&self) -> Option<&[u8]> {
        if self.mapped || !matches!(self.desc, Desc::Buffer(_)) {
            return None;
        }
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
            let bytes = core::slice::from_raw_parts_mut((*r).bytes, (*r).layout.size());
            Some((bytes, &mut (*r).filled))
        }
    }
    pub(super) fn busy(&self) -> bool {
        self.mapped || self.refs.load(Ordering::Acquire) != 1
    }
    pub(super) unsafe fn pixels(&self) -> &[u32] {
        unsafe { core::slice::from_raw_parts(self.bytes.cast(), self.layout.size() / 4) }
    }
    // Callers check that both rectangles are in range and do not alias.
    unsafe fn write_rows(
        &self,
        level: u32,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        src: *const u8,
        pitch: u32,
    ) {
        let (desc, base) = self.desc.level(level).unwrap();
        let size = desc.row_bytes(w) as usize;
        let start = desc.byte_offset(x, y);
        for row in 0..desc.rows(h) {
            let offset = start + (row * desc.pitch()) as usize;
            unsafe {
                ptr::copy_nonoverlapping(
                    src.add(row as usize * pitch as usize),
                    self.bytes.add(base + offset),
                    size,
                );
            }
        }
        unsafe {
            self.decode(
                level,
                Some(Region {
                    left: x,
                    top: y,
                    front: 0,
                    right: x + w,
                    bottom: y + h,
                    back: 1,
                }),
            )
        };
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
            for j in 1..desc.subresources() {
                let (sub, _) = desc.level(j).unwrap();
                let i = &*initial.add(j as usize);
                if i.bytes.is_null() || i.pitch < sub.pitch() {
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
                (_, Desc::Texture(_)) => TEN_TEXTURE_TABLE.as_ptr(),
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
        });
        if resource.is_null() {
            dealloc(bytes, layout);
            return MEMORY;
        }
        if !initial.is_null() {
            for j in 0..desc.subresources() {
                let (sub, _) = desc.level(j).unwrap();
                let (w, h, _) = sub.shape();
                let i = &*initial.add(j as usize);
                (*resource).write_rows(j, 0, 0, w, h, i.bytes, i.pitch);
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
pub(super) unsafe extern "system" fn resource_device(r: *mut Resource, out: *mut *mut Device) {
    unsafe { owner((*r).device, out) }
}
pub(super) unsafe extern "system" fn dimension(r: *mut Resource, out: *mut u32) {
    unsafe {
        out.write(match (*r).desc {
            Desc::Buffer(_) => 1,
            Desc::Texture(_) => 3,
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
            Desc::Texture(t) => out.cast::<TextureDesc>().write(t),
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
        (*r).mapped_level = index;
        (*r).mapped = true;
        out.write(Data {
            bytes: (*r).bytes.add(base),
            pitch: sub.pitch(),
            slice: sub.pitch() * sub.rows(sub.shape().1),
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
    fn within(self, desc: Desc) -> bool {
        let (w, h, _) = desc.shape();
        self.left < self.right
            && self.top < self.bottom
            && self.right <= w
            && self.bottom <= h
            && self.front == 0
            && self.back == 1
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
    _: u32,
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
        let w = a.right - a.left;
        let h = a.bottom - a.top;
        if desc.rows(h) > 1 && pitch < desc.row_bytes(w) {
            return fault(ctx);
        }
        // Vertex and index data are already captured. Texture writes
        // and changes to pixel constants can affect pending results.
        if matches!((*r).desc, Desc::Texture(_)) || (*r).has_bind(4) {
            resolve_draws(ctx);
        }
        (*r).write_rows(index, a.left, a.top, w, h, src, pitch);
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
        if z != 0
            || !owned(d, dst)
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
        let (width, height, format) = to.shape();
        if from.sampling() != to.sampling() {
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
        if w > width || h > height || x > width - w || y > height - h {
            return fault(ctx);
        }
        if to.block_side() == 4 && !subresource::block_bounds([x, y, x + w, y + h], [width, height])
        {
            return fault(ctx);
        }
        resolve_draws(ctx);
        let start = (*src).bytes.add(base + from.byte_offset(a.left, a.top));
        (*dst).write_rows(di, x, y, w, h, start, from.pitch());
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
        resolve_draws(ctx);
        // The raw layouts match even if only one allocation has a decoded chain.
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
