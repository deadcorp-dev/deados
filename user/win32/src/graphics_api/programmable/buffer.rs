//! WGL buffer entry points. All client transfers are synchronous. The
//! application supplies the readable or writable range specified by the
//! call. Validate the server range and permissions before touching it.
use super::{current, invalid, ptr};
use deados_softgl::BufferTarget;

pub(super) unsafe extern "system" fn glCreateBuffers(n: i32, out: *mut u32) {
    if out.is_null() && n > 0 {
        return invalid();
    }
    current(|c, _| c.create_buffers(n, |i, id| unsafe { out.add(i).write_unaligned(id) }))
}
pub(super) unsafe extern "system" fn glGenBuffers(n: i32, out: *mut u32) {
    if out.is_null() && n > 0 {
        return invalid();
    }
    current(|c, _| c.gen_buffers(n, |i, id| unsafe { out.add(i).write_unaligned(id) }))
}
pub(super) unsafe extern "system" fn glDeleteBuffers(n: i32, ids: *const u32) {
    if n < 0 || ids.is_null() && n > 0 {
        return invalid();
    }
    current(|c, _| {
        for i in 0..n as usize {
            c.delete_buffer(unsafe { ids.add(i).read_unaligned() })
        }
    })
}
pub(super) unsafe extern "system" fn glBindBuffer(target: u32, id: u32) {
    current(|c, _| c.bind_buffer(target, id))
}
pub(super) unsafe extern "system" fn glIsBuffer(id: u32) -> u8 {
    current(|c, _| c.is_buffer(id) as u8)
}

// Bound and direct-state-access calls have identical trailing parameters.
// Resolving a name does not disturb the current binding or active VAO.
macro_rules! buffer_calls {
    ($bound:ident, $named:ident, |$target:ident $(, $arg:ident: $ty:ty)*| $(-> $ret:ty)? $body:block) => {
        pub(super) unsafe extern "system" fn $bound(id:u32, $($arg:$ty),*) $(-> $ret)? {
            let $target = BufferTarget::Bound(id);
            $body
        }
        pub(super) unsafe extern "system" fn $named(id:u32, $($arg:$ty),*) $(-> $ret)? {
            let $target = BufferTarget::Named(id);
            $body
        }
    };
}

buffer_calls!(
    glBufferData,
    glNamedBufferData,
    |target, size: isize, data: *const u8, usage: u32| {
        current(|c, _| {
            c.buffer_data(target, size, usage, |dst| {
                if !data.is_null() && !dst.is_empty() {
                    unsafe { ptr::copy_nonoverlapping(data, dst.as_mut_ptr(), dst.len()) }
                }
            })
        })
    }
);
buffer_calls!(
    glBufferStorage,
    glNamedBufferStorage,
    |target, size: isize, data: *const u8, flags: u32| {
        current(|c, _| {
            c.buffer_storage(target, size, flags, |dst| {
                if !data.is_null() {
                    unsafe { ptr::copy_nonoverlapping(data, dst.as_mut_ptr(), dst.len()) }
                }
            })
        })
    }
);
buffer_calls!(
    glBufferSubData,
    glNamedBufferSubData,
    |target, start: isize, size: isize, data: *const u8| {
        if size > 0 && data.is_null() {
            return invalid();
        }
        current(|c, _| {
            c.buffer_sub_data(target, start, size, |dst| {
                if !dst.is_empty() {
                    unsafe { ptr::copy_nonoverlapping(data, dst.as_mut_ptr(), dst.len()) }
                }
            })
        })
    }
);
buffer_calls!(
    glGetBufferSubData,
    glGetNamedBufferSubData,
    |target, start: isize, size: isize, out: *mut u8| {
        if size > 0 && out.is_null() {
            return invalid();
        }
        current(|c, _| {
            c.get_buffer_sub_data(target, start, size, |src| {
                if !src.is_empty() {
                    unsafe { ptr::copy_nonoverlapping(src.as_ptr(), out, src.len()) }
                }
            })
        })
    }
);
buffer_calls!(glMapBuffer, glMapNamedBuffer, |target,
                                              access: u32|
 -> *mut u8 {
    current(|c, _| c.map_buffer(target, access))
});
buffer_calls!(glMapBufferRange, glMapNamedBufferRange, |target,
                                                        offset: isize,
                                                        length: isize,
                                                        flags: u32|
 -> *mut u8 {
    current(|c, _| c.map_buffer_range(target, offset, length, flags))
});
buffer_calls!(
    glFlushMappedBufferRange,
    glFlushMappedNamedBufferRange,
    |target, offset: isize, length: isize| {
        current(|c, _| c.flush_mapped_buffer_range(target, offset, length))
    }
);
buffer_calls!(glUnmapBuffer, glUnmapNamedBuffer, |target| -> u8 {
    current(|c, _| c.unmap_buffer(target) as u8)
});
buffer_calls!(
    glGetBufferPointerv,
    glGetNamedBufferPointerv,
    |target, name: u32, out: *mut *mut u8| {
        if out.is_null() {
            return invalid();
        }
        current(|c, _| {
            if let Some(p) = c.buffer_pointer(target, name) {
                unsafe { out.write_unaligned(p) }
            }
        })
    }
);
buffer_calls!(
    glGetBufferParameteriv,
    glGetNamedBufferParameteriv,
    |target, name: u32, out: *mut i32| {
        if out.is_null() {
            return invalid();
        }
        current(|c, _| {
            if let Some(n) = c.buffer_parameter(target, name) {
                unsafe { out.write_unaligned(n) }
            }
        })
    }
);
buffer_calls!(
    glGetBufferParameteri64v,
    glGetNamedBufferParameteri64v,
    |target, name: u32, out: *mut i64| {
        if out.is_null() {
            return invalid();
        }
        current(|c, _| {
            if let Some(n) = c.buffer_parameter64(target, name) {
                unsafe { out.write_unaligned(n) }
            }
        })
    }
);

pub(super) unsafe extern "system" fn glCopyBufferSubData(
    read: u32,
    write: u32,
    src: isize,
    dst: isize,
    n: isize,
) {
    current(|c, _| c.copy_buffer_sub_data(read, write, src, dst, n))
}

pub(super) unsafe extern "system" fn glCopyNamedBufferSubData(
    read: u32,
    write: u32,
    src: isize,
    dst: isize,
    n: isize,
) {
    current(|c, _| {
        c.copy_buffer_sub_data(
            BufferTarget::Named(read),
            BufferTarget::Named(write),
            src,
            dst,
            n,
        )
    })
}

pub(super) unsafe extern "system" fn glMemoryBarrier(flags: u32) {
    current(|c, _| c.memory_barrier(flags))
}
