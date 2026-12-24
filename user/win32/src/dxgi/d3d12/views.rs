//! Descriptor heaps own the storage for opaque handles, but never own
//! referenced resources. RTVs and DSVs are consumed during recording. Shader-visible
//! tables are read under the scheduler lock at submission.
use super::*;
use crate::dxgi::d3d11::draw12::BufferView;
use core::cell::Cell;

pub(super) const SRV: u32 = 0;
pub(super) const SAMPLER: u32 = 1;
const RTV: u32 = 2;
const DSV: u32 = 3;
const STEP: usize = size_of::<Cell<Entry>>();

#[derive(Clone, Copy)]
pub(super) enum Entry {
    Empty,
    Constant(Option<constants::View>),
    View(*mut Resource),
    NullTarget(u32),
    // A null SRV is an initialized descriptor that reads as zero.
    Shader {
        resource: *mut Resource,
        levels: Mips,
        line: bool,
    },
    Buffer(*mut Resource, BufferView),
    Unordered(*mut Resource, BufferView),
    Depth(*mut Resource, u32),
    Sampler(SamplerDesc),
}

#[repr(C)]
pub(super) struct DescriptorHeap {
    header: Header,
    desc: DescriptorHeapDesc,
    slots: Vec<Cell<Entry>>,
}

pub(super) unsafe extern "system" fn create(
    d: *mut Device,
    input: *const DescriptorHeapDesc,
    iid: *const Guid,
    out: Out,
) -> i32 {
    if !out.is_null() {
        unsafe {
            out.write(ptr::null_mut());
        }
    }
    if input.is_null() {
        return ARG;
    }
    let mut desc = unsafe { input.read_unaligned() };
    if !matches!(desc.kind, SRV | SAMPLER | RTV | DSV) {
        return UNSUPPORTED;
    }
    if desc.node_mask > 1
        || desc.flags > 1
        || matches!(desc.kind, RTV | DSV) && desc.flags != 0
        || desc.count == 0
        || desc.flags == 1
            && desc.count
                > if desc.kind == SAMPLER {
                    2048
                } else {
                    1_000_000
                }
    {
        return ARG;
    }
    desc.node_mask = 1;
    let _guard = lock();
    unsafe {
        let hr = validate(d, DESCRIPTORS, iid, out);
        if hr != 0 {
            return hr;
        }
        let mut slots = Vec::new();
        if (*d).heaps.try_reserve(1).is_err()
            || slots.try_reserve_exact(desc.count as usize).is_err()
        {
            return MEMORY;
        }
        slots.resize_with(desc.count as usize, || Cell::new(Entry::Empty));
        let hr = publish(
            DescriptorHeap {
                header: Header::new(d, DESCRIPTORS, &HEAP_TABLE),
                desc,
                slots,
            },
            out,
        );
        if hr == 0 {
            (*d).heaps.push(out.read().cast());
        }
        hr
    }
}

pub(super) unsafe extern "system" fn increment(_: *mut Device, kind: u32) -> u32 {
    if matches!(kind, SRV | SAMPLER | RTV | DSV) {
        STEP as u32
    } else {
        0
    }
}
pub(super) unsafe extern "system" fn description(
    h: *mut DescriptorHeap,
    out: *mut DescriptorHeapDesc,
) -> *mut DescriptorHeapDesc {
    unsafe {
        out.write_unaligned((*h).desc);
    }
    out
}
pub(super) unsafe extern "system" fn cpu(h: *mut DescriptorHeap, out: *mut usize) -> *mut usize {
    let _guard = lock();
    unsafe {
        out.write_unaligned((*h).slots.as_ptr().addr());
    }
    out
}
impl DescriptorHeap {
    pub(super) fn shader_heap(&self) -> Result<usize, i32> {
        if self.desc.flags != 1 || self.header.refs == 0 {
            return Err(ARG);
        }
        Ok(self.desc.kind as usize)
    }

    fn gpu_base(&self) -> u64 {
        // Keep CPU handles outside the device address namespace.
        if self.desc.flags == 1 {
            (1u64 << 63) | self.slots.as_ptr().addr() as u64
        } else {
            0
        }
    }

    pub(super) fn index(&self, address: u64) -> Result<u32, i32> {
        self.shader_heap()?;
        let delta = address.checked_sub(self.gpu_base()).ok_or(ARG)?;
        let slot = delta / STEP as u64;
        if delta % STEP as u64 != 0 || slot >= u64::from(self.desc.count) {
            return Err(ARG);
        }
        Ok(slot as u32)
    }

    pub(super) fn entry(&self, index: u32) -> Result<Entry, i32> {
        self.shader_heap()?;
        self.slots.get(index as usize).map(Cell::get).ok_or(ARG)
    }
}

pub(super) unsafe extern "system" fn gpu(h: *mut DescriptorHeap, out: *mut u64) -> *mut u64 {
    let _guard = lock();
    unsafe { out.write_unaligned((*h).gpu_base()) };
    out
}

// Final release invalidates weak references before the allocation can
// be reused by an unrelated resource.
pub(super) unsafe fn forget(d: *mut Device, target: *mut Resource) {
    unsafe {
        let buffer = (*target).desc.dimension == resource::BUFFER;
        for &h in &(*d).heaps {
            if (*h).desc.kind == SAMPLER || buffer && (*h).desc.kind != SRV {
                continue;
            }
            for slot in &(*h).slots {
                let resource = match slot.get() {
                    Entry::View(p)
                    | Entry::Shader { resource: p, .. }
                    | Entry::Buffer(p, _)
                    | Entry::Unordered(p, _)
                    | Entry::Depth(p, _) => p,
                    Entry::Constant(Some(view)) => view.resource,
                    _ => continue,
                };
                if resource == target {
                    slot.set(Entry::Empty);
                }
            }
        }
    }
}

// Callers hold the scheduler lock for the lifetime of the returned
// range. Cell keeps distinct slots of one heap independently writable.
unsafe fn range<'a>(
    d: *mut Device,
    kind: u32,
    handle: usize,
    n: usize,
    source: bool,
) -> Result<&'a [Cell<Entry>], i32> {
    unsafe {
        for &h in &(*d).heaps {
            if (*h).desc.kind != kind || (*h).header.refs == 0 || source && (*h).desc.flags != 0 {
                continue;
            }
            let slots = &(*h).slots;
            let Some(delta) = handle.checked_sub(slots.as_ptr().addr()) else {
                continue;
            };
            let index = delta / STEP;
            if delta % STEP == 0 && index < slots.len() && n <= slots.len() - index {
                return Ok(&slots[index..index + n]);
            }
        }
    }
    Err(ARG)
}

pub(super) unsafe fn resolve(d: *mut Device, handle: usize) -> Result<*mut Resource, i32> {
    unsafe {
        let Entry::View(p) = range(d, RTV, handle, 1, false)?[0].get() else {
            return Err(ARG);
        };
        if p.is_null() || (*p.cast::<Header>()).refs == 0 {
            return Err(ARG);
        }
        Ok(p)
    }
}

// A zero format means unbound. A typed null view consumes a slot and
// participates in format validation without pinning a resource.
#[derive(Clone, Default)]
pub(super) struct Colors {
    pub(super) images: [Option<Pin<Resource>>; 8],
    pub(super) formats: [u32; 8],
}

impl Colors {
    pub(super) fn contains(&self, image: *mut Resource) -> bool {
        self.images.iter().flatten().any(|pin| pin.0 == image)
    }
}

pub(super) unsafe fn colors(
    d: *mut Device,
    handles: *const usize,
    count: usize,
    contiguous: bool,
) -> Result<Colors, i32> {
    let mut colors = Colors::default();
    if count == 0 {
        return Ok(colors);
    }
    if count > colors.images.len() || handles.is_null() {
        return Err(ARG);
    }
    unsafe {
        // A contiguous range supplies just one handle. It must fit in
        // one live heap, whereas the array form can span several heaps.
        let slots = if contiguous {
            Some(range(d, RTV, handles.read_unaligned(), count, false)?)
        } else {
            None
        };
        for i in 0..count {
            let entry = match slots {
                Some(range) => range[i].get(),
                None => range(d, RTV, handles.add(i).read_unaligned(), 1, false)?[0].get(),
            };
            match entry {
                Entry::NullTarget(format) => colors.formats[i] = format,
                Entry::View(p) if (*p.cast::<Header>()).refs != 0 && !colors.contains(p) => {
                    colors.formats[i] = (*p).desc.format;
                    colors.images[i] = Some(Pin::new(p));
                }
                _ => return Err(ARG),
            }
        }
    }
    Ok(colors)
}

pub(super) unsafe extern "system" fn cbv(
    d: *mut Device,
    desc: *const ConstantBufferViewDesc,
    handle: usize,
) {
    let _guard = lock();
    unsafe {
        let Ok(dest) = range(d, SRV, handle, 1, false) else {
            return fail(d, ARG);
        };
        // A null description or zero size creates an unbound CBV. Its
        // address is ignored, even when nonzero.
        let view = if desc.is_null() || (&raw const (*desc).size).read_unaligned() == 0 {
            None
        } else {
            let desc = desc.read_unaligned();
            match constants::View::resolve(d, desc.address, Some(desc.size)) {
                Ok(view) => Some(view),
                Err(hr) => return fail(d, hr),
            }
        };
        dest[0].set(Entry::Constant(view));
    }
}

pub(super) unsafe extern "system" fn srv(
    d: *mut Device,
    target: *mut Resource,
    desc: *const ShaderResourceDesc,
    handle: usize,
) {
    let _guard = lock();
    unsafe {
        let Ok(dest) = range(d, SRV, handle, 1, false) else {
            return fail(d, ARG);
        };
        if target.is_null() && desc.is_null() {
            return fail(d, ARG);
        }
        if !target.is_null() && !belongs(target, &RESOURCE_TABLE, d) {
            return fail(d, UNSUPPORTED);
        }
        if !desc.is_null() && (&raw const (*desc).dimension).read_unaligned() == 1 {
            if (&raw const (*desc).mapping).read_unaligned() != 0x1688
                || !target.is_null() && !(*target).readable_buffer()
            {
                return fail(d, UNSUPPORTED);
            }
            let bytes = (!target.is_null()).then(|| (*target).desc.width as usize);
            let format = (&raw const (*desc).format).read_unaligned();
            let buffer = (&raw const (*desc).view.buffer).read_unaligned();
            match BufferView::new(format, buffer, bytes) {
                Ok(view) => dest[0].set(Entry::Buffer(target, view)),
                Err(hr) => fail(d, hr),
            }
            return;
        }
        if !target.is_null()
            && ((*target).desc.dimension == resource::BUFFER
                || resource::depth_format((*target).desc.format))
        {
            return fail(d, UNSUPPORTED);
        }
        // Preserve the target even on null views. A height-one Texture2D
        // still needs two coordinates and is not a Texture1D declaration.
        let mut line =
            !target.is_null() && (*target).desc.dimension == RESOURCE_DIMENSION_TEXTURE1D;
        let mut levels = if target.is_null() {
            Mips::BASE
        } else {
            Mips::all(&(*target).desc)
        };
        if !desc.is_null() {
            let format = (&raw const (*desc).format).read_unaligned();
            // The SDK's default component mapping selects RGBA in order.
            let dimension = (&raw const (*desc).dimension).read_unaligned();
            if !matches!(dimension, 2 | 4)
                || !target.is_null() && (dimension == 2) != line
                || (&raw const (*desc).mapping).read_unaligned() != 0x1688
                || !resource::sample_format(format)
                || (!target.is_null() && format != (*target).desc.format)
            {
                return fail(d, UNSUPPORTED);
            }
            line = dimension == 2;
            let (mip, count, clamp) = if line {
                let v = (&raw const (*desc).view.texture1d).read_unaligned();
                if !resource::line_format(format) {
                    return fail(d, UNSUPPORTED);
                }
                (v.mip, v.levels, v.min_lod)
            } else {
                let v = (&raw const (*desc).view.texture2d).read_unaligned();
                if v.plane != 0 {
                    return fail(d, UNSUPPORTED);
                }
                (v.mip, v.levels, v.min_lod)
            };
            if clamp != 0. {
                return fail(d, UNSUPPORTED);
            }
            let count = if count == u32::MAX {
                levels.count.saturating_sub(mip)
            } else {
                count
            };
            let Some(view) = levels.subset(mip, count) else {
                return fail(d, ARG);
            };
            levels = view;
        }
        dest[0].set(Entry::Shader {
            resource: target,
            levels,
            line,
        });
    }
}

pub(super) unsafe extern "system" fn uav(
    d: *mut Device,
    target: *mut Resource,
    counter: *mut Resource,
    desc: *const UnorderedAccessDesc,
    handle: usize,
) {
    let _guard = lock();
    unsafe {
        let Ok(dest) = range(d, SRV, handle, 1, false) else {
            return fail(d, ARG);
        };
        if !counter.is_null()
            || desc.is_null()
            || (&raw const (*desc).dimension).read_unaligned() != 1
        {
            return fail(d, UNSUPPORTED);
        }
        if !target.is_null()
            && (!belongs(target, &RESOURCE_TABLE, d) || !(*target).writable_buffer())
        {
            return fail(d, ARG);
        }
        let format = (&raw const (*desc).format).read_unaligned();
        let b = (&raw const (*desc).view.buffer).read_unaligned();
        if b.counter_offset != 0 || b.stride == 0 && b.flags != 1 {
            return fail(d, UNSUPPORTED);
        }
        // Buffer UAVs without counters use the same raw and structured
        // element layout and bounds as the corresponding SRVs.
        let view = BufferSrv {
            first: b.first,
            count: b.count,
            stride: b.stride,
            flags: b.flags,
        };
        let bytes = (!target.is_null()).then(|| (*target).desc.width as usize);
        match BufferView::new(format, view, bytes) {
            Ok(view) => dest[0].set(Entry::Unordered(target, view)),
            Err(hr) => fail(d, hr),
        }
    }
}

pub(super) unsafe extern "system" fn sampler(
    d: *mut Device,
    desc: *const SamplerDesc,
    handle: usize,
) {
    let _guard = lock();
    unsafe {
        let Ok(dest) = range(d, SAMPLER, handle, 1, false) else {
            return fail(d, ARG);
        };
        if desc.is_null() {
            return fail(d, ARG);
        }
        let value = desc.read_unaligned();
        if let Err(hr) = crate::dxgi::d3d11::draw12::sampler(&value) {
            return fail(d, hr);
        }
        dest[0].set(Entry::Sampler(value));
    }
}

pub(super) unsafe extern "system" fn rtv(
    d: *mut Device,
    target: *mut Resource,
    desc: *const RenderTargetDesc,
    handle: usize,
) {
    let _guard = lock();
    unsafe {
        let Ok(dest) = range(d, RTV, handle, 1, false) else {
            return fail(d, ARG);
        };
        if !target.is_null()
            && (!belongs(target, &RESOURCE_TABLE, d)
                || (*target).desc.flags != resource::ALLOW_TARGET)
        {
            return fail(d, ARG);
        }
        let mut format = 0;
        if !desc.is_null() {
            format = (&raw const (*desc).format).read_unaligned();
            let dimension = (&raw const (*desc).dimension).read_unaligned();
            if !target.is_null()
                && ((*target).desc.dimension == RESOURCE_DIMENSION_TEXTURE1D) != (dimension == 2)
            {
                return fail(d, UNSUPPORTED);
            }
            let base = match dimension {
                2 => (&raw const (*desc).view.texture1d).read_unaligned().mip == 0,
                4 => {
                    let view = (&raw const (*desc).view.texture2d).read_unaligned();
                    view.mip == 0 && view.plane == 0
                }
                _ => return fail(d, UNSUPPORTED),
            };
            if !base {
                return fail(d, ARG);
            }
        }
        if target.is_null() {
            if Color8::view(format).is_none() {
                return fail(d, ARG);
            }
            dest[0].set(Entry::NullTarget(format));
            return;
        }
        if format != 0 && format != (*target).desc.format {
            return fail(d, UNSUPPORTED);
        }
        dest[0].set(Entry::View(target));
    }
}

pub(super) unsafe extern "system" fn dsv(
    d: *mut Device,
    target: *mut Resource,
    desc: *const DepthStencilViewDesc,
    handle: usize,
) {
    let _guard = lock();
    unsafe {
        let Ok(dest) = range(d, DSV, handle, 1, false) else {
            return fail(d, ARG);
        };
        if !belongs(target, &RESOURCE_TABLE, d) || !resource::depth_format((*target).desc.format) {
            return fail(d, ARG);
        }
        let mut read_only = 0;
        if !desc.is_null() {
            let flags = (&raw const (*desc).flags).read_unaligned();
            let format = (&raw const (*desc).format).read_unaligned();
            let dimension = if (*target).desc.dimension == RESOURCE_DIMENSION_TEXTURE1D {
                1
            } else {
                3
            };
            if (format != 0 && format != (*target).desc.format)
                || (&raw const (*desc).dimension).read_unaligned() != dimension
                || flags & !((1 << resource::planes((*target).desc.format)) - 1) != 0
                || (&raw const (*desc).view[0]).read_unaligned() != 0
            {
                return fail(d, UNSUPPORTED);
            }
            read_only = flags;
        }
        dest[0].set(Entry::Depth(target, read_only));
    }
}

pub(super) unsafe fn resolve_depth(
    d: *mut Device,
    handle: usize,
) -> Result<(*mut Resource, u32), i32> {
    unsafe {
        let Entry::Depth(p, read_only) = range(d, DSV, handle, 1, false)?[0].get() else {
            return Err(ARG);
        };
        if (*p.cast::<Header>()).refs == 0 {
            return Err(ARG);
        }
        Ok((p, read_only))
    }
}

pub(super) unsafe extern "system" fn copy_simple(
    d: *mut Device,
    count: u32,
    dest: usize,
    src: usize,
    kind: u32,
) {
    if count == 0 {
        return;
    }
    let _guard = lock();
    unsafe {
        if !matches!(kind, SRV | SAMPLER | RTV | DSV) {
            return fail(d, UNSUPPORTED);
        }
        let n = count as usize;
        let (Ok(to), Ok(from)) = (range(d, kind, dest, n, false), range(d, kind, src, n, true))
        else {
            return fail(d, ARG);
        };
        for (t, s) in to.iter().zip(from) {
            t.set(s.get());
        }
    }
}

unsafe fn gather<'a>(
    d: *mut Device,
    kind: u32,
    source: bool,
    count: u32,
    handles: *const usize,
    sizes: *const u32,
) -> Result<Vec<&'a Cell<Entry>>, i32> {
    let mut result = Vec::new();
    if count > 0 && (handles.is_null() || count as usize > isize::MAX as usize / size_of::<usize>())
    {
        return Err(ARG);
    }
    unsafe {
        for i in 0..count as usize {
            let n = if sizes.is_null() {
                1
            } else {
                sizes.add(i).read_unaligned() as usize
            };
            if n == 0 {
                continue;
            }
            let base = range(d, kind, handles.add(i).read_unaligned(), n, source)?;
            result.try_reserve(n).map_err(|_| MEMORY)?;
            result.extend(base);
        }
    }
    Ok(result)
}

pub(super) unsafe extern "system" fn copy_ranges(
    d: *mut Device,
    nd: u32,
    dest: *const usize,
    ds: *const u32,
    ns: u32,
    src: *const usize,
    ss: *const u32,
    kind: u32,
) {
    let _guard = lock();
    unsafe {
        if !matches!(kind, SRV | SAMPLER | RTV | DSV) {
            return fail(d, UNSUPPORTED);
        }
        let to = match gather(d, kind, false, nd, dest, ds) {
            Ok(v) => v,
            Err(e) => return fail(d, e),
        };
        let from = match gather(d, kind, true, ns, src, ss) {
            Ok(v) => v,
            Err(e) => return fail(d, e),
        };
        if to.len() != from.len() {
            return fail(d, ARG);
        }
        for (t, s) in to.into_iter().zip(from) {
            t.set(s.get());
        }
    }
}
