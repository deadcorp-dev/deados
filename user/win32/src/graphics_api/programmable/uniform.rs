//! Indexed buffer bindings and uniform reflection for the current WGL context.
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

pub(super) unsafe extern "system" fn glBindBuffersBase(
    target: u32,
    first: u32,
    count: i32,
    buffers: *const u32,
) {
    current(|c, _| {
        c.bind_indexed_buffers(target, first, count, |i| {
            // SAFETY: the provider validated the span. A null array
            // clears every binding in it without reading client memory.
            let name = if buffers.is_null() {
                0
            } else {
                unsafe { buffers.add(i).read_unaligned() }
            };
            (name, None)
        })
    })
}

pub(super) unsafe extern "system" fn glBindBuffersRange(
    target: u32,
    first: u32,
    count: i32,
    buffers: *const u32,
    offsets: *const isize,
    sizes: *const isize,
) {
    if count > 0 && !buffers.is_null() && (offsets.is_null() || sizes.is_null()) {
        return invalid();
    }
    current(|c, _| {
        c.bind_indexed_buffers(target, first, count, |i| {
            if buffers.is_null() {
                return (0, None);
            }
            // SAFETY: the caller supplies count names and native-width
            // offsets and lengths. The provider checks the whole span first.
            unsafe {
                (
                    buffers.add(i).read_unaligned(),
                    Some((
                        offsets.add(i).read_unaligned(),
                        sizes.add(i).read_unaligned(),
                    )),
                )
            }
        })
    })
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

// Named and current-program setters use the same type, location and
// count checks. A direct update must never change the current program.
fn set(
    program: Option<u32>,
    loc: i32,
    n: i32,
    ty: u32,
    transpose: bool,
    read: impl FnMut(usize) -> f32,
) {
    run(|p| match program {
        Some(id) => p.program_uniform(id, loc, n, ty, transpose, read),
        None => p.uniform(loc, n, ty, transpose, read),
    })
}

fn integers(program: Option<u32>, loc: i32, n: i32, ty: u32, read: impl FnMut(usize) -> u32) {
    run(|p| p.uniform_integer(program, loc, n, ty, read))
}

fn floats(program: Option<u32>, loc: i32, n: i32, ty: u32, read: impl FnMut(usize) -> f32) {
    set(program, loc, n, ty, false, read)
}

macro_rules! vector_setters {
    ($set:ident, $raw:ty, $one:ident, $named:ident, $many:ident, $named_many:ident, $ty:expr, $element:ty, $($arg:ident),+) => {
        pub(super) unsafe extern "system" fn $one(loc:i32, $($arg:$element),+) {
            $set(None,loc,1,$ty,|i| [$($arg),+][i] as $raw)
        }
        pub(super) unsafe extern "system" fn $named(id:u32,loc:i32,$($arg:$element),+) {
            $set(Some(id),loc,1,$ty,|i| [$($arg),+][i] as $raw)
        }
        pub(super) unsafe extern "system" fn $many(loc:i32,n:i32,data:*const $element) {
            if data.is_null() && n > 0 && loc != -1 {
                return invalid();
            }
            // SAFETY: the caller supplies n vectors of the declared width.
            $set(None,loc,n,$ty,|i| unsafe { data.add(i).read_unaligned() as $raw })
        }
        pub(super) unsafe extern "system" fn $named_many(id:u32,loc:i32,n:i32,data:*const $element) {
            if data.is_null() && n > 0 && loc != -1 {
                return invalid();
            }
            // SAFETY: the caller supplies n vectors of the declared width.
            $set(Some(id),loc,n,$ty,|i| unsafe { data.add(i).read_unaligned() as $raw })
        }
    };
}

vector_setters!(
    integers,
    u32,
    glUniform1i,
    glProgramUniform1i,
    glUniform1iv,
    glProgramUniform1iv,
    0x1404,
    i32,
    x
);
vector_setters!(
    integers,
    u32,
    glUniform2i,
    glProgramUniform2i,
    glUniform2iv,
    glProgramUniform2iv,
    0x8b53,
    i32,
    x,
    y
);
vector_setters!(
    integers,
    u32,
    glUniform3i,
    glProgramUniform3i,
    glUniform3iv,
    glProgramUniform3iv,
    0x8b54,
    i32,
    x,
    y,
    z
);
vector_setters!(
    integers,
    u32,
    glUniform4i,
    glProgramUniform4i,
    glUniform4iv,
    glProgramUniform4iv,
    0x8b55,
    i32,
    x,
    y,
    z,
    w
);
vector_setters!(
    integers,
    u32,
    glUniform1ui,
    glProgramUniform1ui,
    glUniform1uiv,
    glProgramUniform1uiv,
    0x1405,
    u32,
    x
);
vector_setters!(
    integers,
    u32,
    glUniform2ui,
    glProgramUniform2ui,
    glUniform2uiv,
    glProgramUniform2uiv,
    0x8dc6,
    u32,
    x,
    y
);
vector_setters!(
    integers,
    u32,
    glUniform3ui,
    glProgramUniform3ui,
    glUniform3uiv,
    glProgramUniform3uiv,
    0x8dc7,
    u32,
    x,
    y,
    z
);
vector_setters!(
    integers,
    u32,
    glUniform4ui,
    glProgramUniform4ui,
    glUniform4uiv,
    glProgramUniform4uiv,
    0x8dc8,
    u32,
    x,
    y,
    z,
    w
);
vector_setters!(
    floats,
    f32,
    glUniform1f,
    glProgramUniform1f,
    glUniform1fv,
    glProgramUniform1fv,
    0x1406,
    f32,
    x
);
vector_setters!(
    floats,
    f32,
    glUniform2f,
    glProgramUniform2f,
    glUniform2fv,
    glProgramUniform2fv,
    0x8b50,
    f32,
    x,
    y
);
vector_setters!(
    floats,
    f32,
    glUniform3f,
    glProgramUniform3f,
    glUniform3fv,
    glProgramUniform3fv,
    0x8b51,
    f32,
    x,
    y,
    z
);
vector_setters!(
    floats,
    f32,
    glUniform4f,
    glProgramUniform4f,
    glUniform4fv,
    glProgramUniform4fv,
    0x8b52,
    f32,
    x,
    y,
    z,
    w
);

unsafe fn matrices(
    program: Option<u32>,
    loc: i32,
    n: i32,
    ty: u32,
    transpose: u8,
    data: *const f32,
) {
    if data.is_null() && n > 0 && loc != -1 {
        return invalid();
    }
    // SAFETY: the caller supplies n matrices. The uniform validator
    // checks their dimensions and count before the first read.
    set(program, loc, n, ty, transpose != 0, |i| unsafe {
        data.add(i).read_unaligned()
    })
}

macro_rules! matrix_setters {
    ($current:ident,$named:ident,$ty:expr) => {
        pub(super) unsafe extern "system" fn $current(
            loc: i32,
            n: i32,
            transpose: u8,
            data: *const f32,
        ) {
            unsafe { matrices(None, loc, n, $ty, transpose, data) }
        }
        pub(super) unsafe extern "system" fn $named(
            id: u32,
            loc: i32,
            n: i32,
            transpose: u8,
            data: *const f32,
        ) {
            unsafe { matrices(Some(id), loc, n, $ty, transpose, data) }
        }
    };
}

matrix_setters!(glUniformMatrix2fv, glProgramUniformMatrix2fv, 0x8b5a);
matrix_setters!(glUniformMatrix3fv, glProgramUniformMatrix3fv, 0x8b5b);
matrix_setters!(glUniformMatrix4fv, glProgramUniformMatrix4fv, 0x8b5c);
matrix_setters!(glUniformMatrix2x3fv, glProgramUniformMatrix2x3fv, 0x8b65);
matrix_setters!(glUniformMatrix2x4fv, glProgramUniformMatrix2x4fv, 0x8b66);
matrix_setters!(glUniformMatrix3x2fv, glProgramUniformMatrix3x2fv, 0x8b67);
matrix_setters!(glUniformMatrix3x4fv, glProgramUniformMatrix3x4fv, 0x8b68);
matrix_setters!(glUniformMatrix4x2fv, glProgramUniformMatrix4x2fv, 0x8b69);
matrix_setters!(glUniformMatrix4x3fv, glProgramUniformMatrix4x3fv, 0x8b6a);

macro_rules! getters {
    ($get:ident, $bounded:ident, $read:ident, $ty:ty) => {
        pub(super) unsafe extern "system" fn $get(id: u32, loc: i32, data: *mut $ty) {
            unsafe { $bounded(id, loc, i32::MAX, data) }
        }
        pub(super) unsafe extern "system" fn $bounded(
            id: u32,
            loc: i32,
            size: i32,
            data: *mut $ty,
        ) {
            if data.is_null() {
                return invalid();
            }
            // SAFETY: the provider checks the entire element's byte size
            // before writing components into the caller's result array.
            run(|p| {
                p.$read(id, loc, Some(size), |i, value| unsafe {
                    data.add(i).write_unaligned(value)
                })
            })
        }
    };
}

getters!(glGetUniformiv, glGetnUniformiv, read_uniform_int, i32);
getters!(glGetUniformuiv, glGetnUniformuiv, read_uniform_uint, u32);
getters!(glGetUniformfv, glGetnUniformfv, read_uniform, f32);
