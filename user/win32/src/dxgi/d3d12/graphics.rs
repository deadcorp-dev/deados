//! D3D12 command-list state. Attribute and index views snapshot
//! addresses at recording time. Buffer contents are read at queue execution.
use super::constants::{Buffer, Source, Words};
use super::indirect::Call;
use super::*;
use crate::{
    Rect,
    dxgi::d3d11::draw12::{Arguments, BufferView, Geometry, Inputs, ViewKind},
};

mod compute;
pub(super) use compute::{ComputeBinding, Dispatch};

#[derive(Clone)]
struct Tables {
    heaps: [Option<Pin<DescriptorHeap>>; 2],
    offsets: [Option<u32>; 64],
}
impl Default for Tables {
    fn default() -> Self {
        Self {
            heaps: [None, None],
            offsets: [None; 64],
        }
    }
}

#[derive(Clone)]
struct DepthView {
    image: Pin<Resource>,
    read_only: u32,
}

// The root signature budget limits the number of parameters to 64.
// A table heap change leaves direct GPU addresses intact.
struct Addresses([u64; 64]);

impl Default for Addresses {
    fn default() -> Self {
        Self([0; 64])
    }
}

#[derive(Default)]
struct RootState {
    root: Option<Pin<Root>>,
    constants: Words,
    addresses: Addresses,
    tables: Tables,
}

#[derive(Default)]
pub(super) struct Bindings {
    kind: u32,
    pipeline: Option<Pin<Pipeline>>,
    graphics: RootState,
    compute: RootState,
    topology: u32,
    viewport: Option<Viewport>,
    scissor: Option<Rect>,
    colors: views::Colors,
    depth: Option<DepthView>,
    stencil_ref: u8,
    factor: Option<[f32; 4]>,
    vertices: [Option<VertexBufferView>; 32],
    index: Option<IndexBufferView>,
}

impl Bindings {
    fn arguments(&mut self, compute: bool) -> &mut RootState {
        if compute {
            &mut self.compute
        } else {
            &mut self.graphics
        }
    }

    pub(super) fn reset_indirect(&mut self, signature: &indirect::Signature) -> Result<(), i32> {
        let state = self.arguments(signature.compute());
        signature.reset(state.root.as_ref(), &mut state.constants)
    }

    unsafe fn accept(&self, d: *mut Device, p: *mut Pipeline) -> bool {
        unsafe {
            belongs(p, &PIPELINE_TABLE, d)
                && (self.kind == 0 || self.kind == 2 && (*p).compute().is_ok())
        }
    }

    pub(super) unsafe fn initial(d: *mut Device, kind: u32, p: *mut Pipeline) -> Result<Self, i32> {
        let mut result = Self {
            kind,
            ..Self::default()
        };
        if !p.is_null() {
            if !unsafe { result.accept(d, p) } {
                return Err(ARG);
            }
            result.pipeline = Some(unsafe { Pin::new(p) });
        }
        Ok(result)
    }
}

pub(super) unsafe extern "system" fn clear_state(l: *mut List, p: *mut Pipeline) {
    unsafe {
        commands::bind(l, true, |d, s| {
            *s = Bindings::initial(d, s.kind, p)?;
            Ok(())
        })
    }
}
pub(super) unsafe extern "system" fn pipeline(l: *mut List, p: *mut Pipeline) {
    unsafe {
        commands::bind(l, true, |d, s| {
            if !s.accept(d, p) {
                return Err(ARG);
            }
            s.pipeline = Some(Pin::new(p));
            Ok(())
        })
    }
}
pub(super) unsafe extern "system" fn root<const CS: bool>(l: *mut List, p: *mut Root) {
    unsafe {
        commands::bind(l, CS, |d, bindings| {
            let s = bindings.arguments(CS);
            if !p.is_null() && !belongs(p, &ROOT_TABLE, d) {
                return Err(ARG);
            }
            if s.root.as_ref().map(|r| r.0) != Some(p) {
                s.constants = Words::default();
                s.addresses = Addresses::default();
                s.tables.offsets.fill(None);
                s.root = (!p.is_null()).then(|| Pin::new(p));
            }
            Ok(())
        })
    }
}
pub(super) unsafe extern "system" fn constant<const CS: bool>(
    l: *mut List,
    slot: u32,
    value: u32,
    offset: u32,
) {
    unsafe { constants::<CS>(l, slot, 1, &value, offset) }
}
pub(super) unsafe extern "system" fn constants<const CS: bool>(
    l: *mut List,
    slot: u32,
    count: u32,
    values: *const u32,
    offset: u32,
) {
    unsafe {
        commands::bind(l, CS, |_, bindings| {
            let s = bindings.arguments(CS);
            let key = &(*s.root.as_ref().ok_or(ARG)?.0).key;
            let b = key
                .constants
                .iter()
                .find(|b| b.parameter == slot)
                .ok_or(ARG)?;
            let Source::Inline { first, words: max } = b.source else {
                return Err(ARG);
            };
            if offset > max || count > max - offset || (values.is_null() && count != 0) {
                return Err(ARG);
            }
            for i in 0..count as usize {
                let at = offset as usize + i;
                s.constants.0[first + at / 4][at % 4] =
                    f32::from_bits(values.add(i).read_unaligned());
            }
            Ok(())
        })
    }
}
pub(super) unsafe extern "system" fn constant_buffer<const CS: bool>(
    l: *mut List,
    parameter: u32,
    address: u64,
) {
    unsafe {
        commands::bind(l, CS, |_, bindings| {
            let s = bindings.arguments(CS);
            let key = &(*s.root.as_ref().ok_or(ARG)?.0).key;
            if address == 0
                || address % constants::ALIGNMENT != 0
                || !key
                    .constants
                    .iter()
                    .any(|b| b.parameter == parameter && matches!(b.source, Source::Root { .. }))
            {
                return Err(ARG);
            }
            s.addresses.0[parameter as usize] = address;
            Ok(())
        })
    }
}
pub(super) unsafe extern "system" fn buffer_address<const CS: bool, const WRITE: bool>(
    l: *mut List,
    parameter: u32,
    address: u64,
) {
    unsafe {
        commands::bind(l, CS, |_, bindings| {
            let s = bindings.arguments(CS);
            let key = &(*s.root.as_ref().ok_or(ARG)?.0).key;
            if address == 0
                || address % 4 != 0
                || !key
                    .ranges
                    .iter()
                    .any(|r| r.root && r.writable == WRITE && r.parameter == parameter)
            {
                return Err(ARG);
            }
            s.addresses.0[parameter as usize] = address;
            Ok(())
        })
    }
}

pub(super) unsafe extern "system" fn heaps(
    l: *mut List,
    count: u32,
    data: *const *mut DescriptorHeap,
) {
    unsafe {
        commands::bind(l, true, |d, s| {
            if count > 2 || count != 0 && data.is_null() {
                return Err(ARG);
            }
            let mut next = [None, None];
            for i in 0..count as usize {
                let h = data.add(i).read_unaligned();
                if !belongs(h, &HEAP_TABLE, d) {
                    return Err(ARG);
                }
                let kind = (*h).shader_heap()?;
                if next[kind].is_some() {
                    return Err(ARG);
                }
                next[kind] = Some(Pin::new(h));
            }
            // SetDescriptorHeaps replaces both bindings. A redundant
            // call preserves all previously set root table addresses.
            if next
                .iter()
                .zip(&s.graphics.tables.heaps)
                .any(|(a, b)| a.as_ref().map(|p| p.0) != b.as_ref().map(|p| p.0))
            {
                for state in [&mut s.graphics, &mut s.compute] {
                    state.tables.offsets.fill(None);
                    state.tables.heaps = next.clone();
                }
            }
            Ok(())
        })
    }
}

pub(super) unsafe extern "system" fn table<const CS: bool>(
    l: *mut List,
    parameter: u32,
    address: u64,
) {
    unsafe {
        commands::bind(l, CS, |_, bindings| {
            let s = bindings.arguments(CS);
            let key = &(*s.root.as_ref().ok_or(ARG)?.0).key;
            let kind = key.table(parameter)?;
            let heap = s.tables.heaps[kind].as_ref().ok_or(ARG)?;
            s.tables.offsets[parameter as usize] = Some((*heap.0).index(address)?);
            Ok(())
        })
    }
}

pub(super) unsafe extern "system" fn topology(l: *mut List, kind: u32) {
    unsafe {
        commands::update(l, |_, s| {
            if !matches!(kind, 0 | 4 | 5) {
                return Err(UNSUPPORTED);
            }
            s.topology = kind;
            Ok(())
        })
    }
}
pub(super) unsafe extern "system" fn viewports(l: *mut List, n: u32, data: *const Viewport) {
    unsafe {
        commands::update(l, |_, s| {
            s.viewport = match n {
                0 => None,
                1 if !data.is_null() => {
                    let v = data.read_unaligned();
                    if ![v.x, v.y, v.width, v.height].iter().all(|n| n.is_finite())
                        || v.width < 0.
                        || v.height < 0.
                        || v.x < -32768.
                        || v.y < -32768.
                        || v.x + v.width > 32767.
                        || v.y + v.height > 32767.
                        || !(0.0..=1.0).contains(&v.min)
                        || !(0.0..=1.0).contains(&v.max)
                    {
                        return Err(ARG);
                    }
                    Some(v)
                }
                1 => return Err(ARG),
                _ => return Err(UNSUPPORTED),
            };
            Ok(())
        })
    }
}
pub(super) unsafe extern "system" fn scissors(l: *mut List, n: u32, data: *const Rect) {
    unsafe {
        commands::update(l, |_, s| {
            s.scissor = match n {
                0 => None,
                1 if !data.is_null() => {
                    let r = data.read_unaligned();
                    if r.left > r.right || r.top > r.bottom {
                        return Err(ARG);
                    }
                    Some(r)
                }
                1 => return Err(ARG),
                _ => return Err(UNSUPPORTED),
            };
            Ok(())
        })
    }
}
pub(super) unsafe extern "system" fn stencil_ref(l: *mut List, value: u32) {
    unsafe {
        commands::update(l, |_, s| {
            s.stencil_ref = value as u8;
            Ok(())
        })
    }
}

pub(super) unsafe extern "system" fn blend_factor(l: *mut List, factor: *const [f32; 4]) {
    unsafe {
        commands::update(l, |_, s| {
            s.factor = if factor.is_null() {
                None
            } else {
                let v = factor.read_unaligned();
                if !v.iter().all(|c| c.is_finite()) {
                    return Err(ARG);
                }
                Some(v.map(|c| c.clamp(0., 1.)))
            };
            Ok(())
        })
    }
}

pub(super) unsafe extern "system" fn targets(
    l: *mut List,
    n: u32,
    handles: *const usize,
    contiguous: i32,
    depth: *const usize,
) {
    unsafe {
        commands::update(l, |d, s| {
            let colors = views::colors(d, handles, n as usize, contiguous != 0)?;
            s.depth = if depth.is_null() {
                None
            } else {
                let (p, read_only) = views::resolve_depth(d, depth.read_unaligned())?;
                Some(DepthView {
                    image: Pin::new(p),
                    read_only,
                })
            };
            s.colors = colors;
            Ok(())
        })
    }
}
pub(super) unsafe extern "system" fn vertex_buffers(
    l: *mut List,
    first: u32,
    n: u32,
    views: *const VertexBufferView,
) {
    unsafe {
        commands::update(l, |_, s| {
            if first > 32 || n > 32 - first {
                return Err(ARG);
            }
            for i in 0..n as usize {
                let slot = &mut s.vertices[first as usize + i];
                if views.is_null() {
                    *slot = None;
                } else {
                    let v = views.add(i).read_unaligned();
                    if v.stride > 2048 {
                        return Err(ARG);
                    }
                    *slot = (v.address != 0).then_some(v);
                }
            }
            Ok(())
        })
    }
}
pub(super) unsafe extern "system" fn indices(l: *mut List, data: *const IndexBufferView) {
    unsafe {
        commands::update(l, |_, s| {
            s.index = if data.is_null() {
                None
            } else {
                let i = data.read_unaligned();
                if !matches!(i.format, 42 | 57) {
                    return Err(ARG);
                }
                Some(i)
            };
            Ok(())
        })
    }
}

struct Stream {
    resource: Pin<Resource>,
    offset: usize,
    size: usize,
    stride: u32,
    slot: usize,
}
impl Stream {
    unsafe fn bind(
        d: *mut Device,
        address: u64,
        size: u32,
        stride: u32,
        slot: usize,
    ) -> Result<Self, i32> {
        unsafe {
            let (p, offset, _) = resource::buffer_range(d, address, size)?;
            Ok(Self {
                resource: Pin::new(p),
                offset,
                size: size as usize,
                stride,
                slot,
            })
        }
    }
    fn bytes(&self) -> &[u8] {
        // The pin keeps storage stable and bind checked both endpoints.
        unsafe { (*self.resource.0).buffer_slice(self.offset, self.size) }
    }
}

// A submitted batch owns pins to the resources selected by its tables.
// It does not depend on later heap writes, even during a queue wait.
#[derive(Clone)]
pub(super) enum Bound {
    Constant(Buffer),
    Texture(usize, u32, Pin<Resource>, Mips),
    Elements(usize, u32, Pin<Resource>, BufferView),
    NullTexture(usize),
    Sampler(usize, u32, SamplerDesc),
}

impl Addresses {
    // Capture resources before a command list can rebind their GPU
    // addresses. Only the shader-visible stages consume each descriptor.
    unsafe fn record(
        &self,
        d: *mut Device,
        key: &pipeline::LayoutKey,
        shaders: &crate::dxgi::d3d11::draw12::Shaders,
    ) -> Result<Vec<Bound>, i32> {
        let mut roots = Vec::new();
        for (index, b) in key.constants.iter().enumerate() {
            if matches!(b.source, Source::Root { .. }) && b.used(shaders) {
                let address = self.0[b.parameter as usize];
                let view = unsafe { constants::View::resolve(d, address, None)? };
                roots.try_reserve(1).map_err(|_| MEMORY)?;
                roots.push(Bound::Constant(unsafe { view.pin(index)? }));
            }
        }
        for r in key.ranges.iter().filter(|r| r.root && !r.writable) {
            let slot = r.first as usize;
            for (stage, state) in [(1, resource::NON_PIXEL), (5, resource::PIXEL)] {
                if r.visibility != 0 && r.visibility != stage
                    || shaders.requirements(stage).0 & (1u128 << slot) == 0
                {
                    continue;
                }
                let address = self.0[r.parameter as usize];
                let (p, start, available) = unsafe { resource::buffer_range(d, address, 4)? };
                let view = shaders.root_view(stage, slot, start, available)?;
                roots.try_reserve(1).map_err(|_| MEMORY)?;
                roots.push(Bound::Elements(slot, state, unsafe { Pin::new(p) }, view));
            }
        }
        Ok(roots)
    }
}

pub(super) struct Draw {
    tables: Tables,
    pipeline: Pin<Pipeline>,
    root: Pin<Root>,
    colors: views::Colors,
    depth: Option<DepthView>,
    stencil_ref: u8,
    factor: [f32; 4],
    args: Call<Arguments>,
    constants: Words,
    roots: Vec<Bound>,
    viewport: Viewport,
    scissor: Rect,
    topology: u32,
    streams: Vec<Stream>,
    index: Option<Stream>,
}

// A list and any number of queued replays share one immutable snapshot.
// All owners are acquired and released under the D3D12 scheduler lock.
// Keep the allocation fallible without inflating every copy/barrier op.
struct Recorded<T> {
    owners: usize,
    value: T,
}

pub(super) struct Shared<T>(*mut Recorded<T>);

impl<T> Shared<T> {
    fn new(value: T) -> Result<Self, i32> {
        unsafe {
            let at = alloc(Layout::new::<Recorded<T>>()).cast::<Recorded<T>>();
            if at.is_null() {
                return Err(MEMORY);
            }
            at.write(Recorded { owners: 1, value });
            Ok(Self(at))
        }
    }

    fn get(&self) -> &T {
        // Only the disjoint count can change until the last owner drops.
        unsafe { &(*self.0).value }
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        unsafe {
            (*self.0).owners += 1;
        }
        Self(self.0)
    }
}
impl<T> Drop for Shared<T> {
    fn drop(&mut self) {
        unsafe {
            (*self.0).owners -= 1;
            if (*self.0).owners == 0 {
                ptr::drop_in_place(self.0);
                dealloc(self.0.cast(), Layout::new::<Recorded<T>>());
            }
        }
    }
}

pub(super) type Snapshot = Shared<Draw>;
impl Shared<Draw> {
    pub(super) unsafe fn record(
        d: *mut Device,
        s: &Bindings,
        args: Call<Arguments>,
    ) -> Result<Self, i32> {
        unsafe {
            let pipeline = s.pipeline.as_ref().ok_or(ARG)?;
            let root = s.graphics.root.as_ref().ok_or(ARG)?;
            let mut images = s.colors.images.iter().flatten();
            let desc = (*images.next().ok_or(UNSUPPORTED)?.0).desc;
            for pin in images {
                let t = (*pin.0).desc;
                if t.width != desc.width || t.height != desc.height {
                    return Err(UNSUPPORTED);
                }
            }
            let p = &*pipeline.0;
            let shaders = p.graphics()?;
            if (*p.root.0).key != (*root.0).key
                || p.formats != s.colors.formats
                || s.topology == 0
                || matches!(&args, Call::Direct(a) if a.start.checked_add(a.count).is_none())
            {
                return Err(ARG);
            }
            if let Some(view) = &s.depth {
                let z = (*view.image.0).desc;
                if z.format != p.depth_format
                    || z.width != desc.width
                    || z.height != desc.height
                    || (view.read_only & 1 != 0 && shaders.writes_depth())
                    || (view.read_only & 2 != 0 && shaders.writes_stencil())
                {
                    return Err(ARG);
                }
            } else if p.depth_format != 0 {
                return Err(ARG);
            }
            let roots = s.graphics.addresses.record(d, &(*root.0).key, shaders)?;
            let mut slots = shaders.slots;
            let mut streams = Vec::new();
            streams
                .try_reserve_exact(slots.count_ones() as usize)
                .map_err(|_| MEMORY)?;
            while slots != 0 {
                let slot = slots.trailing_zeros() as usize;
                slots &= slots - 1;
                let v = s.vertices[slot].ok_or(ARG)?;
                streams.push(Stream::bind(d, v.address, v.size, v.stride, slot)?);
            }
            let index = if args.indexed() {
                let i = s.index.ok_or(ARG)?;
                let width = if i.format == 57 { 2 } else { 4 };
                if i.address % u64::from(width) != 0
                    || matches!(&args, Call::Direct(a) if a.start + a.count > i.size / width)
                {
                    return Err(ARG);
                }
                Some(Stream::bind(d, i.address, i.size, width, 0)?)
            } else {
                None
            };
            let mut rect = s.scissor.ok_or(ARG)?;
            rect.left = rect.left.clamp(0, desc.width as i32);
            rect.right = rect.right.clamp(0, desc.width as i32);
            rect.top = rect.top.clamp(0, desc.height as i32);
            rect.bottom = rect.bottom.clamp(0, desc.height as i32);
            let viewport = s.viewport.ok_or(ARG)?;
            Self::new(Draw {
                tables: s.graphics.tables.clone(),
                pipeline: pipeline.clone(),
                root: root.clone(),
                colors: s.colors.clone(),
                depth: s.depth.clone(),
                stencil_ref: s.stencil_ref,
                factor: s.factor.unwrap_or([1.; 4]),
                args,
                constants: s.graphics.constants,
                roots,
                viewport,
                scissor: rect,
                topology: s.topology,
                streams,
                index,
            })
        }
    }
    pub(super) fn alive(&self) -> bool {
        let draw = self.get();
        draw.args.alive()
            && unsafe { (*draw.pipeline.0).header.refs != 0 && (*draw.root.0).header.refs != 0 }
    }
    // Resolve only registers consumed by the shaders. Version 1.0 and
    // volatile 1.1 tables may be edited between Close and submission.
    pub(super) fn bind(&self) -> Result<Vec<Bound>, i32> {
        unsafe {
            let draw = self.get();
            let key = &(*draw.root.0).key;
            let shaders = (*draw.pipeline.0).graphics()?;
            let (vt, vs) = shaders.requirements(1);
            let (pt, ps) = shaders.requirements(5);
            let mut result = Vec::new();
            result
                .try_reserve_exact(
                    (vt.count_ones() + pt.count_ones() + vs.count_ones() + ps.count_ones())
                        as usize
                        + key
                            .constants
                            .iter()
                            .filter(|b| matches!(b.source, Source::Table { .. }))
                            .count(),
                )
                .map_err(|_| MEMORY)?;
            for (index, b) in key.constants.iter().enumerate() {
                let Source::Table { offset, .. } = b.source else {
                    continue;
                };
                if !b.used(shaders) {
                    continue;
                }
                let heap = draw.tables.heaps[0].as_ref().ok_or(ARG)?;
                let start = draw.tables.offsets[b.parameter as usize].ok_or(ARG)?;
                let at = start.checked_add(offset).ok_or(ARG)?;
                match (*heap.0).entry(at)? {
                    views::Entry::Constant(Some(view)) => {
                        result.push(Bound::Constant(view.pin(index)?))
                    }
                    // The empty shader slice returns zero for every index.
                    views::Entry::Constant(None) => {}
                    _ => return Err(ARG),
                }
            }
            // Visibility is part of the register lookup. A vertex table
            // and a pixel table can assign the same slot to different SRVs.
            let stages = |visibility: u32, vertex: bool, pixel: bool| {
                let v = if vertex && visibility != 5 {
                    resource::NON_PIXEL
                } else {
                    0
                };
                let p = if pixel && visibility != 1 {
                    resource::PIXEL
                } else {
                    0
                };
                v | p
            };
            let sampler_stages = |visibility, slot| {
                let bit = 1u16 << slot;
                stages(visibility, vs & bit != 0, ps & bit != 0)
            };
            for s in &key.samplers {
                let state = sampler_stages(s.visibility, s.register);
                if state != 0 {
                    result.push(Bound::Sampler(s.register as usize, state, s.desc));
                }
            }
            for r in key.ranges.iter().filter(|r| !r.root && !r.writable) {
                for i in 0..r.count {
                    let slot = (r.first + i) as usize;
                    let state = if r.heap == 0 {
                        let bit = 1u128 << slot;
                        stages(r.visibility, vt & bit != 0, pt & bit != 0)
                    } else {
                        sampler_stages(r.visibility, slot as u32)
                    };
                    if state == 0 {
                        continue;
                    }
                    let heap = draw.tables.heaps[r.heap].as_ref().ok_or(ARG)?;
                    let start = draw.tables.offsets[r.parameter as usize].ok_or(ARG)?;
                    let at = start.checked_add(r.offset + i).ok_or(ARG)?;
                    let accepts = |view| {
                        (state & resource::NON_PIXEL == 0 || shaders.accepts_view(1, slot, view))
                            && (state & resource::PIXEL == 0 || shaders.accepts_view(5, slot, view))
                    };
                    match (*heap.0).entry(at)? {
                        views::Entry::Shader {
                            resource: p,
                            levels: mips,
                            line,
                        } if r.heap == 0 && accepts(ViewKind::Texture { line }) => {
                            if p.is_null() {
                                if state & resource::PIXEL != 0 {
                                    result.push(Bound::NullTexture(slot));
                                }
                                continue;
                            }
                            if draw.colors.contains(p) || (*p.cast::<Header>()).refs == 0 {
                                return Err(ARG);
                            }
                            result.push(Bound::Texture(slot, state, Pin::new(p), mips));
                        }
                        views::Entry::Buffer(p, view)
                            if r.heap == 0 && accepts(ViewKind::Buffer(view)) =>
                        {
                            // A null buffer has no backing storage. The
                            // interpreter returns four zero components.
                            if !p.is_null() {
                                if (*p.cast::<Header>()).refs == 0 {
                                    return Err(ARG);
                                }
                                result.push(Bound::Elements(slot, state, Pin::new(p), view));
                            }
                        }
                        views::Entry::Sampler(s) if r.heap == 1 => {
                            result.push(Bound::Sampler(slot, state, s))
                        }
                        _ => return Err(ARG),
                    }
                }
            }
            Ok(result)
        }
    }

    pub(super) fn visit(&self, bound: &[Bound], mut f: impl FnMut(*mut Resource, Mips, u32)) {
        let draw = self.get();
        draw.args.visit(&mut f);
        for pin in draw.colors.images.iter().flatten() {
            f(pin.0, Mips::BASE, resource::RENDER);
        }
        if let Some(view) = &draw.depth {
            let format = unsafe { (*view.image.0).desc.format };
            for plane in 0..resource::planes(format) {
                let state = if view.read_only & (1 << plane) != 0 {
                    resource::DEPTH_READ
                } else {
                    resource::DEPTH_WRITE
                };
                f(view.image.0, Mips::one(plane), state);
            }
        }
        for b in draw.roots.iter().chain(bound) {
            match b {
                Bound::Texture(_, state, view, mips) => f(view.0, *mips, *state),
                Bound::Elements(_, state, view, _) => f(view.0, Mips::BASE, *state),
                Bound::Constant(buffer) => f(buffer.pin.0, Mips::BASE, resource::VERTEX_CONSTANT),
                _ => {}
            }
        }
        for s in &draw.streams {
            f(s.resource.0, Mips::BASE, resource::VERTEX_CONSTANT);
        }
        if let Some(i) = &draw.index {
            f(i.resource.0, Mips::BASE, 2);
        }
    }
    pub(super) fn execute(&self, bound: &[Bound]) -> bool {
        let draw = self.get();
        draw.args.draws(&draw.constants, |args, words| {
            if args.count == 0 || args.instances == 0 {
                return true;
            }
            let Some(end) = args.start.checked_add(args.count) else {
                return false;
            };
            if let Some(index) = &draw.index
                && end as usize > index.size / index.stride as usize
            {
                return false;
            }
            self.draw_one(bound, args, words)
        })
    }

    fn draw_one(&self, bound: &[Bound], args: Arguments, values: &Words) -> bool {
        let draw = self.get();
        let r = draw.scissor;
        if r.left >= r.right
            || r.top >= r.bottom
            || draw.viewport.width == 0.
            || draw.viewport.height == 0.
        {
            return true;
        }
        // Buffer resources and color targets have different dimensions
        // and distinct allocations. Read views may alias one another.
        let mut vertices = [None; 32];
        for v in &draw.streams {
            vertices[v.slot] = Some((v.bytes(), v.stride));
        }
        let shaders = unsafe { (*draw.pipeline.0).graphics().unwrap() };
        let mut inputs = Inputs::new();
        let bindings = unsafe { &(*draw.root.0).key.constants };
        for b in bindings {
            if let Source::Inline { first, words } = b.source {
                b.install(
                    &mut inputs,
                    &values.0[first..first + words.div_ceil(4) as usize],
                );
            }
        }
        // Shader views can alias each other. Complete every mutable
        // resolve and upload before borrowing any source pixel slices.
        for b in draw.roots.iter().chain(bound) {
            match b {
                Bound::Constant(buffer) => buffer.install(bindings, &mut inputs),
                Bound::Sampler(slot, state, s) => {
                    if state & resource::NON_PIXEL != 0 {
                        inputs.vertex.samplers[*slot] = Some(s);
                    }
                    if state & resource::PIXEL != 0 {
                        inputs.pixel.samplers[*slot] = Some(s);
                    }
                }
                Bound::Elements(slot, state, pin, view) => {
                    // The pinned allocation cannot change size. Slice it
                    // only after previous commands have finished writing.
                    let bytes = unsafe { (*pin.0).buffer_slice(0, (*pin.0).desc.width as usize) };
                    if state & resource::NON_PIXEL != 0
                        && !inputs.vertex.buffer(*slot, *view, bytes)
                        || state & resource::PIXEL != 0 && !inputs.pixel.buffer(*slot, *view, bytes)
                    {
                        return false;
                    }
                }
                Bound::NullTexture(slot) => inputs.null_textures |= 1u128 << slot,
                Bound::Texture(_, _, p, _) => unsafe {
                    if !(*p.0).prepare() {
                        fail((*p.0.cast::<Header>()).owner, FAIL);
                        return false;
                    }
                },
            }
        }
        // The scheduler holds the pins. Recording rejected duplicate
        // images and submission rejected shader feedback on every slot.
        let mut targets = draw
            .colors
            .images
            .each_ref()
            .map(|view| view.as_ref().map(|pin| unsafe { &mut *pin.0 }));
        let Some(target) = targets.iter().flatten().next() else {
            return false;
        };
        if target.resident() {
            let view = |(selected, sampler)| {
                bound.iter().find_map(|b| {
                    let Bound::Texture(slot, state, pin, mips) = b else {
                        return None;
                    };
                    if state & resource::PIXEL == 0 || *slot != selected {
                        return None;
                    }
                    let format = unsafe { (*pin.0).desc.format };
                    Some((
                        pin.0,
                        *mips,
                        inputs.frame_sampler(sampler, mips.count, format)?,
                    ))
                })
            };
            inputs.device = shaders
                .device_texture(&inputs.pixel_constants, inputs.null_textures)
                .and_then(|(first, second)| {
                    let (a, levels, mut sampling) = view(first)?;
                    let mut handles = [0; 2];
                    let mut sibling = None;
                    if let Some(other) = second {
                        let (b, other_levels, other_sampling) = view(other)?;
                        sampling =
                            sampling.pair(other_sampling, &crate::graphics_api::frame::API)?;
                        // Both handles must survive until the draw. Equal
                        // ranges share one upload, even across samplers.
                        let distinct = a == b && levels != other_levels;
                        sibling = distinct.then_some(other_levels);
                        handles[1] = unsafe {
                            (*b).texture_handle(other_levels, distinct.then_some(levels))?
                        };
                    }
                    handles[0] = unsafe { (*a).texture_handle(levels, sibling)? };
                    Some((handles, sampling))
                });
        }
        for b in bound {
            if let Bound::Texture(slot, state, p, mips) = b {
                // bind rejected feedback and pinned each allocation.
                let (desc, pixels) = unsafe { (*p.0).input(*mips) };
                if state & resource::NON_PIXEL != 0 {
                    inputs.vertex.texture(*slot, &desc, pixels);
                }
                if state & resource::PIXEL != 0 {
                    inputs.pixel.texture(*slot, &desc, pixels);
                }
            }
        }
        let g = Geometry {
            inputs: &inputs,
            factor: draw.factor,
            stencil_ref: draw.stencil_ref,
            arguments: args,
            topology: draw.topology,
            vertices,
            indices: draw.index.as_ref().map(|s| (s.bytes(), s.stride)),
            viewport: draw.viewport,
            scissor: r,
            width: target.desc.width as u32,
            height: target.desc.height,
            format: target.desc.format,
        };
        // Depth is never a color target or shader resource. The recorded
        // view keeps its allocation stable through the whole draw.
        Resource::draw(
            &mut targets,
            shaders,
            &g,
            draw.depth.as_ref().map(|view| &view.image),
        )
    }
}

pub(super) unsafe extern "system" fn draw(
    l: *mut List,
    count: u32,
    instances: u32,
    start: u32,
    first_instance: u32,
) {
    unsafe {
        commands::draw(
            l,
            Arguments {
                count,
                instances,
                start,
                base: None,
                first_instance,
            },
        )
    }
}
pub(super) unsafe extern "system" fn indexed(
    l: *mut List,
    count: u32,
    instances: u32,
    start: u32,
    base: i32,
    first_instance: u32,
) {
    unsafe {
        commands::draw(
            l,
            Arguments {
                count,
                instances,
                start,
                base: Some(base),
                first_instance,
            },
        )
    }
}
