use super::{current, invalid};
use core::{ffi::c_void, ptr};

type GlSync = *mut c_void;

pub(super) unsafe extern "system" fn glFenceSync(condition: u32, flags: u32) -> GlSync {
    ptr::without_provenance_mut(current(|c, _| {
        c.fence_sync_with(
            condition,
            flags,
            crate::graphics_api::coverage::capture_fence,
        )
    }))
}

pub(super) unsafe extern "system" fn glIsSync(sync: GlSync) -> u8 {
    current(|c, _| c.is_sync(sync.addr()) as u8)
}

pub(super) unsafe extern "system" fn glDeleteSync(sync: GlSync) {
    current(|c, _| c.delete_sync(sync.addr()))
}

pub(super) unsafe extern "system" fn glClientWaitSync(
    sync: GlSync,
    flags: u32,
    timeout: u64,
) -> u32 {
    current(|c, _| c.client_wait_sync(sync.addr(), flags, timeout))
}

pub(super) unsafe extern "system" fn glWaitSync(sync: GlSync, flags: u32, timeout: u64) {
    current(|c, _| c.wait_sync(sync.addr(), flags, timeout))
}

pub(super) unsafe extern "system" fn glGetSynciv(
    sync: GlSync,
    property: u32,
    size: i32,
    length: *mut i32,
    values: *mut i32,
) {
    if size > 0 && values.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(value) = c.sync_value(sync.addr(), property, size) {
            // Only a successful query may change either output. All sync
            // properties contain one GLint, even with a larger buffer.
            unsafe {
                if size > 0 {
                    values.write_unaligned(value);
                }
                if !length.is_null() {
                    length.write_unaligned(i32::from(size > 0));
                }
            }
        }
    })
}

pub(super) unsafe extern "system" fn glGetInteger64v(name: u32, out: *mut i64) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some((values, count)) = c.integer64_values(name) {
            for (i, &v) in values[..count].iter().enumerate() {
                unsafe { out.add(i).write_unaligned(v) }
            }
        }
    })
}
