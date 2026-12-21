//! Buffer and texture views pin their resource across binding and presentation.
use super::*;

const RGBA32_FLOAT: u32 = 2;
const VIEW: Guid = guid(0x839d1216_bb2e_412b_b7f4_a9dbebe08ed1);
const SRV: Guid = guid(0xb0e06fe0_8192_4e1a_b1ca_36d7414710b2);
const DSV: Guid = guid(0x9fdac92a_1876_48c3_afad_25b94f84a9b6);
const UAV: Guid = guid(0x28acf509_7f5c_48f6_8611_f316010a6380);
const RTV: Guid = guid(0xdfdba067_0b8d_4865_875b_d7b4516cc164);

#[repr(C)]
pub(in crate::dxgi::d3d11) struct ViewDesc {
    format: u32,
    dimension: u32,
    mip: u32,
    slices: [u32; 2],
}
#[repr(C)]
struct UnorderedDesc {
    format: u32,
    dimension: u32,
    first: u32,
    count: u32,
    flags: u32,
}
#[repr(C)]
struct ShaderDesc {
    format: u32,
    dimension: u32,
    first: u32,
    levels: u32,
    reserved: [u32; 2],
}
#[repr(C)]
struct DepthDesc {
    format: u32,
    dimension: u32,
    flags: u32,
    mip: u32,
    reserved: [u32; 2],
}
const _: () = {
    assert!(size_of::<ViewDesc>() == 20 && core::mem::offset_of!(ViewDesc, slices) == 12);
    assert!(size_of::<UnorderedDesc>() == 20 && core::mem::offset_of!(UnorderedDesc, flags) == 16);
    assert!(size_of::<ShaderDesc>() == 24 && core::mem::offset_of!(ShaderDesc, levels) == 12);
    assert!(core::mem::offset_of!(ShaderDesc, reserved) == 16);
    assert!(size_of::<DepthDesc>() == 24 && core::mem::offset_of!(DepthDesc, mip) == 12);
    assert!(core::mem::offset_of!(ViewDesc, mip) == 8);
};

#[derive(Clone, Copy)]
pub(in crate::dxgi::d3d11) struct TextureSource<'a> {
    pub desc: TextureDesc,
    pub stride: usize,
    base: *const u32,
    len: usize,
    _view: core::marker::PhantomData<&'a View>,
}

impl<'a> TextureSource<'a> {
    pub(in crate::dxgi::d3d11) fn pixels(self, slice: usize) -> &'a [u32] {
        assert!(slice < self.desc.slices as usize);
        // The draw pins the view and excludes overlapping writes. Only
        // borrow this slice's visible chain. Hidden mips between slices
        // may be active targets, even for an SRV spanning the whole array.
        unsafe { core::slice::from_raw_parts(self.base.add(slice * self.stride), self.len) }
    }
}

#[repr(C)]
pub(in crate::dxgi::d3d11) struct View {
    table: *const Method,
    refs: AtomicU64,
    pub(in crate::dxgi::d3d11) resource: *mut Resource,
    pub(in crate::dxgi::d3d11) kind: u32,
    pub(in crate::dxgi::d3d11) first: u32,
    pub(in crate::dxgi::d3d11) count: u32,
    format: u32,
    // Preserve the array dimension even when a view exposes one slice.
    slices: Option<[u32; 2]>,
}

impl Interface for View {
    unsafe fn refs(this: *mut Self) -> *const AtomicU64 {
        unsafe { &raw const (*this).refs }
    }
    unsafe fn supports(this: *mut Self, id: Guid) -> bool {
        let obj = unsafe { &*this };
        if unsafe { (*(*obj.resource).device).api != Api::Eleven } {
            const VIEW10: Guid = guid(0xc902b03f_60a7_49ba_9936_2a3ab37a7e33);
            const RTV10: Guid = guid(0x9b7e4c08_342c_4106_a19f_4f2704f689f0);
            const SRV10: Guid = guid(0x9b7e4c07_342c_4106_a19f_4f2704f689f0);
            const SRV10_1: Guid = guid(0x9b7e4c87_342c_4106_a19f_4f2704f689f0);
            const DSV10: Guid = guid(0x9b7e4c09_342c_4106_a19f_4f2704f689f0);
            return matches!(id, TEN_CHILD | VIEW10)
                || match obj.kind {
                    32 => id == RTV10,
                    8 => matches!(id, SRV10 | SRV10_1),
                    64 => id == DSV10,
                    _ => false,
                };
        }
        matches!(id, CHILD | VIEW)
            || id
                == match obj.kind {
                    8 => SRV,
                    64 => DSV,
                    128 => UAV,
                    _ => RTV,
                }
    }
    unsafe fn device(this: *mut Self) -> *mut Device {
        unsafe { (*(*this).resource).device }
    }
    unsafe fn destroy(this: *mut Self) {
        unsafe {
            unpin((*this).resource);
            dealloc(this.cast(), Layout::new::<Self>());
        }
    }
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn create_view<const KIND: u32>(
    d: *mut Device,
    r: *mut Resource,
    desc: *const c_void,
    out: *mut *mut View,
) -> i32 {
    unsafe {
        if !out.is_null() {
            out.write(ptr::null_mut());
        }
        if !owned(d, r) {
            return ARG;
        }
        let mut slices = None;
        let (first, count, format) = match (*r).desc {
            Desc::Buffer(b)
                if KIND == 8
                    && matches!(b.misc, 0 | 0x20)
                    && !desc.is_null()
                    && (*desc.cast::<ShaderDesc>()).format == RGBA32_FLOAT =>
            {
                // A raw-capable allocation may also have an ordinary typed
                // view. Its elements count float4 records, not raw words.
                let v = &*desc.cast::<ShaderDesc>();
                let elements = b.bytes / 16;
                if b.bind & KIND == 0
                    || v.dimension != 1
                    || v.first >= elements
                    || v.levels == 0
                    || v.levels > elements - v.first
                {
                    return ARG;
                }
                (v.first, v.levels, RGBA32_FLOAT)
            }
            Desc::Buffer(b) => {
                if !matches!(KIND, 8 | 128) || b.bind & KIND == 0 || !matches!(b.misc, 0x20 | 0x40)
                {
                    return ARG;
                }
                let raw = b.misc == 0x20;
                let format = if raw { R32_TYPELESS } else { 0 };
                let elements = b.bytes / if raw { 4 } else { b.stride };
                let (first, count) = if desc.is_null() {
                    if raw {
                        return UNSUPPORTED;
                    }
                    (0, elements)
                } else if KIND == 8 {
                    let v = &*desc.cast::<ShaderDesc>();
                    if v.format != format
                        || v.dimension != (if raw { 11 } else { 1 })
                        || raw && v.reserved[0] != 1
                    {
                        return ARG;
                    }
                    (v.first, v.levels)
                } else {
                    let v = &*desc.cast::<UnorderedDesc>();
                    if v.format != format || v.dimension != 1 {
                        return ARG;
                    }
                    if v.flags != u32::from(raw) {
                        return UNSUPPORTED;
                    }
                    (v.first, v.count)
                };
                // For raw views FirstElement is in words. CS 4.x raw UAVs start on a
                // 256-byte boundary, raw SRVs on a 16-byte boundary.
                let alignment = if KIND == 128 { 64 } else { 4 };
                if first >= elements
                    || count == 0
                    || count > elements - first
                    || raw && first % alignment != 0
                {
                    return ARG;
                }
                (first, count, format)
            }
            Desc::Texture(t) => {
                if t.bind & KIND == 0 {
                    return ARG;
                }
                if t.slices > 1 {
                    slices = Some([0, t.slices]);
                }
                let mut first = 0;
                let mut count = if KIND == 8 { t.mips } else { 1 };
                let requested = if desc.is_null() {
                    0
                } else {
                    desc.cast::<u32>().read()
                };
                let Some(format) = view_format(t.format, requested) else {
                    return ARG;
                };
                if matches!(format, D32 | D24S8) != (KIND == 64) || depth_read(format) && KIND != 8
                {
                    return ARG;
                }
                if !desc.is_null() {
                    let valid = if t.samples > 1 {
                        // TEXTURE2DMS has no mip field. The otherwise unused
                        // union storage need not be initialized by the caller.
                        match KIND {
                            8 => (*desc.cast::<ShaderDesc>()).dimension == 6,
                            32 => (*desc.cast::<ViewDesc>()).dimension == 6,
                            64 if (*r).table == TEN_TEXTURE_TABLE.as_ptr() => {
                                (*desc.cast::<ViewDesc>()).dimension == 5
                            }
                            64 => {
                                let v = &*desc.cast::<DepthDesc>();
                                v.dimension == 5 && v.flags == 0
                            }
                            _ => false,
                        }
                    } else {
                        match KIND {
                            8 => {
                                let v = &*desc.cast::<ShaderDesc>();
                                first = v.first;
                                count = if v.levels == u32::MAX {
                                    t.mips.saturating_sub(first)
                                } else {
                                    v.levels
                                };
                                if v.dimension == 5 {
                                    slices = subresource::slices(v.reserved, t.slices);
                                    if slices.is_none() {
                                        return ARG;
                                    }
                                } else if v.dimension != 4 || t.slices != 1 {
                                    return ARG;
                                }
                                first < t.mips && count > 0 && count <= t.mips - first
                            }
                            64 => {
                                if (*r).table == TEN_TEXTURE_TABLE.as_ptr() {
                                    // D3D10 has the same 20-byte layout as an RTV.
                                    // There is no flags word before the mip.
                                    let v = &*desc.cast::<ViewDesc>();
                                    v.dimension == 3 && v.mip == 0
                                } else {
                                    let v = &*desc.cast::<DepthDesc>();
                                    v.dimension == 3 && v.flags == 0 && v.mip == 0
                                }
                            }
                            _ => {
                                let v = &*desc.cast::<ViewDesc>();
                                first = v.mip;
                                if v.dimension == 5 {
                                    slices = subresource::slices(v.slices, t.slices);
                                    if slices.is_none() {
                                        return ARG;
                                    }
                                } else if v.dimension != 4 || t.slices != 1 {
                                    return ARG;
                                }
                                first < t.mips
                            }
                        }
                    };
                    if !valid {
                        return ARG;
                    }
                }
                (first, count, format)
            }
        };
        if out.is_null() {
            return 1;
        }
        let view = allocate(View {
            table: VIEW_TABLE.as_ptr(),
            refs: AtomicU64::new(1),
            resource: r,
            kind: KIND,
            first,
            count,
            format,
            slices,
        });
        if view.is_null() {
            return MEMORY;
        }
        add(d);
        pin(r);
        out.write(view);
    }
    0
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn view_device(
    v: *mut View,
    out: *mut *mut Device,
) {
    unsafe { resource_device((*v).resource, out) }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn view_resource(
    v: *mut View,
    out: *mut *mut Resource,
) {
    if !out.is_null() {
        unsafe {
            let r = (*v).resource;
            add(r);
            out.write(r);
        }
    }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn view_desc(v: *mut View, out: *mut c_void) {
    if !out.is_null() {
        unsafe {
            let format = (*v).format;
            if (*v).kind == 128 {
                return out.cast::<UnorderedDesc>().write(UnorderedDesc {
                    format,
                    dimension: 1,
                    first: (*v).first,
                    count: (*v).count,
                    flags: u32::from((*v).raw()),
                });
            }
            let multi = (*(*v).resource).desc.sampling().0 > 1;
            if (*v).kind == 8 {
                return out.cast::<ShaderDesc>().write(ShaderDesc {
                    format,
                    dimension: if multi {
                        6
                    } else if (*v).raw() {
                        11
                    } else if (*v).is_buffer() {
                        1
                    } else if (*v).slices.is_some() {
                        5
                    } else {
                        4
                    },
                    first: (*v).first,
                    levels: if multi { 0 } else { (*v).count },
                    reserved: (*v).slices.unwrap_or([u32::from((*v).raw()), 0]),
                });
            }
            if (*v).kind == 64 {
                if (*(*v).resource).table == TEN_TEXTURE_TABLE.as_ptr() {
                    return out.cast::<ViewDesc>().write(ViewDesc {
                        format,
                        dimension: if multi { 5 } else { 3 },
                        mip: 0,
                        slices: [0; 2],
                    });
                }
                return out.cast::<DepthDesc>().write(DepthDesc {
                    format,
                    dimension: if multi { 5 } else { 3 },
                    flags: 0,
                    mip: 0,
                    reserved: [0; 2],
                });
            }
            out.cast::<ViewDesc>().write(ViewDesc {
                format: (*v).format,
                dimension: if multi {
                    6
                } else if (*v).is_array() {
                    5
                } else {
                    4
                },
                mip: (*v).first,
                slices: (*v).slices.unwrap_or([0; 2]),
            });
        }
    }
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn clear_view(
    ctx: *mut Immediate,
    v: *mut View,
    color: *const [f32; 4],
) {
    unsafe {
        if (*ctx).state.skip_command() {
            return;
        }
        if v.is_null() || color.is_null() || v.cast::<*const Method>().read() != VIEW_TABLE.as_ptr()
        {
            return fault(ctx);
        }
        let r = (*v).resource;
        if (*v).kind != 32 || !owned((*ctx).device, r) || (*r).mapped {
            return fault(ctx);
        }
        let pixel = pack(color.read(), (*v).format);
        if (*ctx).batch.defer_color(&(*ctx).state, v, pixel) {
            return;
        }
        resolve_draws(ctx);
        let Some((desc, data, _, stride)) = (*v).range() else {
            return fault(ctx);
        };
        // At feature level 10_1 the clear covers all slices in this view.
        for slice in 0..desc.slices as usize {
            let at = data.add(slice * stride);
            let pixels = core::slice::from_raw_parts_mut(at, desc.words());
            pixels.fill(pixel);
        }
    }
}

pub(in crate::dxgi::d3d11) fn pack(color: [f32; 4], format: u32) -> u32 {
    let mut bytes = color.map(|value| {
        let scaled = value.clamp(0.0, 1.0) * 255.0;
        let low = scaled as u8;
        let fraction = scaled - f32::from(low);
        low + u8::from(fraction > 0.5 || fraction == 0.5 && low & 1 != 0)
    });
    if srgb(format) {
        for i in 0..3 {
            bytes[i] = deados_softgl::srgb::encode(color[i]);
        }
    }
    if linear_format(format) == BGRA {
        bytes.swap(0, 2);
    }
    u32::from_le_bytes(bytes)
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn clear_depth(
    ctx: *mut Immediate,
    v: *mut View,
    flags: u32,
    depth: f32,
    stencil: u8,
) {
    unsafe {
        if (*ctx).state.skip_command() {
            return;
        }
        if flags == 0
            || flags & !3 != 0
            || v.is_null()
            || v.cast::<*const Method>().read() != VIEW_TABLE.as_ptr()
            || (*v).kind != 64
            || !owned((*ctx).device, (*v).resource)
        {
            return fault(ctx);
        }
        if flags & 1 != 0 {
            if (*ctx).batch.clear_depth(&(*ctx).state, v).is_none() {
                return fault(ctx);
            }
        } else {
            resolve_draws(ctx);
        }
        let Some((desc, pixels)) = (*v).target() else {
            return fault(ctx);
        };
        let depth = depth.clamp(0., 1.);
        if desc.format == D32 {
            if flags & 1 != 0 {
                pixels.fill(depth.to_bits());
            }
        } else {
            let value = depth24(depth) | (stencil as u32) << 24;
            let mask = match flags {
                1 => 0xffffff,
                2 => 0xff000000,
                _ => u32::MAX,
            };
            if flags == 3 {
                pixels.fill(value);
            } else {
                for p in pixels {
                    *p = (*p & !mask) | (value & mask);
                }
            }
        }
    }
}

pub(in crate::dxgi::d3d11) fn depth24(z: f32) -> u32 {
    let scaled = f64::from(z.clamp(0., 1.)) * 16777215.;
    let n = scaled as u32;
    let f = scaled - f64::from(n);
    n + u32::from(f > 0.5 || f == 0.5 && n & 1 != 0)
}

impl View {
    pub(in crate::dxgi::d3d11) fn overlaps(&self, other: &Self) -> bool {
        self.resource == other.resource
            && subresource::overlap(
                [self.first, self.count],
                self.slices.unwrap_or([0, 1]),
                [other.first, other.count],
                other.slices.unwrap_or([0, 1]),
            )
    }

    pub(in crate::dxgi::d3d11) fn raw(&self) -> bool {
        self.format == R32_TYPELESS
    }

    pub(in crate::dxgi::d3d11) fn is_buffer(&self) -> bool {
        matches!(unsafe { (*self.resource).desc }, Desc::Buffer(_))
    }

    pub(in crate::dxgi::d3d11) fn float4_buffer(&self) -> bool {
        self.format == RGBA32_FLOAT && self.is_buffer()
    }

    // The pinned allocation is 16-byte aligned, and each validated record
    // spans exactly 16 bytes. The caller must exclude writes during the draw.
    pub(in crate::dxgi::d3d11) unsafe fn vectors(&self) -> Option<&[[f32; 4]]> {
        if !self.float4_buffer() {
            return None;
        }
        let bytes = unsafe { (*self.resource).buffer_bytes()? };
        let start = self.first as usize * 16;
        let len = self.count as usize;
        let data = bytes.get(start..start + len * 16)?;
        Some(unsafe { core::slice::from_raw_parts(data.as_ptr().cast(), len) })
    }

    // A raw declaration has stride zero. Its view counts individual
    // words. Structured views count whole records of the declared stride.
    pub(in crate::dxgi::d3d11) fn words(&self, stride: u8) -> Option<(*mut u32, usize)> {
        let r = unsafe { &*self.resource };
        let Desc::Buffer(b) = r.desc else {
            return None;
        };
        if r.mapped || b.stride != u32::from(stride) * 4 || self.raw() != (stride == 0) {
            return None;
        }
        let words = stride.max(1) as usize;
        let first = self.first as usize * words;
        let len = self.count as usize * words;
        if first + len > r.layout.size() / 4 {
            return None;
        }
        // The view pins the aligned allocation. Dispatch verifies disjointness.
        Some((unsafe { r.bytes.cast::<u32>().add(first) }, len))
    }

    // Base of the first visible mip, visible pixels per slice (including
    // alignment padding) and distance between corresponding array mips.
    fn range(&self) -> Option<(TextureDesc, *mut u32, usize, usize)> {
        unsafe {
            let r = &*self.resource;
            let Desc::Texture(t) = r.desc else {
                return None;
            };
            if r.mapped {
                return None;
            }
            let mut sub = t.level(self.first);
            sub.mips = self.count;
            sub.format = self.format;
            let [first_slice, slices] = self.slices.unwrap_or([0, 1]);
            sub.slices = slices;
            let stride = if self.is_array() {
                t.offset_pixels(t.mips)
            } else {
                0
            };
            let start = first_slice as usize * stride + t.offset_pixels(self.first);
            let len = sub.offset_pixels(sub.mips);
            let pixels = if t.decoded() {
                r.bytes.add(r.desc.raw_bytes())
            } else {
                r.bytes
            };
            Some((sub, pixels.cast::<u32>().add(start), len, stride))
        }
    }
    pub(in crate::dxgi::d3d11) fn texture(&self) -> Option<TextureDesc> {
        Some(self.range()?.0)
    }
    pub(in crate::dxgi::d3d11) fn is_array(&self) -> bool {
        self.slices.is_some()
    }
    pub(in crate::dxgi::d3d11) unsafe fn source(&self) -> Option<TextureSource<'_>> {
        let (desc, data, len, stride) = self.range()?;
        Some(TextureSource {
            desc,
            stride,
            base: data,
            len,
            _view: core::marker::PhantomData,
        })
    }
    // SAFETY: the context owns exclusive write access to the selected
    // subresource. The view and its reference count can still be shared.
    pub(in crate::dxgi::d3d11) unsafe fn target(&self) -> Option<(TextureDesc, &mut [u32])> {
        // Supported shaders have no renderTargetArrayIndex output.
        // Rasterization therefore writes only the first visible slice.
        let (desc, data, _, _) = self.range()?;
        Some((desc, unsafe {
            core::slice::from_raw_parts_mut(data, desc.words())
        }))
    }
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn generate(ctx: *mut Immediate, v: *mut View) {
    unsafe {
        if v.is_null()
            || v.cast::<*const Method>().read() != VIEW_TABLE.as_ptr()
            || (*v).kind != 8
            || !owned((*ctx).device, (*v).resource)
        {
            return fault(ctx);
        }
        resolve_draws(ctx);
        let Some((t, data, len, stride)) = (*v).range() else {
            return fault(ctx);
        };
        if t.misc & 1 == 0 {
            return fault(ctx);
        }
        // The view starts at its first visible level and slice. Use the
        // resource stride to skip any hidden levels between slices.
        for slice in 0..t.slices as usize {
            let pixels = core::slice::from_raw_parts_mut(data.add(slice * stride), len);
            for level in 1..t.mips {
                let from = t.level(level - 1);
                let to = t.level(level);
                let start = t.offset_pixels(level - 1);
                let dest = t.offset_pixels(level);
                let (before, after) = pixels.split_at_mut(dest);
                if (*ctx)
                    .coverage
                    .reduce(
                        [from.width as usize, from.height as usize],
                        &before[start..start + (from.width * from.height) as usize],
                        &mut after[..(to.width * to.height) as usize],
                        if srgb(t.format) {
                            deados_softgl::MipFilter::SrgbEven
                        } else {
                            deados_softgl::MipFilter::LinearEven
                        },
                    )
                    .is_none()
                {
                    return fault(ctx);
                }
            }
        }
    }
}
