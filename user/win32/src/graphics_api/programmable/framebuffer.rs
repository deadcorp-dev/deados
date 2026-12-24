//! Core framebuffer entry points resolved via wglGetProcAddress.
use super::{current, invalid};

pub(super) unsafe extern "system" fn glGenerateMipmap(target: u32) {
    current(|c, s| c.generate_mipmap(s, target))
}

pub(super) unsafe extern "system" fn glBlitFramebuffer(
    sx0: i32,
    sy0: i32,
    sx1: i32,
    sy1: i32,
    dx0: i32,
    dy0: i32,
    dx1: i32,
    dy1: i32,
    mask: u32,
    filter: u32,
) {
    current(|c, s| c.blit_framebuffer(s, [sx0, sy0, sx1, sy1], [dx0, dy0, dx1, dy1], mask, filter))
}

pub(super) unsafe extern "system" fn glStencilFuncSeparate(
    face: u32,
    func: u32,
    reference: i32,
    mask: u32,
) {
    super::super::gl::command(deados_softgl::Command::Fixed(
        deados_softgl::Fixed::StencilFunc(face, func, reference, mask),
    ))
}
pub(super) unsafe extern "system" fn glStencilOpSeparate(
    face: u32,
    fail: u32,
    zfail: u32,
    zpass: u32,
) {
    super::super::gl::command(deados_softgl::Command::Fixed(
        deados_softgl::Fixed::StencilOp(face, [fail, zfail, zpass]),
    ))
}
pub(super) unsafe extern "system" fn glStencilMaskSeparate(face: u32, mask: u32) {
    super::super::gl::command(deados_softgl::Command::Fixed(
        deados_softgl::Fixed::StencilMask(face, mask),
    ))
}
pub(super) unsafe extern "system" fn glClearBufferiv(buffer: u32, slot: i32, value: *const i32) {
    if buffer != 0x1802 {
        return current(|c, _| c.error(0x500));
    }
    if value.is_null() || slot != 0 {
        return invalid();
    }
    // SAFETY: a stencil clear reads exactly one caller-provided integer.
    let stencil = unsafe { value.read_unaligned() };
    super::super::gl::command(deados_softgl::Command::ClearStencilBuffer(None, stencil))
}
pub(super) unsafe extern "system" fn glClearBufferfi(
    buffer: u32,
    slot: i32,
    depth: f32,
    stencil: i32,
) {
    if buffer != 0x84f9 {
        return current(|c, _| c.error(0x500));
    }
    if slot != 0 {
        return invalid();
    }
    super::super::gl::command(deados_softgl::Command::ClearStencilBuffer(
        Some(depth),
        stencil,
    ))
}

pub(super) unsafe extern "system" fn glClearBufferfv(buffer: u32, slot: i32, value: *const f32) {
    let n = match buffer {
        0x1800 => 4,
        0x1801 => 1,
        _ => return current(|c, _| c.error(0x500)),
    };
    if value.is_null() {
        return invalid();
    }
    let mut rgba = [0.; 4];
    // SAFETY: the caller provides four color components or one depth.
    for (i, p) in rgba[..n].iter_mut().enumerate() {
        *p = unsafe { value.add(i).read_unaligned() };
    }
    super::super::gl::command(deados_softgl::Command::ClearBuffer(buffer, slot, rgba));
}

pub(super) unsafe extern "system" fn glColorMaski(index: u32, r: u8, g: u8, b: u8, a: u8) {
    super::super::gl::command(deados_softgl::Command::Fixed(
        deados_softgl::Fixed::ColorMaskAt(index, [r, g, b, a].map(|v| v != 0)),
    ));
}

fn blend_at(target: u32, index: u32, enabled: bool) {
    if target != 0xbe2 {
        return current(|c, _| c.error(0x500));
    }
    super::super::gl::command(deados_softgl::Command::Fixed(
        deados_softgl::Fixed::BlendAt(index, enabled),
    ));
}
pub(super) unsafe extern "system" fn glEnablei(target: u32, index: u32) {
    blend_at(target, index, true)
}
pub(super) unsafe extern "system" fn glDisablei(target: u32, index: u32) {
    blend_at(target, index, false)
}
pub(super) unsafe extern "system" fn glIsEnabledi(target: u32, index: u32) -> u8 {
    current(|c, _| {
        if target != 0xbe2 {
            c.error(0x500);
            return 0;
        }
        c.indexed_query(target, index)
            .map_or(0, |(data, _)| data[0] as u8)
    })
}

unsafe fn get_indexed<T: Copy>(
    data: *mut T,
    query: impl FnOnce(&mut super::Context) -> Option<([T; 4], usize)>,
) {
    if data.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some((v, n)) = query(c) {
            for (i, &item) in v[..n].iter().enumerate() {
                // SAFETY: caller provides space for the queried components.
                unsafe { data.add(i).write_unaligned(item) };
            }
        }
    })
}
pub(super) unsafe extern "system" fn glGetBooleani_v(target: u32, index: u32, data: *mut u8) {
    unsafe {
        get_indexed(data, |c| {
            let (values, n) = c.indexed_query64(target, index)?;
            Some((values.map(|v| u8::from(v != 0)), n))
        })
    }
}
pub(super) unsafe extern "system" fn glGetIntegeri_v(target: u32, index: u32, data: *mut i32) {
    unsafe { get_indexed(data, |c| c.indexed_query(target, index)) }
}
pub(super) unsafe extern "system" fn glGetInteger64i_v(target: u32, index: u32, data: *mut i64) {
    unsafe { get_indexed(data, |c| c.indexed_query64(target, index)) }
}

pub(super) unsafe extern "system" fn glDrawBuffers(n: i32, buffers: *const u32) {
    let mut modes = [0; deados_softgl::DRAW_BUFFERS];
    if n as usize > modes.len() || (n != 0 && buffers.is_null()) {
        return invalid();
    }
    for (i, mode) in modes[..n as usize].iter_mut().enumerate() {
        // SAFETY: the caller supplies n GLenum values, copied for display lists.
        *mode = unsafe { buffers.add(i).read_unaligned() };
    }
    super::super::gl::command(deados_softgl::Command::Fixed(
        deados_softgl::Fixed::DrawBuffers(modes),
    ));
}

pub(super) unsafe extern "system" fn glGenFramebuffers(n: i32, out: *mut u32) {
    if n > 0 && (out.is_null() || n as usize > isize::MAX as usize / 4) {
        return invalid();
    }
    current(|c, _| c.gen_framebuffers(n, |i, name| unsafe { out.add(i).write_unaligned(name) }))
}
pub(super) unsafe extern "system" fn glGenRenderbuffers(n: i32, out: *mut u32) {
    if n > 0 && (out.is_null() || n as usize > isize::MAX as usize / 4) {
        return invalid();
    }
    current(|c, _| c.gen_renderbuffers(n, |i, name| unsafe { out.add(i).write_unaligned(name) }))
}
pub(super) unsafe extern "system" fn glDeleteFramebuffers(n: i32, ids: *const u32) {
    if n > 0 && (ids.is_null() || n as usize > isize::MAX as usize / 4) {
        return invalid();
    }
    current(|c, _| c.delete_framebuffers(n, |i| unsafe { ids.add(i).read_unaligned() }))
}
pub(super) unsafe extern "system" fn glDeleteRenderbuffers(n: i32, ids: *const u32) {
    if n > 0 && (ids.is_null() || n as usize > isize::MAX as usize / 4) {
        return invalid();
    }
    current(|c, _| c.delete_renderbuffers(n, |i| unsafe { ids.add(i).read_unaligned() }))
}
pub(super) unsafe extern "system" fn glIsFramebuffer(name: u32) -> u8 {
    current(|c, _| c.is_framebuffer(name) as u8)
}
pub(super) unsafe extern "system" fn glIsRenderbuffer(name: u32) -> u8 {
    current(|c, _| c.is_renderbuffer(name) as u8)
}
pub(super) unsafe extern "system" fn glBindFramebuffer(target: u32, name: u32) {
    current(|c, _| c.bind_framebuffer(target, name))
}
pub(super) unsafe extern "system" fn glBindRenderbuffer(target: u32, name: u32) {
    current(|c, _| c.bind_renderbuffer(target, name))
}
pub(super) unsafe extern "system" fn glCheckFramebufferStatus(target: u32) -> u32 {
    current(|c, _| c.framebuffer_status(target))
}
pub(super) unsafe extern "system" fn glRenderbufferStorage(
    target: u32,
    format: u32,
    w: i32,
    h: i32,
) {
    current(|c, _| c.renderbuffer_storage(target, format, w, h))
}
pub(super) unsafe extern "system" fn glRenderbufferStorageMultisample(
    target: u32,
    samples: i32,
    format: u32,
    w: i32,
    h: i32,
) {
    current(|c, _| c.renderbuffer_storage_multisample(target, samples, format, w, h))
}
pub(super) unsafe extern "system" fn glSampleCoverage(value: f32, invert: u8) {
    super::super::gl::command(deados_softgl::Command::Fixed(
        deados_softgl::Fixed::SampleCoverage(value, invert != 0),
    ))
}
pub(super) unsafe extern "system" fn glSampleMaski(index: u32, mask: u32) {
    super::super::gl::command(deados_softgl::Command::Fixed(
        deados_softgl::Fixed::SampleMask(index, mask),
    ))
}
pub(super) unsafe extern "system" fn glGetMultisamplefv(key: u32, index: u32, data: *mut f32) {
    if data.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(position) = c.multisample_position(key, index) {
            // SAFETY: SAMPLE_POSITION has two caller-provided floats.
            unsafe { data.cast::<[f32; 2]>().write_unaligned(position) };
        }
    })
}
pub(super) unsafe extern "system" fn glTexImage2DMultisample(
    target: u32,
    samples: i32,
    internal: u32,
    w: i32,
    h: i32,
    fixed: u8,
) {
    current(|c, _| c.multisample_image(target, samples, internal, [w, h], fixed != 0))
}
pub(super) unsafe extern "system" fn glFramebufferRenderbuffer(
    target: u32,
    point: u32,
    kind: u32,
    name: u32,
) {
    current(|c, _| c.framebuffer_renderbuffer(target, point, kind, name))
}
pub(super) unsafe extern "system" fn glFramebufferTexture1D(
    target: u32,
    point: u32,
    kind: u32,
    name: u32,
    level: i32,
) {
    current(|c, _| c.framebuffer_texture_1d(target, point, kind, name, level))
}

pub(super) unsafe extern "system" fn glFramebufferTexture2D(
    target: u32,
    point: u32,
    kind: u32,
    name: u32,
    level: i32,
) {
    current(|c, _| c.framebuffer_texture_2d(target, point, kind, name, level))
}
pub(super) unsafe extern "system" fn glGetFramebufferAttachmentParameteriv(
    target: u32,
    point: u32,
    pname: u32,
    out: *mut i32,
) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(v) = c.attachment_parameter(target, point, pname) {
            unsafe { out.write_unaligned(v) }
        }
    })
}
pub(super) unsafe extern "system" fn glGetRenderbufferParameteriv(
    target: u32,
    pname: u32,
    out: *mut i32,
) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(v) = c.renderbuffer_parameter(target, pname) {
            unsafe { out.write_unaligned(v) }
        }
    })
}
