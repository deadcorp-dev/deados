//! Synchronous pixel transfers hold the WGL lock throughout. The client
//! supplies host memory or offsets into the bound pixel buffer. Validate
//! the entire byte range before modifying a texture or output memory.
use super::wgl::current;
use deados_softgl::{Context, Texture};
mod layout;
use layout::Layout;

pub(super) const LINE: u32 = 0x0de0;
const RECTANGLE: u32 = 0x84f5;
pub(super) const PLANE: u32 = 0x0de1;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glPixelZoom(x: f32, y: f32) {
    super::gl::command(deados_softgl::Command::PixelZoom([x, y]));
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glCopyPixels(x: i32, y: i32, w: i32, h: i32, kind: u32) {
    super::gl::command(deados_softgl::Command::CopyPixels([x, y, w, h], kind));
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glDrawPixels(
    w: i32,
    h: i32,
    format: u32,
    kind: u32,
    pixels: *const u8,
) {
    // SAFETY: the client supplies the addressed rows, or an unpack buffer
    // offset. DrawPixels validates that offset and captures data immediately.
    current(|c, s| unsafe { layout::draw(c, s, [w, h], format, kind, pixels) });
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glPixelStorei(name: u32, value: i32) {
    current(|c, _| c.pixel_store(name, value))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glPixelStoref(name: u32, value: f32) {
    let n = if matches!(name, 0xd00 | 0xd01 | 0xcf0 | 0xcf1) {
        i32::from(value != 0.)
    } else {
        (value as f64 + if value < 0. { -0.5 } else { 0.5 }) as i32
    };
    current(|c, _| c.pixel_store(name, n))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexImage1D(
    target: u32,
    level: i32,
    internal: i32,
    w: i32,
    border: i32,
    format: u32,
    kind: u32,
    pixels: *const u8,
) {
    unsafe {
        define(
            LINE,
            target,
            level,
            internal,
            [w, 1],
            border,
            format,
            kind,
            pixels,
        )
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
    unsafe {
        define(
            PLANE,
            target,
            level,
            internal,
            [w, h],
            border,
            format,
            kind,
            pixels,
        )
    }
}

unsafe fn define(
    expected: u32,
    target: u32,
    level: i32,
    internal: i32,
    [w, h]: [i32; 2],
    border: i32,
    format: u32,
    kind: u32,
    pixels: *const u8,
) {
    super::wgl::texture_update(expected == PLANE, |c| {
        if target != expected && !(expected == PLANE && target == RECTANGLE) {
            return c.error(0x500);
        }
        let Some(layout) = Layout::new(c, format, kind, w, h, false) else {
            return;
        };
        if matches!(target, PLANE | RECTANGLE)
            && level == 0
            && border == 0
            && internal == 0x8058
            && matches!(format, 0x1908 | 0x80e1)
            && kind == 0x1401
            && c.unpack_rgba8(
                target.into(),
                [w, h],
                pixels as usize,
                &layout.rows,
                None,
                format == 0x80e1,
            )
        {
            return;
        }
        let Some(pixels) = layout.unpack(c, pixels) else {
            return;
        };
        if format == 0x1902 {
            return c.depth_image(target, level, internal, [w, h], border, |x, y| unsafe {
                layout.fetch_depth(pixels, x, y)
            });
        }
        if format == 0x84f9 {
            return c.packed_image(target, level, internal, [w, h], border, |x, y| unsafe {
                layout.fetch_packed(pixels, x, y)
            });
        }
        c.image(target, level, internal, [w, h], border, |x, y| unsafe {
            layout.fetch(pixels, x, y)
        })
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexSubImage1D(
    target: u32,
    level: i32,
    x: i32,
    w: i32,
    format: u32,
    kind: u32,
    pixels: *const u8,
) {
    super::wgl::texture_update(false, |c| unsafe {
        upload(
            c,
            LINE,
            Texture::Bound(target),
            level,
            [x, 0],
            [w, 1],
            format,
            kind,
            pixels,
        )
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
    super::wgl::texture_update(true, |c| unsafe {
        upload(
            c,
            PLANE,
            Texture::Bound(target),
            level,
            [x, y],
            [w, h],
            format,
            kind,
            pixels,
        )
    })
}

pub(super) unsafe fn upload(
    c: &mut Context,
    expected: u32,
    target: Texture,
    level: i32,
    [x, y]: [i32; 2],
    [w, h]: [i32; 2],
    format: u32,
    kind: u32,
    pixels: *const u8,
) {
    if !c.image_target_matches(target, expected) {
        return;
    }
    let Some(layout) = Layout::new(c, format, kind, w, h, false) else {
        return;
    };
    if expected == PLANE
        && level == 0
        && matches!(format, 0x1908 | 0x80e1)
        && kind == 0x1401
        && c.unpack_rgba8(
            target,
            [w, h],
            pixels as usize,
            &layout.rows,
            Some([x, y]),
            format == 0x80e1,
        )
    {
        return;
    }
    let Some(pixels) = layout.unpack(c, pixels) else {
        return;
    };
    if pixels.is_null() && w != 0 && h != 0 {
        return c.error(0x501);
    }
    if format == 0x1902 {
        return c.depth_sub_image(target, level, [x, y], [w, h], |i, j| unsafe {
            layout.fetch_depth(pixels, i, j)
        });
    }
    if format == 0x84f9 {
        return c.packed_sub_image(target, level, [x, y], [w, h], |i, j| unsafe {
            layout.fetch_packed(pixels, i, j)
        });
    }
    c.sub_image(target, level, [x, y], [w, h], |i, j| unsafe {
        layout.fetch(pixels, i, j)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glCopyTexImage1D(
    target: u32,
    level: i32,
    internal: u32,
    x: i32,
    y: i32,
    w: i32,
    border: i32,
) {
    super::gl::command(deados_softgl::Command::CopyTexImage1D(
        target,
        level,
        internal,
        [x, y, w],
        border,
    ));
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glCopyTexImage2D(
    target: u32,
    level: i32,
    internal: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    border: i32,
) {
    super::gl::command(deados_softgl::Command::CopyTexImage(
        target,
        level,
        internal,
        [x, y, w, h],
        border,
    ));
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glCopyTexSubImage1D(
    target: u32,
    level: i32,
    xoffset: i32,
    x: i32,
    y: i32,
    w: i32,
) {
    super::gl::command(deados_softgl::Command::CopyTexSubImage1D(
        target,
        level,
        xoffset,
        [x, y, w],
    ));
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
    super::gl::command(deados_softgl::Command::CopyTexSubImage(
        target,
        level,
        [xoffset, yoffset],
        [x, y, w, h],
    ));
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
    unsafe { read_pixels(x, y, w, h, format, kind, None, pixels) }
}

pub(super) unsafe extern "system" fn glReadnPixels(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    format: u32,
    kind: u32,
    capacity: i32,
    pixels: *mut u8,
) {
    unsafe { read_pixels(x, y, w, h, format, kind, Some(capacity), pixels) }
}

unsafe fn read_pixels(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    format: u32,
    kind: u32,
    capacity: Option<i32>,
    pixels: *mut u8,
) {
    current(|c, s| {
        let Some(layout) = Layout::new(c, format, kind, w, h, true) else {
            return;
        };
        let Some(pixels) = layout.pack(c, pixels, capacity) else {
            return;
        };
        // SAFETY: layout checked all rows against any bound pack buffer
        // and explicit byte limit. The caller supplies equivalent space
        // for client transfers. No buffer state can change until return.
        if matches!(format, 0x1901 | 0x84f9) {
            return c.read_stencil(s, format == 0x84f9, |source| {
                for j in 0..h {
                    for i in 0..w {
                        let (u, v) = (x.saturating_add(i), y.saturating_add(j));
                        let st = source.stencil_at(u, v);
                        let z = if format == 0x84f9 {
                            source.depth_at(u, v)
                        } else {
                            0.
                        };
                        unsafe { layout.store_stencil(pixels, i as usize, j as usize, z, st) }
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
                        unsafe { layout.store_depth(pixels, i as usize, j as usize, z) }
                    }
                }
            });
        }
        c.read_surface(s, |source| {
            for j in 0..h {
                for i in 0..w {
                    let rgba = source.rgba(x.saturating_add(i), y.saturating_add(j));
                    unsafe { layout.store(pixels, i as usize, j as usize, rgba, false) }
                }
            }
        })
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetTexImage(
    target: u32,
    level: i32,
    format: u32,
    kind: u32,
    pixels: *mut u8,
) {
    unsafe {
        get_texture(
            Texture::Bound(target),
            level,
            None,
            format,
            kind,
            None,
            pixels,
        )
    }
}

pub(super) unsafe extern "system" fn glGetnTexImage(
    target: u32,
    level: i32,
    format: u32,
    kind: u32,
    capacity: i32,
    pixels: *mut u8,
) {
    unsafe {
        get_texture(
            Texture::Bound(target),
            level,
            None,
            format,
            kind,
            Some(capacity),
            pixels,
        )
    }
}

pub(super) unsafe fn get_texture(
    target: Texture,
    level: i32,
    region: Option<([i32; 3], [i32; 3])>,
    format: u32,
    kind: u32,
    capacity: Option<i32>,
    pixels: *mut u8,
) {
    current(|c, _| {
        let Some([width, height]) = c.texture_read_size(target, level, format) else {
            return;
        };
        let ([left, bottom, layer], [w, h, depth]) = region.unwrap_or(([0; 3], [width, height, 1]));
        if region.is_some() && (bottom != 0 || h != 1) && c.texture_target(target) == Some(LINE) {
            return c.error(0x501);
        }
        if layer != 0
            || depth != 1
            || left < 0
            || bottom < 0
            || w < 0
            || h < 0
            || left > width - w
            || bottom > height - h
        {
            return c.error(0x501);
        }
        let Some(layout) = Layout::new(c, format, kind, w, h, true) else {
            return;
        };
        let Some(pixels) = layout.pack(c, pixels, capacity) else {
            return;
        };
        let Some(source) = c.texture_read(target, level) else {
            return;
        };
        // SAFETY: the same level supplies the extent and components.
        // The layout includes every skipped byte and inter-row gap.
        for y in 0..h as usize {
            for x in 0..w as usize {
                let i = (bottom as usize + y) * width as usize + left as usize + x;
                unsafe {
                    match format {
                        0x1902 => layout.store_depth(pixels, x, y, source.depth(i)),
                        0x1901 => layout.store_stencil(pixels, x, y, 0., source.stencil(i)),
                        0x84f9 => {
                            layout.store_stencil(pixels, x, y, source.depth(i), source.stencil(i))
                        }
                        _ if kind == 0x1406 => {
                            layout.store_float(pixels, x, y, source.color_float(i))
                        }
                        _ => layout.store(pixels, x, y, source.color(i), true),
                    }
                }
            }
        }
    })
}
