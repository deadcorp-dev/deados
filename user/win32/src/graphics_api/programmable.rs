//! OpenGL entry points newer than the Windows 1.1 export table. The
//! application resolves system-ABI addresses against its current context.
mod feedback;
mod framebuffer;
use feedback::*;
mod uniform;
use super::wgl::current;
use alloc::vec::Vec;
use core::{ffi::CStr, ptr};
use deados_softgl::Programs;
use framebuffer::*;
use uniform::*;

const INVALID_VALUE: u32 = 0x501;
fn invalid() {
    current(|c, _| c.error(INVALID_VALUE))
}
fn run<T: Default>(op: impl FnOnce(&mut Programs) -> Result<T, u32>) -> T {
    current(|c, _| {
        if !c.outside() {
            return T::default();
        }
        match op(&mut c.programs) {
            Ok(v) => v,
            Err(e) => {
                c.error(e);
                T::default()
            }
        }
    })
}
unsafe extern "system" fn glCreateShader(t: u32) -> u32 {
    run(|p| p.create(Some(t)))
}
unsafe extern "system" fn glCreateProgram() -> u32 {
    run(|p| p.create(None))
}
unsafe extern "system" fn glIsShader(id: u32) -> u8 {
    run(|p| Ok(p.exists(id, true) as u8))
}
unsafe extern "system" fn glIsProgram(id: u32) -> u8 {
    run(|p| Ok(p.exists(id, false) as u8))
}
unsafe extern "system" fn glDeleteShader(id: u32) {
    run(|p| p.delete(id, true))
}
unsafe extern "system" fn glDeleteProgram(id: u32) {
    run(|p| p.delete(id, false))
}
unsafe extern "system" fn glAttachShader(id: u32, s: u32) {
    run(|p| p.attach(id, s, true))
}
unsafe extern "system" fn glDetachShader(id: u32, s: u32) {
    run(|p| p.attach(id, s, false))
}
unsafe extern "system" fn glCompileShader(id: u32) {
    run(|p| p.compile(id))
}
unsafe extern "system" fn glLinkProgram(id: u32) {
    run(|p| p.link(id))
}
unsafe extern "system" fn glValidateProgram(id: u32) {
    run(|p| p.validate(id))
}
unsafe extern "system" fn glUseProgram(id: u32) {
    run(|p| p.select(id))
}
unsafe extern "system" fn glShaderSource(
    id: u32,
    n: i32,
    strings: *const *const u8,
    lengths: *const i32,
) {
    if n < 0 || strings.is_null() && n != 0 {
        return invalid();
    }
    run(|p| {
        let mut source = Vec::new();
        for j in 0..n as usize {
            // The caller supplies n string pointers and optional signed lengths.
            let (s, len) = unsafe {
                (
                    strings.add(j).read_unaligned(),
                    if lengths.is_null() {
                        -1
                    } else {
                        lengths.add(j).read_unaligned()
                    },
                )
            };
            if s.is_null() {
                return Err(INVALID_VALUE);
            }
            let bytes = unsafe {
                if len < 0 {
                    CStr::from_ptr(s.cast()).to_bytes()
                } else {
                    core::slice::from_raw_parts(s, len as usize)
                }
            };
            if bytes.len() > 262144 - source.len() {
                return Err(0x505);
            }
            source.try_reserve(bytes.len()).map_err(|_| 0x505u32)?;
            source.extend_from_slice(bytes)
        }
        p.source(id, source)
    })
}
unsafe fn identifier<'a>(name: *const u8) -> Result<&'a str, u32> {
    if name.is_null() {
        return Err(INVALID_VALUE);
    }
    unsafe { CStr::from_ptr(name.cast()) }
        .to_str()
        .map_err(|_| INVALID_VALUE)
}
unsafe extern "system" fn glBindFragDataLocation(id: u32, index: u32, name: *const u8) {
    run(|p| p.bind_fragment(id, index, unsafe { identifier(name)? }))
}
unsafe extern "system" fn glGetFragDataLocation(id: u32, name: *const u8) -> i32 {
    run(|p| {
        p.fragment_location(id, unsafe { identifier(name)? })
            .map(Some)
    })
    .unwrap_or(-1)
}
unsafe extern "system" fn glBindAttribLocation(id: u32, index: u32, name: *const u8) {
    run(|p| p.bind_attrib(id, index, unsafe { identifier(name)? }))
}
unsafe extern "system" fn glGetUniformLocation(id: u32, name: *const u8) -> i32 {
    run(|p| p.location(id, unsafe { identifier(name)? }, true).map(Some)).unwrap_or(-1)
}
unsafe extern "system" fn glGetAttribLocation(id: u32, name: *const u8) -> i32 {
    run(|p| {
        p.location(id, unsafe { identifier(name)? }, false)
            .map(Some)
    })
    .unwrap_or(-1)
}
unsafe fn query(id: u32, shader: bool, t: u32, out: *mut i32) {
    if out.is_null() {
        return invalid();
    }
    run(|p| {
        let v = p.query(id, shader, t)?;
        unsafe { out.write_unaligned(v) };
        Ok(())
    })
}
unsafe extern "system" fn glGetShaderiv(id: u32, t: u32, out: *mut i32) {
    unsafe { query(id, true, t, out) }
}
unsafe extern "system" fn glGetProgramiv(id: u32, t: u32, out: *mut i32) {
    unsafe { query(id, false, t, out) }
}
unsafe fn write(src: &[u8], size: i32, len: *mut i32, out: *mut u8) -> Result<(), u32> {
    if size < 0 || size > 0 && out.is_null() {
        return Err(INVALID_VALUE);
    }
    let n = src.len().min((size as usize).saturating_sub(1));
    unsafe {
        if size != 0 {
            ptr::copy_nonoverlapping(src.as_ptr(), out, n);
            out.add(n).write(0)
        }
        if !len.is_null() {
            len.write_unaligned(n as i32)
        }
    }
    Ok(())
}
unsafe extern "system" fn glGetShaderInfoLog(id: u32, size: i32, len: *mut i32, out: *mut u8) {
    run(|p| unsafe { write(p.text(id, true, false)?, size, len, out) })
}
unsafe extern "system" fn glGetProgramInfoLog(id: u32, size: i32, len: *mut i32, out: *mut u8) {
    run(|p| unsafe { write(p.text(id, false, false)?, size, len, out) })
}
unsafe extern "system" fn glGetShaderSource(id: u32, size: i32, len: *mut i32, out: *mut u8) {
    run(|p| unsafe { write(p.text(id, true, true)?, size, len, out) })
}
unsafe fn variable(
    id: u32,
    index: u32,
    cap: i32,
    len: *mut i32,
    size: *mut i32,
    ty: *mut u32,
    name: *mut u8,
    uniform: bool,
) {
    if size.is_null() || ty.is_null() {
        return invalid();
    }
    run(|p| {
        let (key, n, t) = p.variable(id, index, uniform)?;
        unsafe {
            write(key.as_bytes(), cap, len, name)?;
            size.write_unaligned(n);
            ty.write_unaligned(t)
        }
        Ok(())
    })
}
unsafe extern "system" fn glGetActiveUniform(
    id: u32,
    index: u32,
    cap: i32,
    len: *mut i32,
    size: *mut i32,
    ty: *mut u32,
    name: *mut u8,
) {
    unsafe { variable(id, index, cap, len, size, ty, name, true) }
}
unsafe extern "system" fn glGetActiveAttrib(
    id: u32,
    index: u32,
    cap: i32,
    len: *mut i32,
    size: *mut i32,
    ty: *mut u32,
    name: *mut u8,
) {
    unsafe { variable(id, index, cap, len, size, ty, name, false) }
}
unsafe extern "system" fn glUniform1i(loc: i32, x: i32) {
    run(|p| p.uniform(loc, 1, 0x1404, false, |_| x as f32))
}
unsafe extern "system" fn glUniform1f(loc: i32, x: f32) {
    run(|p| p.uniform(loc, 1, 0x1406, false, |_| x))
}
unsafe extern "system" fn glUniform2f(loc: i32, x: f32, y: f32) {
    run(|p| p.uniform(loc, 1, 0x8b50, false, |i| [x, y][i]))
}
unsafe extern "system" fn glUniform3f(loc: i32, x: f32, y: f32, z: f32) {
    run(|p| p.uniform(loc, 1, 0x8b51, false, |i| [x, y, z][i]))
}
unsafe extern "system" fn glUniform4f(loc: i32, x: f32, y: f32, z: f32, w: f32) {
    run(|p| p.uniform(loc, 1, 0x8b52, false, |i| [x, y, z, w][i]))
}
unsafe fn floats(loc: i32, n: i32, ty: u32, transpose: u8, data: *const f32) {
    if data.is_null() && n > 0 && loc != -1 {
        return invalid();
    }
    run(|p| {
        p.uniform(loc, n, ty, transpose != 0, |i| unsafe {
            data.add(i).read_unaligned()
        })
    })
}
unsafe extern "system" fn glUniform1fv(loc: i32, n: i32, data: *const f32) {
    unsafe { floats(loc, n, 0x1406, 0, data) }
}
unsafe extern "system" fn glUniform2fv(loc: i32, n: i32, data: *const f32) {
    unsafe { floats(loc, n, 0x8b50, 0, data) }
}
unsafe extern "system" fn glUniform3fv(loc: i32, n: i32, data: *const f32) {
    unsafe { floats(loc, n, 0x8b51, 0, data) }
}
unsafe extern "system" fn glUniform4fv(loc: i32, n: i32, data: *const f32) {
    unsafe { floats(loc, n, 0x8b52, 0, data) }
}
unsafe extern "system" fn glUniformMatrix2fv(loc: i32, n: i32, transpose: u8, data: *const f32) {
    unsafe { floats(loc, n, 0x8b5a, transpose, data) }
}
unsafe extern "system" fn glUniformMatrix3fv(loc: i32, n: i32, transpose: u8, data: *const f32) {
    unsafe { floats(loc, n, 0x8b5b, transpose, data) }
}
unsafe extern "system" fn glUniformMatrix4fv(loc: i32, n: i32, transpose: u8, data: *const f32) {
    unsafe { floats(loc, n, 0x8b5c, transpose, data) }
}

unsafe extern "system" fn glActiveTexture(unit: u32) {
    current(|c, _| c.active_texture(unit))
}
unsafe extern "system" fn glGenVertexArrays(n: i32, out: *mut u32) {
    if n > 0 && out.is_null() {
        return invalid();
    }
    current(|c, _| c.gen_vertex_arrays(n, |i, name| unsafe { out.add(i).write_unaligned(name) }))
}
unsafe extern "system" fn glDeleteVertexArrays(n: i32, ids: *const u32) {
    if n > 0 && ids.is_null() {
        return invalid();
    }
    current(|c, _| c.delete_vertex_arrays(n, |i| unsafe { ids.add(i).read_unaligned() }))
}
unsafe extern "system" fn glBindVertexArray(name: u32) {
    current(|c, _| c.bind_vertex_array(name))
}
unsafe extern "system" fn glIsVertexArray(name: u32) -> u8 {
    current(|c, _| c.is_vertex_array(name) as u8)
}
unsafe fn get_attrib<T>(index: u32, name: u32, out: *mut T, convert: impl Fn(f64) -> T) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if name == 0x8626 {
            if let Some(values) = c.current_attrib(index) {
                // GL_CURRENT_VERTEX_ATTRIB is the only four-component query.
                for (i, v) in values.into_iter().enumerate() {
                    unsafe { out.add(i).write_unaligned(convert(v as f64)) }
                }
            }
        } else if let Some(v) = c.attrib_parameter(index, name) {
            unsafe { out.write_unaligned(convert(v as f64)) }
        }
    })
}
unsafe extern "system" fn glGetVertexAttribiv(index: u32, name: u32, out: *mut i32) {
    unsafe { get_attrib(index, name, out, |v| (v + 0.5f64.copysign(v)) as i32) }
}
unsafe extern "system" fn glGetVertexAttribfv(index: u32, name: u32, out: *mut f32) {
    unsafe { get_attrib(index, name, out, |v| v as f32) }
}
unsafe extern "system" fn glGetVertexAttribdv(index: u32, name: u32, out: *mut f64) {
    unsafe { get_attrib(index, name, out, |v| v) }
}

fn set_attrib(index: u32, values: [f32; 4]) {
    super::gl::command(deados_softgl::Command::Attribute(index, values))
}
unsafe extern "system" fn glVertexAttrib1f(index: u32, x: f32) {
    set_attrib(index, [x, 0., 0., 1.])
}
unsafe extern "system" fn glVertexAttrib2f(index: u32, x: f32, y: f32) {
    set_attrib(index, [x, y, 0., 1.])
}
unsafe extern "system" fn glVertexAttrib3f(index: u32, x: f32, y: f32, z: f32) {
    set_attrib(index, [x, y, z, 1.])
}
unsafe extern "system" fn glVertexAttrib4f(index: u32, x: f32, y: f32, z: f32, w: f32) {
    set_attrib(index, [x, y, z, w])
}
unsafe fn attrib_vector(index: u32, data: *const f32, count: usize) {
    if data.is_null() {
        return invalid();
    }
    let mut values = [0., 0., 0., 1.];
    for (i, v) in values[..count].iter_mut().enumerate() {
        *v = unsafe { data.add(i).read_unaligned() };
    }
    set_attrib(index, values)
}
unsafe extern "system" fn glVertexAttrib1fv(index: u32, data: *const f32) {
    unsafe { attrib_vector(index, data, 1) }
}
unsafe extern "system" fn glVertexAttrib2fv(index: u32, data: *const f32) {
    unsafe { attrib_vector(index, data, 2) }
}
unsafe extern "system" fn glVertexAttrib3fv(index: u32, data: *const f32) {
    unsafe { attrib_vector(index, data, 3) }
}
unsafe extern "system" fn glVertexAttrib4fv(index: u32, data: *const f32) {
    unsafe { attrib_vector(index, data, 4) }
}
unsafe extern "system" fn glGetVertexAttribPointerv(index: u32, name: u32, out: *mut *const u8) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(v) = c.attrib_pointer_value(index, name) {
            unsafe { out.write_unaligned(v) }
        }
    })
}
unsafe extern "system" fn glGenBuffers(n: i32, out: *mut u32) {
    if out.is_null() && n > 0 {
        return invalid();
    }
    current(|c, _| c.gen_buffers(n, |i, id| unsafe { out.add(i).write_unaligned(id) }))
}
unsafe extern "system" fn glDeleteBuffers(n: i32, ids: *const u32) {
    if n < 0 || ids.is_null() && n > 0 {
        return invalid();
    }
    current(|c, _| {
        for i in 0..n as usize {
            c.delete_buffer(unsafe { ids.add(i).read_unaligned() })
        }
    })
}
unsafe extern "system" fn glBindBuffer(target: u32, id: u32) {
    current(|c, _| c.bind_buffer(target, id))
}
unsafe extern "system" fn glIsBuffer(id: u32) -> u8 {
    current(|c, _| c.is_buffer(id) as u8)
}
unsafe extern "system" fn glBufferData(target: u32, size: isize, data: *const u8, usage: u32) {
    current(|c, _| {
        c.buffer_data(target, size, usage, |dst| {
            if !data.is_null() {
                unsafe { ptr::copy_nonoverlapping(data, dst.as_mut_ptr(), dst.len()) }
            }
        })
    })
}
unsafe extern "system" fn glBufferSubData(target: u32, start: isize, size: isize, data: *const u8) {
    if size > 0 && data.is_null() {
        return invalid();
    }
    current(|c, _| {
        c.buffer_sub_data(target, start, size, |dst| {
            if !dst.is_empty() {
                unsafe { ptr::copy_nonoverlapping(data, dst.as_mut_ptr(), dst.len()) }
            }
        })
    })
}
unsafe extern "system" fn glDrawArraysInstanced(mode: u32, first: i32, count: i32, instances: i32) {
    current(|c, s| unsafe { c.draw_instanced(s, mode, first, count, None, instances) })
}

unsafe extern "system" fn glDrawElementsInstanced(
    mode: u32,
    count: i32,
    kind: u32,
    indices: *const u8,
    instances: i32,
) {
    current(|c, s| unsafe { c.draw_instanced(s, mode, 0, count, Some((kind, indices)), instances) })
}

unsafe extern "system" fn glDrawRangeElements(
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

unsafe extern "system" fn glMultiDrawArrays(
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
            (first.add(i).read_unaligned(), None)
        })
    }
}

unsafe extern "system" fn glMultiDrawElements(
    mode: u32,
    counts: *const i32,
    kind: u32,
    indices: *const *const u8,
    draws: i32,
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
            (0, Some((kind, indices.add(i).read_unaligned())))
        })
    }
}

unsafe fn multi_draw(
    mode: u32,
    counts: *const i32,
    draws: i32,
    entry: impl Fn(usize) -> (i32, Option<(u32, *const u8)>),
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
                let (first, indices) = entry(i);
                unsafe { c.draw(s, mode, first, count, indices) }
            }
        }
    })
}

unsafe extern "system" fn glPrimitiveRestartIndex(index: u32) {
    current(|c, s| c.submit(s, deados_softgl::Command::RestartIndex(index)))
}

unsafe extern "system" fn glVertexAttribDivisor(index: u32, divisor: u32) {
    current(|c, _| c.attrib_divisor(index, divisor))
}

unsafe extern "system" fn glVertexAttribPointer(
    index: u32,
    size: i32,
    ty: u32,
    normalize: u8,
    stride: i32,
    data: *const u8,
) {
    current(|c, _| c.attrib_pointer(index, size, ty, normalize != 0, stride, data))
}
unsafe extern "system" fn glEnableVertexAttribArray(index: u32) {
    current(|c, _| c.enable_attrib(index, true))
}
unsafe extern "system" fn glDisableVertexAttribArray(index: u32) {
    current(|c, _| c.enable_attrib(index, false))
}

// The context validates the complete S3TC layout before requesting
// rows. A null full-image pointer allocates unspecified (zeroed) bytes.
unsafe extern "system" fn glCompressedTexImage2D(
    target: u32,
    level: i32,
    format: u32,
    w: i32,
    h: i32,
    border: i32,
    size: i32,
    data: *const u8,
) {
    current(|c, _| {
        c.compressed_image(
            target,
            level,
            format,
            [w, h],
            border,
            None,
            size,
            |offset, row| {
                if !data.is_null() {
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            data.add(offset),
                            row.as_mut_ptr(),
                            row.len(),
                        )
                    }
                }
            },
        )
    })
}
unsafe extern "system" fn glCompressedTexSubImage2D(
    target: u32,
    level: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    format: u32,
    size: i32,
    data: *const u8,
) {
    current(|c, _| {
        if data.is_null() && size > 0 {
            return c.error(0x501);
        }
        c.compressed_image(
            target,
            level,
            format,
            [w, h],
            0,
            Some([x, y]),
            size,
            |offset, row| unsafe {
                core::ptr::copy_nonoverlapping(data.add(offset), row.as_mut_ptr(), row.len())
            },
        )
    })
}
unsafe extern "system" fn glGetCompressedTexImage(target: u32, level: i32, out: *mut u8) {
    current(|c, _| {
        if out.is_null() {
            return c.error(0x501);
        }
        c.read_compressed(target, level, |bytes| {
            // The caller supplies GL_TEXTURE_COMPRESSED_IMAGE_SIZE bytes.
            unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) }
        })
    })
}
pub(super) fn address(name: &[u8]) -> Option<usize> {
    let name = match name {
        b"glCompressedTexImage2DARB" => b"glCompressedTexImage2D".as_slice(),
        b"glCompressedTexSubImage2DARB" => b"glCompressedTexSubImage2D".as_slice(),
        b"glGetCompressedTexImageARB" => b"glGetCompressedTexImage".as_slice(),
        b"glDrawBuffersARB" => b"glDrawBuffers".as_slice(),
        b"glGenerateMipmapEXT" => b"glGenerateMipmap".as_slice(),
        b"glBlitFramebufferEXT" => b"glBlitFramebuffer".as_slice(),
        b"glDrawArraysInstancedARB" => b"glDrawArraysInstanced".as_slice(),
        b"glDrawElementsInstancedARB" => b"glDrawElementsInstanced",
        b"glVertexAttribDivisorARB" => b"glVertexAttribDivisor",
        _ => name,
    };
    macro_rules! entry {
        ($($f:ident),*)=>{
            $(if name==stringify!($f).as_bytes(){return Some($f as *const () as usize)})*
        }
    }
    entry!(
        glDrawArraysInstanced,
        glDrawElementsInstanced,
        glMultiDrawArrays,
        glMultiDrawElements,
        glDrawRangeElements,
        glPrimitiveRestartIndex,
        glVertexAttribDivisor,
        glBlendEquation,
        glBlendEquationSeparate,
        glBlendColor,
        glBlendFuncSeparate,
        glGenQueries,
        glDeleteQueries,
        glIsQuery,
        glBeginQuery,
        glEndQuery,
        glGetQueryiv,
        glGetQueryObjectiv,
        glGetQueryObjectuiv,
        glCreateShader,
        glCreateProgram,
        glIsShader,
        glIsProgram,
        glDeleteShader,
        glDeleteProgram,
        glAttachShader,
        glDetachShader,
        glCompileShader,
        glLinkProgram,
        glValidateProgram,
        glUseProgram,
        glShaderSource,
        glBindFragDataLocation,
        glGetFragDataLocation,
        glBindAttribLocation,
        glGetUniformLocation,
        glBindBufferBase,
        glBindBufferRange,
        glGetUniformBlockIndex,
        glUniformBlockBinding,
        glGetActiveUniformBlockiv,
        glGetActiveUniformBlockName,
        glGetUniformIndices,
        glGetActiveUniformsiv,
        glGetActiveUniformName,
        glGetAttribLocation,
        glGetShaderiv,
        glGetProgramiv,
        glGetShaderInfoLog,
        glGetProgramInfoLog,
        glGetShaderSource,
        glGetActiveUniform,
        glGetActiveAttrib,
        glTransformFeedbackVaryings,
        glGetTransformFeedbackVarying,
        glBeginTransformFeedback,
        glEndTransformFeedback,
        glUniform1i,
        glUniform1f,
        glUniform2f,
        glUniform3f,
        glUniform4f,
        glUniform1fv,
        glUniform2fv,
        glUniform3fv,
        glUniform4fv,
        glUniformMatrix2fv,
        glUniformMatrix3fv,
        glUniformMatrix4fv,
        glActiveTexture,
        glDrawBuffers,
        glClearBufferfv,
        glClearBufferiv,
        glClearBufferfi,
        glStencilFuncSeparate,
        glStencilMaskSeparate,
        glStencilOpSeparate,
        glEnablei,
        glDisablei,
        glIsEnabledi,
        glColorMaski,
        glGetIntegeri_v,
        glGetBooleani_v,
        glGenerateMipmap,
        glBlitFramebuffer,
        glGenFramebuffers,
        glDeleteFramebuffers,
        glIsFramebuffer,
        glBindFramebuffer,
        glCheckFramebufferStatus,
        glGenRenderbuffers,
        glDeleteRenderbuffers,
        glIsRenderbuffer,
        glBindRenderbuffer,
        glRenderbufferStorage,
        glGetRenderbufferParameteriv,
        glFramebufferTexture2D,
        glFramebufferRenderbuffer,
        glGetFramebufferAttachmentParameteriv,
        glGenVertexArrays,
        glDeleteVertexArrays,
        glBindVertexArray,
        glIsVertexArray,
        glGetVertexAttribiv,
        glGetVertexAttribfv,
        glGetVertexAttribdv,
        glVertexAttrib1f,
        glVertexAttrib2f,
        glVertexAttrib3f,
        glVertexAttrib4f,
        glVertexAttrib1fv,
        glVertexAttrib2fv,
        glVertexAttrib3fv,
        glVertexAttrib4fv,
        glGetVertexAttribPointerv,
        glGenBuffers,
        glDeleteBuffers,
        glBindBuffer,
        glIsBuffer,
        glBufferData,
        glBufferSubData,
        glGetBufferSubData,
        glGetBufferParameteriv,
        glMapBuffer,
        glMapBufferRange,
        glFlushMappedBufferRange,
        glUnmapBuffer,
        glGetBufferPointerv,
        glCopyBufferSubData,
        glVertexAttribPointer,
        glEnableVertexAttribArray,
        glDisableVertexAttribArray,
        glGetCompressedTexImage,
        glCompressedTexImage2D,
        glCompressedTexSubImage2D
    );
    None
}

unsafe extern "system" fn glGenQueries(n: i32, out: *mut u32) {
    if n > 0 && out.is_null() {
        return invalid();
    }
    current(|c, _| c.gen_queries(n, |j, id| unsafe { out.add(j).write_unaligned(id) }))
}
unsafe extern "system" fn glDeleteQueries(n: i32, ids: *const u32) {
    if n > 0 && ids.is_null() {
        return invalid();
    }
    current(|c, _| c.delete_queries(n, |j| unsafe { ids.add(j).read_unaligned() }))
}
unsafe extern "system" fn glIsQuery(id: u32) -> u8 {
    current(|c, _| c.is_query(id) as u8)
}
unsafe extern "system" fn glBeginQuery(target: u32, id: u32) {
    current(|c, _| c.begin_query(target, id))
}
unsafe extern "system" fn glEndQuery(target: u32) {
    current(|c, _| c.end_query(target))
}
unsafe extern "system" fn glGetQueryiv(target: u32, name: u32, out: *mut i32) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(v) = c.query_info(target, name) {
            unsafe { out.write_unaligned(v as i32) }
        }
    })
}
unsafe extern "system" fn glGetQueryObjectiv(id: u32, name: u32, out: *mut i32) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(v) = c.query_result(id, name) {
            unsafe { out.write_unaligned(v.min(i32::MAX as u32) as i32) }
        }
    })
}
unsafe extern "system" fn glGetQueryObjectuiv(id: u32, name: u32, out: *mut u32) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(v) = c.query_result(id, name) {
            unsafe { out.write_unaligned(v) }
        }
    })
}

unsafe extern "system" fn glBlendEquation(mode: u32) {
    super::gl::command(deados_softgl::Command::Fixed(
        deados_softgl::Fixed::BlendEquation([mode; 2]),
    ))
}
unsafe extern "system" fn glBlendEquationSeparate(rgb: u32, alpha: u32) {
    super::gl::command(deados_softgl::Command::Fixed(
        deados_softgl::Fixed::BlendEquation([rgb, alpha]),
    ))
}
unsafe extern "system" fn glBlendColor(r: f32, g: f32, b: f32, a: f32) {
    super::gl::command(deados_softgl::Command::Fixed(
        deados_softgl::Fixed::BlendColor([r, g, b, a]),
    ))
}
unsafe extern "system" fn glBlendFuncSeparate(src: u32, dst: u32, src_alpha: u32, dst_alpha: u32) {
    super::gl::command(deados_softgl::Command::Fixed(
        deados_softgl::Fixed::BlendSeparate([src, dst, src_alpha, dst_alpha]),
    ))
}

unsafe extern "system" fn glMapBuffer(target: u32, access: u32) -> *mut u8 {
    current(|c, _| c.map_buffer(target, access))
}
unsafe extern "system" fn glMapBufferRange(
    target: u32,
    offset: isize,
    length: isize,
    flags: u32,
) -> *mut u8 {
    current(|c, _| c.map_buffer_range(target, offset, length, flags))
}
unsafe extern "system" fn glFlushMappedBufferRange(target: u32, offset: isize, length: isize) {
    current(|c, _| c.flush_mapped_buffer_range(target, offset, length))
}
unsafe extern "system" fn glUnmapBuffer(target: u32) -> u8 {
    current(|c, _| c.unmap_buffer(target) as u8)
}
unsafe extern "system" fn glGetBufferPointerv(target: u32, name: u32, out: *mut *mut u8) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(p) = c.buffer_pointer(target, name) {
            unsafe { out.write_unaligned(p) }
        }
    })
}
unsafe extern "system" fn glCopyBufferSubData(
    read: u32,
    write: u32,
    src: isize,
    dst: isize,
    size: isize,
) {
    current(|c, _| c.copy_buffer_sub_data(read, write, src, dst, size))
}

unsafe extern "system" fn glGetBufferParameteriv(target: u32, name: u32, out: *mut i32) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(v) = c.buffer_parameter(target, name) {
            unsafe { out.write_unaligned(v) }
        }
    })
}
unsafe extern "system" fn glGetBufferSubData(target: u32, start: isize, size: isize, out: *mut u8) {
    if size > 0 && out.is_null() {
        return invalid();
    }
    // Readback shares the exact range checks used for a partial upload.
    current(|c, _| {
        c.buffer_sub_data(target, start, size, |src| {
            if !src.is_empty() {
                unsafe { ptr::copy_nonoverlapping(src.as_ptr(), out, src.len()) }
            }
        })
    })
}
