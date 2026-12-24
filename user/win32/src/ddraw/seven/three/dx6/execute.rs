//! IDirect3D exposes its HAL by querying an original DirectDraw surface.
//! That surface owns the device until the shared final Release.
use super::*;
use dx5::{create_material1, formats2};
use viewport::{View, create_original};

mod commands;
mod matrices;
mod storage;
pub(in crate::ddraw::seven::three) use matrices::Matrices;
use matrices::{
    create as create_matrix, delete as delete_matrix, get as get_matrix, set as set_matrix,
};
use storage::{create_buffer, execute};

pub(in crate::ddraw) const D3D: [u8; 16] = guid(0x3bba0080_2421_11cf_a31a_00aa00b93356);
const DEVICE: [u8; 16] = guid(0x64108800_957d_11d0_89ab_00a0c9054129);

interface!(d3d, false);
unsafe extern "system" fn create_light1(
    this: *mut *const Method,
    out: *mut *mut light::Object,
    outer: Handle,
) -> i32 {
    unsafe { light::create(parent(this), out, outer) }
}

pub(in crate::ddraw) static ONE_TABLE: [Method; 9] = table!(
    query_interface,
    retain,
    drop_interface,
    no2,
    enumerate,
    create_light1,
    create_material1,
    create_original,
    no3
);
pub(in crate::ddraw::seven::three) static DEVICE_TABLE: [Method; 22] = table!(
    query_device,
    retain_device,
    release_device,
    no4,
    get_caps,
    no3,
    create_buffer,
    no2,
    execute,
    add_viewport,
    delete_viewport,
    next_viewport,
    no5,
    no3,
    formats2,
    create_matrix,
    set_matrix,
    get_matrix,
    delete_matrix,
    begin,
    end,
    get_api
);

pub(super) unsafe fn parent(this: *mut *const Method) -> *mut Device {
    unsafe { owner(this) }
}
unsafe extern "system" fn enumerate(_: Handle, cb: Option<EnumDevice3>, ctx: Handle) -> i32 {
    unsafe { enumerate_caps(cb, ctx, offset_of!(DeviceDesc, min_width) as u32) }
}
unsafe extern "system" fn query_device(
    device: *mut HalDevice,
    iid: *const [u8; 16],
    out: *mut *mut Surface,
) -> i32 {
    if iid.is_null() || out.is_null() {
        return INVALID;
    }
    unsafe {
        // This HAL is selected by its device-class GUID. The Windows
        // device rejects IID_IDirect3DDevice and identifies as its target.
        if iid.read_unaligned() == DEVICE {
            out.write(ptr::null_mut());
            return INVALID;
        }
        surface::identify((*device).target, iid, out)
    }
}
unsafe extern "system" fn retain_device(device: *mut HalDevice) -> u32 {
    unsafe { surface::retain((*device).target) }
}
unsafe extern "system" fn release_device(device: *mut HalDevice) -> u32 {
    unsafe { drop_surface((*device).target) }
}
unsafe extern "system" fn get_api(device: *mut HalDevice, out: *mut *mut Device) -> i32 {
    unsafe { query((*(*device).target).owner, &D3D, out) }
}
