//! OpenGL 4.3 separate attribute formats, multi-bind and named arrays.
//! None selects the current VAO. Some(0) selects the compatibility
//! default VAO without touching the current bindings.
use super::super::gl::command;
use super::{current, invalid};
use deados_softgl::{Command, VertexInput};

pub(super) unsafe extern "system" fn glCreateVertexArrays(count: i32, out: *mut u32) {
    if count < 0 || count as usize > isize::MAX as usize / 4 || (count != 0 && out.is_null()) {
        return invalid();
    }
    current(|c, _| {
        c.create_vertex_arrays(count, |i, name| unsafe { out.add(i).write_unaligned(name) })
    })
}
pub(super) unsafe extern "system" fn glVertexArrayElementBuffer(vao: u32, buffer: u32) {
    current(|c, _| c.vertex_array_element(vao, buffer))
}
pub(super) unsafe extern "system" fn glEnableVertexArrayAttrib(vao: u32, index: u32) {
    current(|c, _| c.enable_vertex_attrib(Some(vao), index, true))
}
pub(super) unsafe extern "system" fn glDisableVertexArrayAttrib(vao: u32, index: u32) {
    current(|c, _| c.enable_vertex_attrib(Some(vao), index, false))
}

pub(super) unsafe extern "system" fn glBindVertexBuffer(
    index: u32,
    buffer: u32,
    offset: isize,
    stride: i32,
) {
    current(|c, _| c.vertex_buffer(None, index, buffer, offset, stride))
}
pub(super) unsafe extern "system" fn glVertexArrayVertexBuffer(
    vao: u32,
    index: u32,
    buffer: u32,
    offset: isize,
    stride: i32,
) {
    current(|c, _| c.vertex_buffer(Some(vao), index, buffer, offset, stride))
}
unsafe fn multi(
    vao: Option<u32>,
    first: u32,
    count: i32,
    buffers: *const u32,
    offsets: *const isize,
    strides: *const i32,
) {
    if count > 0 && !buffers.is_null() && (offsets.is_null() || strides.is_null()) {
        return invalid();
    }
    current(|c, _| {
        c.vertex_buffers(vao, first, count, |i| {
            if buffers.is_null() {
                return (0, 0, 16);
            }
            // SAFETY: the provider bounds the binding range before
            // reading these three caller-supplied arrays. Only GLintptr
            // has pointer width on AMD64.
            unsafe {
                (
                    buffers.add(i).read_unaligned(),
                    offsets.add(i).read_unaligned(),
                    strides.add(i).read_unaligned(),
                )
            }
        })
    })
}
pub(super) unsafe extern "system" fn glBindVertexBuffers(
    first: u32,
    count: i32,
    buffers: *const u32,
    offsets: *const isize,
    strides: *const i32,
) {
    unsafe { multi(None, first, count, buffers, offsets, strides) }
}
pub(super) unsafe extern "system" fn glVertexArrayVertexBuffers(
    vao: u32,
    first: u32,
    count: i32,
    buffers: *const u32,
    offsets: *const isize,
    strides: *const i32,
) {
    unsafe { multi(Some(vao), first, count, buffers, offsets, strides) }
}
pub(super) unsafe extern "system" fn glVertexBindingDivisor(index: u32, divisor: u32) {
    current(|c, _| c.vertex_divisor(None, index, divisor))
}
pub(super) unsafe extern "system" fn glVertexArrayBindingDivisor(
    vao: u32,
    index: u32,
    divisor: u32,
) {
    current(|c, _| c.vertex_divisor(Some(vao), index, divisor))
}
pub(super) unsafe extern "system" fn glVertexAttribBinding(index: u32, binding: u32) {
    current(|c, _| c.vertex_attrib_binding(None, index, binding))
}
pub(super) unsafe extern "system" fn glVertexArrayAttribBinding(
    vao: u32,
    index: u32,
    binding: u32,
) {
    current(|c, _| c.vertex_attrib_binding(Some(vao), index, binding))
}
pub(super) unsafe extern "system" fn glVertexAttribFormat(
    index: u32,
    size: i32,
    kind: u32,
    normalized: u8,
    relative: u32,
) {
    current(|c, _| {
        c.vertex_format(
            None,
            index,
            size,
            kind,
            VertexInput::Float(normalized != 0),
            relative,
        )
    })
}
pub(super) unsafe extern "system" fn glVertexArrayAttribFormat(
    vao: u32,
    index: u32,
    size: i32,
    kind: u32,
    normalized: u8,
    relative: u32,
) {
    current(|c, _| {
        c.vertex_format(
            Some(vao),
            index,
            size,
            kind,
            VertexInput::Float(normalized != 0),
            relative,
        )
    })
}

macro_rules! typed_input {
    ($pointer:ident,$format:ident,$named:ident,$input:expr) => {
        pub(super) unsafe extern "system" fn $pointer(
            index: u32,
            size: i32,
            kind: u32,
            stride: i32,
            ptr: *const u8,
        ) {
            current(|c, _| c.vertex_pointer(index, size, kind, $input, stride, ptr))
        }
        pub(super) unsafe extern "system" fn $format(
            index: u32,
            size: i32,
            kind: u32,
            relative: u32,
        ) {
            current(|c, _| c.vertex_format(None, index, size, kind, $input, relative))
        }
        pub(super) unsafe extern "system" fn $named(
            vao: u32,
            index: u32,
            size: i32,
            kind: u32,
            relative: u32,
        ) {
            current(|c, _| c.vertex_format(Some(vao), index, size, kind, $input, relative))
        }
    };
}
typed_input!(
    glVertexAttribIPointer,
    glVertexAttribIFormat,
    glVertexArrayAttribIFormat,
    VertexInput::Integer
);
typed_input!(
    glVertexAttribLPointer,
    glVertexAttribLFormat,
    glVertexArrayAttribLFormat,
    VertexInput::Long
);

pub(super) unsafe extern "system" fn glGetVertexArrayiv(vao: u32, key: u32, out: *mut i32) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(value) = c.vertex_array_parameter(vao, key) {
            unsafe { out.write_unaligned(value) }
        }
    })
}
pub(super) unsafe extern "system" fn glGetVertexArrayIndexediv(
    vao: u32,
    index: u32,
    key: u32,
    out: *mut i32,
) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(value) = c.named_attrib_parameter(vao, index, key) {
            unsafe { out.write_unaligned(value) }
        }
    })
}
pub(super) unsafe extern "system" fn glGetVertexArrayIndexed64iv(
    vao: u32,
    index: u32,
    key: u32,
    out: *mut i64,
) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(value) = c.vertex_binding_parameter(Some(vao), index, key) {
            unsafe { out.write_unaligned(value) }
        }
    })
}

// Floating generic attributes use the same current state and immediate
// vertex path for all source widths. Only the N forms are normalized.
macro_rules! float_scalars {
    ($ty:ty,$one:ident,$two:ident,$three:ident,$four:ident) => {
        pub(super) unsafe extern "system" fn $one(i: u32, x: $ty) {
            command(Command::Attribute(i, [x as f32, 0., 0., 1.]))
        }
        pub(super) unsafe extern "system" fn $two(i: u32, x: $ty, y: $ty) {
            command(Command::Attribute(i, [x as f32, y as f32, 0., 1.]))
        }
        pub(super) unsafe extern "system" fn $three(i: u32, x: $ty, y: $ty, z: $ty) {
            command(Command::Attribute(i, [x as f32, y as f32, z as f32, 1.]))
        }
        pub(super) unsafe extern "system" fn $four(i: u32, x: $ty, y: $ty, z: $ty, w: $ty) {
            command(Command::Attribute(
                i,
                [x as f32, y as f32, z as f32, w as f32],
            ))
        }
    };
}

macro_rules! float_vector {
    ($name:ident,$ty:ty,$n:literal,$convert:expr) => {
        pub(super) unsafe extern "system" fn $name(index: u32, ptr: *const $ty) {
            if ptr.is_null() {
                return invalid();
            }
            // SAFETY: the caller supplies $n readable components, possibly unaligned.
            let input = unsafe { ptr.cast::<[$ty; $n]>().read_unaligned() };
            let mut values = [0., 0., 0., 1.];
            values[..$n].copy_from_slice(&input.map($convert));
            command(Command::Attribute(index, values))
        }
    };
    ($name:ident,$ty:ty,$n:literal) => {
        float_vector!($name, $ty, $n, |v| v as f32);
    };
}

float_scalars!(
    f32,
    glVertexAttrib1f,
    glVertexAttrib2f,
    glVertexAttrib3f,
    glVertexAttrib4f
);
float_scalars!(
    f64,
    glVertexAttrib1d,
    glVertexAttrib2d,
    glVertexAttrib3d,
    glVertexAttrib4d
);
float_scalars!(
    i16,
    glVertexAttrib1s,
    glVertexAttrib2s,
    glVertexAttrib3s,
    glVertexAttrib4s
);
float_vector!(glVertexAttrib1fv, f32, 1);
float_vector!(glVertexAttrib2fv, f32, 2);
float_vector!(glVertexAttrib3fv, f32, 3);
float_vector!(glVertexAttrib4fv, f32, 4);
float_vector!(glVertexAttrib1dv, f64, 1);
float_vector!(glVertexAttrib2dv, f64, 2);
float_vector!(glVertexAttrib3dv, f64, 3);
float_vector!(glVertexAttrib4dv, f64, 4);
float_vector!(glVertexAttrib1sv, i16, 1);
float_vector!(glVertexAttrib2sv, i16, 2);
float_vector!(glVertexAttrib3sv, i16, 3);
float_vector!(glVertexAttrib4sv, i16, 4);
float_vector!(glVertexAttrib4bv, i8, 4);
float_vector!(glVertexAttrib4iv, i32, 4);
float_vector!(glVertexAttrib4ubv, u8, 4);
float_vector!(glVertexAttrib4usv, u16, 4);
float_vector!(glVertexAttrib4uiv, u32, 4);

// Use the same signed conversion as vertex arrays and current Windows
// contexts. The minimum integer is clamped and zero maps to zero.
float_vector!(glVertexAttrib4Nbv, i8, 4, |v| (v as f32 / i8::MAX as f32)
    .max(-1.));
float_vector!(glVertexAttrib4Nsv, i16, 4, |v| (v as f32 / i16::MAX as f32)
    .max(-1.));
float_vector!(glVertexAttrib4Niv, i32, 4, |v| (v as f32 / i32::MAX as f32)
    .max(-1.));
float_vector!(glVertexAttrib4Nubv, u8, 4, |v| v as f32 / u8::MAX as f32);
float_vector!(glVertexAttrib4Nusv, u16, 4, |v| v as f32 / u16::MAX as f32);
float_vector!(glVertexAttrib4Nuiv, u32, 4, |v| v as f32 / u32::MAX as f32);

pub(super) unsafe extern "system" fn glVertexAttrib4Nub(index: u32, x: u8, y: u8, z: u8, w: u8) {
    // SAFETY: all four bytes remain live through the synchronous copy.
    unsafe { glVertexAttrib4Nubv(index, [x, y, z, w].as_ptr()) }
}

// OpenGL 3.0 pure integer inputs. Only the current value query returns
// four components. Array properties use the same state as the float API.
unsafe fn integer_query(index: u32, key: u32, out: *mut u32) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if key == 0x8626 {
            if let Some(value) = c.current_attrib(index) {
                // SAFETY: the caller supplies space for four GLint or GLuint words.
                unsafe {
                    out.cast::<[u32; 4]>()
                        .write_unaligned(value.map(f32::to_bits))
                }
            }
        } else if let Some(v) = c.attrib_parameter(index, key) {
            unsafe { out.write_unaligned(v as u32) }
        }
    })
}
pub(super) unsafe extern "system" fn glGetVertexAttribIiv(index: u32, key: u32, out: *mut i32) {
    unsafe { integer_query(index, key, out.cast()) }
}
pub(super) unsafe extern "system" fn glGetVertexAttribIuiv(index: u32, key: u32, out: *mut u32) {
    unsafe { integer_query(index, key, out) }
}

macro_rules! vector {
    ($name:ident,$ty:ty,$signed:expr,$n:literal) => {
        pub(super) unsafe extern "system" fn $name(index: u32, ptr: *const $ty) {
            if ptr.is_null() {
                return invalid();
            }
            // SAFETY: the caller supplies exactly $n readable components.
            let values = unsafe { ptr.cast::<[$ty; $n]>().read_unaligned() };
            let mut words = [0, 0, 0, 1];
            for (dst, value) in words.iter_mut().zip(values) {
                *dst = value as u32;
            }
            command(Command::IntegerAttribute(index, words, $signed))
        }
    };
}

macro_rules! scalar {
    ($ty:ty,$signed:expr,$one:ident,$two:ident,$three:ident,$four:ident) => {
        pub(super) unsafe extern "system" fn $one(i: u32, x: $ty) {
            command(Command::IntegerAttribute(i, [x as u32, 0, 0, 1], $signed))
        }
        pub(super) unsafe extern "system" fn $two(i: u32, x: $ty, y: $ty) {
            command(Command::IntegerAttribute(
                i,
                [x as u32, y as u32, 0, 1],
                $signed,
            ))
        }
        pub(super) unsafe extern "system" fn $three(i: u32, x: $ty, y: $ty, z: $ty) {
            command(Command::IntegerAttribute(
                i,
                [x as u32, y as u32, z as u32, 1],
                $signed,
            ))
        }
        pub(super) unsafe extern "system" fn $four(i: u32, x: $ty, y: $ty, z: $ty, w: $ty) {
            command(Command::IntegerAttribute(
                i,
                [x as u32, y as u32, z as u32, w as u32],
                $signed,
            ))
        }
    };
}
scalar!(
    i32,
    true,
    glVertexAttribI1i,
    glVertexAttribI2i,
    glVertexAttribI3i,
    glVertexAttribI4i
);
scalar!(
    u32,
    false,
    glVertexAttribI1ui,
    glVertexAttribI2ui,
    glVertexAttribI3ui,
    glVertexAttribI4ui
);
vector!(glVertexAttribI1iv, i32, true, 1);
vector!(glVertexAttribI2iv, i32, true, 2);
vector!(glVertexAttribI3iv, i32, true, 3);
vector!(glVertexAttribI4iv, i32, true, 4);
vector!(glVertexAttribI1uiv, u32, false, 1);
vector!(glVertexAttribI2uiv, u32, false, 2);
vector!(glVertexAttribI3uiv, u32, false, 3);
vector!(glVertexAttribI4uiv, u32, false, 4);
vector!(glVertexAttribI4bv, i8, true, 4);
vector!(glVertexAttribI4ubv, u8, false, 4);
vector!(glVertexAttribI4sv, i16, true, 4);
vector!(glVertexAttribI4usv, u16, false, 4);
