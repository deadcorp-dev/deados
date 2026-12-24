//! IDirect3DDevice3::Begin and BeginIndexed. A Vertex call supplies one
//! packed record. The indexed form borrows the caller's array through End.
use super::*;
use crate::d3d9::legacy::VertexLayout;
use alloc::vec::Vec;
use core::mem::MaybeUninit;

pub(in crate::ddraw::seven::three) struct Batch {
    kind: u32,
    layout: VertexLayout,
    flags: u32,
    input: Input,
}

enum Input {
    Vertices(Vec<MaybeUninit<u8>>),
    Indexed {
        base: *const u8,
        count: u32,
        indices: Vec<u16>,
    },
}

unsafe fn start(p: *mut HalDevice, kind: u32, fvf: u32, flags: u32, input: Input) -> i32 {
    if flags & !0x1d != 0 {
        return UNSUPPORTED;
    }
    if !(1..=6).contains(&kind) {
        return dd(736);
    }
    let Some(layout) = VertexLayout::new(fvf) else {
        return dd(2048);
    };
    unsafe {
        let _guard = (*(*p).target).guard();
        (*p).batch = Some(Batch {
            kind,
            layout,
            flags,
            input,
        });
    }
    0
}

pub(super) unsafe extern "system" fn begin_primitive(
    p: *mut HalDevice,
    kind: u32,
    fvf: u32,
    flags: u32,
) -> i32 {
    unsafe { start(p, kind, fvf, flags, Input::Vertices(Vec::new())) }
}

pub(super) unsafe extern "system" fn begin_indexed(
    p: *mut HalDevice,
    kind: u32,
    fvf: u32,
    base: *const u8,
    count: u32,
    flags: u32,
) -> i32 {
    if base.is_null() || count == 0 {
        return INVALID;
    }
    if count > 65535 {
        return dd(2085);
    }
    unsafe {
        start(
            p,
            kind,
            fvf,
            flags,
            Input::Indexed {
                base,
                count,
                indices: Vec::new(),
            },
        )
    }
}

pub(super) unsafe extern "system" fn vertex(p: *mut HalDevice, data: *const u8) -> i32 {
    if data.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = (*(*p).target).guard();
        let Some(Batch {
            layout,
            input: Input::Vertices(bytes),
            ..
        }) = &mut (*p).batch
        else {
            return INVALID;
        };
        let stride = layout.stride();
        if bytes.len() / stride >= 65535 {
            return dd(2085);
        }
        if bytes.try_reserve(stride).is_err() {
            return MEMORY;
        }
        // The FVF determines the caller's record size. Its reserved fields
        // may be uninitialized, so preserve the bytes without reading them.
        let len = bytes.len();
        ptr::copy_nonoverlapping(data.cast(), bytes.as_mut_ptr().add(len), stride);
        bytes.set_len(len + stride);
    }
    0
}

pub(super) unsafe extern "system" fn index(p: *mut HalDevice, i: u16) -> i32 {
    unsafe {
        let _guard = (*(*p).target).guard();
        let Some(Batch {
            input: Input::Indexed { count, indices, .. },
            ..
        }) = &mut (*p).batch
        else {
            return INVALID;
        };
        if u32::from(i) >= *count {
            return INVALID;
        }
        if indices.try_reserve(1).is_err() {
            return MEMORY;
        }
        indices.push(i);
    }
    0
}

pub(super) unsafe extern "system" fn end_primitive(p: *mut HalDevice, flags: u32) -> i32 {
    // The caller can free the indexed source as soon as End returns,
    // including after a busy texture or target prevents submission.
    let batch = unsafe {
        let _guard = (*(*p).target).guard();
        (*p).batch.take()
    };
    let Some(batch) = batch else {
        return INVALID;
    };
    if flags & !0x1d != 0 {
        return UNSUPPORTED;
    }
    unsafe {
        buffer::submit(p, ptr::null_mut(), |r| {
            let (base, count, indices, n) = match &batch.input {
                Input::Vertices(bytes) => {
                    let count = (bytes.len() / batch.layout.stride()) as u32;
                    (bytes.as_ptr().cast(), count, ptr::null(), count)
                }
                Input::Indexed {
                    base,
                    count,
                    indices,
                } => (*base, *count, indices.as_ptr(), indices.len() as u32),
            };
            if n == 0 {
                return INVALID;
            }
            r.draw_input(
                batch.kind,
                batch.layout.packed(base, count),
                indices,
                n,
                batch.flags | flags,
            )
        })
    }
}
