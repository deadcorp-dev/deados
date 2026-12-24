//! Stable aligned storage for committed buffers and textures.
//! Texture rows are packed internally. Only a placed footprint in a buffer
//! carries the application-provided pitch and offset.
use super::*;
use alloc::alloc::alloc_zeroed;

pub(super) mod frame;
mod layout;
mod texture;
pub(super) use layout::Mips;
use layout::{Unit, chain_bytes, level, offset, row_bytes};
pub(super) const BUFFER: u32 = 1;
pub(super) const PIXEL: u32 = 0x80;
pub(super) const INDIRECT: u32 = 0x200;
pub(super) const NON_PIXEL: u32 = 0x40;
pub(super) const ALLOW_TARGET: u32 = 1;
const ALLOW_UAV: u32 = 4;
pub(super) const UNORDERED: u32 = 8;
const ALLOW_DEPTH: u32 = 2;
const DENY_SHADER: u32 = 8;
pub(super) const RENDER: u32 = 4;
pub(super) const DEPTH_WRITE: u32 = 0x10;
pub(super) const DEPTH_READ: u32 = 0x20;
pub(super) const D32: u32 = 40;
pub(super) const D16: u32 = 55;
pub(super) const D24S8: u32 = 45;

pub(super) fn planes(format: u32) -> u32 {
    if format == D24S8 { 2 } else { 1 }
}

pub(super) fn depth_format(format: u32) -> bool {
    matches!(format, D16 | D32 | D24S8)
}

const ALIGN: u64 = 65536;
const DEFAULT: u32 = 1;
const UPLOAD: u32 = 2;
const READBACK: u32 = 3;
pub(super) const COMMON: u32 = 0;
pub(super) const VERTEX_CONSTANT: u32 = 1;
pub(super) const DEST: u32 = 0x400;
pub(super) const SOURCE: u32 = 0x800;
pub(super) const GENERIC: u32 = 0xac3;
const BUFFERS_ONLY: u32 = 0xc0;

#[repr(C)]
pub(super) struct Resource {
    header: Header,
    heap: HeapProperties,
    flags: u32,
    pub(super) desc: ResourceDesc,
    allocation: Layout,
    memory: *mut u8,
    maps: usize,
    surface: Option<frame::Surface>,
    depth: frame::Depth,
    sampled: [Option<frame::Sampled>; 2],
    decoded: Vec<u32>,
    // At most 15 levels for a 16384 by 16384 texture.
    states: [State; 15],
}

#[derive(Clone, Copy)]
struct State {
    current: u32,
    trial: u32,
    promoted_read: bool,
}

impl Drop for Resource {
    fn drop(&mut self) {
        unsafe { dealloc(self.memory, self.allocation) }
    }
}

fn extent(desc: &mut ResourceDesc) -> Result<u64, i32> {
    if !matches!(desc.alignment, 0 | ALIGN)
        || desc.width == 0
        || desc.height == 0
        || desc.depth != 1
        || desc.samples != 1
        || desc.quality != 0
    {
        return Err(ARG);
    }
    match desc.dimension {
        BUFFER => {
            if desc.height != 1 || desc.format != 0 || desc.layout != 1 || desc.levels != 1 {
                return Err(ARG);
            }
            if !matches!(desc.flags, 0 | ALLOW_UAV) || desc.width > u32::MAX as u64 {
                return Err(UNSUPPORTED);
            }
        }
        RESOURCE_DIMENSION_TEXTURE1D | RESOURCE_DIMENSION_TEXTURE2D => {
            if desc.width > 16384
                || desc.height > 16384
                || desc.dimension == RESOURCE_DIMENSION_TEXTURE1D && desc.height != 1
            {
                return Err(ARG);
            }
            let levels = (desc.width as u32).max(desc.height).ilog2() as u16 + 1;
            if desc.levels == 0 {
                desc.levels = levels;
            }
            let unit = Unit::new(desc.format).ok_or(UNSUPPORTED)?;
            if desc.levels > levels
                || desc.width % u64::from(unit.side) != 0
                || desc.height % unit.side != 0
            {
                return Err(ARG);
            }
            let supported = match desc.format {
                D16 | D32 | D24S8 => desc.levels == 1 && desc.flags & !DENY_SHADER == ALLOW_DEPTH,
                _ if desc.flags == ALLOW_TARGET => {
                    desc.levels == 1 && Color8::view(desc.format).is_some()
                }
                _ => desc.flags == 0,
            };
            if !supported || desc.layout != 0 {
                return Err(UNSUPPORTED);
            }
        }
        _ => return Err(UNSUPPORTED),
    }
    // A full 16384-square RGBA16 chain fits in u32. Keep allocation
    // sizes in u64 here. Layout rejects oversized requests on x86.
    Ok(chain_bytes(desc).next_multiple_of(ALIGN))
}

pub(super) fn line_format(format: u32) -> bool {
    Unit::new(format).is_some_and(|unit| unit.side == 1)
}

pub(super) fn sample_format(format: u32) -> bool {
    !depth_format(format) && Unit::new(format).is_some()
}

fn heap_flags(desc: &ResourceDesc) -> u32 {
    if desc.dimension == BUFFER {
        BUFFERS_ONLY
    } else if desc.flags & (ALLOW_TARGET | ALLOW_DEPTH) != 0 {
        0x84
    } else {
        0x44
    }
}

fn state_allowed(desc: &ResourceDesc, state: u32) -> bool {
    if depth_format(desc.format) {
        return matches!(state, COMMON | SOURCE | DEST | DEPTH_READ | DEPTH_WRITE);
    }
    matches!(state, COMMON | SOURCE | DEST | GENERIC)
        || (desc.dimension == BUFFER && state & !(SOURCE | PIXEL | NON_PIXEL | INDIRECT | 3) == 0)
        || (desc.dimension != BUFFER && state & !(SOURCE | PIXEL | NON_PIXEL) == 0)
        || (state == RENDER && desc.flags == ALLOW_TARGET)
        || (state == UNORDERED && desc.dimension == BUFFER && desc.flags == ALLOW_UAV)
}

pub(super) unsafe extern "system" fn info(
    _: *mut Device,
    out: *mut AllocationInfo,
    mask: u32,
    count: u32,
    descs: *const ResourceDesc,
) -> *mut AllocationInfo {
    let mut size = 0;
    if mask > 1
        || count == 0
        || descs.is_null()
        || count as usize > isize::MAX as usize / size_of::<ResourceDesc>()
    {
        size = u64::MAX;
    } else {
        for i in 0..count as usize {
            let mut d = unsafe { descs.add(i).read_unaligned() };
            let Some(sum) = extent(&mut d).ok().and_then(|n| size.checked_add(n)) else {
                size = u64::MAX;
                break;
            };
            size = sum;
        }
    }
    unsafe {
        out.write_unaligned(AllocationInfo {
            size,
            alignment: ALIGN,
        });
    }
    out
}

pub(super) unsafe extern "system" fn footprints(
    _: *mut Device,
    desc: *const ResourceDesc,
    first: u32,
    count: u32,
    base: u64,
    out: *mut PlacedFootprint,
    rows: *mut u32,
    row_size: *mut u64,
    total: *mut u64,
) {
    unsafe {
        if !total.is_null() {
            total.write_unaligned(u64::MAX);
        }
        if desc.is_null() || count == 0 {
            return;
        }
        let mut d = desc.read_unaligned();
        if extent(&mut d).is_err() {
            return;
        }
        let Some(mips) = Mips::all(&d).subset(first, count) else {
            return;
        };
        let side = Unit::new(d.format).map_or(1, |unit| unit.side);
        let mut end = 0u64;
        for (i, index) in mips.indices().enumerate() {
            let mip = layout::transfer(&d, index);
            let bytes = Unit::transfer(mip.format).map_or(mip.width, |u| u.row_bytes(mip.width));
            let alignment = if d.format == D24S8 { 512 } else { 256 };
            let Ok(pitch) = u32::try_from(bytes.next_multiple_of(alignment)) else {
                return;
            };
            let start = end.next_multiple_of(512);
            let Some(offset) = base.checked_add(start) else {
                return;
            };
            let n = layout::rows(&mip);
            end = start + u64::from(n - 1) * u64::from(pitch) + bytes;
            if !out.is_null() {
                out.add(i).write_unaligned(PlacedFootprint {
                    offset,
                    format: mip.format,
                    width: (mip.width as u32).next_multiple_of(side),
                    height: mip.height.next_multiple_of(side),
                    depth: 1,
                    pitch,
                });
            }
            if !rows.is_null() {
                rows.add(i).write_unaligned(n);
            }
            if !row_size.is_null() {
                row_size.add(i).write_unaligned(bytes);
            }
        }
        if !total.is_null() {
            total.write_unaligned(end);
        }
    }
}

pub(super) unsafe extern "system" fn custom(
    _: *mut Device,
    out: *mut HeapProperties,
    node: u32,
    kind: u32,
) -> *mut HeapProperties {
    // One coherent UMA node. Both CPU-visible heap types are write-back.
    let props = if node <= 1 && matches!(kind, DEFAULT | UPLOAD | READBACK) {
        HeapProperties {
            kind: 4,
            page: if kind == DEFAULT { 1 } else { 3 },
            pool: 1,
            creation: 1,
            visible: 1,
        }
    } else {
        HeapProperties::default()
    };
    unsafe {
        out.write_unaligned(props);
    }
    out
}

pub(super) unsafe extern "system" fn create(
    d: *mut Device,
    props: *const HeapProperties,
    flags: u32,
    input: *const ResourceDesc,
    state: u32,
    clear: *const ClearValue,
    iid: *const Guid,
    out: Out,
) -> i32 {
    if input.is_null() || props.is_null() {
        return ARG;
    }
    let heap = unsafe { props.read_unaligned() };
    let mut desc = unsafe { input.read_unaligned() };
    let size = match extent(&mut desc) {
        Ok(n) => n,
        Err(e) => return e,
    };
    if (desc.dimension != BUFFER || desc.flags == ALLOW_UAV) && heap.kind != DEFAULT {
        return ARG;
    }
    // An optimized clear value is a hint. It does not initialize pixels.
    if !clear.is_null()
        && (desc.flags & (ALLOW_TARGET | ALLOW_DEPTH) == 0
            || unsafe { (&raw const (*clear).format).read_unaligned() } != desc.format)
    {
        return ARG;
    }
    if (flags != 0 && flags != heap_flags(&desc))
        || !matches!(heap.kind, DEFAULT | UPLOAD | READBACK)
    {
        return UNSUPPORTED;
    }
    if heap.page != 0 || heap.pool != 0 || heap.creation > 1 || heap.visible > 1 {
        return ARG;
    }
    match heap.kind {
        UPLOAD if state != GENERIC => return ARG,
        READBACK if state != DEST => return ARG,
        DEFAULT if !state_allowed(&desc, state) => return UNSUPPORTED,
        _ => (),
    }
    let _guard = lock();
    unsafe {
        let hr = validate(d, RESOURCE, iid, out);
        if hr != 0 {
            return hr;
        }
        allocate(d, heap, desc, size, state, heap_flags(&desc), out)
    }
}

// Both callers hold the scheduler lock. Publication takes a device
// reference only after storage and the COM object have been allocated.
unsafe fn allocate(
    d: *mut Device,
    mut heap: HeapProperties,
    mut desc: ResourceDesc,
    size: u64,
    state: u32,
    flags: u32,
    out: Out,
) -> i32 {
    let Some(layout) = usize::try_from(size)
        .ok()
        .and_then(|n| Layout::from_size_align(n, ALIGN as usize).ok())
    else {
        return MEMORY;
    };
    unsafe {
        if desc.dimension == BUFFER && (*d).buffers.try_reserve(1).is_err() {
            return MEMORY;
        }
        let memory = alloc_zeroed(layout);
        if memory.is_null() {
            return MEMORY;
        }
        heap.creation = 1;
        heap.visible = 1;
        desc.alignment = ALIGN;
        let hr = publish(
            Resource {
                header: Header::new(d, RESOURCE, &RESOURCE_TABLE),
                heap,
                flags,
                desc,
                allocation: layout,
                memory,
                maps: 0,
                surface: None,
                depth: frame::Depth::Host,
                sampled: [None, None],
                decoded: Vec::new(),
                states: [State {
                    current: state,
                    trial: state,
                    promoted_read: false,
                }; 15],
            },
            out,
        );
        if hr == 0 && desc.dimension == BUFFER {
            (*d).buffers.push(out.read().cast());
        }
        hr
    }
}

// A chain owns one ordinary reference to each buffer. Recorded lists
// may still pin the allocation after the chain drops that reference.
pub(super) struct BackBuffer(pub(super) *mut Resource);
impl Drop for BackBuffer {
    fn drop(&mut self) {
        unsafe {
            (*self.0).header.refs -= 1;
            retire(self.0.cast());
        }
    }
}
impl BackBuffer {
    pub(super) fn held(&self) -> bool {
        unsafe { (*self.0).header.refs != 1 }
    }

    pub(super) unsafe fn new(
        d: *mut Device,
        width: u32,
        height: u32,
        format: u32,
    ) -> Result<Self, i32> {
        let mut desc = ResourceDesc {
            dimension: RESOURCE_DIMENSION_TEXTURE2D,
            alignment: ALIGN,
            width: width.into(),
            height,
            depth: 1,
            levels: 1,
            format,
            samples: 1,
            quality: 0,
            layout: 0,
            flags: ALLOW_TARGET,
        };
        let size = extent(&mut desc)?;
        let heap = HeapProperties {
            kind: DEFAULT,
            ..HeapProperties::default()
        };
        let mut p = ptr::null_mut();
        // ALLOW_ONLY_RT_DS_TEXTURES | ALLOW_DISPLAY | SHARED, as
        // returned by GetHeapProperties on the reference WARP chain.
        let hr = unsafe { allocate(d, heap, desc, size, COMMON, 0x8d, &mut p) };
        if hr != 0 { Err(hr) } else { Ok(Self(p.cast())) }
    }
}
impl Resource {
    pub(super) fn base_state(&self) -> u32 {
        self.states[0].current
    }

    pub(super) fn readable_buffer(&self) -> bool {
        self.desc.dimension == BUFFER && self.heap.kind != READBACK
    }

    pub(super) fn writable_buffer(&self) -> bool {
        self.desc.dimension == BUFFER && self.desc.flags == ALLOW_UAV && self.heap.kind == DEFAULT
    }

    pub(super) fn unordered_words(&mut self) -> Option<&mut [u32]> {
        // Only the queue owns default-heap writes. The allocation is
        // aligned and initialized, including bytes untouched by a kernel.
        if !self.writable_buffer() {
            return None;
        }
        Some(unsafe {
            core::slice::from_raw_parts_mut(self.memory.cast(), self.desc.width as usize / 4)
        })
    }

    pub(super) unsafe fn buffer_slice(&self, start: usize, n: usize) -> &[u8] {
        debug_assert!(self.readable_buffer() && start + n <= self.desc.width as usize);
        unsafe { core::slice::from_raw_parts(self.memory.add(start), n) }
    }

    fn texture_words(&self) -> usize {
        debug_assert_ne!(self.desc.dimension, BUFFER);
        // Rows are contiguous even when a row ends within a word. The
        // aligned zeroed allocation covers the final partial word.
        (chain_bytes(&self.desc) as usize).div_ceil(4)
    }

    pub(super) fn pixels(&self) -> &[u32] {
        unsafe { core::slice::from_raw_parts(self.memory.cast(), self.texture_words()) }
    }
}

pub(super) unsafe extern "system" fn describe(
    b: *mut Resource,
    out: *mut ResourceDesc,
) -> *mut ResourceDesc {
    unsafe {
        out.write_unaligned((*b).desc);
    }
    out
}
pub(super) unsafe extern "system" fn heap(
    b: *mut Resource,
    out: *mut HeapProperties,
    flags: *mut u32,
) -> i32 {
    unsafe {
        if !out.is_null() {
            out.write_unaligned((*b).heap);
        }
        if !flags.is_null() {
            flags.write_unaligned((*b).flags);
        }
    }
    0
}

// Resolve a GPU address to a live buffer while holding the scheduler
// lock. Committed buffers fit usize on both supported architectures.
// Keep the allocation's pointer provenance for all subsequent reads.
pub(super) unsafe fn buffer_range(
    d: *mut Device,
    location: u64,
    required: u32,
) -> Result<(*mut Resource, usize, usize), i32> {
    unsafe {
        for &p in &(*d).buffers {
            let Some(offset) = location.checked_sub(address(p)) else {
                continue;
            };
            if offset <= (*p).desc.width
                && u64::from(required) <= (*p).desc.width - offset
                && (*p).header.refs != 0
                && (*p).readable_buffer()
            {
                return Ok((p, offset as usize, ((*p).desc.width - offset) as usize));
            }
        }
    }
    Err(ARG)
}

pub(super) unsafe extern "system" fn address(b: *mut Resource) -> u64 {
    unsafe {
        if (*b).desc.dimension == BUFFER {
            (*b).memory.addr() as u64
        } else {
            0
        }
    }
}
pub(super) unsafe extern "system" fn map(
    b: *mut Resource,
    index: u32,
    range: *const Range,
    out: *mut *mut u8,
) -> i32 {
    let _guard = lock();
    unsafe {
        if index != 0 || (*b).heap.kind == DEFAULT {
            return ARG;
        }
        if !range.is_null() {
            let r = range.read_unaligned();
            if r.end > r.begin && r.end as u64 > (*b).desc.width {
                return ARG;
            }
        }
        let Some(n) = (*b).maps.checked_add(1) else {
            return MEMORY;
        };
        (*b).maps = n;
        if !out.is_null() {
            out.write((*b).memory);
        }
    }
    0
}

pub(super) unsafe extern "system" fn unmap(b: *mut Resource, index: u32, _: *const Range) {
    let _guard = lock();
    if index == 0 {
        unsafe { (*b).maps = (*b).maps.saturating_sub(1) }
    }
}

pub(super) unsafe extern "system" fn subresource(
    _: *mut Resource,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
) -> i32 {
    UNSUPPORTED
}

#[derive(Clone)]
pub(super) enum Op {
    Draw(graphics::Snapshot, Vec<graphics::Bound>),
    Dispatch(graphics::Dispatch, Vec<graphics::ComputeBinding>),
    // Dispatches retire in order, including device-backed word operations.
    // Keep an explicit barrier for lifetime checks, without changing state.
    UavBarrier(Option<Pin<Resource>>),
    Copy {
        from: Pin<Resource>,
        to: Pin<Resource>,
        levels: [Mips; 2],
        // A whole-resource copy transfers both packed components at once.
        plane: Option<u32>,
        src: usize,
        dst: usize,
        bytes: usize,
        rows: usize,
        src_pitch: usize,
        dst_pitch: usize,
    },
    Clear {
        target: Pin<Resource>,
        rect: deados_bindings::Rect,
        value: u32,
        // Color uses zero. The low two bits select depth and stencil.
        planes: u32,
    },
    Transition {
        buffer: Pin<Resource>,
        levels: Mips,
        before: u32,
        after: u32,
    },
}

impl Op {
    // The positions and lengths are checked before narrowing on i386.
    // Pins protect both allocations through replay and deferred execution.
    pub(super) unsafe fn copy(
        d: *mut Device,
        to: *mut Resource,
        dst: u64,
        from: *mut Resource,
        src: u64,
        length: Option<u64>,
    ) -> Result<Self, i32> {
        unsafe {
            if to == from || !belongs(to, &RESOURCE_TABLE, d) || !belongs(from, &RESOURCE_TABLE, d)
            {
                return Err(ARG);
            }
            let a = (*from).desc;
            let b = (*to).desc;
            if a.dimension != b.dimension
                || a.format != b.format
                || a.height != b.height
                || a.levels != b.levels
                || (length.is_none() && a.width != b.width)
                || (length.is_some() && a.dimension != BUFFER)
            {
                return Err(ARG);
            }
            let size = chain_bytes(&a);
            let target = chain_bytes(&b);
            let bytes = length.unwrap_or(size);
            if length.is_none() && size != target
                || src > size
                || bytes > size - src
                || dst > target
                || bytes > target - dst
                || (*to).heap.kind == UPLOAD
                || (*from).heap.kind == READBACK
            {
                return Err(ARG);
            }
            Ok(Self::Copy {
                from: Pin::new(from),
                to: Pin::new(to),
                levels: [Mips::all(&a), Mips::all(&b)],
                plane: None,
                src: src as usize,
                dst: dst as usize,
                bytes: bytes as usize,
                rows: 1,
                src_pitch: 0,
                dst_pitch: 0,
            })
        }
    }

    pub(super) unsafe fn transition(
        d: *mut Device,
        b: *const ResourceBarrier,
        list_kind: u32,
    ) -> Result<Self, i32> {
        unsafe {
            if (&raw const (*b).flags).read_unaligned() != 0 {
                return Err(UNSUPPORTED);
            }
            match (&raw const (*b).kind).read_unaligned() {
                0 => (),
                2 if list_kind != 3 => {
                    let p = (&raw const (*b).data.uav)
                        .read_unaligned()
                        .cast::<Resource>();
                    if p.is_null() {
                        return Ok(Self::UavBarrier(None));
                    }
                    if !belongs(p, &RESOURCE_TABLE, d) || !(*p).writable_buffer() {
                        return Err(ARG);
                    }
                    return Ok(Self::UavBarrier(Some(Pin::new(p))));
                }
                _ => return Err(UNSUPPORTED),
            }
            let t = (&raw const (*b).data.transition).read_unaligned();
            let p = t.resource.cast::<Resource>();
            if !belongs(p, &RESOURCE_TABLE, d)
                || (*p).heap.kind != DEFAULT
                || (t.subresource != u32::MAX && t.subresource >= Mips::all(&(*p).desc).count)
                || t.before == t.after
            {
                return Err(ARG);
            }
            if list_kind == 3 && (t.before == UNORDERED || t.after == UNORDERED)
                || !state_allowed(&(*p).desc, t.before)
                || !state_allowed(&(*p).desc, t.after)
            {
                return Err(UNSUPPORTED);
            }
            Ok(Self::Transition {
                buffer: Pin::new(p),
                levels: if t.subresource == u32::MAX {
                    Mips::all(&(*p).desc)
                } else {
                    Mips::one(t.subresource)
                },
                before: t.before,
                after: t.after,
            })
        }
    }

    // Validate the entire ExecuteCommandLists group before copying a
    // single byte. A view or copy touches only the levels it names.
    fn visit(&self, mut f: impl FnMut(*mut Resource, Mips, u32)) {
        match self {
            Self::Copy {
                from, to, levels, ..
            } => {
                f(from.0, levels[0], SOURCE);
                f(to.0, levels[1], DEST);
            }
            Self::Transition {
                buffer,
                levels,
                before,
                ..
            } => f(buffer.0, *levels, *before),
            Self::Clear { target, planes, .. } => {
                if *planes == 0 {
                    f(target.0, Mips::BASE, RENDER);
                } else {
                    for i in 0..2 {
                        if planes & (1 << i) != 0 {
                            f(target.0, Mips::one(i), DEPTH_WRITE);
                        }
                    }
                }
            }
            Self::Draw(draw, bound) => draw.visit(bound, f),
            Self::Dispatch(dispatch, bound) => dispatch.visit(bound, f),
            Self::UavBarrier(_) => (),
        }
    }

    pub(super) fn alive(&self) -> bool {
        let mut alive = match self {
            Self::Draw(draw, _) => draw.alive(),
            Self::Dispatch(dispatch, _) => dispatch.alive(),
            Self::UavBarrier(Some(p)) => unsafe { (*p.0).header.refs != 0 },
            _ => true,
        };
        self.visit(|p, _, _| unsafe {
            alive &= (*p).header.refs != 0;
        });
        alive
    }

    // Pins keep every allocation stable. The scheduler lock and the
    // sequential visit let read views overlap without aliasing state edits.
    fn states(&self, mut f: impl FnMut(&mut State, ResourceDesc, u32, u32)) {
        self.visit(|p, levels, want| unsafe {
            for i in levels.indices() {
                f(
                    &mut (*p).states[i as usize],
                    (*p).desc,
                    (*p).heap.kind,
                    want,
                );
            }
        });
    }

    pub(super) fn execute(ops: &[Self], copy_queue: bool) -> bool {
        for op in ops {
            op.states(|s, _, _, _| {
                s.trial = s.current;
                s.promoted_read = false;
            });
        }
        for op in ops {
            let mut valid = true;
            op.states(|s, desc, _, want| {
                if let Self::Transition { after, .. } = op {
                    valid &= s.trial == want || (s.trial == COMMON && desc.dimension == BUFFER);
                    s.trial = *after;
                    s.promoted_read = false;
                } else if depth_format(desc.format) || want == RENDER {
                    // Depth and render target use require explicit transitions.
                    valid &= s.trial == want;
                } else {
                    if s.trial == COMMON {
                        s.trial = want;
                        s.promoted_read = !matches!(want, DEST | UNORDERED);
                    } else if s.promoted_read && !matches!(want, DEST | UNORDERED) {
                        // Implicit read promotions accumulate, including
                        // shader and copy reads of one texture.
                        s.trial |= want;
                    }
                    valid &= s.trial & want == want;
                }
            });
            if !valid {
                return false;
            }
        }
        unsafe {
            for op in ops {
                match op {
                    Self::Copy {
                        from,
                        to,
                        src,
                        dst,
                        bytes,
                        rows,
                        src_pitch,
                        dst_pitch,
                        plane,
                        ..
                    } => {
                        // Disjoint subresources and all row bounds were
                        // checked at recording time. Pins keep both alive.
                        if from.0 != to.0
                            && plane.is_none()
                            && let Some(ok) = (*to.0).copy_color(
                                &*from.0,
                                [*src, *dst],
                                [*bytes, *rows],
                                [*src_pitch, *dst_pitch],
                            )
                        {
                            if !ok {
                                fail((*to.0).header.owner, FAIL);
                                return false;
                            }
                            continue;
                        }
                        if !(*from.0).resolve() || !(*to.0).resolve() || !(*to.0).discard_surface()
                        {
                            fail((*to.0).header.owner, FAIL);
                            return false;
                        }
                        (*to.0).sampled = [None, None];
                        (*to.0).decoded.clear();
                        for row in 0..*rows {
                            let source = (*from.0).memory.add(*src + row * src_pitch);
                            let destination = (*to.0).memory.add(*dst + row * dst_pitch);
                            if let Some(plane) = plane {
                                texture::copy_plane_row(
                                    *plane,
                                    *bytes,
                                    source,
                                    destination,
                                    (*from.0).desc.format == D24S8,
                                    (*to.0).desc.format == D24S8,
                                );
                            } else {
                                ptr::copy_nonoverlapping(source, destination, *bytes);
                            }
                        }
                    }
                    Self::Clear {
                        target,
                        rect,
                        value,
                        planes,
                    } => {
                        if !(*target.0).clear_plane(rect, *value, *planes) {
                            fail((*target.0).header.owner, FAIL);
                            return false;
                        }
                    }
                    Self::Draw(draw, bound) => {
                        if !draw.execute(bound) {
                            return false;
                        }
                    }
                    Self::Dispatch(dispatch, bound) => {
                        if !dispatch.execute(bound) {
                            return false;
                        }
                    }
                    Self::Transition { .. } | Self::UavBarrier(_) => (),
                }
            }
        }
        // Only buffers, copy queues and implicitly promoted reads
        // decay here. Explicit texture transitions survive submission.
        for op in ops {
            op.states(|s, desc, heap, _| {
                if heap == DEFAULT {
                    s.current = if copy_queue || desc.dimension == BUFFER || s.promoted_read {
                        COMMON
                    } else {
                        s.trial
                    };
                }
            });
        }
        true
    }
}
