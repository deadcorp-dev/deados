//! Shader Model 4 stream output. The D3D10 and D3D11 SDK entry
//! layouts differ. Store only resolved register components, never caller
//! strings or declaration pointers.
use super::*;

#[repr(C)]
pub(in super::super) struct Entry10 {
    name: *const u8,
    index: u32,
    start: u8,
    count: u8,
    slot: u8,
}

const _: () = {
    let p = size_of::<usize>();
    assert!(size_of::<Entry10>() == p + 8 && core::mem::offset_of!(Entry10, slot) == p + 6);
};

mod packing;
use packing::Entry;
pub(super) use packing::{Declaration, Writer};

pub(in super::super) unsafe extern "system" fn create_stream(
    d: *mut Device,
    code: *const u8,
    len: usize,
    entries: *const Entry,
    count: u32,
    strides: *const u32,
    n: u32,
    rasterized: u32,
    linkage: *mut c_void,
    out: *mut *mut ShaderObject,
) -> i32 {
    unsafe {
        if !out.is_null() {
            out.write(ptr::null_mut());
        }
        if count == 0 {
            return shader::<2>(d, code, len, linkage, out);
        }
        if entries.is_null()
            || count > 64
            || n > 4
            || n != 0 && strides.is_null()
            || rasterized != 0
            || code.is_null()
            || !(32..=1 << 20).contains(&len)
        {
            return ARG;
        }
        if !linkage.is_null() {
            return UNSUPPORTED;
        }
        let blob = core::slice::from_raw_parts(code, len);
        // Vertex bytecode describes the preceding stage's outputs. It
        // does not execute a second time in the geometry slot.
        let (program, passthrough) = match Program::try_parse_for_level(blob, 2, (*d).level) {
            Ok(gs) => (gs, false),
            Err(ShaderError::Invalid) => match Program::try_parse_for_level(blob, 1, (*d).level) {
                Ok(vs) => (vs, true),
                Err(error) => return shader_error(error),
            },
            Err(error) => return shader_error(error),
        };
        let strides = if n == 0 {
            &[][..]
        } else {
            core::slice::from_raw_parts(strides, n as usize)
        };
        let decl = match Declaration::resolve(
            &program.outputs,
            core::slice::from_raw_parts(entries, count as usize),
            strides,
            passthrough,
        ) {
            Some(v) => v,
            None => return ARG,
        };
        create(d, GEOMETRY, Payload::Stream(program, decl), out)
    }
}

pub(in super::super) unsafe extern "system" fn create_stream10(
    d: *mut Device,
    code: *const u8,
    len: usize,
    entries: *const Entry10,
    count: u32,
    stride: u32,
    out: *mut *mut ShaderObject,
) -> i32 {
    unsafe {
        if !out.is_null() {
            out.write(ptr::null_mut());
        }
        if count > 64 || count != 0 && entries.is_null() {
            return ARG;
        }
        let mut converted = [const {
            Entry {
                stream: 0,
                name: ptr::null(),
                index: 0,
                start: 0,
                count: 0,
                slot: 0,
            }
        }; 64];
        for (i, to) in converted[..count as usize].iter_mut().enumerate() {
            let e = &*entries.add(i);
            *to = Entry {
                stream: 0,
                name: e.name,
                index: e.index,
                start: e.start,
                count: e.count,
                slot: e.slot,
            };
        }
        create_stream(
            d,
            code,
            len,
            converted.as_ptr(),
            count,
            &stride,
            u32::from(stride != 0),
            0,
            ptr::null_mut(),
            out,
        )
    }
}

#[derive(Default)]
pub(super) struct Target {
    buffer: Slot<Resource>,
    offset: u32,
}

impl Pipeline {
    pub(super) fn writing_stream(&self, buffer: *mut Resource) -> bool {
        !buffer.is_null() && self.so.iter().any(|t| t.buffer.0 == buffer)
    }

    // Only buffer resources can be bound here. Giving the output
    // priority removes all possible read aliases before the draw.
    unsafe fn evict_inputs(&mut self, r: *mut Resource) {
        unsafe {
            for s in &mut self.streams {
                if s.buffer.0 == r {
                    *s = Stream::default();
                }
            }
            if self.index.0 == r {
                self.index.set(ptr::null_mut());
                self.index_format = 0;
                self.index_offset = 0;
            }
            for slot in self
                .vs_srv
                .slots
                .iter_mut()
                .chain(&mut self.gs_srv.slots)
                .chain(&mut self.ps_srv.slots)
                .chain(&mut self.cs_srv.slots)
            {
                if slot.0.as_ref().is_some_and(|view| view.resource == r) {
                    slot.set(ptr::null_mut());
                }
            }
        }
    }
}

pub(in super::super) unsafe extern "system" fn set_streams(
    ctx: *mut Immediate,
    count: u32,
    buffers: *const *mut Resource,
    offsets: *const u32,
) {
    unsafe {
        if count > 4 {
            return fault(ctx);
        }
        let mut next: [Target; 4] = Default::default();
        for i in 0..count as usize {
            if buffers.is_null() {
                break;
            }
            let r = buffers.add(i).read();
            if r.is_null() {
                continue;
            }
            let offset = if offsets.is_null() {
                0
            } else {
                offsets.add(i).read()
            };
            if !valid_buffer(ctx, r, 0x10)
                || next[..i].iter().any(|t| t.buffer.0 == r)
                || offset != u32::MAX && offset % 4 != 0
            {
                return fault(ctx);
            }
            next[i].buffer.set(r);
            next[i].offset = offset;
        }
        // All replacements are pinned and validated. No failed bind
        // should discard the old outputs or reset a buffer's cursor.
        let s = &mut (*ctx).state;
        for t in &next {
            let r = t.buffer.0;
            if !r.is_null() {
                s.evict_inputs(r);
                if t.offset != u32::MAX {
                    (*r).filled = t.offset;
                }
            }
        }
        s.so = next;
    }
}

pub(in super::super) unsafe extern "system" fn get_streams10(
    ctx: *mut Immediate,
    count: u32,
    buffers: *mut *mut Resource,
    offsets: *mut u32,
) {
    unsafe {
        if count > 4 {
            return fault(ctx);
        }
        for (i, t) in (*ctx).state.so.iter().take(count as usize).enumerate() {
            if !buffers.is_null() {
                t.buffer.get(buffers.add(i));
            }
            if !offsets.is_null() {
                // Both D3D10 interfaces on 26100 WARP report append
                // immediately after binding, even before a draw.
                offsets
                    .add(i)
                    .write(if t.buffer.0.is_null() { 0 } else { u32::MAX });
            }
        }
    }
}
pub(in super::super) unsafe extern "system" fn get_streams(
    ctx: *mut Immediate,
    count: u32,
    buffers: *mut *mut Resource,
) {
    unsafe { get_streams10(ctx, count, buffers, ptr::null_mut()) }
}

pub(in super::super) unsafe extern "system" fn draw_auto(ctx: *mut Immediate) {
    unsafe {
        if (*ctx).state.skip_command() {
            return;
        }
        let input = &(*ctx).state.streams[0];
        let Some(buffer) = input.buffer.0.as_ref() else {
            return fault(ctx);
        };
        if !buffer.has_bind(0x10) || input.stride == 0 {
            return fault(ctx);
        }
        let count = buffer.filled.saturating_sub(input.offset) / input.stride;
        draw(ctx, count, 0);
    }
}

impl<'a> Writer<'a> {
    // SAFETY: context pins each output exactly once. Bind validation
    // excludes all input aliases and the context is single-threaded.
    pub(super) unsafe fn new(s: &'a Pipeline, decl: &'a Declaration) -> Option<Self> {
        let mut targets: [Option<(&mut [u8], &mut u32)>; 4] = Default::default();
        for (i, t) in s.so.iter().enumerate() {
            if decl.strides[i] != 0 && !t.buffer.0.is_null() {
                targets[i] = Some(unsafe { Resource::stream_storage(t.buffer.0)? });
            }
        }
        Some(Self { decl, targets })
    }
}
