//! Indexed uniform bindings and reflection for the current WGL context.
use super::*;

pub(super) unsafe extern "system" fn glBindBufferBase(target: u32, index: u32, id: u32) {
    current(|c, _| c.bind_indexed_buffer(target, index, id, None))
}

pub(super) unsafe extern "system" fn glBindBufferRange(
    target: u32,
    index: u32,
    id: u32,
    offset: isize,
    size: isize,
) {
    current(|c, _| c.bind_indexed_buffer(target, index, id, Some((offset, size))))
}

pub(super) unsafe extern "system" fn glUniformBlockBinding(id: u32, index: u32, binding: u32) {
    run(|p| p.bind_block(id, index, binding))
}

pub(super) unsafe extern "system" fn glGetUniformBlockIndex(id: u32, name: *const u8) -> u32 {
    // SAFETY: the caller supplies a terminated identifier.
    run(|p| p.block_index(id, unsafe { identifier(name)? }).map(Some)).unwrap_or(u32::MAX)
}

pub(super) unsafe extern "system" fn glGetActiveUniformBlockiv(
    id: u32,
    index: u32,
    key: u32,
    out: *mut i32,
) {
    if out.is_null() {
        return invalid();
    }
    // SAFETY: GL requires space for one result, or the active member
    // count for GL_UNIFORM_BLOCK_ACTIVE_UNIFORM_INDICES.
    run(|p| {
        p.block_info(id, index, key, |i, v| unsafe {
            out.add(i).write_unaligned(v)
        })
    })
}

pub(super) unsafe extern "system" fn glGetActiveUniformBlockName(
    id: u32,
    index: u32,
    size: i32,
    len: *mut i32,
    out: *mut u8,
) {
    // SAFETY: write checks capacity and permits a null length pointer.
    run(|p| unsafe { write(p.block_name(id, index)?.as_bytes(), size, len, out) })
}

pub(super) unsafe extern "system" fn glGetActiveUniformName(
    id: u32,
    index: u32,
    size: i32,
    len: *mut i32,
    out: *mut u8,
) {
    // SAFETY: the caller provides size writable bytes.
    run(|p| unsafe { write(p.variable(id, index, true)?.0.as_bytes(), size, len, out) })
}

// Stage all results so that one bad index cannot partially update the
// output or overwrite an input that has yet to be read.
unsafe fn query_many<T: Copy>(
    id: u32,
    count: i32,
    input: *const T,
    output: *mut u32,
    mut one: impl FnMut(&mut Programs, T) -> Result<u32, u32>,
) {
    if count < 0 || count > 0 && (input.is_null() || output.is_null()) {
        return invalid();
    }
    run(|p| {
        p.query(id, false, 0x8b86)?;
        if count == 0 {
            return Ok(());
        }
        let mut values = Vec::new();
        values
            .try_reserve_exact(count as usize)
            .map_err(|_| 0x505u32)?;
        // SAFETY: both caller arrays contain count elements. The temporary
        // is private and the copy uses byte units for unaligned GL storage.
        unsafe {
            for i in 0..count as usize {
                values.push(one(p, input.add(i).read_unaligned())?);
            }
            ptr::copy_nonoverlapping(
                values.as_ptr().cast::<u8>(),
                output.cast(),
                values.len() * 4,
            );
        }
        Ok(())
    })
}

pub(super) unsafe extern "system" fn glGetUniformIndices(
    id: u32,
    count: i32,
    names: *const *const u8,
    out: *mut u32,
) {
    // SAFETY: the caller provides count names and count output slots.
    unsafe {
        query_many(id, count, names, out, |p, name| {
            p.uniform_index(id, identifier(name)?)
        })
    }
}

pub(super) unsafe extern "system" fn glGetActiveUniformsiv(
    id: u32,
    count: i32,
    indices: *const u32,
    key: u32,
    out: *mut i32,
) {
    if !(0x8a37..=0x8a3e).contains(&key) {
        return current(|c, _| c.error(0x500));
    }
    // SAFETY: equal-sized integer arrays with count entries.
    unsafe {
        query_many(id, count, indices, out.cast(), |p, index| {
            p.uniform_info(id, index, key).map(|v| v as u32)
        })
    }
}
