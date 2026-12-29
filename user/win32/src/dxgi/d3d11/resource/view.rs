//! Buffer and texture views pin their resource across binding and presentation.
use super::super::program::TextureKind;
use super::super::program::vertex::{Format, ShaderBuffer};
use super::*;

const VIEW: Guid = guid(0x839d1216_bb2e_412b_b7f4_a9dbebe08ed1);
const SRV: Guid = guid(0xb0e06fe0_8192_4e1a_b1ca_36d7414710b2);
const DSV: Guid = guid(0x9fdac92a_1876_48c3_afad_25b94f84a9b6);
const UAV: Guid = guid(0x28acf509_7f5c_48f6_8611_f316010a6380);
const RTV: Guid = guid(0xdfdba067_0b8d_4865_875b_d7b4516cc164);
// Texture3D has the same dimension value in both SRV and RTV descriptors.
const TEXTURE3D: u32 = 8;
const SRV_CUBE: u32 = 9;
const SRV_CUBE_ARRAY: u32 = 10;

#[repr(C)]
pub(in crate::dxgi::d3d11) struct ViewDesc {
    format: u32,
    dimension: u32,
    range: [u32; 3],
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
    range: [u32; 3],
}
const _: () = {
    assert!(size_of::<ViewDesc>() == 20 && core::mem::offset_of!(ViewDesc, range) == 8);
    assert!(size_of::<UnorderedDesc>() == 20 && core::mem::offset_of!(UnorderedDesc, flags) == 16);
    assert!(size_of::<ShaderDesc>() == 24 && core::mem::offset_of!(ShaderDesc, levels) == 12);
    assert!(core::mem::offset_of!(ShaderDesc, reserved) == 16);
    assert!(size_of::<DepthDesc>() == 24 && core::mem::offset_of!(DepthDesc, range) == 12);
    assert!(core::mem::offset_of!(ShaderDesc, first) == 8);
};

// The depth dimension enum starts one earlier than the color and shader
// enums. Each has three pairs of single and array views, in the order
// Texture1D, Texture2D and Texture2DMS.
fn texture_dimension(kind: u32, line: bool, multi: bool, array: bool) -> u32 {
    let base = if kind == 64 { 1 } else { 2 };
    base + 2 * (u32::from(!line) + u32::from(multi)) + u32::from(array)
}

// Read only fields of the selected union member. In particular a plain
// TEXTURE2DMS view doesn't require any initialized words in the union.
unsafe fn texture_range(
    desc: *const c_void,
    kind: u32,
    device: &Device,
    t: TextureDesc,
    line: bool,
) -> Option<(u32, u32, Option<[u32; 2]>, TextureKind)> {
    let multi = t.samples > 1;
    unsafe {
        // D3D10 DSVs share the RTV header. Only D3D11 DSVs insert Flags.
        let (dimension, data) = if kind == 64 && device.api == Api::Eleven {
            let v = desc.cast::<DepthDesc>();
            if (*v).flags != 0 {
                return None;
            }
            ((*v).dimension, (&raw const (*v).range).cast::<u32>())
        } else if kind == 8 {
            let v = desc.cast::<ShaderDesc>();
            ((*v).dimension, &raw const (*v).first)
        } else {
            let v = desc.cast::<ViewDesc>();
            ((*v).dimension, (&raw const (*v).range).cast::<u32>())
        };
        if kind == 8 && t.cube() && matches!(dimension, SRV_CUBE | SRV_CUBE_ARRAY) {
            let [first, count] = subresource::slices(data.cast::<[u32; 2]>().read(), t.mips)?;
            if dimension == SRV_CUBE {
                return Some((first, count, Some([0, 6]), TextureKind::Cube));
            }
            if device.level < 0xa100 {
                return None;
            }
            let faces = subresource::cube_faces(data.add(2).cast::<[u32; 2]>().read(), t.slices)?;
            return Some((first, count, Some(faces), TextureKind::CubeArray));
        }
        let array = dimension == texture_dimension(kind, line, multi, true);
        if !array && dimension != texture_dimension(kind, line, multi, false) {
            return None;
        }
        let ([first, count], start) = if multi {
            ([0, 1], 0)
        } else if kind == 8 {
            (
                subresource::slices(data.cast::<[u32; 2]>().read(), t.mips)?,
                2,
            )
        } else {
            let mip = data.read();
            if mip >= t.mips {
                return None;
            }
            ([mip, 1], 1)
        };
        let slices = if array {
            let range = data.add(start).cast::<[u32; 2]>().read();
            Some(subresource::slices(range, t.slices)?)
        } else {
            None
        };
        Some((first, count, slices, TextureKind::planar(line, array)))
    }
}

#[derive(Clone, Copy)]
pub(in crate::dxgi::d3d11) struct TextureSource<'a> {
    pub desc: TextureDesc,
    pub stride: usize,
    pub depth: u32,
    pub kind: TextureKind,
    base: *const u32,
    len: usize,
    _view: core::marker::PhantomData<&'a View>,
}

impl<'a> TextureSource<'a> {
    pub(in crate::dxgi::d3d11) fn planar(desc: TextureDesc, pixels: &'a [u32], line: bool) -> Self {
        // A D3D12 view borrows the visible levels of one 1D or 2D texture.
        // A decoded block occupies one word per logical texel. Keep the
        // typed format to select the channel representation in the shader.
        assert!(
            (flat_color_bytes(desc.format).is_some() || Compression::typed(desc.format).is_some())
                && (1..=15).contains(&desc.mips)
                && desc.slices == 1
                && (!line || desc.height == 1)
                && desc.samples == 1
                && desc.offset_words(desc.mips - 1) + desc.level(desc.mips - 1).words()
                    == pixels.len()
        );
        Self {
            desc,
            stride: pixels.len(),
            depth: 1,
            kind: TextureKind::planar(line, false),
            base: pixels.as_ptr(),
            len: pixels.len(),
            _view: core::marker::PhantomData,
        }
    }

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
    // Array slices, or the W range within one mip for a volume RTV.
    slices: Option<[u32; 2]>,
    pub(in crate::dxgi::d3d11) texture_kind: TextureKind,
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
        let mut texture_kind = TextureKind::Flat;
        let (first, count, format) = match (*r).desc {
            Desc::Buffer(b)
                if KIND == 8
                    && matches!(b.misc, 0 | 0x20)
                    && !desc.is_null()
                    && (*desc.cast::<ShaderDesc>()).dimension == 1 =>
            {
                // Raw-capable allocations also allow ordinary typed SRVs.
                // Both FirstElement and NumElements use the view's format.
                let v = &*desc.cast::<ShaderDesc>();
                if b.bind & KIND == 0
                    || legacy_bgr((*d).api, v.format)
                    || Format::from_dxgi(v.format)
                        .and_then(|f| f.range(b.bytes as usize, v.first, v.levels))
                        .is_none()
                {
                    return ARG;
                }
                (v.first, v.levels, v.format)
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
            Desc::Volume(t) => {
                if !matches!(KIND, 8 | 32) || t.bind & KIND == 0 {
                    return ARG;
                }
                texture_kind = TextureKind::Volume;
                let (requested, range) = if KIND == 32 {
                    let (requested, [mip, start, size]) = if desc.is_null() {
                        (0, [0, 0, t.depth])
                    } else {
                        let v = desc.cast::<ViewDesc>();
                        if (*v).dimension != TEXTURE3D {
                            return ARG;
                        }
                        ((*v).format, (*v).range)
                    };
                    if mip >= t.mips {
                        return ARG;
                    }
                    slices = subresource::slices([start, size], t.level(mip).depth);
                    if slices.is_none() {
                        return ARG;
                    }
                    (requested, [mip, 1])
                } else if desc.is_null() {
                    (0, [0, t.mips])
                } else {
                    let v = desc.cast::<ShaderDesc>();
                    if (*v).dimension != TEXTURE3D {
                        return ARG;
                    }
                    ((*v).format, [(*v).first, (*v).levels])
                };
                let Some([first, count]) = subresource::slices(range, t.mips) else {
                    return ARG;
                };
                let Some(format) = view_format(t.format, requested).filter(|&f| volume_format(f))
                else {
                    return ARG;
                };
                (first, count, format)
            }
            Desc::Line(t) | Desc::Texture(t) => {
                let line = matches!((*r).desc, Desc::Line(_));
                if t.bind & KIND == 0 {
                    return ARG;
                }
                let requested = if desc.is_null() {
                    0
                } else {
                    desc.cast::<u32>().read()
                };
                let Some(format) = view_format(t.format, requested) else {
                    return ARG;
                };
                if depth_format(format) != (KIND == 64)
                    || format == R24_UNORM_X8_TYPELESS && KIND != 8
                {
                    return ARG;
                }
                let (first, count, layers, dimension) = if desc.is_null() {
                    // WARP keeps trailing faces in the resource. The default
                    // shader view spans only complete cubes.
                    let faces = if KIND == 8 && t.cube() {
                        t.slices / 6 * 6
                    } else {
                        t.slices
                    };
                    let layers = (faces > 1).then_some([0, faces]);
                    (
                        0,
                        if KIND == 8 { t.mips } else { 1 },
                        layers,
                        if KIND == 8 && t.cube() {
                            if faces == 6 {
                                TextureKind::Cube
                            } else {
                                TextureKind::CubeArray
                            }
                        } else {
                            TextureKind::planar(line, layers.is_some())
                        },
                    )
                } else {
                    let Some(range) = texture_range(desc, KIND, &*d, t, line) else {
                        return ARG;
                    };
                    range
                };
                slices = layers;
                texture_kind = dimension;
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
            texture_kind,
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
            let kind = (*v).kind;
            let dimension = if (*v).texture_kind == TextureKind::Volume {
                TEXTURE3D
            } else {
                texture_dimension(
                    kind,
                    (*v).texture_kind.is_line(),
                    multi,
                    (*v).slices.is_some(),
                )
            };
            let [slice, size] = (*v).slices.unwrap_or([0; 2]);
            if kind == 8 {
                return out.cast::<ShaderDesc>().write(ShaderDesc {
                    format,
                    dimension: if (*v).raw() {
                        11
                    } else if (*v).is_buffer() {
                        1
                    } else if (*v).texture_kind == TextureKind::CubeArray {
                        SRV_CUBE_ARRAY
                    } else if (*v).texture_kind == TextureKind::Cube {
                        SRV_CUBE
                    } else {
                        dimension
                    },
                    first: if multi { slice } else { (*v).first },
                    levels: if multi { size } else { (*v).count },
                    reserved: if (*v).texture_kind == TextureKind::CubeArray {
                        [slice, size / 6]
                    } else if multi || (*v).texture_kind == TextureKind::Cube {
                        [0; 2]
                    } else {
                        (*v).slices.unwrap_or([u32::from((*v).raw()), 0])
                    },
                });
            }
            let range = if multi {
                [slice, size, 0]
            } else {
                [(*v).first, slice, size]
            };
            if kind == 64 && (*(*v).resource).table != TEN_TEXTURE_TABLE.as_ptr() {
                return out.cast::<DepthDesc>().write(DepthDesc {
                    format,
                    dimension,
                    flags: 0,
                    range,
                });
            }
            out.cast::<ViewDesc>().write(ViewDesc {
                format,
                dimension,
                range,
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
        let pixel = if let Some(view) = Rgba16::view((*v).format) {
            view.pack(color.read())
        } else {
            let word = pack(color.read(), (*v).format);
            let single = (*r).copy_target().is_some_and(|desc| {
                desc.bind == 0x20 && matches!(desc.format, 28 | BGRA) && desc.format == (*v).format
            });
            if (*ctx).batch.defer_color(&(*ctx).state, v, word, single) {
                return;
            }
            [word, 0]
        };
        if !(*ctx).batch.clear_detached(r) {
            resolve_draws(ctx);
        }
        if (*v).clear(pixel, u32::MAX).is_none() {
            return fault(ctx);
        }
    }
}

pub(in crate::dxgi::d3d11) fn pack(color: [f32; 4], format: u32) -> u32 {
    if format == R16_FLOAT {
        return u32::from(float::half_bits(color[0]));
    }
    if format == R16_UNORM {
        return unorm::quantize(color[0], unorm::MAX16);
    }
    if format == R8_UNORM {
        return unorm::quantize(color[0], 255);
    }
    if format == A8_UNORM {
        return unorm::pack_a8(color);
    }
    if format == RG8_UNORM {
        return unorm::pack_rg8(color[0], color[1]);
    }
    if format == RG16_FLOAT {
        return float::pack_rg16(color[0], color[1]);
    }
    if format == RG16_UNORM {
        return unorm::pack_rg16(color[0], color[1]);
    }
    if format == R32_FLOAT {
        return color[0].to_bits();
    }
    if format == RGB10A2 {
        return packed::pack(color);
    }
    if format == RG11B10_FLOAT {
        return float::pack_rg11b10(color);
    }
    let mut bytes = color.map(|value| packed::unorm(value, 255) as u8);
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
        let depth = depth.clamp(0., 1.);
        let (value, mask) = if (*v).format != D24S8 {
            if flags & 1 == 0 {
                return;
            }
            let value = if (*v).format == D16 {
                unorm::quantize(depth, unorm::MAX16)
            } else {
                depth.to_bits()
            };
            (value, u32::MAX)
        } else {
            let value = unorm::quantize(depth, unorm::MAX24) | (stencil as u32) << 24;
            let mask = match flags {
                1 => 0xffffff,
                2 => 0xff000000,
                _ => u32::MAX,
            };
            (value, mask)
        };
        if (*v).clear([value, 0], mask).is_none() {
            return fault(ctx);
        }
    }
}

impl View {
    pub(in crate::dxgi::d3d11) fn overlaps(&self, other: &Self) -> bool {
        // All W planes of a volume mip form one subresource. A partial
        // output still conflicts with a shader view of the entire mip.
        let layers = |v: &Self| {
            if v.texture_kind == TextureKind::Volume {
                [0, 1]
            } else {
                v.slices.unwrap_or([0, 1])
            }
        };
        self.resource == other.resource
            && subresource::overlap(
                [self.first, self.count],
                layers(self),
                [other.first, other.count],
                layers(other),
            )
    }

    pub(in crate::dxgi::d3d11) fn raw(&self) -> bool {
        self.format == R32_TYPELESS
    }

    pub(in crate::dxgi::d3d11) fn is_buffer(&self) -> bool {
        matches!(unsafe { (*self.resource).desc }, Desc::Buffer(_))
    }

    pub(in crate::dxgi::d3d11) fn typed_buffer(&self) -> bool {
        self.is_buffer() && self.format != 0 && !self.raw()
    }

    // The view pins the allocation. The caller excludes writes for this draw.
    pub(in crate::dxgi::d3d11) unsafe fn typed_source(&self) -> Option<ShaderBuffer<'_>> {
        if !self.typed_buffer() {
            return None;
        }
        let bytes = unsafe { (*self.resource).buffer_bytes()? };
        ShaderBuffer::new(self.format, bytes, self.first, self.count)
    }

    pub(in crate::dxgi::d3d11) fn stream_buffer(
        &self,
        n: usize,
        stride: u8,
    ) -> Option<(&Resource, usize)> {
        let r = unsafe { &*self.resource };
        let Desc::Buffer(b) = r.desc else { return None };
        (!r.mapped
            && stride <= 1
            && b.stride == 4 * u32::from(stride)
            && self.raw() == (stride == 0)
            && b.bytes % 4 == 0
            && n <= self.count as usize
            && self.first.checked_add(self.count)? <= b.bytes / 4)
            .then_some((r, self.first as usize))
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
        r.resolve_stream();
        // The view pins the aligned allocation. Dispatch verifies disjointness.
        Some((unsafe { r.bytes.cast::<u32>().add(first) }, len))
    }

    // Base of the first visible mip, visible words per slice (including
    // alignment padding) and distance between corresponding array mips.
    fn range(&self) -> Option<(TextureDesc, *mut u32, usize, usize)> {
        unsafe {
            let r = &*self.resource;
            if r.mapped {
                return None;
            }
            if let Desc::Volume(t) = r.desc {
                let mut sub = t.level(self.first);
                sub.mips = self.count;
                sub.format = self.format;
                let data = r.bytes.add(t.offset_bytes(self.first)).cast::<u32>();
                let mut plane = sub.plane();
                if let Some([start, count]) = self.slices {
                    // Output views expose one mip. Its planes are adjacent,
                    // unlike arrays where each slice has its own mip chain.
                    plane.slices = count;
                    let stride = plane.words();
                    return Some((plane, data.add(start as usize * stride), stride, stride));
                }
                return Some((plane, data, sub.offset_bytes(sub.mips) / 4, 0));
            }
            let (Desc::Line(t) | Desc::Texture(t)) = r.desc else {
                return None;
            };
            let mut sub = t.level(self.first);
            sub.mips = self.count;
            sub.format = self.format;
            let [first_slice, slices] = self.slices.unwrap_or([0, 1]);
            sub.slices = slices;
            let stride = if self.slices.is_some() {
                t.offset_words(t.mips)
            } else {
                0
            };
            let start = first_slice as usize * stride + t.offset_words(self.first);
            let len = sub.offset_words(sub.mips);
            let pixels = if t.decoded() {
                r.bytes
                    .add(r.desc.raw_bytes() + t.decoded_offset(self.format))
            } else {
                r.bytes
            };
            Some((sub, pixels.cast::<u32>().add(start), len, stride))
        }
    }
    pub(in crate::dxgi::d3d11) fn texture(&self) -> Option<TextureDesc> {
        Some(self.range()?.0)
    }
    pub(in crate::dxgi::d3d11) unsafe fn source(&self) -> Option<TextureSource<'_>> {
        let (desc, data, len, stride) = self.range()?;
        Some(TextureSource {
            kind: self.texture_kind,
            depth: match unsafe { (*self.resource).desc } {
                Desc::Volume(t) => t.level(self.first).depth,
                _ => 1,
            },
            desc,
            stride,
            base: data,
            len,
            _view: core::marker::PhantomData,
        })
    }
    // The context must exclude other accesses to all selected slices.
    // Clears span the view, skipping hidden mips and alignment padding.
    pub(in crate::dxgi::d3d11) unsafe fn clear(&self, pixel: [u32; 2], mask: u32) -> Option<()> {
        let value = pixel[0];
        let (desc, data, _, stride) = self.range()?;
        for slice in 0..desc.slices as usize {
            let pixels =
                unsafe { core::slice::from_raw_parts_mut(data.add(slice * stride), desc.words()) };
            if Rgba16::view(desc.format).is_some() {
                pixels.as_chunks_mut::<2>().0.fill(pixel);
            } else if desc.format == D16 || two_byte_color(desc.format) {
                packed::clear16(pixels, desc.sample_count(), value as u16);
            } else if matches!(desc.format, A8_UNORM | R8_UNORM) {
                packed::clear8(pixels, desc.sample_count(), value as u8);
            } else if mask == u32::MAX {
                pixels.fill(value);
            } else {
                for p in pixels {
                    *p = (*p & !mask) | (value & mask);
                }
            }
        }
        Some(())
    }

    // SAFETY: the context owns exclusive write access to the selected
    // subresource. The view and its reference count can still be shared.
    pub(in crate::dxgi::d3d11) unsafe fn target(
        &self,
        slice: u32,
    ) -> Option<(TextureDesc, &mut [u32])> {
        let (desc, data, _, stride) = self.range()?;
        if slice >= desc.slices {
            return None;
        }
        Some((desc, unsafe {
            core::slice::from_raw_parts_mut(data.add(slice as usize * stride), desc.words())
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
        // GenerateMips has no effect on a resource without the creation flag.
        let desc = (*(*v).resource).desc;
        match desc {
            Desc::Volume(t) if t.misc & 1 != 0 => {}
            Desc::Line(t) | Desc::Texture(t) if t.misc & 1 != 0 => {}
            _ => return,
        }
        resolve_draws(ctx);
        let Some((t, data, len, stride)) = (*v).range() else {
            return fault(ctx);
        };
        if let Desc::Volume(volume) = desc {
            let depth = volume.level((*v).first).depth;
            return volume::generate(t, depth, core::slice::from_raw_parts_mut(data, len));
        }
        // The view starts at its first visible level and slice. Use the
        // resource stride to skip any hidden levels between slices.
        for slice in 0..t.slices as usize {
            let pixels = core::slice::from_raw_parts_mut(data.add(slice * stride), len);
            for level in 1..t.mips {
                let from = t.level(level - 1);
                let to = t.level(level);
                let start = t.offset_words(level - 1);
                let dest = t.offset_words(level);
                let (before, after) = pixels.split_at_mut(dest);
                let size = [from.width as usize, from.height as usize];
                let src = &before[start..start + from.words()];
                let dst = &mut after[..to.words()];
                if t.format == R16_FLOAT {
                    float::reduce16(size, src, dst);
                    continue;
                }
                if t.format == R16_UNORM {
                    unorm::reduce16(size, src, dst);
                    continue;
                }
                if matches!(t.format, A8_UNORM | R8_UNORM) {
                    unorm::reduce8::<1>(size, src, dst);
                    continue;
                }
                if t.format == RG8_UNORM {
                    unorm::reduce8::<2>(size, src, dst);
                    continue;
                }
                if let Some(view) = Rgba16::view(t.format) {
                    subresource::reduce(
                        size,
                        src.as_chunks::<2>().0,
                        dst.as_chunks_mut::<2>().0,
                        |samples| view.average(samples),
                    );
                    continue;
                }
                if t.format == RG16_FLOAT {
                    subresource::reduce(size, src, dst, float::average_rg16);
                    continue;
                }
                if t.format == RG16_UNORM {
                    subresource::reduce(size, src, dst, unorm::average_rg16);
                    continue;
                }
                if t.format == R32_FLOAT {
                    subresource::reduce(size, src, dst, float::average);
                    continue;
                }
                if t.format == RGB10A2 {
                    subresource::reduce(size, src, dst, packed::average);
                    continue;
                }
                if t.format == RG11B10_FLOAT {
                    subresource::reduce(size, src, dst, float::average_rg11b10);
                    continue;
                }
                if (*ctx)
                    .coverage
                    .reduce(
                        size,
                        src,
                        dst,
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
