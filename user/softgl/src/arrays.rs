//! Client pointers remain borrowed until replaced. Dereference only at the
//! unsafe draw boundary. Display lists record values, never borrowed pointers.
use super::{Command, Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, Surface};
#[derive(Clone, Copy, Default)]
pub(super) struct Array {
    pub enabled: bool,
    ptr: *const u8,
    buffer: BufferSlot,
    kind: u32,
    count: usize,
    stride: usize,
}
pub(super) fn slot(name: u32) -> Option<usize> {
    match name {
        0x8074 => Some(0),
        0x8076 => Some(1),
        0x8078 => Some(2),
        0x8075 => Some(3),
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
    unsafe fn fetch(self, i: usize, normalized: bool) -> Option<[f32; 4]> {
        let at = i.checked_mul(self.stride)?;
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
    pub fn client(&mut self, name: u32, enabled: bool) {
        if !self.outside() {
            return;
        }
        let Some(i) = slot(name) else {
            return self.error(INVALID_ENUM);
        };
        self.buffers.active.fixed[i].enabled = enabled;
    }
    pub fn pointer(&mut self, name: u32, size: i32, kind: u32, stride: i32, ptr: *const u8) {
        if !self.outside() {
            return;
        }
        let Some(i) = slot(name) else {
            return self.error(INVALID_ENUM);
        };
        if stride < 0 || !([2, 3, 1, 3][i]..=[4, 4, 4, 3][i]).contains(&size) {
            return self.error(INVALID_VALUE);
        }
        if width(kind) == 0
            || i != 1
                && !matches!(kind, 0x1402 | 0x1404 | 0x1406 | 0x140a)
                && !(i == 3 && kind == 0x1400)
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
            stride: if stride == 0 {
                width(kind) * size as usize
            } else {
                stride as usize
            },
        };
        self.buffers.release_deleted(old);
    }
    /// # Safety
    /// All enabled arrays must contain a live, initialized element at i.
    pub unsafe fn element(&mut self, s: &mut Surface, i: usize) {
        for j in [1, 2, 3, 0] {
            let a = self.buffers.active.fixed[j];
            if !a.enabled {
                continue;
            }
            let Some(v) = (unsafe { self.buffers.read(a, i, j == 1 || j == 3) }) else {
                return self.error(INVALID_OPERATION);
            };
            self.submit(
                s,
                match j {
                    1 => Command::Rgba(v),
                    2 => Command::Tex(v),
                    3 => Command::Normal([v[0], v[1], v[2]]),
                    _ => Command::Position(v),
                },
            )
        }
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
        if self.targets.draw != 0 && !s.offscreen() && self.recording.is_none() {
            // SAFETY: this synchronous call changes only the destination.
            return self.with_target(s, crate::framebuffer::Access::Draw, |c, target| unsafe {
                c.draw_instanced(target, mode, first, count, indices, instances)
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
        // Reject the entire draw before fetching the first vertex.
        if self.buffers.active.inputs().any(|a| {
            a.enabled && a.buffer != 0 && self.buffers.objects[a.buffer - 1].mapping.is_some()
        }) {
            return self.error(INVALID_OPERATION);
        }
        if self.programs.capturing.is_some()
            && (self
                .buffers
                .active
                .inputs()
                .any(|a| a.enabled && self.buffers.capture.references(a.buffer))
                || indices.is_some()
                    && self.buffers.capture.references(self.buffers.active.element))
        {
            return self.error(INVALID_OPERATION);
        }
        let mut indices = indices;
        if let Some((kind, ptr)) = indices {
            if count as usize > isize::MAX as usize / width(kind) {
                return self.error(INVALID_VALUE);
            }
            if self.buffers.active.element != 0 {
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
        let programmed = self.programs.active().is_some();
        if programmed && self.recording.is_some() {
            return self.error(INVALID_OPERATION);
        }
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
                    // The Windows compatibility context also compares
                    // first+n on non-indexed draws. Split before fetch,
                    // resetting strip parity and closing line loops.
                    if self.flags & super::state::RESTART != 0 && i == self.restart_index as usize {
                        self.submit(s, Command::End);
                        self.submit(s, Command::Begin(mode));
                        continue;
                    }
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
                            let Some(v) = exe.vertex(&self.textures, i, instance, |slot| {
                                self.buffers.fetch(slot, i, instance, self.generic[slot])
                            }) else {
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

mod feedback;
mod mapping;
mod vertex;
use crate::OUT_OF_MEMORY;
use alloc::vec::Vec;
use mapping::Mapping;
use vertex::VertexArray;

// A binding addresses a stable one-based slot. GL names may be reused
// while an inactive vertex array still references the previous store.
type BufferSlot = usize;

struct Buffer {
    usage: u32,
    access: u32,
    mapping: Option<Mapping>,
    name: u32,
    deleted: bool,
    bound: bool,
    bytes: Vec<u8>,
}
impl Default for Buffer {
    fn default() -> Self {
        Self {
            name: 0,
            deleted: false,
            bound: false,
            bytes: Vec::new(),
            usage: 0x88e4,
            access: 0x88ba,
            mapping: None,
        }
    }
}
#[derive(Clone, Copy)]
struct Attribute {
    array: Array,
    divisor: u32,
    normalized: bool,
    stride: i32,
}
impl Default for Attribute {
    fn default() -> Self {
        Self {
            array: Array {
                count: 4,
                kind: 0x1406,
                ..Default::default()
            },
            normalized: false,
            divisor: 0,
            stride: 0,
        }
    }
}
pub(super) const UNIFORM_SLOTS: usize = 24;
pub(super) const UNIFORM_ALIGNMENT: usize = 16;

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
    indexed: [IndexedBinding; UNIFORM_SLOTS],
    objects: Vec<Buffer>,
    cache: Vec<Option<(usize, crate::Vertex)>>,
    pub array: BufferSlot,
    pub copy_read: BufferSlot,
    pub copy_write: BufferSlot,
    pub active: VertexArray,
    inactive: Vec<VertexArray>,
    reserved: Vec<u32>,
}
impl Buffers {
    pub(super) fn uniform_bytes(&self, index: usize, size: usize) -> Option<&[u8]> {
        let binding = self.indexed.get(index)?;
        let b = self.objects.get(binding.slot.checked_sub(1)?)?;
        if b.mapping.is_some() || binding.size != 0 && binding.size < size {
            return None;
        }
        b.bytes.get(binding.start..binding.start.checked_add(size)?)
    }

    pub(super) fn uniform_query(&self, key: u32, index: usize) -> Option<i32> {
        let b = self.indexed.get(index)?;
        Some(match key {
            0x8a28 => self.name(b.slot) as i32,
            0x8a29 => b.start as i32,
            0x8a2a => b.size as i32,
            _ => return None,
        })
    }

    fn range(&self, slot: BufferSlot, start: usize, len: usize) -> Option<*const u8> {
        let b = self.objects.get(slot.checked_sub(1)?)?;
        if b.mapping.is_some() {
            return None;
        }
        Some(b.bytes.get(start..start.checked_add(len)?)?.as_ptr())
    }
    unsafe fn fetch(
        &self,
        slot: usize,
        i: usize,
        instance: u32,
        current: [f32; 4],
    ) -> Option<[f32; 4]> {
        let Attribute {
            array,
            normalized,
            divisor,
            ..
        } = self.active.attributes[slot];
        if !array.enabled {
            return Some(current);
        }
        let element = instance.checked_div(divisor).map_or(i, |n| n as usize);
        unsafe { self.read(array, element, normalized) }
    }
    unsafe fn read(&self, mut array: Array, i: usize, normalized: bool) -> Option<[f32; 4]> {
        let buffer = array.buffer;
        let mut index = i;
        if buffer != 0 {
            let start = (array.ptr as usize).checked_add(i.checked_mul(array.stride)?)?;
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
    fn target(&mut self, target: u32) -> Result<&mut BufferSlot, u32> {
        match target {
            0x8c8e => Ok(&mut self.feedback),
            0x8a11 => Ok(&mut self.uniform),
            0x8892 => Ok(&mut self.array),
            0x8893 => Ok(&mut self.active.element),
            0x8f36 => Ok(&mut self.copy_read),
            0x8f37 => Ok(&mut self.copy_write),
            _ => Err(INVALID_ENUM),
        }
    }
    fn object(&mut self, target: u32) -> Result<&mut Buffer, u32> {
        let index = self.index(target)?;
        Ok(&mut self.objects[index])
    }
    fn index(&mut self, target: u32) -> Result<usize, u32> {
        self.target(target)?.checked_sub(1).ok_or(INVALID_OPERATION)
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
    pub fn gen_buffers(&mut self, n: i32, mut out: impl FnMut(usize, u32)) {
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
            buffers.insert(id);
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
    pub fn bind_indexed_buffer(
        &mut self,
        target: u32,
        index: u32,
        id: u32,
        range: Option<(isize, isize)>,
    ) {
        if !self.outside() {
            return;
        }
        if target == 0x8c8e {
            return self.bind_feedback_buffer(index, id, range);
        }
        if target != 0x8a11 {
            return self.error(INVALID_ENUM);
        }
        if index as usize >= UNIFORM_SLOTS {
            return self.error(INVALID_VALUE);
        }
        let mut binding = IndexedBinding::default();
        if id != 0 {
            let Some(slot) = self.buffers.lookup(id) else {
                return self.error(INVALID_OPERATION);
            };
            binding.slot = slot;
            if let Some((offset, size)) = range {
                if offset < 0 || offset as usize % UNIFORM_ALIGNMENT != 0 || size <= 0 {
                    return self.error(INVALID_VALUE);
                }
                binding.start = offset as usize;
                binding.size = size as usize;
            }
            self.buffers.objects[slot - 1].bound = true;
        }
        self.buffers.uniform = binding.slot;
        self.buffers.indexed[index as usize] = binding;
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
        if self.programs.capturing.is_some() && b.capture.references(slot) {
            return self.error(INVALID_OPERATION);
        }
        for entry in b.indexed.iter_mut().chain(&mut b.capture.bindings) {
            if entry.slot == slot {
                *entry = IndexedBinding::default();
            }
        }
        for binding in [
            &mut b.feedback,
            &mut b.uniform,
            &mut b.array,
            &mut b.copy_read,
            &mut b.copy_write,
            &mut b.active.element,
        ] {
            if *binding == slot {
                *binding = 0;
            }
        }
        for a in b
            .active
            .fixed
            .iter_mut()
            .chain(b.active.attributes.iter_mut().map(|a| &mut a.array))
        {
            if a.buffer == slot {
                a.buffer = 0;
                a.ptr = core::ptr::null();
            }
        }
        b.objects[slot - 1].deleted = true;
        b.objects[slot - 1].mapping = None;
        b.release_deleted(slot);
    }
    pub fn buffer_data(
        &mut self,
        target: u32,
        size: isize,
        usage: u32,
        fill: impl FnOnce(&mut [u8]),
    ) {
        if !self.outside() {
            return;
        }
        if size < 0 {
            return self.error(INVALID_VALUE);
        }
        if !matches!(usage,0x88e0..=0x88e2|0x88e4..=0x88e6|0x88e8..=0x88ea) {
            return self.error(INVALID_ENUM);
        }
        let b = match self.buffers.object(target) {
            Ok(b) => b,
            Err(e) => return self.error(e),
        };
        let n = size as usize;
        if b.bytes
            .try_reserve_exact(n.saturating_sub(b.bytes.len()))
            .is_err()
        {
            return self.error(OUT_OF_MEMORY);
        }
        b.mapping = None;
        b.access = 0x88ba;
        b.bytes.resize(n, 0);
        b.usage = usage;
        fill(&mut b.bytes);
    }
    pub fn buffer_parameter(&mut self, target: u32, pname: u32) -> Option<i32> {
        if !self.outside() {
            return None;
        }
        let b = match self.buffers.object(target) {
            Ok(b) => b,
            Err(e) => {
                self.error(e);
                return None;
            }
        };
        match pname {
            0x8764 => Some(b.bytes.len().min(i32::MAX as usize) as i32),
            0x8765 => Some(b.usage as i32),
            0x88bb => Some(b.access as i32),
            0x88bc => Some(b.mapping.is_some() as i32),
            0x911f => Some(b.mapping.map_or(0, |m| m.flags as i32)),
            0x9120 => Some(
                b.mapping
                    .map_or(0, |m| m.length.min(i32::MAX as usize) as i32),
            ),
            0x9121 => Some(
                b.mapping
                    .map_or(0, |m| m.offset.min(i32::MAX as usize) as i32),
            ),
            _ => {
                self.error(INVALID_ENUM);
                None
            }
        }
    }
    pub fn buffer_sub_data(
        &mut self,
        target: u32,
        start: isize,
        size: isize,
        fill: impl FnOnce(&mut [u8]),
    ) {
        if !self.outside() {
            return;
        }
        let b = match self.buffers.object(target) {
            Ok(b) => b,
            Err(e) => return self.error(e),
        };
        if b.mapping.is_some() {
            return self.error(INVALID_OPERATION);
        }
        if start < 0 || size < 0 {
            return self.error(INVALID_VALUE);
        }
        let Some(range) = b
            .bytes
            .get_mut(start as usize..start as usize + size as usize)
        else {
            return self.error(INVALID_VALUE);
        };
        fill(range)
    }
    pub fn enable_attrib(&mut self, index: u32, enabled: bool) {
        if !self.outside() {
            return;
        }
        let Some(a) = self.buffers.active.attributes.get_mut(index as usize) else {
            return self.error(INVALID_VALUE);
        };
        a.array.enabled = enabled;
    }
    pub fn attrib_pointer(
        &mut self,
        index: u32,
        size: i32,
        kind: u32,
        normalized: bool,
        stride: i32,
        ptr: *const u8,
    ) {
        if !self.outside() {
            return;
        }
        if stride < 0 || !(1..=4).contains(&size) || index >= 16 {
            return self.error(INVALID_VALUE);
        }
        if width(kind) == 0 {
            return self.error(INVALID_ENUM);
        }
        if !self.buffers.accepts_pointer(ptr) {
            return self.error(INVALID_OPERATION);
        }
        let a = &mut self.buffers.active.attributes[index as usize];
        let old = a.array.buffer;
        a.normalized = normalized;
        a.stride = stride;
        a.array = Array {
            buffer: self.buffers.array,
            enabled: a.array.enabled,
            ptr,
            kind,
            count: size as usize,
            stride: if stride == 0 {
                width(kind) * size as usize
            } else {
                stride as usize
            },
        };
        self.buffers.release_deleted(old);
    }
}
