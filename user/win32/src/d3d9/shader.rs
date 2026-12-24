//! IDirect3DVertexShader9 and IDirect3DPixelShader9. Code is immutable after validation. Constants
//! set through the device are separate from local DEF instructions.
mod program;
use super::child::{Child, Interface};
use super::*;
pub(super) use program::{
    Modulation, PixelConstants, Program, Read, Semantic, Tint, VertexConstants, linked,
};

pub(super) type Shader<const VERTEX: bool> = Child<Program<VERTEX>>;

impl<const VERTEX: bool> Interface for Program<VERTEX> {
    const IID: Guid = if VERTEX {
        crate::guid(0xefc5557e_6265_4613_8a94_43857889eb36)
    } else {
        crate::guid(0x6d3bdbdc_5b02_4415_b852_ce5e8bccb289)
    };
    fn methods() -> &'static [Method] {
        if VERTEX { &VERTEX_TABLE } else { &PIXEL_TABLE }
    }
}

static VERTEX_TABLE: [Method; 5] = [
    Method(Shader::<true>::query as _),
    Method(Shader::<true>::add as _),
    Method(Shader::<true>::release as _),
    Method(Shader::<true>::get_device as _),
    Method(function::<true> as _),
];
static PIXEL_TABLE: [Method; 5] = [
    Method(Shader::<false>::query as _),
    Method(Shader::<false>::add as _),
    Method(Shader::<false>::release as _),
    Method(Shader::<false>::get_device as _),
    Method(function::<false> as _),
];

unsafe extern "system" fn function<const VERTEX: bool>(
    this: *mut Shader<VERTEX>,
    data: *mut u8,
    size: *mut u32,
) -> i32 {
    if size.is_null() {
        return INVALID;
    }
    unsafe {
        let words = &(*this).value.words;
        let bytes = words.len() * 4;
        if !data.is_null() {
            if (size.read_unaligned() as usize) < bytes {
                return INVALID;
            }
            ptr::copy_nonoverlapping(words.as_ptr().cast::<u8>(), data, bytes);
        }
        size.write_unaligned(bytes as u32);
    }
    OK
}

pub(super) unsafe extern "system" fn create<const VERTEX: bool>(
    device: *mut Device,
    code: *const u32,
    out: *mut *mut Shader<VERTEX>,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if code.is_null() {
            return INVALID;
        }
        // This API takes no size. The caller supplies readable instruction
        // spans through D3DSIO_END. The decoder also caps total token count.
        let tokens = (0..).map(|i| code.add(i).read_unaligned());
        let program = match Program::<VERTEX>::compile(tokens) {
            Ok(p) => p,
            Err(program::Error::Invalid) => return INVALID,
            Err(program::Error::Memory) => return MEMORY,
        };
        match Shader::<VERTEX>::create(device, program, false) {
            Ok(shader) => {
                out.write(shader);
                OK
            }
            Err(e) => e,
        }
    }
}

pub(super) unsafe extern "system" fn set_vertex(
    device: *mut Device,
    shader: *mut Shader<true>,
) -> i32 {
    unsafe {
        let _guard = device::lock(device);
        Shader::replace(device, &mut (*device).vertex_shader, shader)
    }
}

pub(super) unsafe extern "system" fn get_vertex(
    device: *mut Device,
    out: *mut *mut Shader<true>,
) -> i32 {
    unsafe {
        let _guard = device::lock(device);
        Shader::get((*device).vertex_shader, out)
    }
}

pub(super) unsafe extern "system" fn set_pixel(
    device: *mut Device,
    shader: *mut Shader<false>,
) -> i32 {
    unsafe {
        let _guard = device::lock(device);
        Shader::replace(device, &mut (*device).shader, shader)
    }
}

pub(super) unsafe extern "system" fn get_pixel(
    device: *mut Device,
    out: *mut *mut Shader<false>,
) -> i32 {
    unsafe {
        let _guard = device::lock(device);
        Shader::get((*device).shader, out)
    }
}

pub(super) const FLOAT: u8 = 0;
pub(super) const INTEGER: u8 = 1;
pub(super) const BOOLEAN: u8 = 2;

// All six register files use DWORD-aligned arguments. The count is in
// registers, with one BOOL or four numeric components per register.
pub(super) unsafe extern "system" fn constants<
    const VERTEX: bool,
    const SET: bool,
    const KIND: u8,
>(
    device: *mut Device,
    first: u32,
    data: *mut u32,
    count: u32,
) -> i32 {
    let limit = if KIND == FLOAT {
        Program::<VERTEX>::LIMIT as u32
    } else {
        16
    };
    if first > limit || count > limit - first || data.is_null() {
        return INVALID;
    }
    // SAFETY: the caller supplies count registers. The range was checked
    // against this stage and file before taking a pointer into device state.
    unsafe {
        let _guard = device::lock(device);
        let (base, stride) = if VERTEX {
            bank::<_, KIND>(&mut (*device).state.vertex_constants)
        } else {
            bank::<_, KIND>(&mut (*device).state.constants)
        };
        let local = base.add(first as usize * stride);
        let words = count as usize * stride;
        if SET {
            ptr::copy_nonoverlapping(data, local, words);
        } else {
            ptr::copy_nonoverlapping(local, data, words);
        }
    }
    OK
}

fn bank<const N: usize, const KIND: u8>(c: &mut program::Constants<N>) -> (*mut u32, usize) {
    match KIND {
        FLOAT => (c.float.as_mut_ptr().cast(), 4),
        INTEGER => (c.integer.as_mut_ptr().cast(), 4),
        BOOLEAN => (c.boolean.as_mut_ptr().cast(), 1),
        _ => unreachable!(),
    }
}
