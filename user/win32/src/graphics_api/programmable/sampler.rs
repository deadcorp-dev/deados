//! GL_ARB_sampler_objects. Copy input values at the call boundary so
//! display lists never retain application pointers.
use super::super::gl::command;
use super::{current, invalid};
use deados_softgl::{Command, Fixed, SamplerValue};

// Both calls return fully initialized sampler state in this provider.
pub(super) use glGenSamplers as glCreateSamplers;

pub(super) unsafe extern "system" fn glGenSamplers(n: i32, out: *mut u32) {
    if n as usize > isize::MAX as usize / 4 || (n != 0 && out.is_null()) {
        return invalid();
    }
    current(|c, _| {
        // SAFETY: the caller supplies n writable names.
        c.gen_samplers(n as usize, |i, id| unsafe {
            out.add(i).write_unaligned(id)
        })
    })
}

pub(super) unsafe extern "system" fn glDeleteSamplers(n: i32, names: *const u32) {
    if n as usize > isize::MAX as usize / 4 || (n != 0 && names.is_null()) {
        return invalid();
    }
    current(|c, _| {
        if c.outside() {
            for i in 0..n as usize {
                // SAFETY: the caller supplies n readable names.
                c.delete_sampler(unsafe { names.add(i).read_unaligned() });
            }
        }
    })
}

pub(super) unsafe extern "system" fn glIsSampler(name: u32) -> u8 {
    current(|c, _| c.is_sampler(name) as u8)
}

pub(super) unsafe extern "system" fn glBindSampler(unit: u32, name: u32) {
    command(Command::Fixed(Fixed::BindSampler(unit, name)))
}

pub(super) unsafe extern "system" fn glBindSamplers(first: u32, count: i32, names: *const u32) {
    current(|c, _| {
        c.bind_samplers(first, count, |i| {
            if names.is_null() {
                0
            } else {
                // SAFETY: the caller supplies count names. The unit range
                // is checked before any element is read.
                unsafe { names.add(i).read_unaligned() }
            }
        })
    })
}

fn set(name: u32, key: u32, value: SamplerValue) {
    command(Command::Fixed(Fixed::SamplerParameter(name, key, value)))
}

pub(super) unsafe extern "system" fn glSamplerParameteri(name: u32, key: u32, value: i32) {
    set(name, key, SamplerValue::Integer(value))
}

pub(super) unsafe extern "system" fn glSamplerParameterf(name: u32, key: u32, value: f32) {
    set(name, key, SamplerValue::Number(value))
}

macro_rules! vector {
    ($entry:ident, $ty:ty, $color:ident) => {
        pub(super) unsafe extern "system" fn $entry(name: u32, key: u32, input: *const $ty) {
            if input.is_null() {
                return invalid();
            }
            // SAFETY: only GL_TEXTURE_BORDER_COLOR takes four components.
            let param = unsafe {
                if key == 0x1004 {
                    SamplerValue::$color(input.cast::<[$ty; 4]>().read_unaligned())
                } else {
                    SamplerValue::Number(input.read_unaligned() as f32)
                }
            };
            set(name, key, param)
        }
    };
}

vector!(glSamplerParameteriv, i32, normalized);
vector!(glSamplerParameterfv, f32, Color);
vector!(glSamplerParameterIiv, i32, Signed);
vector!(glSamplerParameterIuiv, u32, Unsigned);

macro_rules! query {
    ($entry:ident, $ty:ty, $convert:ident) => {
        pub(super) unsafe extern "system" fn $entry(name: u32, key: u32, out: *mut $ty) {
            if out.is_null() {
                return invalid();
            }
            current(|c, _| {
                if let Some(value) = c.sampler_value(name, key) {
                    let count = if key == 0x1004 { 4 } else { 1 };
                    for (i, v) in value.$convert().into_iter().take(count).enumerate() {
                        // SAFETY: the caller supplies room for this property.
                        unsafe { out.add(i).write_unaligned(v as $ty) }
                    }
                }
            })
        }
    };
}

query!(glGetSamplerParameteriv, i32, integers);
query!(glGetSamplerParameterfv, f32, floats);
query!(glGetSamplerParameterIiv, i32, integers);
query!(glGetSamplerParameterIuiv, u32, integers);
