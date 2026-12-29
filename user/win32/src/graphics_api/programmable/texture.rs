//! Immutable storage, multi-bind and direct texture commands. Named
//! commands run under the WGL lock so pending draws see the old images.
use super::super::{pixels, wgl};
use super::{current, invalid};
use deados_softgl::{SamplerValue, Texture::Named};

pub(super) unsafe extern "system" fn glCreateTextures(target: u32, count: i32, out: *mut u32) {
    if count < 0 || count as usize > isize::MAX as usize / 4 || (count != 0 && out.is_null()) {
        return invalid();
    }
    wgl::texture_update(false, |c| {
        // SAFETY: the caller provides count writable names.
        c.create_textures(target, count as usize, |i, id| unsafe {
            out.add(i).write_unaligned(id)
        })
    })
}

pub(super) unsafe extern "system" fn glBindTextureUnit(unit: u32, name: u32) {
    current(|c, _| c.bind_texture_unit(unit, name))
}

pub(super) unsafe extern "system" fn glBindTextures(first: u32, count: i32, names: *const u32) {
    current(|c, _| {
        c.bind_textures(first, count, |i| {
            if names.is_null() {
                0
            } else {
                // SAFETY: the range is validated before reading any name.
                unsafe { names.add(i).read_unaligned() }
            }
        })
    })
}

pub(super) unsafe extern "system" fn glTexBuffer(target: u32, internal: u32, buffer: u32) {
    wgl::texture_update(false, |c| c.texture_buffer(target, internal, buffer, None))
}

pub(super) unsafe extern "system" fn glTexBufferRange(
    target: u32,
    internal: u32,
    buffer: u32,
    offset: isize,
    size: isize,
) {
    wgl::texture_update(false, |c| {
        c.texture_buffer(target, internal, buffer, Some((offset, size)))
    })
}

pub(super) unsafe extern "system" fn glTextureBuffer(name: u32, internal: u32, buffer: u32) {
    wgl::texture_update(false, |c| {
        c.texture_buffer(Named(name), internal, buffer, None)
    })
}

pub(super) unsafe extern "system" fn glTextureBufferRange(
    name: u32,
    internal: u32,
    buffer: u32,
    offset: isize,
    size: isize,
) {
    wgl::texture_update(false, |c| {
        c.texture_buffer(Named(name), internal, buffer, Some((offset, size)))
    })
}

pub(super) unsafe extern "system" fn glTexStorage1D(
    target: u32,
    levels: i32,
    internal: u32,
    w: i32,
) {
    current(|c, _| c.texture_storage_1d(target, levels, internal, w))
}

pub(super) unsafe extern "system" fn glTextureStorage1D(
    name: u32,
    levels: i32,
    internal: u32,
    w: i32,
) {
    current(|c, _| c.texture_storage_1d(Named(name), levels, internal, w))
}

pub(super) unsafe extern "system" fn glTexStorage2D(
    target: u32,
    levels: i32,
    internal: u32,
    w: i32,
    h: i32,
) {
    current(|c, _| c.texture_storage(target, levels, internal, [w, h]))
}

pub(super) unsafe extern "system" fn glTextureStorage2D(
    name: u32,
    levels: i32,
    internal: u32,
    w: i32,
    h: i32,
) {
    current(|c, _| c.texture_storage(Named(name), levels, internal, [w, h]))
}

pub(super) unsafe extern "system" fn glTexStorage2DMultisample(
    target: u32,
    samples: i32,
    internal: u32,
    w: i32,
    h: i32,
    fixed: u8,
) {
    current(|c, _| c.multisample_storage(target, samples, internal, [w, h], fixed != 0))
}

pub(super) unsafe extern "system" fn glTextureStorage2DMultisample(
    name: u32,
    samples: i32,
    internal: u32,
    w: i32,
    h: i32,
    fixed: u8,
) {
    current(|c, _| c.multisample_storage(Named(name), samples, internal, [w, h], fixed != 0))
}

pub(super) unsafe extern "system" fn glGenerateTextureMipmap(name: u32) {
    current(|c, s| c.generate_mipmap(s, Named(name)))
}

pub(super) unsafe extern "system" fn glCopyTextureSubImage1D(
    name: u32,
    level: i32,
    xoffset: i32,
    x: i32,
    y: i32,
    w: i32,
) {
    current(|c, s| {
        if c.image_target_matches(Named(name), pixels::LINE) {
            c.copy_sub_image(s, Named(name), level, [xoffset, 0], [x, y], [w, 1])
        }
    })
}

pub(super) unsafe extern "system" fn glCopyTextureSubImage2D(
    name: u32,
    level: i32,
    xoffset: i32,
    yoffset: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) {
    current(|c, s| {
        if c.image_target_matches(Named(name), pixels::PLANE) {
            c.copy_sub_image(s, Named(name), level, [xoffset, yoffset], [x, y], [w, h])
        }
    })
}

pub(super) unsafe extern "system" fn glTextureSubImage1D(
    name: u32,
    level: i32,
    x: i32,
    w: i32,
    format: u32,
    kind: u32,
    data: *const u8,
) {
    current(|c, _| unsafe {
        pixels::upload(
            c,
            pixels::LINE,
            Named(name),
            level,
            [x, 0],
            [w, 1],
            format,
            kind,
            data,
        )
    })
}

pub(super) unsafe extern "system" fn glTextureSubImage2D(
    name: u32,
    level: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    format: u32,
    kind: u32,
    data: *const u8,
) {
    current(|c, _| unsafe {
        pixels::upload(
            c,
            pixels::PLANE,
            Named(name),
            level,
            [x, y],
            [w, h],
            format,
            kind,
            data,
        )
    })
}

pub(super) unsafe extern "system" fn glCompressedTextureSubImage2D(
    name: u32,
    level: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    format: u32,
    bytes: i32,
    data: *const u8,
) {
    current(|c, _| unsafe {
        super::compressed_upload(c, Named(name), level, [x, y], [w, h], format, bytes, data)
    })
}

pub(super) unsafe extern "system" fn glGetTextureImage(
    name: u32,
    level: i32,
    format: u32,
    kind: u32,
    capacity: i32,
    out: *mut u8,
) {
    unsafe { pixels::get_texture(Named(name), level, None, format, kind, Some(capacity), out) }
}

pub(super) unsafe extern "system" fn glGetTextureSubImage(
    name: u32,
    level: i32,
    x: i32,
    y: i32,
    z: i32,
    w: i32,
    h: i32,
    d: i32,
    format: u32,
    kind: u32,
    capacity: i32,
    out: *mut u8,
) {
    unsafe {
        pixels::get_texture(
            Named(name),
            level,
            Some(([x, y, z], [w, h, d])),
            format,
            kind,
            Some(capacity),
            out,
        )
    }
}

pub(super) unsafe extern "system" fn glGetCompressedTextureImage(
    name: u32,
    level: i32,
    capacity: i32,
    out: *mut u8,
) {
    unsafe { super::get_compressed(Named(name), level, None, Some(capacity), out) }
}

pub(super) unsafe extern "system" fn glGetCompressedTextureSubImage(
    name: u32,
    level: i32,
    x: i32,
    y: i32,
    z: i32,
    w: i32,
    h: i32,
    d: i32,
    capacity: i32,
    out: *mut u8,
) {
    unsafe {
        super::get_compressed(
            Named(name),
            level,
            Some(([x, y, z], [w, h, d])),
            Some(capacity),
            out,
        )
    }
}

fn set(name: u32, key: u32, value: SamplerValue) {
    current(|c, _| c.set_texture_value(Named(name), key, value))
}

pub(super) unsafe extern "system" fn glTextureParameteri(name: u32, key: u32, value: i32) {
    set(name, key, SamplerValue::Integer(value))
}

pub(super) unsafe extern "system" fn glTextureParameterf(name: u32, key: u32, value: f32) {
    set(name, key, SamplerValue::Number(value))
}

macro_rules! vector {
    ($entry:ident,$ty:ty,$scalar:ident,$color:ident) => {
        pub(super) unsafe extern "system" fn $entry(name: u32, key: u32, input: *const $ty) {
            if input.is_null() {
                return invalid();
            }
            // SAFETY: the caller supplies four values for the border color
            // and one value for each supported scalar property.
            let value = unsafe {
                if key == 0x1004 {
                    SamplerValue::$color(input.cast::<[$ty; 4]>().read_unaligned())
                } else {
                    SamplerValue::$scalar(input.read_unaligned() as _)
                }
            };
            set(name, key, value)
        }
    };
}
vector!(glTextureParameteriv, i32, Integer, normalized);
vector!(glTextureParameterfv, f32, Number, Color);
vector!(glTextureParameterIiv, i32, Integer, Signed);
vector!(glTextureParameterIuiv, u32, Integer, Unsigned);

macro_rules! query {
    ($entry:ident,$ty:ty,$convert:ident) => {
        pub(super) unsafe extern "system" fn $entry(name: u32, key: u32, out: *mut $ty) {
            if out.is_null() {
                return invalid();
            }
            current(|c, _| {
                if let Some(value) = c.texture_value(Named(name), key) {
                    let count = if key == 0x1004 { 4 } else { 1 };
                    for (i, v) in value.$convert().into_iter().take(count).enumerate() {
                        // SAFETY: the caller supplies space for this property.
                        unsafe { out.add(i).write_unaligned(v as $ty) }
                    }
                }
            })
        }
    };
}
query!(glGetTextureParameteriv, i32, integers);
query!(glGetTextureParameterfv, f32, floats);
query!(glGetTextureParameterIiv, i32, integers);
query!(glGetTextureParameterIuiv, u32, integers);

macro_rules! level_query {
    ($entry:ident,$ty:ty) => {
        pub(super) unsafe extern "system" fn $entry(
            name: u32,
            level: i32,
            key: u32,
            out: *mut $ty,
        ) {
            if out.is_null() {
                return invalid();
            }
            current(|c, _| {
                if let Some(v) = c.texture_level(Named(name), level, key) {
                    // SAFETY: all supported level properties are scalars.
                    unsafe { out.write_unaligned(v as $ty) }
                }
            })
        }
    };
}
level_query!(glGetTextureLevelParameteriv, i32);
level_query!(glGetTextureLevelParameterfv, f32);
