//! OpenGL entry points newer than the Windows 1.1 export table. The
//! application resolves system-ABI addresses against its current context.
mod buffer;
use buffer::*;
mod draw;
mod feedback;
mod framebuffer;
mod sampler;
mod sync;
mod texture;
use draw::*;
use feedback::*;
use sampler::*;
use sync::*;
use texture::*;
mod uniform;
mod vertex;
use super::pixels::{glGetnTexImage, glReadnPixels};
use super::wgl::current;
use alloc::vec::Vec;
use core::{ffi::CStr, ptr};
use deados_softgl::{ComputeGrid, Context, Programs, Texture};
use framebuffer::*;
use uniform::*;
use vertex::*;

const INVALID_VALUE: u32 = 0x501;
unsafe extern "system" fn glGetStringi(name: u32, index: u32) -> *const u8 {
    current(|c, _| {
        c.indexed_string(name, index)
            .map_or(ptr::null(), |s| s.as_ptr().cast())
    })
}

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
unsafe extern "system" fn glGetAttachedShaders(
    id: u32,
    limit: i32,
    count: *mut i32,
    out: *mut u32,
) {
    run(|p| {
        if limit < 0 {
            return Err(INVALID_VALUE);
        }
        let names = p.attached_shaders(id)?;
        let n = names.len().min(limit as usize);
        if n > 0 && out.is_null() {
            return Err(INVALID_VALUE);
        }
        // SAFETY: the caller provides up to limit writable shader names
        // and optionally a single count. Never touch the unused suffix.
        unsafe {
            for (i, &name) in names[..n].iter().enumerate() {
                out.add(i).write_unaligned(name);
            }
            if !count.is_null() {
                count.write_unaligned(n as i32);
            }
        }
        Ok(())
    })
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
fn dispatch(grid: ComputeGrid) {
    use super::coverage;
    use core::sync::atomic::{AtomicU32, Ordering};
    static REPORTED: AtomicU32 = AtomicU32::new(0);
    current(|c, _| {
        let mut device = coverage::provider::<{ coverage::GL }>();
        let mut virgl = if device.accepts_words() {
            None
        } else {
            coverage::compute_words()
        };
        let Some(float) = c.dispatch_compute(grid, virgl.as_mut().unwrap_or(&mut device)) else {
            return;
        };
        if let Some(source) = virgl {
            let indirect = matches!(grid, ComputeGrid::Indirect(_));
            let kind = usize::from(indirect) + 2 * usize::from(float);
            let labels: [&[u8]; 4] = [
                b"VirGL GL compute uint\0",
                b"VirGL GL compute indirect uint\0",
                b"VirGL GL compute float\0",
                b"VirGL GL compute indirect float\0",
            ];
            if REPORTED.fetch_or(1 << kind, Ordering::Relaxed) & (1 << kind) == 0 {
                unsafe { crate::OutputDebugStringA(labels[kind].as_ptr().cast()) }
            }
            let bit = 1 << (kind + 4);
            if source.fused_tiles() != 0 && REPORTED.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
                let labels: [&[u8]; 4] = [
                    b"VirGL GL fused uint\0",
                    b"VirGL GL fused indirect uint\0",
                    b"VirGL GL fused float\0",
                    b"VirGL GL fused indirect float\0",
                ];
                unsafe { crate::OutputDebugStringA(labels[kind].as_ptr().cast()) }
            }
        }
    })
}
unsafe extern "system" fn glDispatchCompute(x: u32, y: u32, z: u32) {
    dispatch(ComputeGrid::Direct([x, y, z]))
}
unsafe extern "system" fn glDispatchComputeIndirect(offset: isize) {
    dispatch(ComputeGrid::Indirect(offset))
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
unsafe extern "system" fn glGetFragDataIndex(id: u32, name: *const u8) -> i32 {
    // The compiler accepts only single-source fragment outputs.
    if unsafe { glGetFragDataLocation(id, name) } < 0 {
        -1
    } else {
        0
    }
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
    if t == 0x8267 && !out.is_null() {
        return run(|p| {
            let size = p.work_group_size(id)?;
            // SAFETY: GL_COMPUTE_WORK_GROUP_SIZE returns three GLint values.
            unsafe { out.cast::<[i32; 3]>().write_unaligned(size) };
            Ok(())
        });
    }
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
unsafe extern "system" fn glActiveTexture(unit: u32) {
    super::wgl::command(deados_softgl::Command::ActiveTexture(unit))
}
unsafe extern "system" fn glClientActiveTexture(unit: u32) {
    current(|c, _| c.client_active_texture(unit))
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

// The context validates the complete block layout before requesting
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
        if size < 0 {
            return c.error(INVALID_VALUE);
        }
        let Some(data) = c.pixel_address(false, data.cast_mut(), size as usize, 1, None) else {
            return;
        };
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
    current(|c, _| unsafe {
        compressed_upload(
            c,
            Texture::Bound(target),
            level,
            [x, y],
            [w, h],
            format,
            size,
            data,
        )
    })
}

unsafe fn compressed_upload(
    c: &mut Context,
    target: Texture,
    level: i32,
    [x, y]: [i32; 2],
    [w, h]: [i32; 2],
    format: u32,
    size: i32,
    data: *const u8,
) {
    if size < 0 {
        return c.error(INVALID_VALUE);
    }
    let Some(data) = c.pixel_address(false, data.cast_mut(), size as usize, 1, None) else {
        return;
    };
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
}
unsafe extern "system" fn glGetCompressedTexImage(target: u32, level: i32, out: *mut u8) {
    unsafe { get_compressed(Texture::Bound(target), level, None, None, out) }
}

unsafe extern "system" fn glGetnCompressedTexImage(
    target: u32,
    level: i32,
    capacity: i32,
    out: *mut u8,
) {
    unsafe { get_compressed(Texture::Bound(target), level, None, Some(capacity), out) }
}

unsafe fn get_compressed(
    target: Texture,
    level: i32,
    region: Option<([i32; 3], [i32; 3])>,
    capacity: Option<i32>,
    out: *mut u8,
) {
    current(|c, _| {
        // Compressed blocks are contiguous. Ordinary pack and unpack
        // row modes have no effect without compressed block parameters.
        let Some(layout) = c.compressed_rows(target, level, region) else {
            return;
        };
        let size = layout.row_bytes * layout.rows;
        let Some(out) = c.pixel_address(true, out, size, 1, capacity) else {
            return;
        };
        if size == 0 {
            return;
        }
        if out.is_null() {
            return c.error(INVALID_VALUE);
        }
        c.read_compressed(target, level, |bytes| {
            for y in 0..layout.rows {
                let start = layout.start + y * layout.stride;
                let row = &bytes[start..start + layout.row_bytes];
                // SAFETY: the whole destination was checked before the
                // first write. Each row is disjoint from texture storage.
                unsafe {
                    ptr::copy_nonoverlapping(row.as_ptr(), out.add(y * layout.row_bytes), row.len())
                }
            }
        })
    })
}
pub(super) fn address(name: &[u8]) -> Option<usize> {
    if name.starts_with(b"glLoadTransposeMatrix") || name.starts_with(b"glMultTransposeMatrix") {
        return super::fixed::transpose_address(name);
    }
    if name.starts_with(b"glWindowPos") {
        return super::fixed::window_pos_address(name);
    }
    if name.starts_with(b"glMultiTexCoord") {
        return super::fixed::multi_tex_coord(name);
    }
    let name = match name {
        b"glActiveTextureARB" => b"glActiveTexture".as_slice(),
        b"glClientActiveTextureARB" => b"glClientActiveTexture".as_slice(),
        b"glGenBuffersARB" => b"glGenBuffers".as_slice(),
        b"glDeleteBuffersARB" => b"glDeleteBuffers".as_slice(),
        b"glBindBufferARB" => b"glBindBuffer".as_slice(),
        b"glTexBufferARB" => b"glTexBuffer".as_slice(),
        b"glIsBufferARB" => b"glIsBuffer".as_slice(),
        b"glBufferDataARB" => b"glBufferData".as_slice(),
        b"glBufferSubDataARB" => b"glBufferSubData".as_slice(),
        b"glGetBufferSubDataARB" => b"glGetBufferSubData".as_slice(),
        b"glGetBufferParameterivARB" => b"glGetBufferParameteriv".as_slice(),
        b"glMapBufferARB" => b"glMapBuffer".as_slice(),
        b"glUnmapBufferARB" => b"glUnmapBuffer".as_slice(),
        b"glGetBufferPointervARB" => b"glGetBufferPointerv".as_slice(),
        b"glGetnUniformivARB" => b"glGetnUniformiv".as_slice(),
        b"glGetnUniformfvARB" => b"glGetnUniformfv".as_slice(),
        b"glReadnPixelsARB" => b"glReadnPixels".as_slice(),
        b"glGetnTexImageARB" => b"glGetnTexImage".as_slice(),
        b"glGetnCompressedTexImageARB" => b"glGetnCompressedTexImage".as_slice(),
        b"glCompressedTexImage2DARB" => b"glCompressedTexImage2D".as_slice(),
        b"glCompressedTexSubImage2DARB" => b"glCompressedTexSubImage2D".as_slice(),
        b"glGetCompressedTexImageARB" => b"glGetCompressedTexImage".as_slice(),
        b"glDrawBuffersARB" => b"glDrawBuffers".as_slice(),
        b"glBlendFunciARB" => b"glBlendFunci".as_slice(),
        b"glBlendFuncSeparateiARB" => b"glBlendFuncSeparatei".as_slice(),
        b"glBlendEquationiARB" => b"glBlendEquationi".as_slice(),
        b"glBlendEquationSeparateiARB" => b"glBlendEquationSeparatei".as_slice(),
        b"glGenerateMipmapEXT" => b"glGenerateMipmap".as_slice(),
        b"glBlitFramebufferEXT" => b"glBlitFramebuffer".as_slice(),
        b"glRenderbufferStorageMultisampleEXT" => b"glRenderbufferStorageMultisample".as_slice(),
        b"glSampleCoverageARB" => b"glSampleCoverage".as_slice(),
        b"glMultiDrawArraysIndirectCountARB" => b"glMultiDrawArraysIndirectCount",
        b"glMultiDrawElementsIndirectCountARB" => b"glMultiDrawElementsIndirectCount",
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
        glDrawElementsBaseVertex,
        glDrawRangeElementsBaseVertex,
        glDrawElementsInstancedBaseVertex,
        glMultiDrawElementsBaseVertex,
        glDrawArraysInstancedBaseInstance,
        glDrawElementsInstancedBaseInstance,
        glDrawElementsInstancedBaseVertexBaseInstance,
        glDrawArraysIndirect,
        glDrawElementsIndirect,
        glMultiDrawArraysIndirect,
        glMultiDrawElementsIndirect,
        glMultiDrawArraysIndirectCount,
        glMultiDrawElementsIndirectCount,
        glPrimitiveRestartIndex,
        glVertexAttribDivisor,
        glBlendEquation,
        glBlendEquationSeparate,
        glBlendColor,
        glBlendFuncSeparate,
        glBlendFunci,
        glBlendFuncSeparatei,
        glBlendEquationi,
        glBlendEquationSeparatei,
        glGenQueries,
        glCreateQueries,
        glDeleteQueries,
        glIsQuery,
        glBeginConditionalRender,
        glEndConditionalRender,
        glBeginQuery,
        glEndQuery,
        glGetQueryiv,
        glBeginQueryIndexed,
        glEndQueryIndexed,
        glGetQueryIndexediv,
        glGetQueryObjectiv,
        glGetQueryObjectuiv,
        glGetQueryObjecti64v,
        glGetQueryObjectui64v,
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
        glDispatchCompute,
        glDispatchComputeIndirect,
        glUniform1ui,
        glUniform1uiv,
        glUniform2ui,
        glUniform2uiv,
        glUniform3ui,
        glUniform3uiv,
        glUniform4ui,
        glUniform4uiv,
        glProgramUniform1ui,
        glProgramUniform1uiv,
        glProgramUniform2ui,
        glProgramUniform2uiv,
        glProgramUniform3ui,
        glProgramUniform3uiv,
        glProgramUniform4ui,
        glProgramUniform4uiv,
        glGetUniformuiv,
        glGetnUniformuiv,
        glShaderSource,
        glBindFragDataLocation,
        glGetFragDataLocation,
        glGetFragDataIndex,
        glBindAttribLocation,
        glGetUniformLocation,
        glBindBufferBase,
        glBindBufferRange,
        glBindBuffersBase,
        glBindBuffersRange,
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
        glGetAttachedShaders,
        glGetShaderInfoLog,
        glGetProgramInfoLog,
        glGetShaderSource,
        glGetActiveUniform,
        glGetActiveAttrib,
        glTransformFeedbackVaryings,
        glGetTransformFeedbackVarying,
        glBeginTransformFeedback,
        glEndTransformFeedback,
        glGenTransformFeedbacks,
        glCreateTransformFeedbacks,
        glDeleteTransformFeedbacks,
        glBindTransformFeedback,
        glIsTransformFeedback,
        glPauseTransformFeedback,
        glResumeTransformFeedback,
        glTransformFeedbackBufferBase,
        glTransformFeedbackBufferRange,
        glGetTransformFeedbackiv,
        glGetTransformFeedbacki_v,
        glGetTransformFeedbacki64_v,
        glDrawTransformFeedback,
        glDrawTransformFeedbackInstanced,
        glDrawTransformFeedbackStream,
        glDrawTransformFeedbackStreamInstanced,
        glUniform1i,
        glUniform1iv,
        glUniform2i,
        glUniform2iv,
        glUniform3i,
        glUniform3iv,
        glUniform4i,
        glUniform4iv,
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
        glUniformMatrix2x3fv,
        glUniformMatrix2x4fv,
        glUniformMatrix3x2fv,
        glUniformMatrix3x4fv,
        glUniformMatrix4x2fv,
        glUniformMatrix4x3fv,
        glProgramUniform1i,
        glProgramUniform1iv,
        glProgramUniform2i,
        glProgramUniform2iv,
        glProgramUniform3i,
        glProgramUniform3iv,
        glProgramUniform4i,
        glProgramUniform4iv,
        glProgramUniform1f,
        glProgramUniform2f,
        glProgramUniform3f,
        glProgramUniform4f,
        glProgramUniform1fv,
        glProgramUniform2fv,
        glProgramUniform3fv,
        glProgramUniform4fv,
        glProgramUniformMatrix2fv,
        glProgramUniformMatrix3fv,
        glProgramUniformMatrix4fv,
        glProgramUniformMatrix2x3fv,
        glProgramUniformMatrix2x4fv,
        glProgramUniformMatrix3x2fv,
        glProgramUniformMatrix3x4fv,
        glProgramUniformMatrix4x2fv,
        glProgramUniformMatrix4x3fv,
        glGetUniformiv,
        glGetnUniformiv,
        glGetUniformfv,
        glGetnUniformfv,
        glActiveTexture,
        glClientActiveTexture,
        glCreateTextures,
        glBindTextureUnit,
        glBindTextures,
        glTexBuffer,
        glTexBufferRange,
        glTextureBuffer,
        glTextureBufferRange,
        glTexStorage1D,
        glTexStorage2D,
        glTextureStorage1D,
        glTextureStorage2D,
        glTexStorage2DMultisample,
        glTextureStorage2DMultisample,
        glGenerateTextureMipmap,
        glCopyTextureSubImage1D,
        glCopyTextureSubImage2D,
        glTextureSubImage1D,
        glTextureSubImage2D,
        glCompressedTextureSubImage2D,
        glGetTextureImage,
        glGetTextureSubImage,
        glGetCompressedTextureImage,
        glGetCompressedTextureSubImage,
        glTextureParameteri,
        glTextureParameterf,
        glTextureParameteriv,
        glTextureParameterfv,
        glTextureParameterIiv,
        glTextureParameterIuiv,
        glGetTextureParameteriv,
        glGetTextureParameterfv,
        glGetTextureParameterIiv,
        glGetTextureParameterIuiv,
        glGetTextureLevelParameteriv,
        glGetTextureLevelParameterfv,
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
        glGetStringi,
        glGetInteger64v,
        glGetInteger64i_v,
        glGenSamplers,
        glCreateSamplers,
        glDeleteSamplers,
        glIsSampler,
        glBindSampler,
        glBindSamplers,
        glSamplerParameteri,
        glSamplerParameteriv,
        glSamplerParameterf,
        glSamplerParameterfv,
        glSamplerParameterIiv,
        glSamplerParameterIuiv,
        glGetSamplerParameteriv,
        glGetSamplerParameterfv,
        glGetSamplerParameterIiv,
        glGetSamplerParameterIuiv,
        glFenceSync,
        glIsSync,
        glDeleteSync,
        glClientWaitSync,
        glWaitSync,
        glGetSynciv,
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
        glRenderbufferStorageMultisample,
        glSampleCoverage,
        glSampleMaski,
        glGetMultisamplefv,
        glTexImage2DMultisample,
        glGetRenderbufferParameteriv,
        glFramebufferTexture1D,
        glFramebufferTexture2D,
        glFramebufferRenderbuffer,
        glGetFramebufferAttachmentParameteriv,
        glCreateVertexArrays,
        glVertexArrayElementBuffer,
        glVertexArrayVertexBuffer,
        glVertexArrayVertexBuffers,
        glBindVertexBuffer,
        glBindVertexBuffers,
        glVertexBindingDivisor,
        glVertexArrayBindingDivisor,
        glVertexAttribBinding,
        glVertexArrayAttribBinding,
        glVertexAttribFormat,
        glVertexAttribIFormat,
        glVertexAttribLFormat,
        glVertexArrayAttribFormat,
        glVertexArrayAttribIFormat,
        glVertexArrayAttribLFormat,
        glVertexAttribIPointer,
        glVertexAttribLPointer,
        glEnableVertexArrayAttrib,
        glDisableVertexArrayAttrib,
        glGetVertexArrayiv,
        glGetVertexArrayIndexediv,
        glGetVertexArrayIndexed64iv,
        glGenVertexArrays,
        glDeleteVertexArrays,
        glBindVertexArray,
        glIsVertexArray,
        glGetVertexAttribIiv,
        glGetVertexAttribIuiv,
        glVertexAttribI1iv,
        glVertexAttribI1i,
        glVertexAttribI2iv,
        glVertexAttribI2i,
        glVertexAttribI3iv,
        glVertexAttribI3i,
        glVertexAttribI4iv,
        glVertexAttribI4i,
        glVertexAttribI1uiv,
        glVertexAttribI1ui,
        glVertexAttribI2uiv,
        glVertexAttribI2ui,
        glVertexAttribI3uiv,
        glVertexAttribI3ui,
        glVertexAttribI4uiv,
        glVertexAttribI4ui,
        glVertexAttribI4bv,
        glVertexAttribI4ubv,
        glVertexAttribI4sv,
        glVertexAttribI4usv,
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
        glVertexAttrib1d,
        glVertexAttrib2d,
        glVertexAttrib3d,
        glVertexAttrib4d,
        glVertexAttrib1dv,
        glVertexAttrib2dv,
        glVertexAttrib3dv,
        glVertexAttrib4dv,
        glVertexAttrib1s,
        glVertexAttrib2s,
        glVertexAttrib3s,
        glVertexAttrib4s,
        glVertexAttrib1sv,
        glVertexAttrib2sv,
        glVertexAttrib3sv,
        glVertexAttrib4sv,
        glVertexAttrib4bv,
        glVertexAttrib4iv,
        glVertexAttrib4ubv,
        glVertexAttrib4usv,
        glVertexAttrib4uiv,
        glVertexAttrib4Nub,
        glVertexAttrib4Nbv,
        glVertexAttrib4Nsv,
        glVertexAttrib4Niv,
        glVertexAttrib4Nubv,
        glVertexAttrib4Nusv,
        glVertexAttrib4Nuiv,
        glGetVertexAttribPointerv,
        glCreateBuffers,
        glBufferStorage,
        glGetBufferParameteri64v,
        glNamedBufferStorage,
        glNamedBufferData,
        glNamedBufferSubData,
        glGetNamedBufferSubData,
        glCopyNamedBufferSubData,
        glGetNamedBufferParameteriv,
        glGetNamedBufferParameteri64v,
        glMapNamedBuffer,
        glMapNamedBufferRange,
        glFlushMappedNamedBufferRange,
        glUnmapNamedBuffer,
        glGetNamedBufferPointerv,
        glMemoryBarrier,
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
        glGetnTexImage,
        glReadnPixels,
        glGetnCompressedTexImage,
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
unsafe extern "system" fn glCreateQueries(target: u32, n: i32, out: *mut u32) {
    if n > 0 && out.is_null() {
        return invalid();
    }
    // SAFETY: the caller provides n writable GLuints.
    current(|c, _| c.create_queries(target, n, |i, id| unsafe { out.add(i).write_unaligned(id) }))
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
unsafe extern "system" fn glBeginConditionalRender(id: u32, mode: u32) {
    super::wgl::command(deados_softgl::Command::BeginConditionalRender(id, mode))
}
unsafe extern "system" fn glEndConditionalRender() {
    super::wgl::command(deados_softgl::Command::EndConditionalRender)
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
unsafe extern "system" fn glBeginQueryIndexed(target: u32, index: u32, id: u32) {
    current(|c, _| c.begin_query_indexed(target, index, id))
}
unsafe extern "system" fn glEndQueryIndexed(target: u32, index: u32) {
    current(|c, _| c.end_query_indexed(target, index))
}
unsafe extern "system" fn glGetQueryIndexediv(target: u32, index: u32, name: u32, out: *mut i32) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(v) = c.query_info_indexed(target, index, name) {
            // SAFETY: on success the caller supplies one writable GLint.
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

unsafe extern "system" fn glGetQueryObjecti64v(id: u32, name: u32, out: *mut i64) {
    // SAFETY: results are at most 32 unsigned bits. Both 64-bit
    // destinations have the same size and represent all results exactly.
    unsafe { glGetQueryObjectui64v(id, name, out.cast()) }
}
unsafe extern "system" fn glGetQueryObjectui64v(id: u32, name: u32, out: *mut u64) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(v) = c.query_result(id, name) {
            // SAFETY: on success the caller supplies one writable GLuint64.
            unsafe { out.write_unaligned(u64::from(v)) }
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
unsafe extern "system" fn glBlendEquationi(slot: u32, mode: u32) {
    unsafe { glBlendEquationSeparatei(slot, mode, mode) }
}
unsafe extern "system" fn glBlendEquationSeparatei(slot: u32, rgb: u32, alpha: u32) {
    super::gl::command(deados_softgl::Command::Fixed(
        deados_softgl::Fixed::BlendEquationAt(slot, [rgb, alpha]),
    ))
}
unsafe extern "system" fn glBlendFunci(slot: u32, src: u32, dst: u32) {
    unsafe { glBlendFuncSeparatei(slot, src, dst, src, dst) }
}
unsafe extern "system" fn glBlendFuncSeparatei(
    slot: u32,
    src: u32,
    dst: u32,
    src_alpha: u32,
    dst_alpha: u32,
) {
    super::gl::command(deados_softgl::Command::Fixed(
        deados_softgl::Fixed::BlendSeparateAt(slot, [src, dst, src_alpha, dst_alpha]),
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
