//! Immediate context bindings. Applications serialize context commands.
use super::program::{CBUFFERS, Compute, ComputeError, INPUTS, Program, Signature};
use super::*;
mod address;
mod dispatch;
pub(super) use dispatch::*;
mod filter;
mod fragment;
mod input;
mod queries;
pub(super) use queries::*;
mod raster;
pub(super) use raster::Batch;
mod state;
mod stream;
pub(super) use state::*;
pub(super) use stream::*;

const VERTEX: Guid = guid(0x3b301d64_d678_4289_8897_22f8928b72f3);
const PIXEL: Guid = guid(0xea82e40d_51dc_4f33_93d4_db7c9125ae8c);
const GEOMETRY: Guid = guid(0x38325b96_effb_4022_ba02_2e795b70275c);
const COMPUTE: Guid = guid(0x4f5b196e_c2bd_495e_bd01_1fded38e4969);
const INPUT: Guid = guid(0xe4819ddc_4cf0_4025_bd26_5de82a3e07b7);

pub(super) unsafe fn pin<T: Interface>(p: *mut T) {
    if !p.is_null() {
        unsafe {
            (*T::refs(p)).fetch_add(PIN, Ordering::Relaxed);
        }
    }
}
pub(super) unsafe fn unpin<T: Interface>(p: *mut T) {
    if !p.is_null() {
        unsafe {
            if T::decrement(p, PIN) == PIN {
                T::destroy(p);
            }
        }
    }
}

struct Slot<T: Interface>(*mut T);
impl<T: Interface> Default for Slot<T> {
    fn default() -> Self {
        Self(ptr::null_mut())
    }
}
impl<T: Interface> Drop for Slot<T> {
    fn drop(&mut self) {
        unsafe { unpin(self.0) }
    }
}
impl<T: Interface> Slot<T> {
    unsafe fn set(&mut self, p: *mut T) {
        unsafe {
            pin(p);
            unpin(core::mem::replace(&mut self.0, p));
        }
    }
    unsafe fn get(&self, out: *mut *mut T) {
        if !out.is_null() {
            unsafe {
                if !self.0.is_null() {
                    add(self.0);
                }
                out.write(self.0);
            }
        }
    }
}

#[repr(C)]
pub(super) struct Element {
    name: *const u8,
    index: u32,
    format: u32,
    slot: u32,
    offset: u32,
    class: u32,
    step: u32,
}
#[repr(C)]
#[derive(Default, Copy, Clone)]
pub(super) struct Viewport {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    min: f32,
    max: f32,
}
const _: () = {
    assert!(size_of::<Element>() == 32 && core::mem::offset_of!(Element, offset) == 20);
    assert!(
        core::mem::offset_of!(Element, class) == 24 && core::mem::offset_of!(Element, step) == 28
    );
    assert!(size_of::<Viewport>() == 24 && core::mem::offset_of!(Viewport, min) == 16);
};

#[derive(Default)]
struct Stream {
    buffer: Slot<Resource>,
    stride: u32,
    offset: u32,
}

struct GraphicsViews {
    slots: [Slot<View>; program::GRAPHICS_SLOTS],
}

impl Default for GraphicsViews {
    fn default() -> Self {
        Self {
            slots: core::array::from_fn(|_| Slot::default()),
        }
    }
}

#[derive(Default)]
pub(super) struct Pipeline {
    predication: Predication,
    layout: Slot<ShaderObject>,
    // Indexed by the DXBC program type (PS, VS, GS, HS, DS, CS).
    shaders: [Slot<ShaderObject>; 6],
    constants: [Slot<Resource>; 3],
    cs_constants: [Slot<Resource>; CBUFFERS],
    vs_srv: GraphicsViews,
    cs_srv: GraphicsViews,
    cs_uav: Slot<View>,
    streams: [Stream; input::SLOTS],
    so: [stream::Target; 4],
    index: Slot<Resource>,
    index_offset: u32,
    index_format: u32,
    topology: u32,
    viewport: Option<Viewport>,
    targets: [Slot<View>; 4],
    depth: Slot<View>,
    ps_srv: GraphicsViews,
    // PS, VS and CS bindings have independent lifetimes.
    samplers: [[Slot<State>; program::SAMPLERS]; 3],
    output: Output,
}

enum Payload {
    Code(Program),
    Stream(Program, stream::Declaration),
    Kernel(Compute),
    Layout(Signature, [Option<input::Attribute>; 4]),
}
#[repr(C)]
pub(super) struct ShaderObject {
    table: *const Method,
    refs: AtomicU64,
    device: *mut Device,
    id: Guid,
    payload: Payload,
}
impl Interface for ShaderObject {
    unsafe fn refs(this: *mut Self) -> *const AtomicU64 {
        unsafe { &raw const (*this).refs }
    }
    unsafe fn supports(this: *mut Self, id: Guid) -> bool {
        let obj = unsafe { &*this };
        if unsafe { (*obj.device).api != Api::Eleven } {
            if id == TEN_CHILD {
                return true;
            }
            return id
                == match obj.id {
                    INPUT => guid(0x9b7e4c0b_342c_4106_a19f_4f2704f689f0),
                    VERTEX => guid(0x9b7e4c0a_342c_4106_a19f_4f2704f689f0),
                    PIXEL => guid(0x4968b601_9d00_4cde_8346_8e7f675819b6),
                    GEOMETRY => guid(0x6316be88_54cd_4040_ab44_20461bc81f68),
                    _ => return false,
                };
        }
        id == CHILD || id == obj.id
    }
    unsafe fn device(this: *mut Self) -> *mut Device {
        unsafe { (*this).device }
    }
    unsafe fn destroy(p: *mut Self) {
        unsafe {
            // Compute programs own a fallibly allocated instruction vector.
            ptr::drop_in_place(p);
            dealloc(p.cast(), Layout::new::<Self>())
        }
    }
}

pub(super) unsafe extern "system" fn shader_device(p: *mut ShaderObject, out: *mut *mut Device) {
    unsafe { owner((*p).device, out) }
}

unsafe fn create(d: *mut Device, id: Guid, payload: Payload, out: *mut *mut ShaderObject) -> i32 {
    if out.is_null() {
        return 1;
    }
    let p = allocate(ShaderObject {
        table: SHADER_TABLE.as_ptr(),
        refs: AtomicU64::new(1),
        device: d,
        id,
        payload,
    });
    if p.is_null() {
        return MEMORY;
    }
    unsafe {
        add(d);
        out.write(p);
    }
    0
}

unsafe fn decode(
    level: u32,
    code: *const u8,
    len: usize,
    stage: u8,
    out: *mut *mut ShaderObject,
) -> Result<Payload, i32> {
    unsafe {
        if !out.is_null() {
            out.write(ptr::null_mut());
        }
        if code.is_null() || !(32..=1 << 20).contains(&len) {
            return Err(ARG);
        }
        let bytes = core::slice::from_raw_parts(code, len);
        if stage == 5 {
            Compute::parse_for_level(bytes, level)
                .map(Payload::Kernel)
                .map_err(|e| match e {
                    ComputeError::Invalid => ARG,
                    ComputeError::Memory => MEMORY,
                })
        } else {
            Program::parse_for_level(bytes, stage, level)
                .map(Payload::Code)
                .ok_or(ARG)
        }
    }
}

pub(super) unsafe extern "system" fn shader<const STAGE: usize>(
    d: *mut Device,
    code: *const u8,
    len: usize,
    linkage: *mut c_void,
    out: *mut *mut ShaderObject,
) -> i32 {
    unsafe {
        let program = match decode((*d).level, code, len, STAGE as u8, out) {
            Ok(p) => p,
            Err(error) => return error,
        };
        if !linkage.is_null() {
            return UNSUPPORTED;
        }
        create(d, shader_id(STAGE), program, out)
    }
}

pub(super) unsafe extern "system" fn layout(
    d: *mut Device,
    elems: *const Element,
    count: u32,
    code: *const u8,
    len: usize,
    out: *mut *mut ShaderObject,
) -> i32 {
    unsafe {
        let Ok(Payload::Code(program)) = decode((*d).level, code, len, 1, out) else {
            return ARG;
        };
        if elems.is_null()
            || count as usize
                != program
                    .inputs
                    .iter()
                    .flatten()
                    .filter(|s| s.system == 0)
                    .count()
        {
            return ARG;
        }
        let mut attributes = input::Attributes::default();
        for i in 0..count as usize {
            let e = &*elems.add(i);
            if e.name.is_null() {
                return ARG;
            }
            if e.format != 2 {
                return UNSUPPORTED;
            }
            let mut name = [0u8; 32];
            for (j, b) in name.iter_mut().enumerate() {
                *b = e.name.add(j).read().to_ascii_uppercase();
                if *b == 0 {
                    break;
                }
            }
            let Some(reg) = program.inputs.iter().position(|v| {
                v.is_some_and(|s| s.system == 0 && s.name == name && s.index == e.index)
            }) else {
                return ARG;
            };
            if attributes
                .insert(reg, e.slot, e.offset, e.class, e.step)
                .is_none()
            {
                return ARG;
            }
        }
        create(
            d,
            INPUT,
            Payload::Layout(program.inputs, attributes.entries),
            out,
        )
    }
}

unsafe fn compatible<T: Interface>(ctx: *mut Immediate, p: *mut T, table: *const Method) -> bool {
    unsafe {
        p.is_null() || (p.cast::<*const Method>().read() == table && T::device(p) == (*ctx).device)
    }
}
fn shader_id(stage: usize) -> Guid {
    match stage {
        0 => PIXEL,
        1 => VERTEX,
        2 => GEOMETRY,
        5 => COMPUTE,
        _ => unreachable!(),
    }
}
unsafe fn bind_shader(ctx: *mut Immediate, s: *mut ShaderObject, stage: Option<usize>) {
    unsafe {
        let id = stage.map_or(INPUT, shader_id);
        if !compatible(ctx, s, SHADER_TABLE.as_ptr()) || !s.is_null() && (*s).id != id {
            return fault(ctx);
        }
        if matches!(stage, Some(0..=2)) {
            resolve_draws(ctx);
        }
        let state = &mut (*ctx).state;
        let slot = match stage {
            Some(i) => &mut state.shaders[i],
            None => &mut state.layout,
        };
        slot.set(s);
    }
}
pub(super) unsafe extern "system" fn set_layout(ctx: *mut Immediate, s: *mut ShaderObject) {
    unsafe { bind_shader(ctx, s, None) }
}
pub(super) unsafe extern "system" fn set_shader<const STAGE: usize>(
    ctx: *mut Immediate,
    s: *mut ShaderObject,
    _: *const *mut c_void,
    count: u32,
) {
    unsafe {
        if count != 0 {
            return fault(ctx);
        }
        bind_shader(ctx, s, Some(STAGE));
    }
}
pub(super) unsafe extern "system" fn get_layout(ctx: *mut Immediate, out: *mut *mut ShaderObject) {
    unsafe { (*ctx).state.layout.get(out) }
}
pub(super) unsafe extern "system" fn get_shader<const STAGE: usize>(
    ctx: *mut Immediate,
    out: *mut *mut ShaderObject,
    _: *mut *mut c_void,
    count: *mut u32,
) {
    unsafe {
        if !count.is_null() {
            count.write(0);
        }
        let state = &(*ctx).state;
        state.shaders[STAGE].get(out);
    }
}

unsafe fn valid_buffer(ctx: *mut Immediate, r: *mut Resource, flag: u32) -> bool {
    unsafe { r.is_null() || owned((*ctx).device, r) && (*r).has_bind(flag) }
}
pub(super) unsafe extern "system" fn set_constants<const STAGE: usize>(
    ctx: *mut Immediate,
    start: u32,
    count: u32,
    buffers: *const *mut Resource,
) {
    if count == 0 {
        return;
    }
    unsafe {
        let n = count as usize;
        let first = start as usize;
        let limit = if STAGE == 5 { CBUFFERS } else { 1 };
        if first + n > limit || buffers.is_null() {
            return fault(ctx);
        }
        // Pin the complete incoming range before releasing the old one.
        // This also rolls back partial validation failures via Slot::drop.
        let mut next: [Slot<Resource>; CBUFFERS] = Default::default();
        for (i, slot) in next[..n].iter_mut().enumerate() {
            let buffer = buffers.add(i).read();
            if !valid_buffer(ctx, buffer, 4) {
                return fault(ctx);
            }
            slot.set(buffer);
        }
        if STAGE == 0 {
            resolve_draws(ctx);
        }
        let state = &mut (*ctx).state;
        if STAGE == 5 {
            state.cs_constants[first..first + n].swap_with_slice(&mut next[..n]);
        } else {
            core::mem::swap(&mut state.constants[STAGE], &mut next[0]);
        }
    }
}
pub(super) unsafe extern "system" fn get_constants<const STAGE: usize>(
    ctx: *mut Immediate,
    start: u32,
    count: u32,
    out: *mut *mut Resource,
) {
    unsafe {
        if count == 0 {
            return;
        }
        let n = count as usize;
        let first = start as usize;
        let limit = if STAGE == 5 { CBUFFERS } else { 1 };
        if first + n > limit || out.is_null() {
            return fault(ctx);
        }
        let state = &(*ctx).state;
        if STAGE == 5 {
            for (i, slot) in state.cs_constants[first..first + n].iter().enumerate() {
                slot.get(out.add(i));
            }
        } else {
            state.constants[STAGE].get(out);
        }
    }
}
impl Pipeline {
    unsafe fn output_overlaps(&self, view: *mut View) -> bool {
        unsafe { self.targets.iter().any(|t| overlaps(view, t.0)) || overlaps(view, self.depth.0) }
    }

    fn compute_writes(&self, buffer: *mut Resource) -> bool {
        // The output slot pins the view and the view pins its resource.
        unsafe {
            self.cs_uav
                .0
                .as_ref()
                .is_some_and(|view| view.resource == buffer)
        }
    }
}

pub(super) unsafe extern "system" fn get_vertices(
    ctx: *mut Immediate,
    start: u32,
    count: u32,
    buffers: *mut *mut Resource,
    strides: *mut u32,
    offsets: *mut u32,
) {
    if count == 0 {
        return;
    }
    unsafe {
        let Some(range) = input::slots(start, count) else {
            return fault(ctx);
        };
        let s = &(*ctx).state;
        for (i, stream) in s.streams[range].iter().enumerate() {
            if !buffers.is_null() {
                stream.buffer.get(buffers.add(i));
            }
            if !strides.is_null() {
                strides.add(i).write(stream.stride);
            }
            if !offsets.is_null() {
                offsets.add(i).write(stream.offset);
            }
        }
    }
}

pub(super) unsafe extern "system" fn get_indices(
    ctx: *mut Immediate,
    buffer: *mut *mut Resource,
    format: *mut u32,
    offset: *mut u32,
) {
    unsafe {
        let s = &(*ctx).state;
        s.index.get(buffer);
        if !format.is_null() {
            format.write(s.index_format);
        }
        if !offset.is_null() {
            offset.write(s.index_offset);
        }
    }
}

pub(super) unsafe extern "system" fn set_vertices(
    ctx: *mut Immediate,
    start: u32,
    count: u32,
    buffers: *const *mut Resource,
    strides: *const u32,
    offsets: *const u32,
) {
    if count == 0 {
        return;
    }
    unsafe {
        let Some(range) = input::slots(start, count) else {
            return fault(ctx);
        };
        if buffers.is_null() || strides.is_null() || offsets.is_null() {
            return fault(ctx);
        }
        // Pin the entire replacement range before dropping any old bindings.
        // On failure the temporary streams release all pins acquired so far.
        let mut next: [Stream; input::SLOTS] = Default::default();
        let s = &(*ctx).state;
        let pending = &mut next[..range.len()];
        for (i, stream) in pending.iter_mut().enumerate() {
            let buffer = *buffers.add(i);
            stream.stride = *strides.add(i);
            stream.offset = *offsets.add(i);
            if stream.stride > 2048 || !valid_buffer(ctx, buffer, 1) {
                return fault(ctx);
            }
            if !s.compute_writes(buffer) && !s.writing_stream(buffer) {
                stream.buffer.set(buffer);
            }
        }
        let s = &mut (*ctx).state;
        s.streams[range].swap_with_slice(pending);
    }
}
pub(super) unsafe extern "system" fn set_indices(
    ctx: *mut Immediate,
    b: *mut Resource,
    format: u32,
    offset: u32,
) {
    unsafe {
        if !valid_buffer(ctx, b, 2) || !b.is_null() && !matches!(format, 42 | 57) {
            return fault(ctx);
        }
        let s = &mut (*ctx).state;
        s.index.set(if s.compute_writes(b) || s.writing_stream(b) {
            ptr::null_mut()
        } else {
            b
        });
        s.index_offset = offset;
        s.index_format = format;
    }
}
pub(super) unsafe extern "system" fn set_topology(ctx: *mut Immediate, t: u32) {
    unsafe {
        if !matches!(t, 0 | 4) {
            return fault(ctx);
        }
        (*ctx).state.topology = t;
    }
}
pub(super) unsafe extern "system" fn get_topology(ctx: *mut Immediate, out: *mut u32) {
    if !out.is_null() {
        unsafe {
            out.write((*ctx).state.topology);
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Viewport10 {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    min: f32,
    max: f32,
}
const _: () =
    assert!(size_of::<Viewport10>() == 24 && core::mem::offset_of!(Viewport10, min) == 16);

pub(super) unsafe extern "system" fn set_viewport10(
    d: *mut Device,
    count: u32,
    input: *const Viewport10,
) {
    unsafe {
        let c = &raw mut (*d).context;
        if count == 0 || input.is_null() {
            return set_viewport(c, count, ptr::null());
        }
        let v = input.read();
        let converted = Viewport {
            x: v.x as f32,
            y: v.y as f32,
            width: v.width as f32,
            height: v.height as f32,
            min: v.min,
            max: v.max,
        };
        set_viewport(c, count, &converted);
    }
}

pub(super) unsafe extern "system" fn get_viewport10(
    d: *mut Device,
    count: *mut u32,
    out: *mut Viewport10,
) {
    unsafe {
        let Some(count) = count.as_mut() else {
            return fault(&raw mut (*d).context);
        };
        let vp = (*d).context.state.viewport;
        if !out.is_null()
            && *count > 0
            && let Some(v) = vp
        {
            out.write(Viewport10 {
                x: v.x as i32,
                y: v.y as i32,
                width: v.width as u32,
                height: v.height as u32,
                min: v.min,
                max: v.max,
            });
        }
        *count = u32::from(vp.is_some());
    }
}

pub(super) unsafe extern "system" fn set_viewport(
    ctx: *mut Immediate,
    count: u32,
    v: *const Viewport,
) {
    unsafe {
        resolve_draws(ctx);
        if count == 0 {
            (*ctx).state.viewport = None;
            return;
        }
        if count != 1 || v.is_null() {
            return fault(ctx);
        }
        let v = *v;
        if !(0.0..=16384.).contains(&v.width)
            || !(0.0..=16384.).contains(&v.height)
            || !(0.0..=16384.).contains(&v.x)
            || !(0.0..=16384.).contains(&v.y)
            || !(0.0..=1.).contains(&v.min)
            || !(0.0..=1.).contains(&v.max)
        {
            return fault(ctx);
        }
        (*ctx).state.viewport = Some(v);
    }
}
unsafe fn valid_view(ctx: *mut Immediate, v: *mut View, kind: u32) -> bool {
    unsafe { v.is_null() || compatible(ctx, v, VIEW_TABLE.as_ptr()) && (*v).kind == kind }
}
unsafe fn overlaps(a: *mut View, b: *mut View) -> bool {
    unsafe { !a.is_null() && !b.is_null() && (*a).overlaps(&*b) }
}
pub(super) unsafe extern "system" fn set_targets(
    ctx: *mut Immediate,
    count: u32,
    targets: *const *mut View,
    depth: *mut View,
) {
    unsafe {
        let n = count as usize;
        let mut next = [ptr::null_mut(); 4];
        if n > next.len() || !valid_view(ctx, depth, 64) || n > 0 && targets.is_null() {
            return fault(ctx);
        }
        let mut shape = depth
            .as_ref()
            .and_then(|d| d.texture())
            .map(|t| (t.width, t.height, t.slices));
        for i in 0..n {
            let view = *targets.add(i);
            if view.is_null() {
                continue;
            }
            if !valid_view(ctx, view, 32) || next[..i].iter().any(|&v| overlaps(v, view)) {
                return fault(ctx);
            }
            let Some(t) = (*view).texture() else {
                return fault(ctx);
            };
            if shape.is_some_and(|size| size != (t.width, t.height, t.slices)) {
                return fault(ctx);
            }
            shape = Some((t.width, t.height, t.slices));
            next[i] = view;
        }
        resolve_draws(ctx);
        let s = &mut (*ctx).state;
        // Only views sharing a slice and a mip conflict, in any stage.
        for source in s
            .ps_srv
            .slots
            .iter_mut()
            .chain(&mut s.vs_srv.slots)
            .chain(&mut s.cs_srv.slots)
        {
            if !source.0.is_null()
                && (next.iter().any(|&v| overlaps(v, source.0)) || overlaps(depth, source.0))
            {
                source.set(ptr::null_mut());
            }
        }
        // Retain every new slot before dropping old ones, including swaps.
        let mut bound: [Slot<View>; 4] = Default::default();
        for (slot, v) in bound.iter_mut().zip(next) {
            slot.set(v);
        }
        s.targets = bound;
        s.depth.set(depth);
    }
}
pub(super) unsafe extern "system" fn get_targets(
    ctx: *mut Immediate,
    count: u32,
    out: *mut *mut View,
    depth: *mut *mut View,
) {
    unsafe {
        if count > 8 {
            return fault(ctx);
        }
        let s = &(*ctx).state;
        s.depth.get(depth);
        if !out.is_null() {
            for i in 0..count as usize {
                if let Some(slot) = s.targets.get(i) {
                    slot.get(out.add(i));
                } else {
                    out.add(i).write(ptr::null_mut());
                }
            }
        }
    }
}
pub(super) unsafe extern "system" fn clear_state(ctx: *mut Immediate) {
    unsafe {
        resolve_draws(ctx);
        let s = &mut (*ctx).state;
        let mut next = Pipeline::default();
        // Windows 10.0.26100 WARP preserves the stride and offset of a
        // vertex slot that was already null when ClearState was called.
        for (old, new) in s.streams.iter().zip(&mut next.streams) {
            if old.buffer.0.is_null() {
                new.stride = old.stride;
                new.offset = old.offset;
            }
        }
        *s = next;
    }
}
pub(super) unsafe extern "system" fn draw(ctx: *mut Immediate, count: u32, start: u32) {
    unsafe {
        if raster::draw(
            &(*ctx).state,
            &mut (*ctx).coverage,
            &mut (*ctx).counters,
            (*(*ctx).device).measuring.load(Ordering::Relaxed) != 0,
            &mut (*ctx).batch,
            count,
            start,
            None,
            1,
            0,
        )
        .is_none()
        {
            fault(ctx);
        }
    }
}
pub(super) unsafe extern "system" fn draw_indexed(
    ctx: *mut Immediate,
    count: u32,
    start: u32,
    base: i32,
) {
    unsafe {
        if raster::draw(
            &(*ctx).state,
            &mut (*ctx).coverage,
            &mut (*ctx).counters,
            (*(*ctx).device).measuring.load(Ordering::Relaxed) != 0,
            &mut (*ctx).batch,
            count,
            start,
            Some(base),
            1,
            0,
        )
        .is_none()
        {
            fault(ctx);
        }
    }
}

pub(super) unsafe extern "system" fn draw_instanced(
    ctx: *mut Immediate,
    count: u32,
    instances: u32,
    start: u32,
    first: u32,
) {
    unsafe {
        if raster::draw(
            &(*ctx).state,
            &mut (*ctx).coverage,
            &mut (*ctx).counters,
            (*(*ctx).device).measuring.load(Ordering::Relaxed) != 0,
            &mut (*ctx).batch,
            count,
            start,
            None,
            instances,
            first,
        )
        .is_none()
        {
            fault(ctx);
        }
    }
}

pub(super) unsafe extern "system" fn draw_indexed_instanced(
    ctx: *mut Immediate,
    count: u32,
    instances: u32,
    start: u32,
    base: i32,
    first: u32,
) {
    unsafe {
        if raster::draw(
            &(*ctx).state,
            &mut (*ctx).coverage,
            &mut (*ctx).counters,
            (*(*ctx).device).measuring.load(Ordering::Relaxed) != 0,
            &mut (*ctx).batch,
            count,
            start,
            Some(base),
            instances,
            first,
        )
        .is_none()
        {
            fault(ctx);
        }
    }
}
