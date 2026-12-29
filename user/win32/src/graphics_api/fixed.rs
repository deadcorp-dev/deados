//! OpenGL 1.x fixed-function exports. Keep client pointers at the ABI
//! boundary and resolve the current drawable for each call.
use super::{gl::command, wgl::current};
use deados_softgl::{Command, Fixed, SamplerValue};
mod immediate;
mod matrix;
pub(super) use immediate::window_pos_address;
pub(super) use matrix::transpose_address;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glBitmap(
    width: i32,
    height: i32,
    xorig: f32,
    yorig: f32,
    xmove: f32,
    ymove: f32,
    data: *const u8,
) {
    // SAFETY: the client provides the unpack rows or a bound buffer offset.
    current(|c, s| unsafe { c.bitmap(s, [width, height], [xorig, yorig], [xmove, ymove], data) })
}

fn fixed(cmd: Fixed) {
    command(Command::Fixed(cmd))
}
fn invalid() {
    current(|c, _| c.error(0x501))
}

// The Windows client supplies the specified vector. Copy its components
// before recording a display list, including for unaligned input.
unsafe fn vector<T: Copy, const N: usize>(ptr: *const T, make: impl FnOnce([T; N]) -> Command) {
    if ptr.is_null() {
        return invalid();
    }
    command(make(unsafe { ptr.cast::<[T; N]>().read_unaligned() }))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGenTextures(n: i32, names: *mut u32) {
    super::wgl::texture_update(false, |c| {
        if n < 0 || n as usize > isize::MAX as usize / 4 || (n > 0 && names.is_null()) {
            return c.error(0x501);
        }
        // The GL caller provides space for n output names. Emit only
        // after successful reservation, without reading uninitialized data.
        c.gen_textures(n as usize, |i, id| unsafe {
            names.add(i).write_unaligned(id)
        });
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glDeleteTextures(n: i32, names: *const u32) {
    super::wgl::delete_objects(|c| {
        if !c.outside() {
            return;
        }
        if n < 0 || n as usize > isize::MAX as usize / 4 || (n > 0 && names.is_null()) {
            return c.error(0x501);
        }
        for i in 0..n as usize {
            c.delete_texture(unsafe { names.add(i).read_unaligned() })
        }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glIsEnabled(name: u32) -> u8 {
    current(|c, _| c.is_enabled(name) as u8)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glIsTexture(id: u32) -> u8 {
    current(|c, _| c.is_texture(id) as u8)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetTexParameteriv(target: u32, key: u32, out: *mut i32) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(value) = c.texture_value(target, key) {
            // SAFETY: the caller supplies room for the requested property.
            if key == 0x1004 {
                unsafe { out.cast::<[_; 4]>().write_unaligned(value.integers()) }
            } else {
                unsafe { out.write_unaligned(value.integers()[0]) }
            }
        }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetTexParameterfv(target: u32, key: u32, out: *mut f32) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(value) = c.texture_value(target, key) {
            // SAFETY: the caller supplies room for the requested property.
            if key == 0x1004 {
                unsafe { out.cast::<[_; 4]>().write_unaligned(value.floats()) }
            } else {
                unsafe { out.write_unaligned(value.floats()[0]) }
            }
        }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetTexLevelParameteriv(
    target: u32,
    level: i32,
    key: u32,
    out: *mut i32,
) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(v) = c.texture_level(target, level, key) {
            unsafe { out.write_unaligned(v) }
        }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetTexLevelParameterfv(
    target: u32,
    level: i32,
    key: u32,
    out: *mut f32,
) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(v) = c.texture_level(target, level, key) {
            unsafe { out.write_unaligned(v as f32) }
        }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetIntegerv(name: u32, out: *mut i32) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some((v, n)) = c.integer_values(name) {
            for (i, &item) in v[..n].iter().enumerate() {
                unsafe { out.add(i).write_unaligned(item) }
            }
        }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetBooleanv(name: u32, out: *mut u8) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        // Floating-point values, including fractional matrix elements,
        // are compared to zero before any integer rounding.
        if let Some((v, n)) = c.float_values(name) {
            for (i, &item) in v[..n].iter().enumerate() {
                unsafe { out.add(i).write((item != 0.) as u8) }
            }
        }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glDrawElements(mode: u32, count: i32, kind: u32, indices: *const u8) {
    current(|c, s| unsafe { c.draw(s, mode, 0, count, Some((kind, indices))) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glDrawArrays(mode: u32, first: i32, count: i32) {
    current(|c, s| unsafe { c.draw(s, mode, first, count, None) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glArrayElement(i: i32) {
    if i < 0 {
        return invalid();
    }
    current(|c, s| unsafe { c.element(s, i as usize) })
}

// current() resolves display lists. The independent retained frame
// stream still needs a submission, which also waits for completion.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glFlush() {
    current(|c, _| {
        c.finish_commands();
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glFinish() {
    current(|c, _| {
        if c.finish_commands() && !super::coverage::finish_streams() {
            c.error(0x502);
        }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glAlphaFunc(func: u32, value: f32) {
    fixed(Fixed::Alpha(func, value))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glBindTexture(target: u32, id: u32) {
    fixed(Fixed::Bind(target, id))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glBlendFunc(src: u32, dst: u32) {
    fixed(Fixed::Blend(src, dst))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glClearDepth(depth: f64) {
    fixed(Fixed::ClearDepth(depth))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glClearStencil(value: i32) {
    fixed(Fixed::ClearStencil(value))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glClipPlane(plane: u32, eq: *const f64) {
    unsafe { vector(eq, |v| Command::Fixed(Fixed::Plane(plane, v))) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glColorMask(r: u8, g: u8, b: u8, a: u8) {
    fixed(Fixed::ColorMask([r, g, b, a].map(|v| v != 0)))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glColorPointer(size: i32, kind: u32, stride: i32, p: *const u8) {
    current(|c, _| c.pointer(0x8076, size, kind, stride, p))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glCullFace(face: u32) {
    fixed(Fixed::Cull(face))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glDepthFunc(func: u32) {
    fixed(Fixed::DepthFunc(func))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glDepthMask(mask: u8) {
    fixed(Fixed::DepthMask(mask != 0))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glDepthRange(near: f64, far: f64) {
    fixed(Fixed::DepthRange(near, far))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glDisableClientState(array: u32) {
    current(|c, _| c.client(array, false))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glDrawBuffer(mode: u32) {
    fixed(Fixed::DrawBuffer(mode))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glEnableClientState(array: u32) {
    current(|c, _| c.client(array, true))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glFrontFace(mode: u32) {
    fixed(Fixed::Front(mode))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glLineWidth(w: f32) {
    fixed(Fixed::LineWidth(w))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glNormalPointer(kind: u32, stride: i32, p: *const u8) {
    current(|c, _| c.pointer(0x8075, 3, kind, stride, p))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glOrtho(l: f64, r: f64, b: f64, t: f64, n: f64, f: f64) {
    command(Command::Ortho([l, r, b, t, n, f]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glPolygonMode(face: u32, mode: u32) {
    fixed(Fixed::Polygon(face, mode))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glPolygonOffset(factor: f32, units: f32) {
    fixed(Fixed::Offset(factor, units))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glScissor(x: i32, y: i32, w: i32, h: i32) {
    fixed(Fixed::Scissor([x, y, w, h]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glStencilFunc(func: u32, reference: i32, mask: u32) {
    fixed(Fixed::StencilFunc(0x408, func, reference, mask))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glStencilMask(mask: u32) {
    fixed(Fixed::StencilMask(0x408, mask))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glStencilOp(fail: u32, zfail: u32, zpass: u32) {
    fixed(Fixed::StencilOp(0x408, [fail, zfail, zpass]))
}
fn coordinates<const N: usize>(values: [f32; N]) -> [f32; 4] {
    let mut result = [0., 0., 0., 1.];
    result[..N].copy_from_slice(&values);
    result
}

// The 1.1 export always targets set zero, even when a different server
// unit or client array is selected. Both vector forms capture by value.
macro_rules! tex_coords {
    ($(($ty:ty, $n:literal, $one:ident, $vec:ident, $multi:ident, $multi_vec:ident, $($arg:ident),+)),+ $(,)?) => {
        $(
            #[cfg_attr(feature = "exports", unsafe(no_mangle))]
            pub unsafe extern "system" fn $one($($arg: $ty),+) {
                command(Command::Tex(coordinates([$($arg as f32),+])))
            }
            #[cfg_attr(feature = "exports", unsafe(no_mangle))]
            pub unsafe extern "system" fn $vec(v: *const $ty) {
                // SAFETY: the client supplies the specified number of values.
                unsafe { vector(v, |a: [$ty; $n]| Command::Tex(coordinates(a.map(|x| x as f32)))) }
            }
            unsafe extern "system" fn $multi(unit: u32, $($arg: $ty),+) {
                command(Command::MultiTex(unit, coordinates([$($arg as f32),+])))
            }
            unsafe extern "system" fn $multi_vec(unit: u32, v: *const $ty) {
                // SAFETY: the client supplies the specified number of values.
                unsafe { vector(v, |a: [$ty; $n]| Command::MultiTex(unit, coordinates(a.map(|x| x as f32)))) }
            }
        )+

        pub(super) fn multi_tex_coord(name: &[u8]) -> Option<usize> {
            let name = name.strip_suffix(b"ARB").unwrap_or(name);
            $(
                if name == stringify!($multi).as_bytes() {
                    return Some($multi as *const () as usize);
                }
                if name == stringify!($multi_vec).as_bytes() {
                    return Some($multi_vec as *const () as usize);
                }
            )+
            None
        }
    };
}

tex_coords!(
    (
        f64,
        1,
        glTexCoord1d,
        glTexCoord1dv,
        glMultiTexCoord1d,
        glMultiTexCoord1dv,
        s
    ),
    (
        f32,
        1,
        glTexCoord1f,
        glTexCoord1fv,
        glMultiTexCoord1f,
        glMultiTexCoord1fv,
        s
    ),
    (
        i32,
        1,
        glTexCoord1i,
        glTexCoord1iv,
        glMultiTexCoord1i,
        glMultiTexCoord1iv,
        s
    ),
    (
        i16,
        1,
        glTexCoord1s,
        glTexCoord1sv,
        glMultiTexCoord1s,
        glMultiTexCoord1sv,
        s
    ),
    (
        f64,
        2,
        glTexCoord2d,
        glTexCoord2dv,
        glMultiTexCoord2d,
        glMultiTexCoord2dv,
        s,
        t
    ),
    (
        f32,
        2,
        glTexCoord2f,
        glTexCoord2fv,
        glMultiTexCoord2f,
        glMultiTexCoord2fv,
        s,
        t
    ),
    (
        i32,
        2,
        glTexCoord2i,
        glTexCoord2iv,
        glMultiTexCoord2i,
        glMultiTexCoord2iv,
        s,
        t
    ),
    (
        i16,
        2,
        glTexCoord2s,
        glTexCoord2sv,
        glMultiTexCoord2s,
        glMultiTexCoord2sv,
        s,
        t
    ),
    (
        f64,
        3,
        glTexCoord3d,
        glTexCoord3dv,
        glMultiTexCoord3d,
        glMultiTexCoord3dv,
        s,
        t,
        r
    ),
    (
        f32,
        3,
        glTexCoord3f,
        glTexCoord3fv,
        glMultiTexCoord3f,
        glMultiTexCoord3fv,
        s,
        t,
        r
    ),
    (
        i32,
        3,
        glTexCoord3i,
        glTexCoord3iv,
        glMultiTexCoord3i,
        glMultiTexCoord3iv,
        s,
        t,
        r
    ),
    (
        i16,
        3,
        glTexCoord3s,
        glTexCoord3sv,
        glMultiTexCoord3s,
        glMultiTexCoord3sv,
        s,
        t,
        r
    ),
    (
        f64,
        4,
        glTexCoord4d,
        glTexCoord4dv,
        glMultiTexCoord4d,
        glMultiTexCoord4dv,
        s,
        t,
        r,
        q
    ),
    (
        f32,
        4,
        glTexCoord4f,
        glTexCoord4fv,
        glMultiTexCoord4f,
        glMultiTexCoord4fv,
        s,
        t,
        r,
        q
    ),
    (
        i32,
        4,
        glTexCoord4i,
        glTexCoord4iv,
        glMultiTexCoord4i,
        glMultiTexCoord4iv,
        s,
        t,
        r,
        q
    ),
    (
        i16,
        4,
        glTexCoord4s,
        glTexCoord4sv,
        glMultiTexCoord4s,
        glMultiTexCoord4sv,
        s,
        t,
        r,
        q
    ),
);
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetPointerv(name: u32, out: *mut *mut u8) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(ptr) = c.array_pointer(name) {
            unsafe { out.write_unaligned(ptr.cast_mut()) }
        }
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexCoordPointer(size: i32, kind: u32, stride: i32, p: *const u8) {
    current(|c, _| c.pointer(0x8078, size, kind, stride, p))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexEnvf(target: u32, name: u32, value: f32) {
    fixed(Fixed::Environment(
        target,
        name,
        SamplerValue::Number(value),
    ))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexEnvi(target: u32, name: u32, value: i32) {
    fixed(Fixed::Environment(
        target,
        name,
        SamplerValue::Integer(value),
    ))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexParameteriv(target: u32, name: u32, values: *const i32) {
    if name == 0x1004 {
        unsafe {
            vector(values, |v| {
                Command::Fixed(Fixed::TextureSampling(
                    target,
                    name,
                    SamplerValue::normalized(v),
                ))
            })
        }
    } else {
        unsafe {
            vector(values, |[v]| {
                Command::Fixed(Fixed::Parameter(target, name, v as u32))
            })
        }
    }
}

fn float_parameter(target: u32, name: u32, value: f32) -> Fixed {
    if matches!(name, 0x813a | 0x813b | 0x8501) {
        Fixed::TextureSampling(target, name, SamplerValue::Number(value))
    } else {
        Fixed::Parameter(target, name, value as u32)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexParameterfv(target: u32, name: u32, values: *const f32) {
    if name == 0x1004 {
        unsafe {
            vector(values, |v| {
                Command::Fixed(Fixed::TextureSampling(target, name, SamplerValue::Color(v)))
            })
        }
    } else {
        unsafe {
            vector(values, |[v]| {
                Command::Fixed(float_parameter(target, name, v))
            })
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexParameterf(target: u32, name: u32, value: f32) {
    fixed(float_parameter(target, name, value))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexParameteri(target: u32, name: u32, value: i32) {
    fixed(Fixed::Parameter(target, name, value as u32))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glInterleavedArrays(format: u32, stride: i32, p: *const u8) {
    current(|c, _| c.interleaved_arrays(format, stride, p))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glVertexPointer(size: i32, kind: u32, stride: i32, p: *const u8) {
    current(|c, _| c.pointer(0x8074, size, kind, stride, p))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glReadBuffer(mode: u32) {
    current(|c, _| c.read_buffer(mode))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetDoublev(name: u32, out: *mut f64) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some((v, n)) = c.double_values(name) {
            for (i, &item) in v[..n].iter().enumerate() {
                unsafe { out.add(i).write_unaligned(item) }
            }
        }
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetFloatv(name: u32, out: *mut f32) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some((v, n)) = c.float_values(name) {
            for (i, &item) in v[..n].iter().enumerate() {
                unsafe { out.add(i).write_unaligned(item) }
            }
        }
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexEnviv(target: u32, name: u32, p: *const i32) {
    if p.is_null() {
        return invalid();
    }
    if name == 0x2201 {
        // SAFETY: TEXTURE_ENV_COLOR has exactly four components.
        unsafe {
            vector(p, |v| {
                Command::Fixed(Fixed::Environment(
                    target,
                    name,
                    SamplerValue::normalized(v),
                ))
            })
        }
    } else {
        unsafe { glTexEnvi(target, name, p.read_unaligned()) }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetTexEnviv(target: u32, name: u32, p: *mut i32) {
    if p.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(value) = c.texture_environment(target, name) {
            // SAFETY: scalar properties need one component, the color needs four.
            if name == 0x2201 {
                unsafe { p.cast::<[_; 4]>().write_unaligned(value.integers()) }
            } else {
                unsafe { p.write_unaligned(value.integers()[0]) }
            }
        }
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexEnvfv(target: u32, name: u32, p: *const f32) {
    if p.is_null() {
        return invalid();
    }
    if name == 0x2201 {
        // SAFETY: TEXTURE_ENV_COLOR has exactly four components.
        unsafe {
            vector(p, |v| {
                Command::Fixed(Fixed::Environment(target, name, SamplerValue::Color(v)))
            })
        }
    } else {
        unsafe { glTexEnvf(target, name, p.read_unaligned()) }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetTexEnvfv(target: u32, name: u32, p: *mut f32) {
    if p.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(value) = c.texture_environment(target, name) {
            // SAFETY: scalar properties need one component, the color needs four.
            if name == 0x2201 {
                unsafe { p.cast::<[_; 4]>().write_unaligned(value.floats()) }
            } else {
                unsafe { p.write_unaligned(value.floats()[0]) }
            }
        }
    })
}
