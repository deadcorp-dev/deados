//! GL draw entry points beyond 1.1. The caller supplies live client
//! arrays and argument lists until the synchronous draw returns.
use super::{INVALID_VALUE, current, invalid};
use deados_softgl::DrawParameters;

pub(super) unsafe extern "system" fn glDrawArraysInstanced(
    mode: u32,
    first: i32,
    count: i32,
    instances: i32,
) {
    current(|c, s| unsafe { c.draw_instanced(s, mode, first, count, None, instances) })
}

pub(super) unsafe extern "system" fn glDrawElementsInstanced(
    mode: u32,
    count: i32,
    kind: u32,
    indices: *const u8,
    instances: i32,
) {
    current(|c, s| unsafe { c.draw_instanced(s, mode, 0, count, Some((kind, indices)), instances) })
}

pub(super) unsafe extern "system" fn glDrawRangeElements(
    mode: u32,
    start: u32,
    end: u32,
    count: i32,
    kind: u32,
    indices: *const u8,
) {
    if end < start {
        return invalid();
    }
    // The range describes the caller's indices. Buffer reads still use
    // the actual element values and the normal storage bounds checks.
    current(|c, s| unsafe { c.draw(s, mode, 0, count, Some((kind, indices))) })
}

pub(super) unsafe extern "system" fn glDrawRangeElementsBaseVertex(
    mode: u32,
    start: u32,
    end: u32,
    count: i32,
    kind: u32,
    indices: *const u8,
    base_vertex: i32,
) {
    if end < start {
        return invalid();
    }
    unsafe { glDrawElementsBaseVertex(mode, count, kind, indices, base_vertex) }
}

pub(super) unsafe extern "system" fn glDrawArraysInstancedBaseInstance(
    mode: u32,
    first: i32,
    count: i32,
    instances: i32,
    base_instance: u32,
) {
    let params = DrawParameters {
        instances,
        base_instance,
        ..Default::default()
    };
    current(|c, s| unsafe { c.draw_with(s, mode, first, count, None, params) })
}

pub(super) unsafe extern "system" fn glDrawElementsBaseVertex(
    mode: u32,
    count: i32,
    kind: u32,
    indices: *const u8,
    base_vertex: i32,
) {
    unsafe {
        glDrawElementsInstancedBaseVertexBaseInstance(mode, count, kind, indices, 1, base_vertex, 0)
    }
}

pub(super) unsafe extern "system" fn glDrawElementsInstancedBaseVertex(
    mode: u32,
    count: i32,
    kind: u32,
    indices: *const u8,
    instances: i32,
    base_vertex: i32,
) {
    unsafe {
        glDrawElementsInstancedBaseVertexBaseInstance(
            mode,
            count,
            kind,
            indices,
            instances,
            base_vertex,
            0,
        )
    }
}

pub(super) unsafe extern "system" fn glDrawElementsInstancedBaseInstance(
    mode: u32,
    count: i32,
    kind: u32,
    indices: *const u8,
    instances: i32,
    base_instance: u32,
) {
    unsafe {
        glDrawElementsInstancedBaseVertexBaseInstance(
            mode,
            count,
            kind,
            indices,
            instances,
            0,
            base_instance,
        )
    }
}

pub(super) unsafe extern "system" fn glDrawElementsInstancedBaseVertexBaseInstance(
    mode: u32,
    count: i32,
    kind: u32,
    indices: *const u8,
    instances: i32,
    base_vertex: i32,
    base_instance: u32,
) {
    let params = DrawParameters {
        instances,
        base_vertex,
        base_instance,
        draw_id: 0,
    };
    current(|c, s| unsafe { c.draw_with(s, mode, 0, count, Some((kind, indices)), params) })
}

pub(super) unsafe extern "system" fn glMultiDrawArrays(
    mode: u32,
    first: *const i32,
    counts: *const i32,
    draws: i32,
) {
    if draws > 0 && first.is_null() {
        return invalid();
    }
    // SAFETY: the caller supplies draws first indices and counts.
    unsafe {
        multi_draw(mode, counts, draws, |i| {
            (first.add(i).read_unaligned(), None, 0)
        })
    }
}

pub(super) unsafe extern "system" fn glMultiDrawElements(
    mode: u32,
    counts: *const i32,
    kind: u32,
    indices: *const *const u8,
    draws: i32,
) {
    unsafe { multi_elements(mode, counts, kind, indices, draws, None) }
}

pub(super) unsafe extern "system" fn glMultiDrawElementsBaseVertex(
    mode: u32,
    counts: *const i32,
    kind: u32,
    indices: *const *const u8,
    draws: i32,
    base: *const i32,
) {
    if draws > 0 && base.is_null() {
        return invalid();
    }
    unsafe { multi_elements(mode, counts, kind, indices, draws, Some(base)) }
}

unsafe fn multi_elements(
    mode: u32,
    counts: *const i32,
    kind: u32,
    indices: *const *const u8,
    draws: i32,
    base: Option<*const i32>,
) {
    if draws > 0 && indices.is_null() {
        return invalid();
    }
    if !matches!(kind, 0x1401 | 0x1403 | 0x1405) {
        return current(|c, _| c.error(0x500));
    }
    // SAFETY: indices points to draws pointers or element buffer offsets.
    unsafe {
        multi_draw(mode, counts, draws, |i| {
            let vertex = base.map_or(0, |p| p.add(i).read_unaligned());
            (0, Some((kind, indices.add(i).read_unaligned())), vertex)
        })
    }
}

unsafe fn multi_draw(
    mode: u32,
    counts: *const i32,
    draws: i32,
    entry: impl Fn(usize) -> (i32, Option<(u32, *const u8)>, i32),
) {
    current(|c, s| {
        if !c.outside() {
            return;
        }
        if mode > 9 {
            return c.error(0x500);
        }
        if draws < 0
            || draws as usize > isize::MAX as usize / size_of::<usize>()
            || draws > 0 && counts.is_null()
        {
            return c.error(INVALID_VALUE);
        }
        // Validate the counts before emitting any primitive. A zero
        // count never consumes its associated pointer or array offset.
        for i in 0..draws as usize {
            if unsafe { counts.add(i).read_unaligned() } < 0 {
                return c.error(INVALID_VALUE);
            }
        }
        for i in 0..draws as usize {
            let count = unsafe { counts.add(i).read_unaligned() };
            if count > 0 {
                let (first, indices, base_vertex) = entry(i);
                let params = DrawParameters {
                    base_vertex,
                    draw_id: i as u32,
                    ..Default::default()
                };
                unsafe { c.draw_with(s, mode, first, count, indices, params) }
            }
        }
    })
}

pub(super) unsafe extern "system" fn glDrawArraysIndirect(mode: u32, indirect: *const u8) {
    unsafe { glMultiDrawArraysIndirect(mode, indirect, 1, 0) }
}

pub(super) unsafe extern "system" fn glDrawElementsIndirect(
    mode: u32,
    kind: u32,
    indirect: *const u8,
) {
    unsafe { glMultiDrawElementsIndirect(mode, kind, indirect, 1, 0) }
}

pub(super) unsafe extern "system" fn glMultiDrawArraysIndirect(
    mode: u32,
    indirect: *const u8,
    draws: i32,
    stride: i32,
) {
    current(|c, s| unsafe { c.draw_indirect(s, mode, None, indirect, None, draws, stride) })
}

pub(super) unsafe extern "system" fn glMultiDrawElementsIndirect(
    mode: u32,
    kind: u32,
    indirect: *const u8,
    draws: i32,
    stride: i32,
) {
    current(|c, s| unsafe { c.draw_indirect(s, mode, Some(kind), indirect, None, draws, stride) })
}

pub(super) unsafe extern "system" fn glMultiDrawArraysIndirectCount(
    mode: u32,
    indirect: *const u8,
    offset: isize,
    limit: i32,
    stride: i32,
) {
    current(|c, s| unsafe { c.draw_indirect(s, mode, None, indirect, Some(offset), limit, stride) })
}

pub(super) unsafe extern "system" fn glMultiDrawElementsIndirectCount(
    mode: u32,
    kind: u32,
    indirect: *const u8,
    offset: isize,
    limit: i32,
    stride: i32,
) {
    current(|c, s| unsafe {
        c.draw_indirect(s, mode, Some(kind), indirect, Some(offset), limit, stride)
    })
}
