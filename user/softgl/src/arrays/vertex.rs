//! Context-local vertex arrays. A generic attribute selects one binding.
//! Multiple attributes may select the same binding, or none may use it.
//! The binding itself retains the buffer, independently of enable state.
use super::{
    Array, Buffer, BufferSlot, Buffers, Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE,
    OUT_OF_MEMORY,
};

mod format;
use format::Format;
pub use format::VertexInput;

// Buffer texels use the same scalar conversions as vertex fields.
pub(crate) fn read_element(
    bytes: &[u8],
    count: i32,
    kind: u32,
    input: VertexInput,
) -> Option<[f32; 4]> {
    let format = Format::new(count, kind, input, 0).ok()?;
    let field = bytes.get(..format.bytes())?;
    // SAFETY: the complete field is in the slice and fetch uses unaligned reads.
    unsafe { format.fetch(field.as_ptr()) }
}

#[cfg(test)]
mod tests;

pub(crate) const MAX_BINDINGS: usize = 16;
pub(crate) const MAX_STRIDE: i32 = 2048;
pub(crate) const MAX_RELATIVE: u32 = 2047;

#[derive(Clone, Copy, Default)]
struct Attribute {
    enabled: bool,
    format: Format,
    binding: usize,
    // These are the last VertexAttrib*Pointer arguments. Rebinding
    // vertex buffers must not overwrite the legacy query results.
    stride: i32,
    pointer: *const u8,
}

#[derive(Clone, Copy)]
struct Binding {
    buffer: BufferSlot,
    offset: usize,
    stride: usize,
    divisor: u32,
    // Only a legacy pointer on VAO zero can grant client access.
    // A numeric offset on a detached binding is never a pointer.
    client: *const u8,
}
impl Default for Binding {
    fn default() -> Self {
        Self {
            buffer: 0,
            offset: 0,
            stride: 16,
            divisor: 0,
            client: core::ptr::null(),
        }
    }
}

pub(crate) struct VertexArray {
    pub name: u32,
    pub fixed: [Array; super::COORD + super::FIXED_UNITS],
    pub element: BufferSlot,
    attributes: [Attribute; 16],
    bindings: [Binding; MAX_BINDINGS],
}
impl Default for VertexArray {
    fn default() -> Self {
        Self {
            name: 0,
            fixed: Default::default(),
            element: 0,
            attributes: core::array::from_fn(|binding| Attribute {
                binding,
                ..Default::default()
            }),
            bindings: [Binding::default(); MAX_BINDINGS],
        }
    }
}

impl VertexArray {
    pub(super) fn enabled_sources(&self) -> impl Iterator<Item = BufferSlot> + '_ {
        self.fixed
            .iter()
            .filter(|a| a.enabled)
            .map(|a| a.buffer)
            .chain(
                self.attributes
                    .iter()
                    .filter(|a| a.enabled)
                    .map(|a| self.bindings[a.binding].buffer),
            )
    }

    pub(super) fn stores(&self) -> impl Iterator<Item = BufferSlot> + '_ {
        self.fixed
            .iter()
            .map(|a| a.buffer)
            .chain(self.bindings.iter().map(|b| b.buffer))
    }

    fn references(&self, slot: BufferSlot) -> bool {
        self.element == slot || self.stores().any(|b| b == slot)
    }
    pub(super) fn detach(&mut self, slot: BufferSlot) {
        for a in &mut self.fixed {
            if a.buffer == slot {
                a.buffer = 0;
                a.ptr = core::ptr::null();
            }
        }
        for b in &mut self.bindings {
            if b.buffer == slot {
                b.buffer = 0;
            }
        }
    }
    fn binding_parameter(&self, buffers: &Buffers, index: usize, key: u32) -> Result<i64, u32> {
        let b = self.bindings.get(index).ok_or(INVALID_VALUE)?;
        Ok(match key {
            0x8f4f => buffers.name(b.buffer) as i64,
            0x82d6 => b.divisor as i64,
            0x82d7 => b.offset as i64,
            0x82d8 => b.stride as i64,
            _ => return Err(INVALID_ENUM),
        })
    }

    fn parameter(
        &self,
        buffers: &Buffers,
        index: usize,
        key: u32,
        named: bool,
    ) -> Result<i32, u32> {
        if named && matches!(key, 0x8f4f | 0x82d6 | 0x82d8) {
            return self
                .binding_parameter(buffers, index, key)
                .map(|v| v as i32);
        }
        let a = self.attributes.get(index).ok_or(INVALID_VALUE)?;
        let b = &self.bindings[a.binding];
        Ok(match key {
            0x88fe => b.divisor as i32,
            0x8622 => a.enabled as i32,
            0x8623 => a.format.size,
            0x8624 => a.stride,
            0x8625 => a.format.kind as i32,
            0x886a => (a.format.input == VertexInput::Float(true)) as i32,
            0x889f => buffers.name(b.buffer) as i32,
            0x88fd => (a.format.input == VertexInput::Integer) as i32,
            0x874e => (a.format.input == VertexInput::Long) as i32,
            0x82d4 if !named => a.binding as i32,
            0x82d5 => a.format.relative as i32,
            _ => return Err(INVALID_ENUM),
        })
    }
}

impl Buffers {
    pub(super) unsafe fn fetch(
        &self,
        slot: usize,
        i: usize,
        instance: u32,
        base_instance: u32,
        current: [f32; 4],
    ) -> Option<[f32; 4]> {
        let a = &self.active.attributes[slot];
        if !a.enabled {
            return Some(current);
        }
        let b = &self.active.bindings[a.binding];
        let element = match instance.checked_div(b.divisor) {
            Some(n) => base_instance.checked_add(n)? as usize,
            None => i,
        };
        let at = element
            .checked_mul(b.stride)?
            .checked_add(a.format.relative as usize)?;
        let bytes = a.format.bytes();
        let p = if b.buffer != 0 {
            self.range(b.buffer, b.offset.checked_add(at)?, bytes)?
        } else {
            if b.client.is_null() || at.checked_add(bytes)? > isize::MAX as usize {
                return None;
            }
            // SAFETY: client storage remains borrowed at the draw boundary.
            unsafe { b.client.add(at) }
        };
        unsafe { a.format.fetch(p) }
    }

    fn array_index(&self, name: Option<u32>) -> Result<Option<usize>, u32> {
        match name {
            None => Ok(None),
            Some(n) if self.active.name == n => Ok(None),
            Some(n) => self
                .inactive
                .iter()
                .position(|v| v.name == n)
                .map(Some)
                .ok_or(INVALID_OPERATION),
        }
    }
    fn vao(&self, name: Option<u32>) -> Result<&VertexArray, u32> {
        Ok(match self.array_index(name)? {
            None => &self.active,
            Some(i) => &self.inactive[i],
        })
    }
    fn array_mut(&mut self, index: Option<usize>) -> &mut VertexArray {
        match index {
            Some(i) => &mut self.inactive[i],
            None => &mut self.active,
        }
    }

    fn vertex_source(&mut self, id: u32, create: bool) -> Result<BufferSlot, u32> {
        if id == 0 {
            return Ok(0);
        }
        let slot = match self.lookup(id) {
            Some(slot) if create || self.objects[slot - 1].bound => slot,
            None if create => {
                self.objects.try_reserve(1).map_err(|_| OUT_OF_MEMORY)?;
                self.insert(id)
            }
            _ => return Err(INVALID_OPERATION),
        };
        self.objects[slot - 1].bound = true;
        Ok(slot)
    }

    fn set_binding(
        &mut self,
        vao: Option<usize>,
        index: usize,
        (id, offset, stride): (u32, isize, i32),
        create: bool,
    ) -> Result<(), u32> {
        if index >= MAX_BINDINGS || offset < 0 || !(0..=MAX_STRIDE).contains(&stride) {
            return Err(INVALID_VALUE);
        }
        let buffer = self.vertex_source(id, create)?;
        let b = &mut self.array_mut(vao).bindings[index];
        let old = b.buffer;
        *b = Binding {
            buffer,
            offset: offset as usize,
            stride: stride as usize,
            divisor: b.divisor,
            client: core::ptr::null(),
        };
        self.release_deleted(old);
        Ok(())
    }
    pub(super) fn accepts_pointer(&self, ptr: *const u8) -> bool {
        self.active.name == 0 || self.array != 0 || ptr.is_null()
    }

    // Deletion detaches the current bindings immediately. Other arrays
    // keep the store alive even for attributes that are currently disabled.
    pub(super) fn release_deleted(&mut self, slot: BufferSlot) {
        if slot != 0
            && self.objects[slot - 1].deleted
            && self.objects[slot - 1].parked == 0
            && self.objects[slot - 1].texture_views == 0
            && ![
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
            ]
            .contains(&slot)
            && !self
                .uniforms
                .iter()
                .chain(&self.storage_ranges)
                .chain(&self.counter_ranges)
                .any(|b| b.slot == slot)
            && !self.capture.objects().any(|o| o.references(slot))
            && !self.active.references(slot)
            && !self.inactive.iter().any(|vao| vao.references(slot))
        {
            self.objects[slot - 1] = Buffer::default();
        }
    }

    fn has_array(&self, name: u32) -> bool {
        self.active.name == name || self.inactive.iter().any(|a| a.name == name)
    }

    fn select(&mut self, name: u32) -> Result<(), u32> {
        if self.active.name == name {
            return Ok(());
        }
        if let Some(array) = self.inactive.iter_mut().find(|a| a.name == name) {
            core::mem::swap(&mut self.active, array);
            return Ok(());
        }
        // The default array always exists. Its first switch out saves it
        // alongside the other inactive arrays, so returning to it cannot fail.
        let i = self
            .reserved
            .iter()
            .position(|&id| id == name)
            .ok_or(INVALID_OPERATION)?;
        self.inactive.try_reserve(1).map_err(|_| OUT_OF_MEMORY)?;
        self.reserved.swap_remove(i);
        let array = VertexArray {
            name,
            ..Default::default()
        };
        self.inactive
            .push(core::mem::replace(&mut self.active, array));
        Ok(())
    }
}

impl Context {
    pub fn gen_vertex_arrays(&mut self, count: i32, write: impl FnMut(usize, u32)) {
        self.new_vertex_arrays(count, false, write)
    }
    pub fn create_vertex_arrays(&mut self, count: i32, write: impl FnMut(usize, u32)) {
        self.new_vertex_arrays(count, true, write)
    }
    fn new_vertex_arrays(&mut self, count: i32, create: bool, mut write: impl FnMut(usize, u32)) {
        if !self.outside() {
            return;
        }
        if count < 0 {
            return self.error(INVALID_VALUE);
        }
        let buffers = &mut self.buffers;
        let result = if create {
            buffers.inactive.try_reserve(count as usize)
        } else {
            buffers.reserved.try_reserve(count as usize)
        };
        if result.is_err() {
            return self.error(OUT_OF_MEMORY);
        }
        let mut name = 0u32;
        for i in 0..count as usize {
            loop {
                let Some(next) = name.checked_add(1) else {
                    return self.error(OUT_OF_MEMORY);
                };
                name = next;
                if !buffers.has_array(name) && !buffers.reserved.contains(&name) {
                    break;
                }
            }
            if create {
                buffers.inactive.push(VertexArray {
                    name,
                    ..Default::default()
                });
            } else {
                buffers.reserved.push(name);
            }
            write(i, name);
        }
    }

    fn edit_vao(&mut self, name: Option<u32>, f: impl FnOnce(&mut VertexArray) -> Result<(), u32>) {
        if !self.outside() {
            return;
        }
        let b = &mut self.buffers;
        if let Err(e) = b.array_index(name).and_then(|i| f(b.array_mut(i))) {
            self.error(e);
        }
    }

    pub fn vertex_array_element(&mut self, name: u32, id: u32) {
        if !self.outside() {
            return;
        }
        let b = &mut self.buffers;
        let vao = match b.array_index(Some(name)) {
            Ok(i) => i,
            Err(e) => return self.error(e),
        };
        let slot = match b.vertex_source(id, false) {
            Ok(s) => s,
            Err(e) => return self.error(e),
        };
        let old = core::mem::replace(&mut b.array_mut(vao).element, slot);
        b.release_deleted(old);
    }

    pub fn vertex_buffer(
        &mut self,
        name: Option<u32>,
        index: u32,
        id: u32,
        offset: isize,
        stride: i32,
    ) {
        if !self.outside() {
            return;
        }
        let b = &mut self.buffers;
        if let Err(e) = b
            .array_index(name)
            .and_then(|i| b.set_binding(i, index as usize, (id, offset, stride), true))
        {
            self.error(e);
        }
    }

    pub fn vertex_buffers(
        &mut self,
        name: Option<u32>,
        first: u32,
        count: i32,
        mut read: impl FnMut(usize) -> (u32, isize, i32),
    ) {
        if !self.outside() {
            return;
        }
        let vao = match self.buffers.array_index(name) {
            Ok(i) => i,
            Err(e) => return self.error(e),
        };
        if count < 0 {
            return self.error(INVALID_VALUE);
        }
        if first > MAX_BINDINGS as u32 || count as usize > MAX_BINDINGS - first as usize {
            return self.error(INVALID_OPERATION);
        }
        // GL multi-bind checks the range up front, then applies each
        // valid entry even if another entry in the same call is invalid.
        for j in 0..count as usize {
            if let Err(e) = self
                .buffers
                .set_binding(vao, first as usize + j, read(j), false)
            {
                self.error(e);
            }
        }
    }

    pub fn vertex_format(
        &mut self,
        name: Option<u32>,
        index: u32,
        size: i32,
        kind: u32,
        input: VertexInput,
        relative: u32,
    ) {
        self.edit_vao(name, |vao| {
            let a = vao
                .attributes
                .get_mut(index as usize)
                .ok_or(INVALID_VALUE)?;
            a.format = Format::new(size, kind, input, relative)?;
            Ok(())
        });
    }
    pub fn vertex_attrib_binding(&mut self, name: Option<u32>, index: u32, binding: u32) {
        self.edit_vao(name, |vao| {
            if binding as usize >= MAX_BINDINGS {
                return Err(INVALID_VALUE);
            }
            let a = vao
                .attributes
                .get_mut(index as usize)
                .ok_or(INVALID_VALUE)?;
            a.binding = binding as usize;
            Ok(())
        });
    }
    pub fn vertex_divisor(&mut self, name: Option<u32>, index: u32, divisor: u32) {
        self.edit_vao(name, |vao| {
            vao.bindings
                .get_mut(index as usize)
                .ok_or(INVALID_VALUE)?
                .divisor = divisor;
            Ok(())
        });
    }
    pub fn enable_vertex_attrib(&mut self, name: Option<u32>, index: u32, enabled: bool) {
        self.edit_vao(name, |vao| {
            vao.attributes
                .get_mut(index as usize)
                .ok_or(INVALID_VALUE)?
                .enabled = enabled;
            Ok(())
        });
    }
    pub fn enable_attrib(&mut self, index: u32, enabled: bool) {
        self.enable_vertex_attrib(None, index, enabled)
    }
    pub fn attrib_divisor(&mut self, index: u32, divisor: u32) {
        self.edit_vao(None, |vao| {
            let i = index as usize;
            vao.attributes.get_mut(i).ok_or(INVALID_VALUE)?.binding = i;
            vao.bindings[i].divisor = divisor;
            Ok(())
        });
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
        self.vertex_pointer(
            index,
            size,
            kind,
            VertexInput::Float(normalized),
            stride,
            ptr,
        )
    }
    pub fn vertex_pointer(
        &mut self,
        index: u32,
        size: i32,
        kind: u32,
        input: VertexInput,
        stride: i32,
        ptr: *const u8,
    ) {
        if !self.outside() {
            return;
        }
        let i = index as usize;
        if !(0..=MAX_STRIDE).contains(&stride) || i >= self.buffers.active.attributes.len() {
            return self.error(INVALID_VALUE);
        }
        let format = match Format::new(size, kind, input, 0) {
            Ok(f) => f,
            Err(e) => return self.error(e),
        };
        if !self.buffers.accepts_pointer(ptr) {
            return self.error(INVALID_OPERATION);
        }
        let b = &mut self.buffers;
        let old = b.active.bindings[i];
        let a = &mut b.active.attributes[i];
        *a = Attribute {
            enabled: a.enabled,
            binding: i,
            format,
            stride,
            pointer: ptr,
        };
        b.active.bindings[i] = Binding {
            buffer: b.array,
            offset: ptr as usize,
            stride: if stride == 0 {
                format.bytes()
            } else {
                stride as usize
            },
            divisor: old.divisor,
            client: if b.array == 0 { ptr } else { core::ptr::null() },
        };
        b.release_deleted(old.buffer);
    }
    pub fn bind_vertex_array(&mut self, name: u32) {
        if !self.outside() {
            return;
        }
        if let Err(e) = self.buffers.select(name) {
            self.error(e);
        }
    }

    pub fn is_vertex_array(&mut self, name: u32) -> bool {
        self.outside() && name != 0 && self.buffers.has_array(name)
    }

    pub fn delete_vertex_arrays(&mut self, count: i32, mut read: impl FnMut(usize) -> u32) {
        if !self.outside() {
            return;
        }
        if count < 0 {
            return self.error(INVALID_VALUE);
        }
        let buffers = &mut self.buffers;
        for i in 0..count as usize {
            let name = read(i);
            if name == 0 {
                continue;
            }
            if let Some(j) = buffers.reserved.iter().position(|&id| id == name) {
                buffers.reserved.swap_remove(j);
                continue;
            }
            if name == buffers.active.name {
                if let Err(e) = buffers.select(0) {
                    return self.error(e);
                }
            }
            if let Some(j) = buffers.inactive.iter().position(|a| a.name == name) {
                let removed = buffers.inactive.swap_remove(j);
                buffers.release_deleted(removed.element);
                for slot in removed.stores() {
                    buffers.release_deleted(slot);
                }
            }
        }
    }

    pub fn current_attrib(&mut self, index: u32) -> Option<[f32; 4]> {
        if !self.outside() {
            return None;
        }
        // OpenGL 3.0 compatibility vertex submission has no current
        // position. Attribute zero emits a vertex instead.
        if index == 0 {
            self.error(INVALID_OPERATION);
            return None;
        }
        let value = self.generic.get(index as usize).copied();
        if value.is_none() {
            self.error(INVALID_VALUE);
        }
        value
    }

    fn vertex_query<T>(
        &mut self,
        name: Option<u32>,
        f: impl FnOnce(&VertexArray, &Buffers) -> Result<T, u32>,
    ) -> Option<T> {
        if !self.outside() {
            return None;
        }
        let b = &self.buffers;
        match b.vao(name).and_then(|vao| f(vao, b)) {
            Ok(v) => Some(v),
            Err(e) => {
                self.error(e);
                None
            }
        }
    }
    pub fn vertex_array_parameter(&mut self, name: u32, key: u32) -> Option<i32> {
        self.vertex_query(Some(name), |vao, b| {
            if key != 0x8895 {
                return Err(INVALID_ENUM);
            }
            Ok(b.name(vao.element) as i32)
        })
    }
    pub fn vertex_binding_parameter(
        &mut self,
        name: Option<u32>,
        index: u32,
        key: u32,
    ) -> Option<i64> {
        self.vertex_query(name, |vao, b| {
            if name.is_some() && key != 0x82d7 {
                return Err(INVALID_ENUM);
            }
            vao.binding_parameter(b, index as usize, key)
        })
    }
    pub fn named_attrib_parameter(&mut self, name: u32, index: u32, key: u32) -> Option<i32> {
        self.vertex_query(Some(name), |vao, b| {
            vao.parameter(b, index as usize, key, true)
        })
    }
    pub fn attrib_parameter(&mut self, index: u32, key: u32) -> Option<i32> {
        self.vertex_query(None, |vao, b| vao.parameter(b, index as usize, key, false))
    }
    pub fn attrib_pointer_value(&mut self, index: u32, key: u32) -> Option<*const u8> {
        self.vertex_query(None, |vao, _| {
            let a = vao.attributes.get(index as usize).ok_or(INVALID_VALUE)?;
            if key != 0x8645 {
                return Err(INVALID_ENUM);
            }
            Ok(a.pointer)
        })
    }
}
