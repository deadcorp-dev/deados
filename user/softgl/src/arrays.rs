//! Client pointers remain borrowed until replaced. Dereference only at the
//! unsafe draw boundary. Display lists record values, never borrowed pointers.
use super::{
    Command, Context, FIXED_UNITS, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, Surface,
};
/// Offsets belong to one subdraw, independent of the bound vertex array.
#[derive(Clone, Copy)]
pub struct DrawParameters {
    pub instances: i32,
    pub base_vertex: i32,
    pub base_instance: u32,
    pub draw_id: u32,
}

impl Default for DrawParameters {
    fn default() -> Self {
        Self {
            instances: 1,
            base_vertex: 0,
            base_instance: 0,
            draw_id: 0,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Array {
    pub enabled: bool,
    ptr: *const u8,
    buffer: BufferSlot,
    kind: u32,
    count: usize,
    stride: usize,
}
// Position, color, normal, followed by one array per coordinate set.
const COORD: usize = 3;
pub(super) fn slot(name: u32, client_unit: usize) -> Option<usize> {
    match name {
        0x8074 => Some(0),
        0x8076 => Some(1),
        0x8078 => Some(COORD + client_unit),
        0x8075 => Some(2),
        _ => None,
    }
}
fn width(kind: u32) -> usize {
    match kind {
        0x1400 | 0x1401 => 1,
        0x1402 | 0x1403 => 2,
        0x1404..=0x1406 => 4,
        0x140a => 8,
        _ => 0,
    }
}
impl Array {
    fn step(self) -> usize {
        if self.stride == 0 {
            width(self.kind) * self.count
        } else {
            self.stride
        }
    }

    unsafe fn fetch(self, i: usize, normalized: bool) -> Option<[f32; 4]> {
        let at = i.checked_mul(self.step())?;
        let step = width(self.kind);
        if self.ptr.is_null() || at.checked_add(step * self.count)? > isize::MAX as usize {
            return None;
        }
        let mut v = [0., 0., 0., 1.];
        // The GL client supplies a readable record for every referenced
        // index. Strides and field offsets need not be naturally aligned.
        for (j, out) in v[..self.count].iter_mut().enumerate() {
            unsafe {
                let p = self.ptr.add(at + j * step);
                let (x, d) = match self.kind {
                    0x1400 => (p.cast::<i8>().read() as f32, 127.),
                    0x1401 => (p.read() as f32, 255.),
                    0x1402 => (p.cast::<i16>().read_unaligned() as f32, 32767.),
                    0x1403 => (p.cast::<u16>().read_unaligned() as f32, 65535.),
                    0x1404 => (p.cast::<i32>().read_unaligned() as f32, i32::MAX as f32),
                    0x1405 => (p.cast::<u32>().read_unaligned() as f32, u32::MAX as f32),
                    0x1406 => (p.cast::<f32>().read_unaligned(), 1.),
                    0x140a => (p.cast::<f64>().read_unaligned() as f32, 1.),
                    _ => return None,
                };
                *out = if normalized { (x / d).max(-1.) } else { x }
            }
        }
        Some(v)
    }
}
impl Context {
    pub fn client_active_texture(&mut self, unit: u32) {
        if !self.outside() {
            return;
        }
        let index = unit.wrapping_sub(0x84c0) as usize;
        if index >= FIXED_UNITS {
            return self.error(INVALID_ENUM);
        }
        self.client_unit = index;
    }

    pub(super) fn array_query(&self, name: u32) -> i32 {
        let slot = match name {
            0x807a..=0x807c | 0x8896 => 0,
            0x807e..=0x807f | 0x8897 => 2,
            0x8081..=0x8083 | 0x8898 => 1,
            0x8088..=0x808a | 0x889a => COORD + self.client_unit,
            _ => unreachable!(),
        };
        let a = self.buffers.active.fixed[slot];
        match name {
            0x807a | 0x8081 | 0x8088 => {
                if a.count == 0 {
                    4
                } else {
                    a.count as i32
                }
            }
            0x807b | 0x807e | 0x8082 | 0x8089 => {
                if a.kind == 0 {
                    0x1406
                } else {
                    a.kind as i32
                }
            }
            0x807c | 0x807f | 0x8083 | 0x808a => a.stride as i32,
            _ => self.buffers.name(a.buffer) as i32,
        }
    }

    /// The fields are stored in texture, color, normal, position order.
    /// Only the selected client texture unit participates. Disabled
    /// arrays keep both their pointer and their buffer reference.
    pub fn interleaved_arrays(&mut self, format: u32, stride: i32, ptr: *const u8) {
        if !self.outside() {
            return;
        }
        let counts: [usize; 4] = match format {
            0x2a20 => [0, 0, 0, 2], // V2F
            0x2a21 => [0, 0, 0, 3], // V3F
            0x2a22 => [0, 4, 0, 2], // C4UB_V2F
            0x2a23 => [0, 4, 0, 3], // C4UB_V3F
            0x2a24 => [0, 3, 0, 3], // C3F_V3F
            0x2a25 => [0, 0, 3, 3], // N3F_V3F
            0x2a26 => [0, 4, 3, 3], // C4F_N3F_V3F
            0x2a27 => [2, 0, 0, 3], // T2F_V3F
            0x2a28 => [4, 0, 0, 4], // T4F_V4F
            0x2a29 => [2, 4, 0, 3], // T2F_C4UB_V3F
            0x2a2a => [2, 3, 0, 3], // T2F_C3F_V3F
            0x2a2b => [2, 0, 3, 3], // T2F_N3F_V3F
            0x2a2c => [2, 4, 3, 3], // T2F_C4F_N3F_V3F
            0x2a2d => [4, 4, 3, 4], // T4F_C4F_N3F_V4F
            _ => return self.error(INVALID_ENUM),
        };
        if stride < 0 {
            return self.error(INVALID_VALUE);
        }
        let bytes = matches!(format, 0x2a22 | 0x2a23 | 0x2a29);
        let slots = [COORD + self.client_unit, 1, 2, 0];
        let mut arrays = slots.map(|i| self.buffers.active.fixed[i]);
        let mut offset = 0;
        for (i, a) in arrays.iter_mut().enumerate() {
            a.enabled = counts[i] != 0;
            if a.enabled {
                // Buffer offsets are encoded as pointers. Do not require
                // live client memory until the draw actually fetches it.
                if (ptr as usize).checked_add(offset).is_none() {
                    return self.error(INVALID_OPERATION);
                }
                a.ptr = ptr.wrapping_add(offset);
                if !self.buffers.accepts_pointer(a.ptr) {
                    return self.error(INVALID_OPERATION);
                }
                a.buffer = self.buffers.array;
                a.count = counts[i];
                a.kind = if i == 1 && bytes { 0x1401 } else { 0x1406 };
                offset += a.count * width(a.kind);
            }
        }
        // Validate the entire record before replacing any live binding.
        for (slot, mut a) in slots.into_iter().zip(arrays) {
            if a.enabled {
                a.stride = if stride == 0 { offset } else { stride as usize };
            }
            let old = core::mem::replace(&mut self.buffers.active.fixed[slot], a);
            self.buffers.release_deleted(old.buffer);
        }
    }

    pub fn array_pointer(&mut self, name: u32) -> Option<*const u8> {
        if !self.outside() {
            return None;
        }
        let i = match name {
            0x808e => 0,
            0x8090 => 1,
            0x808f => 2,
            0x8092 => COORD + self.client_unit,
            _ => {
                self.error(INVALID_ENUM);
                return None;
            }
        };
        Some(self.buffers.active.fixed[i].ptr)
    }

    pub fn client(&mut self, name: u32, enabled: bool) {
        if !self.outside() {
            return;
        }
        let Some(i) = slot(name, self.client_unit) else {
            return self.error(INVALID_ENUM);
        };
        self.buffers.active.fixed[i].enabled = enabled;
    }
    pub fn pointer(&mut self, name: u32, size: i32, kind: u32, stride: i32, ptr: *const u8) {
        if !self.outside() {
            return;
        }
        let Some(i) = slot(name, self.client_unit) else {
            return self.error(INVALID_ENUM);
        };
        let sizes = match i {
            0 => 2..=4,
            1 => 3..=4,
            2 => 3..=3,
            _ => 1..=4,
        };
        if stride < 0 || !sizes.contains(&size) {
            return self.error(INVALID_VALUE);
        }
        if width(kind) == 0
            || i != 1
                && !matches!(kind, 0x1402 | 0x1404 | 0x1406 | 0x140a)
                && !(i == 2 && kind == 0x1400)
        {
            return self.error(INVALID_ENUM);
        }
        if !self.buffers.accepts_pointer(ptr) {
            return self.error(INVALID_OPERATION);
        }
        let old = self.buffers.active.fixed[i].buffer;
        self.buffers.active.fixed[i] = Array {
            buffer: self.buffers.array,
            ptr,
            count: size as usize,
            kind,
            enabled: self.buffers.active.fixed[i].enabled,
            stride: stride as usize,
        };
        self.buffers.release_deleted(old);
    }
    /// # Safety
    /// All enabled arrays must contain a live, initialized element at i.
    pub unsafe fn element(&mut self, s: &mut Surface, i: usize) {
        for j in (1..COORD + FIXED_UNITS).chain([0]) {
            let a = self.buffers.active.fixed[j];
            if !a.enabled {
                continue;
            }
            let Some(v) = (unsafe { self.buffers.read(a, i, j == 1 || j == 2) }) else {
                return self.error(INVALID_OPERATION);
            };
            self.submit(
                s,
                match j {
                    1 => Command::Rgba(v),
                    2 => Command::Normal([v[0], v[1], v[2]]),
                    0 => Command::Position(v),
                    COORD => Command::Tex(v),
                    _ => Command::MultiTex(0x84c0 + (j - COORD) as u32, v),
                },
            )
        }
    }
    // Reject mapped inputs and live transform feedback aliases even if the
    // draw is discarded before reading any vertex or index data.
    fn draw_sources_available(&self, indexed: bool) -> bool {
        let input = |slot: usize| {
            slot == 0
                || !self.buffers.objects[slot - 1].busy()
                    && !(self.programs.capturing.is_some()
                        && self.buffers.capture.bound.references(slot))
        };
        self.buffers.active.enabled_sources().all(input)
            && (!indexed || input(self.buffers.active.element))
    }

    /// # Safety
    /// All enabled client arrays must be readable at every supplied index.
    /// Indexed draws require count indices of the indicated unsigned type.
    pub unsafe fn draw(
        &mut self,
        s: &mut Surface,
        mode: u32,
        first: i32,
        count: i32,
        indices: Option<(u32, *const u8)>,
    ) {
        // SAFETY: ordinary draws fetch element zero of any divided array.
        unsafe { self.draw_instanced(s, mode, first, count, indices, 1) }
    }

    /// # Safety
    /// Client vertex and index arrays must be readable as for draw. A
    /// divided attribute must cover every instance / divisor element.
    pub unsafe fn draw_instanced(
        &mut self,
        s: &mut Surface,
        mode: u32,
        first: i32,
        count: i32,
        indices: Option<(u32, *const u8)>,
        instances: i32,
    ) {
        // SAFETY: this entry point uses zero offsets for all arrays.
        unsafe {
            self.draw_with(
                s,
                mode,
                first,
                count,
                indices,
                DrawParameters {
                    instances,
                    ..Default::default()
                },
            )
        }
    }

    /// # Safety
    /// As for draw_instanced, including the base offset in each client
    /// array. The index stream itself is read without a base offset.
    pub unsafe fn draw_with(
        &mut self,
        s: &mut Surface,
        mode: u32,
        first: i32,
        count: i32,
        indices: Option<(u32, *const u8)>,
        params: DrawParameters,
    ) {
        let instances = params.instances;
        if self.targets.draw != 0 && !s.offscreen() && self.recording.is_none() {
            // SAFETY: this synchronous call changes only the destination.
            return self.with_target(s, crate::framebuffer::Access::Draw, |c, target| unsafe {
                c.draw_with(target, mode, first, count, indices, params)
            });
        }
        if !self.outside() || self.recording.as_ref().is_some_and(|l| l.inside) {
            return self.error(INVALID_OPERATION);
        }
        if mode > 9 {
            return self.error(INVALID_ENUM);
        }
        if count < 0 || first < 0 || instances < 0 {
            return self.error(INVALID_VALUE);
        }
        if indices.is_some_and(|(kind, _)| !matches!(kind, 0x1401 | 0x1403 | 0x1405)) {
            return self.error(INVALID_ENUM);
        }
        if instances == 0 || count == 0 {
            return;
        }
        let discard = self.queries.discard_render() && self.recording.is_none();
        if !self.draw_sources_available(indices.is_some())
            || discard
                && (!self.feedback_draw(mode)
                    || self.programs.active().is_some_and(|exe| !exe.valid()))
        {
            return self.error(INVALID_OPERATION);
        }
        let programmed = self.programs.active().is_some();
        if !discard
            && !programmed
            && mode == 4
            && count % 3 == 0
            && count as u32 <= deados_abi::graphics::STREAM_VERTICES
            && instances == 1
            && self.recording.is_none()
            && self.flags & !(crate::DITHER | crate::state::MULTISAMPLE) == 0
            && !self.flat
            && self.matrices[0] == crate::ID
            && self.matrices[1] == crate::ID
            && self.textures.fixed_mask() <= 1
            && self.state.polygon == [0x1b02; 2]
            && self.state.range == [0., 1.]
            && self.programs.capturing.is_none()
        {
            // A CPU range lookup resolves a pending element buffer. Try
            // all resident inputs before taking any ordinary byte slices.
            let textured = self.textures.fixed_mask() == 1;
            let slot = if textured { COORD } else { 1 };
            let (position, varying) = (
                self.buffers.active.fixed[0],
                self.buffers.active.fixed[slot],
            );
            let mut draw = || -> Option<bool> {
                let stride = if textured {
                    if self.textures.fixed_line(0)
                        || self.legacy.generate[0] != 0
                        || self.matrices[2] != crate::ID
                        || self.textures.fixed_sampler(0)?.device_combine()?
                            != deados_abi::graphics::frame::COMBINE_REPLACE
                        || varying.count != 2
                        || varying.kind != 0x1406
                    {
                        return None;
                    }
                    2
                } else {
                    if varying.count != 4 || varying.kind != 0x1401 {
                        return None;
                    }
                    1
                };
                if !position.enabled
                    || !varying.enabled
                    || position.buffer == varying.buffer
                    || varying.buffer == 0
                    || varying.step() != stride * 4
                    || varying.ptr as usize % 4 != 0
                    || self
                        .buffers
                        .active
                        .fixed
                        .iter()
                        .enumerate()
                        .any(|(i, a)| i != 0 && i != slot && a.enabled)
                {
                    return None;
                }
                let objects = &self.buffers.objects;
                let index = if let Some((kind, ptr)) = indices {
                    let slot = self.buffers.active.element;
                    let width = width(kind);
                    if slot == 0
                        || slot == varying.buffer
                        || slot == position.buffer
                        || !matches!(width, 2 | 4)
                        || ptr as usize % width != 0
                        || objects[slot - 1].busy()
                        || params.base_vertex < 0
                    {
                        return None;
                    }
                    let offset = u32::try_from(ptr as usize / width).ok()?;
                    Some((&objects[slot - 1].bytes.pending, offset, width as u32))
                } else {
                    None
                };
                let base = if index.is_some() {
                    params.base_vertex
                } else {
                    first
                } as usize;
                let start = u32::try_from(
                    (varying.ptr as usize / 4).checked_add(base.checked_mul(stride)?)?,
                )
                .ok()?;
                let store = &objects[varying.buffer - 1].bytes;
                let word = position.ptr as u64 / 4 + base as u64 * 4;
                let position_store = (word <= u32::MAX as u64
                    && position.buffer != 0
                    && position.count == 4
                    && position.kind == 0x1406
                    && position.step() == 16
                    && position.ptr as usize % 4 == 0)
                    .then(|| &objects[position.buffer - 1].bytes.pending);
                let colors = store.pending.take()?;
                let resident = position_store.and_then(|cell| cell.take().map(|job| (cell, job)));
                let elements = index.and_then(|(cell, first, width)| {
                    cell.take().map(|job| (cell, job, first, width))
                });
                let positions =
                    resident
                        .as_ref()
                        .map(|(_, buffer)| crate::stream::PositionStream {
                            buffer,
                            first_word: word as u32,
                            clip: deados_abi::graphics::StreamClip::Gl,
                            indices: elements.as_ref().map(|(_, buffer, first, width)| {
                                crate::stream::IndexStream {
                                    buffer,
                                    first: *first,
                                    width: *width,
                                }
                            }),
                        });
                let done = (!textured || positions.is_some())
                    && (index.is_none() || (positions.is_some() && elements.is_some()))
                    && s.stream_triangles(self, &colors, start, count as usize, positions, |i| {
                        // SAFETY: only nonindexed draws with inline positions
                        // reach this closure, with the original array range.
                        unsafe { self.buffers.read(position, base + i, false) }
                    });
                if let Some((cell, job, _, _)) = elements {
                    cell.set(Some(job));
                }
                if let Some((cell, job)) = resident {
                    cell.set(Some(job));
                }
                store.pending.set(Some(colors));
                Some(done)
            };
            if draw() == Some(true) {
                return;
            }
        }
        let mut indices = indices;
        if let Some((kind, ptr)) = indices {
            if count as usize > isize::MAX as usize / width(kind) {
                return self.error(INVALID_VALUE);
            }
            if self.buffers.active.element != 0 {
                if discard {
                    if !self.buffers.covers(
                        self.buffers.active.element,
                        ptr as usize,
                        count as usize * width(kind),
                    ) {
                        self.error(INVALID_OPERATION);
                    }
                    return;
                }
                let Some(p) = self.buffers.range(
                    self.buffers.active.element,
                    ptr as usize,
                    count as usize * width(kind),
                ) else {
                    return self.error(INVALID_OPERATION);
                };
                indices = Some((kind, p));
            } else if ptr.is_null() {
                return self.error(INVALID_VALUE);
            }
        }
        if discard {
            return;
        }
        if programmed && self.recording.is_some() {
            return self.error(INVALID_OPERATION);
        }
        // Fixed restart takes precedence and only affects indexed draws.
        // The Windows compatibility context compares first+n for custom restart.
        let restart = if self.flags & super::state::FIXED_RESTART != 0 {
            indices.map(|(kind, _)| match kind {
                0x1401 => u8::MAX as usize,
                0x1403 => u16::MAX as usize,
                _ => u32::MAX as usize,
            })
        } else {
            (self.flags & super::state::RESTART != 0).then_some(self.restart_index as usize)
        };
        // An identical index can produce different vertices in different
        // instances. Retain the allocation but reset the cache each time.
        // Feedback needs the complete vertex register file, including
        // outputs unused by the fragment stage.
        let cache = programmed
            && self.programs.capturing.is_none()
            && indices.is_some()
            && count >= 6
            && self.buffers.cache.try_reserve(32).is_ok();
        for instance in 0..instances as u32 {
            if cache {
                self.buffers.cache.resize(32, None)
            }
            self.submit(s, Command::Begin(mode));
            // No shader inputs may be fetched after a rejected Begin.
            if programmed && self.primitive == 0 {
                return;
            }
            for n in 0..count as usize {
                unsafe {
                    let i = match indices {
                        None => first as usize + n,
                        Some((0x1401, p)) => p.add(n).read() as usize,
                        Some((0x1403, p)) => p.cast::<u16>().add(n).read_unaligned() as usize,
                        Some((_, p)) => p.cast::<u32>().add(n).read_unaligned() as usize,
                    };
                    // Compare the original index before adding the signed
                    // base. Narrow indices promote to u32 before wrapping.
                    if restart == Some(i) {
                        self.submit(s, Command::End);
                        self.submit(s, Command::Begin(mode));
                        continue;
                    }
                    let i = if indices.is_some() {
                        if (i as i64 + params.base_vertex as i64) < 0 {
                            self.buffers.cache.clear();
                            self.submit(s, Command::End);
                            return self.error(INVALID_OPERATION);
                        }
                        (i as u32).wrapping_add_signed(params.base_vertex) as usize
                    } else {
                        i
                    };
                    if let Some(exe) = self.programs.active() {
                        let slot = i & 31;
                        let hit = if cache {
                            self.buffers.cache[slot].filter(|&(key, _)| key == i)
                        } else {
                            None
                        };
                        let v = if let Some((_, v)) = hit {
                            v
                        } else {
                            let Some(v) = exe.vertex(
                                (&self.textures, &self.buffers),
                                i,
                                instance,
                                params,
                                |slot| {
                                    self.buffers.fetch(
                                        slot,
                                        i,
                                        instance,
                                        params.base_instance,
                                        self.generic[slot],
                                    )
                                },
                            ) else {
                                self.buffers.cache.clear();
                                self.submit(s, Command::End);
                                return self.error(INVALID_OPERATION);
                            };
                            if cache {
                                self.buffers.cache[slot] = Some((i, v))
                            }
                            v
                        };
                        self.emit_vertex(s, v)
                    } else {
                        self.element(s, i)
                    }
                }
            }
            self.buffers.cache.clear();
            self.submit(s, Command::End);
        }
    }
}

mod compute;
pub use compute::ComputeGrid;
mod feedback;
mod indexed;
mod indirect;
mod mapping;
pub(crate) mod storage;
pub use storage::BufferTarget;
pub(crate) mod vertex;
use crate::OUT_OF_MEMORY;
use alloc::vec::Vec;
use mapping::Mapping;
use vertex::VertexArray;
pub use vertex::VertexInput;

// A binding addresses a stable one-based slot. GL names may be reused
// while an inactive vertex array still references the previous store.
type BufferSlot = usize;

struct Buffer {
    parked: usize,
    texture_views: usize,
    usage: u32,
    access: u32,
    mapping: Option<Mapping>,
    immutable: bool,
    flags: u32,
    name: u32,
    deleted: bool,
    bound: bool,
    bytes: storage::Store,
}
impl Default for Buffer {
    fn default() -> Self {
        Self {
            name: 0,
            parked: 0,
            texture_views: 0,
            deleted: false,
            bound: false,
            bytes: storage::Store::default(),
            immutable: false,
            flags: 0,
            usage: 0x88e4,
            access: 0x88ba,
            mapping: None,
        }
    }
}
pub(super) const UNIFORM_SLOTS: usize = 24;
pub(super) const UNIFORM_ALIGNMENT: usize = 16;
pub(super) const STORAGE_SLOTS: usize = 16;
pub(super) const STORAGE_ALIGNMENT: usize = 4;
pub(super) const COUNTER_SLOTS: usize = 8;

#[derive(Clone, Copy, Default)]
struct IndexedBinding {
    slot: BufferSlot,
    start: usize,
    // Zero tracks the entire store, including subsequent reallocations.
    size: usize,
}

#[derive(Default)]
pub(super) struct Buffers {
    capture: feedback::Capture,
    pub feedback: BufferSlot,
    pub uniform: BufferSlot,
    uniforms: [IndexedBinding; UNIFORM_SLOTS],
    pub storage: BufferSlot,
    storage_ranges: [IndexedBinding; STORAGE_SLOTS],
    pub counter: BufferSlot,
    counter_ranges: [IndexedBinding; COUNTER_SLOTS],
    objects: Vec<Buffer>,
    cache: Vec<Option<(usize, crate::Vertex)>>,
    pub array: BufferSlot,
    pub pack: BufferSlot,
    pub unpack: BufferSlot,
    pub copy_read: BufferSlot,
    pub copy_write: BufferSlot,
    pub indirect: BufferSlot,
    pub parameter: BufferSlot,
    pub dispatch: BufferSlot,
    pub texture: BufferSlot,
    pub active: VertexArray,
    inactive: Vec<VertexArray>,
    reserved: Vec<u32>,
}
impl Buffers {
    pub(super) fn shareable_empty(&self) -> bool {
        self.objects.iter().all(|b| b.name == 0)
    }

    // Slots are stable until the last binding is gone. Count every
    // reference, including duplicate bindings and disabled VAO inputs.
    fn parked_bindings(&mut self, add: bool) {
        let objects = &mut self.objects;
        let mut visit = |slot: BufferSlot| {
            if slot != 0 {
                let b = &mut objects[slot - 1];
                if add {
                    b.parked += 1;
                } else {
                    b.parked -= 1;
                }
            }
        };
        for slot in [
            self.feedback,
            self.uniform,
            self.storage,
            self.counter,
            self.array,
            self.pack,
            self.unpack,
            self.copy_read,
            self.copy_write,
            self.indirect,
            self.parameter,
            self.dispatch,
            self.texture,
        ] {
            visit(slot);
        }
        for b in self
            .uniforms
            .iter()
            .chain(&self.storage_ranges)
            .chain(&self.counter_ranges)
            .chain(self.capture.objects().flat_map(|o| &o.bindings))
        {
            visit(b.slot);
        }
        for vao in self.inactive.iter().chain([&self.active]) {
            visit(vao.element);
            for slot in vao.stores() {
                visit(slot);
            }
        }
    }

    pub(super) fn transfer(&mut self, to: &mut Self, retiring: bool) {
        if !retiring {
            self.parked_bindings(true);
        }
        core::mem::swap(&mut self.objects, &mut to.objects);
        to.parked_bindings(false);
        if retiring {
            for slot in 1..=to.objects.len() {
                to.release_deleted(slot);
            }
        }
    }

    // A texture keeps the storage generation alive independently of
    // the buffer name, generic binding and active texture unit.
    pub(super) fn texture_store(&self, name: u32) -> Option<(BufferSlot, usize)> {
        let slot = self.lookup(name)?;
        let b = &self.objects[slot - 1];
        b.bound.then_some((slot, b.bytes.len()))
    }

    pub(super) fn retain_view(&mut self, slot: BufferSlot) {
        self.objects[slot - 1].texture_views += 1;
    }

    pub(super) fn release_view(&mut self, slot: BufferSlot) {
        self.objects[slot - 1].texture_views -= 1;
        self.release_deleted(slot);
    }

    pub(super) fn view_size(&self, slot: BufferSlot) -> usize {
        self.objects[slot - 1].bytes.len()
    }

    pub(super) fn view_bytes(
        &self,
        slot: BufferSlot,
        range: core::ops::Range<usize>,
    ) -> Option<&[u8]> {
        let b = &self.objects[slot - 1];
        if b.busy() {
            return None;
        }
        b.bytes.get(range)
    }

    pub(super) fn uniform_bytes(&self, index: usize, size: usize) -> Option<&[u8]> {
        let binding = self.uniforms.get(index)?;
        let b = self.objects.get(binding.slot.checked_sub(1)?)?;
        if b.busy() || binding.size != 0 && binding.size < size {
            return None;
        }
        b.bytes.get(binding.start..binding.start.checked_add(size)?)
    }

    // A discarded draw still checks its input ranges. Looking up the bytes
    // themselves would wait on the device and materialize an unused result.
    pub(super) fn covers(&self, slot: BufferSlot, start: usize, len: usize) -> bool {
        slot.checked_sub(1)
            .and_then(|i| self.objects.get(i))
            .is_some_and(|b| {
                !b.busy()
                    && start
                        .checked_add(len)
                        .is_some_and(|end| end <= b.bytes.len())
            })
    }

    fn range(&self, slot: BufferSlot, start: usize, len: usize) -> Option<*const u8> {
        let b = self.objects.get(slot.checked_sub(1)?)?;
        if b.busy() {
            return None;
        }
        Some(b.bytes.get(start..start.checked_add(len)?)?.as_ptr())
    }
    unsafe fn read(&self, mut array: Array, i: usize, normalized: bool) -> Option<[f32; 4]> {
        let buffer = array.buffer;
        let mut index = i;
        if buffer != 0 {
            let start = (array.ptr as usize).checked_add(i.checked_mul(array.step())?)?;
            array.ptr = self.range(buffer, start, width(array.kind) * array.count)?;
            index = 0;
        }
        // SAFETY: the buffer range was checked above, or the client array
        // belongs to the caller for the duration of this draw.
        unsafe {
            array.fetch(
                index,
                normalized && array.kind != 0x1406 && array.kind != 0x140a,
            )
        }
    }
    pub(super) fn unpack_stream<T>(
        &self,
        f: impl FnOnce(&crate::stream::Stream) -> Option<T>,
    ) -> Option<T> {
        let buffer = self.objects.get(self.unpack.checked_sub(1)?)?;
        if buffer.busy() {
            return None;
        }
        let stream = buffer.bytes.pending.take()?;
        let result = f(&stream);
        buffer.bytes.pending.set(Some(stream));
        result
    }

    // A transfer is synchronous. The caller does not retain the pointer
    // or touch buffer storage while the pixel routine consumes it.
    pub(super) fn pixel_address(
        &mut self,
        pack: bool,
        ptr: *mut u8,
        len: usize,
        datum: usize,
    ) -> Option<*mut u8> {
        let slot = if pack { self.pack } else { self.unpack };
        if slot == 0 || len == 0 {
            return Some(ptr);
        }
        let b = &mut self.objects[slot - 1];
        let offset = ptr as usize;
        if b.busy() || !offset.is_multiple_of(datum) {
            return None;
        }
        Some(
            b.bytes
                .get_mut(offset..offset.checked_add(len)?)?
                .as_mut_ptr(),
        )
    }

    fn target(&mut self, target: u32) -> Result<&mut BufferSlot, u32> {
        match target {
            0x8892 => Ok(&mut self.array),
            0x8893 => Ok(&mut self.active.element),
            0x88eb => Ok(&mut self.pack),
            0x88ec => Ok(&mut self.unpack),
            0x8f36 => Ok(&mut self.copy_read),
            0x8f37 => Ok(&mut self.copy_write),
            0x8f3f => Ok(&mut self.indirect),
            0x80ee => Ok(&mut self.parameter),
            0x90ee => Ok(&mut self.dispatch),
            crate::texture::TEXTURE_BUFFER => Ok(&mut self.texture),
            _ => self.indexed_target(target).map(|(slot, _)| slot),
        }
    }
    fn object(&mut self, target: impl Into<BufferTarget>) -> Result<&mut Buffer, u32> {
        let index = self.index(target)?;
        Ok(&mut self.objects[index])
    }
    fn index(&mut self, target: impl Into<BufferTarget>) -> Result<usize, u32> {
        match target.into() {
            BufferTarget::Bound(target) => {
                self.target(target)?.checked_sub(1).ok_or(INVALID_OPERATION)
            }
            BufferTarget::Named(id) => self
                .lookup(id)
                .map(|slot| slot - 1)
                .filter(|&i| self.objects[i].bound)
                .ok_or(INVALID_OPERATION),
        }
    }
    pub(super) fn name(&self, slot: BufferSlot) -> u32 {
        if slot == 0 {
            0
        } else {
            self.objects[slot - 1].name
        }
    }
    fn lookup(&self, name: u32) -> Option<BufferSlot> {
        self.objects
            .iter()
            .position(|b| b.name == name && name != 0 && !b.deleted)
            .map(|i| i + 1)
    }
    // Callers reserve capacity before creating one or more names.
    fn insert(&mut self, name: u32) -> BufferSlot {
        let buffer = Buffer {
            name,
            ..Default::default()
        };
        if let Some(i) = self.objects.iter().position(|b| b.name == 0) {
            self.objects[i] = buffer;
            i + 1
        } else {
            self.objects.push(buffer);
            self.objects.len()
        }
    }
}
impl Context {
    pub fn active_texture(&mut self, unit: u32) {
        if !self.outside() {
            return;
        }
        if !(0x84c0..0x84d0).contains(&unit) {
            return self.error(INVALID_ENUM);
        }
        self.textures.unit = (unit - 0x84c0) as usize
    }
    pub fn gen_buffers(&mut self, n: i32, out: impl FnMut(usize, u32)) {
        self.new_buffers(n, false, out)
    }

    pub fn create_buffers(&mut self, n: i32, out: impl FnMut(usize, u32)) {
        self.new_buffers(n, true, out)
    }

    fn new_buffers(&mut self, n: i32, create: bool, mut out: impl FnMut(usize, u32)) {
        if !self.outside() {
            return;
        }
        if n < 0 {
            return self.error(INVALID_VALUE);
        }
        let buffers = &mut self.buffers;
        if buffers.objects.try_reserve(n as usize).is_err() {
            return self.error(OUT_OF_MEMORY);
        }
        let mut id = 0;
        for i in 0..n as usize {
            loop {
                if id == u32::MAX {
                    return self.error(OUT_OF_MEMORY);
                }
                id += 1;
                if buffers.lookup(id).is_none() {
                    break;
                }
            }
            let slot = buffers.insert(id);
            buffers.objects[slot - 1].bound = create;
            out(i, id)
        }
    }
    pub fn bind_buffer(&mut self, target: u32, id: u32) {
        if !self.outside() {
            return;
        }
        let b = &mut self.buffers;
        if b.target(target).is_err() {
            return self.error(INVALID_ENUM);
        }
        let slot = if id == 0 {
            0
        } else {
            let slot = match b.lookup(id) {
                Some(slot) => slot,
                None => {
                    if b.objects.try_reserve(1).is_err() {
                        return self.error(OUT_OF_MEMORY);
                    }
                    b.insert(id)
                }
            };
            b.objects[slot - 1].bound = true;
            slot
        };
        if let Ok(binding) = b.target(target) {
            let old = core::mem::replace(binding, slot);
            b.release_deleted(old);
        }
    }
    pub fn is_buffer(&self, id: u32) -> bool {
        self.buffers
            .lookup(id)
            .is_some_and(|slot| self.buffers.objects[slot - 1].bound)
    }
    pub fn delete_buffer(&mut self, id: u32) {
        if !self.outside() || id == 0 {
            return;
        }
        let b = &mut self.buffers;
        let Some(slot) = b.lookup(id) else { return };
        if b.capture.bound.active() && b.capture.bound.references(slot) {
            return self.error(INVALID_OPERATION);
        }
        for entry in b
            .uniforms
            .iter_mut()
            .chain(&mut b.storage_ranges)
            .chain(&mut b.counter_ranges)
            .chain(&mut b.capture.bound.bindings)
        {
            if entry.slot == slot {
                *entry = IndexedBinding::default();
            }
        }
        for binding in [
            &mut b.feedback,
            &mut b.uniform,
            &mut b.storage,
            &mut b.counter,
            &mut b.array,
            &mut b.pack,
            &mut b.unpack,
            &mut b.copy_read,
            &mut b.copy_write,
            &mut b.indirect,
            &mut b.parameter,
            &mut b.dispatch,
            &mut b.texture,
            &mut b.active.element,
        ] {
            if *binding == slot {
                *binding = 0;
            }
        }
        b.active.detach(slot);
        b.objects[slot - 1].deleted = true;
        b.objects[slot - 1].mapping = None;
        b.release_deleted(slot);
    }
}
