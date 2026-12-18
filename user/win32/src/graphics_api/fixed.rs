//! OpenGL 1.x fixed-function exports. Keep client pointers at the ABI
//! boundary and resolve the current drawable for each call.
use super::{gl::command, wgl::current};
use deados_softgl::{Command, Context, Fixed};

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

// Sizes and strides are in bytes. Padding belongs to the caller. Do not
// read past the final component of a pixel or overwrite row padding.
struct Layout {
    channels: usize,
    stride: usize,
    format: u32,
}
impl Layout {
    fn new(c: &mut Context, format: u32, kind: u32, w: i32, h: i32, read: bool) -> Option<Self> {
        if !c.outside() {
            return None;
        }
        let channels = match format {
            0x1901 if read && kind == 0x1401 => 1,
            0x1901 if read && kind == 0x1403 => 2,
            0x1901 if read && matches!(kind, 0x1405 | 0x1406) => 4,
            0x84f9 if read && kind == 0x84fa => 4,
            0x84f9 if read && kind == 0x8dad => 8,
            0x1902 if kind == 0x1401 => 1,
            0x1902 if kind == 0x1403 => 2,
            0x1902 if matches!(kind, 0x1405 | 0x1406) => 4,
            0x1906 | 0x1909 => 1,
            0x190a => 2,
            0x1907 => 3,
            0x1908 => 4,
            _ => {
                c.error(0x500);
                return None;
            }
        };
        if kind != 0x1401 && !matches!(format, 0x1901 | 0x1902 | 0x84f9) {
            c.error(0x500);
            return None;
        }
        let Some(stride) = (w as usize)
            .checked_mul(channels)
            .and_then(|n| n.checked_next_multiple_of(c.alignment(read)))
        else {
            c.error(0x501);
            return None;
        };
        if w < 0
            || h < 0
            || stride
                .checked_mul(h as usize)
                .is_none_or(|n| n > isize::MAX as usize)
        {
            c.error(0x501);
            return None;
        }
        Some(Self {
            channels,
            stride,
            format,
        })
    }
    // Called only for a depth layout and an in-bounds pixel. The caller
    // provides the client memory. Pack and unpack allow unaligned rows.
    unsafe fn fetch_depth(&self, p: *const u8, x: usize, y: usize, kind: u32) -> f32 {
        if p.is_null() {
            return 0.;
        }
        unsafe {
            let at = p.add(y * self.stride + x * self.channels);
            match kind {
                0x1401 => *at as f32 / 255.,
                0x1403 => at.cast::<u16>().read_unaligned() as f32 / 65535.,
                0x1405 => (at.cast::<u32>().read_unaligned() as f64 / u32::MAX as f64) as f32,
                0x1406 => at.cast::<f32>().read_unaligned(),
                _ => unreachable!(),
            }
        }
    }

    unsafe fn store_depth(&self, p: *mut u8, x: usize, y: usize, kind: u32, z: f32) {
        let scaled = |max: u32| (z.clamp(0., 1.) as f64 * max as f64 + 0.5) as u32;
        unsafe {
            let at = p.add(y * self.stride + x * self.channels);
            match kind {
                0x1401 => *at = scaled(255) as u8,
                0x1403 => at.cast::<u16>().write_unaligned(scaled(65535) as u16),
                0x1405 => at.cast::<u32>().write_unaligned(scaled(u32::MAX)),
                0x1406 => at.cast::<f32>().write_unaligned(z),
                _ => unreachable!(),
            }
        }
    }

    unsafe fn fetch(&self, p: *const u8, x: usize, y: usize) -> [u8; 4] {
        if p.is_null() {
            return [0; 4];
        }
        unsafe {
            let p = p.add(y * self.stride + x * self.channels);
            let r = *p;
            match self.format {
                0x1906 => [0, 0, 0, r],
                0x1909 => [r, r, r, 255],
                0x190a => [r, r, r, *p.add(1)],
                0x1907 => [r, *p.add(1), *p.add(2), 255],
                _ => p.cast::<[u8; 4]>().read_unaligned(),
            }
        }
    }
    unsafe fn store(&self, p: *mut u8, x: usize, y: usize, rgba: [u8; 4]) {
        let [r, g, b, a] = rgba;
        let l = (u16::from(r) + u16::from(g) + u16::from(b)).min(255) as u8;
        let bytes = match self.format {
            0x1906 => [a, 0, 0, 0],
            0x1909 | 0x190a => [l, a, 0, 0],
            _ => rgba,
        };
        unsafe {
            core::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                p.add(y * self.stride + x * self.channels),
                self.channels,
            )
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexImage2D(
    target: u32,
    level: i32,
    internal: i32,
    w: i32,
    h: i32,
    border: i32,
    format: u32,
    kind: u32,
    pixels: *const u8,
) {
    super::wgl::texture_update(true, |c| {
        let Some(layout) = Layout::new(c, format, kind, w, h, false) else {
            return;
        };
        if format == 0x1902 {
            return c.depth_image(target, level, internal, [w, h], border, |x, y| unsafe {
                layout.fetch_depth(pixels, x, y, kind)
            });
        }
        c.image(target, level, internal, [w, h], border, |x, y| unsafe {
            layout.fetch(pixels, x, y)
        })
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexSubImage2D(
    target: u32,
    level: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    format: u32,
    kind: u32,
    pixels: *const u8,
) {
    super::wgl::texture_update(true, |c| {
        let Some(layout) = Layout::new(c, format, kind, w, h, false) else {
            return;
        };
        if pixels.is_null() && w != 0 && h != 0 {
            return c.error(0x501);
        }
        if format == 0x1902 {
            return c.depth_sub_image(target, level, [x, y], [w, h], |i, j| unsafe {
                layout.fetch_depth(pixels, i, j, kind)
            });
        }
        c.sub_image(target, level, [x, y], [w, h], |i, j| unsafe {
            layout.fetch(pixels, i, j)
        })
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glCopyTexSubImage2D(
    target: u32,
    level: i32,
    xoffset: i32,
    yoffset: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) {
    current(|c, s| c.copy_sub_image(s, target, level, [xoffset, yoffset], [x, y], [w, h]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glReadPixels(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    format: u32,
    kind: u32,
    pixels: *mut u8,
) {
    current(|c, s| {
        let Some(layout) = Layout::new(c, format, kind, w, h, true) else {
            return;
        };
        if w == 0 || h == 0 {
            return;
        }
        if pixels.is_null() {
            return c.error(0x501);
        }
        if matches!(format, 0x1901 | 0x84f9) {
            return c.read_stencil(s, format == 0x84f9, |source| {
                for j in 0..h {
                    for i in 0..w {
                        let (u, v) = (x.saturating_add(i), y.saturating_add(j));
                        let st = source.stencil_at(u, v);
                        // SAFETY: Layout checked every row and component size.
                        // GL packs stencil indices without color normalization.
                        unsafe {
                            let at = pixels
                                .add(j as usize * layout.stride + i as usize * layout.channels);
                            match kind {
                                0x1401 => *at = st,
                                0x1403 => at.cast::<u16>().write_unaligned(st.into()),
                                0x1405 => at.cast::<u32>().write_unaligned(st.into()),
                                0x1406 => at.cast::<f32>().write_unaligned(st.into()),
                                0x84fa => {
                                    let z = (source.depth_at(u, v).clamp(0., 1.) as f64 * 16777215.
                                        + 0.5) as u32;
                                    at.cast::<u32>().write_unaligned((z << 8) | u32::from(st));
                                }
                                0x8dad => {
                                    at.cast::<f32>().write_unaligned(source.depth_at(u, v));
                                    at.add(4).cast::<u32>().write_unaligned(st.into());
                                }
                                _ => unreachable!(),
                            }
                        }
                    }
                }
            });
        }
        if format == 0x1902 {
            return c.read_depth(s, |source| {
                for j in 0..h {
                    for i in 0..w {
                        let z = source.depth_at(x.saturating_add(i), y.saturating_add(j));
                        // Layout bounded the full byte extent, including row padding.
                        unsafe { layout.store_depth(pixels, i as usize, j as usize, kind, z) }
                    }
                }
            });
        }
        c.read_surface(s, |source| {
            for j in 0..h {
                for i in 0..w {
                    let rgba = source.rgba(x.saturating_add(i), y.saturating_add(j));
                    unsafe { layout.store(pixels, i as usize, j as usize, rgba) }
                }
            }
        })
    })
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
        if let Some(value) = c.texture_parameter(target, key) {
            // SAFETY: all supported names return one scalar to client storage.
            unsafe { out.write_unaligned(value) }
        }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetTexParameterfv(target: u32, key: u32, out: *mut f32) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(value) = c.texture_parameter(target, key) {
            // SAFETY: all supported names return one scalar to client storage.
            unsafe { out.write_unaligned(value as f32) }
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
        if let Some((v, n)) = c.integer_values(name) {
            for (i, &item) in v[..n].iter().enumerate() {
                unsafe { out.add(i).write((item != 0) as u8) }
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

// current() resolves pending display lists and waits for their fences.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glFlush() {
    current(|c, _| {
        c.outside();
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glFinish() {
    current(|c, _| {
        c.outside();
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
pub unsafe extern "system" fn glColor4f(r: f32, g: f32, b: f32, a: f32) {
    command(Command::Rgba([r, g, b, a]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glColor4ubv(v: *const u8) {
    unsafe { vector(v, |v: [u8; 4]| Command::Rgba(v.map(|n| n as f32 / 255.))) }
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
pub unsafe extern "system" fn glLoadMatrixf(m: *const f32) {
    unsafe { vector(m, Command::Matrix) }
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
pub unsafe extern "system" fn glPixelStorei(name: u32, value: i32) {
    current(|c, _| c.pixel_store(name, value))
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
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexCoord2f(s: f32, t: f32) {
    command(Command::Tex([s, t, 0., 1.]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexCoord2fv(v: *const f32) {
    unsafe { vector(v, |[s, t]| Command::Tex([s, t, 0., 1.])) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexCoord3f(s: f32, t: f32, r: f32) {
    command(Command::Tex([s, t, r, 1.]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexCoord3fv(v: *const f32) {
    // SAFETY: the client supplies three coordinates.
    unsafe { vector(v, |[s, t, r]| Command::Tex([s, t, r, 1.])) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexCoord4f(s: f32, t: f32, r: f32, q: f32) {
    command(Command::Tex([s, t, r, q]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexCoord4fv(v: *const f32) {
    // SAFETY: the client supplies four coordinates.
    unsafe { vector(v, Command::Tex) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexCoordPointer(size: i32, kind: u32, stride: i32, p: *const u8) {
    current(|c, _| c.pointer(0x8078, size, kind, stride, p))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexEnvf(target: u32, name: u32, value: f32) {
    fixed(Fixed::Environment(target, name, value as u32))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexEnvi(target: u32, name: u32, value: i32) {
    fixed(Fixed::Environment(target, name, value as u32))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexParameteriv(target: u32, name: u32, values: *const i32) {
    // SAFETY: supported texture parameters all have one component.
    unsafe {
        vector(values, |[v]| {
            Command::Fixed(Fixed::Parameter(target, name, v as u32))
        })
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexParameterfv(target: u32, name: u32, values: *const f32) {
    // SAFETY: supported texture parameters all have one component.
    unsafe {
        vector(values, |[v]| {
            Command::Fixed(Fixed::Parameter(target, name, v as u32))
        })
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexParameterf(target: u32, name: u32, value: f32) {
    fixed(Fixed::Parameter(target, name, value as u32))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexParameteri(target: u32, name: u32, value: i32) {
    fixed(Fixed::Parameter(target, name, value as u32))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glVertex2f(x: f32, y: f32) {
    command(Command::Vertex([x, y, 0.]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glVertex3fv(v: *const f32) {
    unsafe { vector(v, Command::Vertex) }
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
