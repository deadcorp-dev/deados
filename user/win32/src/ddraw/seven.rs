//! DirectDraw 4 and 7 and their versioned 3D interfaces share the original IUnknown.
use super::*;
use core::mem::offset_of;
use deados_bindings::ddraw::SurfaceDesc2;

mod clipper;
mod depth;
mod surface;
#[cfg(target_arch = "x86")]
pub(super) use three::{
    D3D_TABLE,
    dx6::{
        D3D3, THREE_TABLE,
        execute::{D3D, ONE_TABLE},
    },
};

pub(super) const DRAW4: [u8; 16] = guid(0x9c59509a_39bd_11d1_8c4a_00c04fd930c5);

pub(super) const DRAW7: [u8; 16] = guid(0x15e65ec0_3b9c_11d2_b92f_00609797ea5b);
#[cfg(target_arch = "x86")]
pub(super) const D3D7: [u8; 16] = guid(0xf5049e77_4861_11d2_a407_00a0c90629a8);

unsafe extern "system" fn no6(_: usize, _: usize, _: usize, _: usize, _: usize, _: usize) -> i32 {
    UNSUPPORTED
}

// Each embedded interface points at its own vtable. Only the controlling
// IUnknown is at the start of the allocation.
macro_rules! interface {
    ($field:ident, $v4:literal) => {
        unsafe fn owner(this: *mut *const Method) -> *mut Device {
            unsafe { this.byte_sub(offset_of!(Device, $field)).cast() }
        }
        fn is_four(_: *mut *const Method) -> bool {
            $v4
        }
        interface!();
    };
    () => {
        unsafe extern "system" fn query_interface(
            this: *mut *const Method,
            iid: *const [u8; 16],
            out: *mut *mut Device,
        ) -> i32 {
            unsafe { query(owner(this), iid, out) }
        }
        unsafe extern "system" fn retain(this: *mut *const Method) -> u32 {
            unsafe { add_ref(owner(this), is_four(this)) }
        }
        unsafe extern "system" fn drop_interface(this: *mut *const Method) -> u32 {
            unsafe { drop_ref(owner(this), is_four(this)) }
        }
    };
}
// Both draw interfaces have the same slots through GetDeviceIdentifier,
// which is unsupported here. Their distinct tables identify the parent
// field and the version of the surface returned by CreateSurface.
unsafe fn is_four(this: *mut *const Method) -> bool {
    unsafe { *this == FOUR_TABLE.as_ptr() }
}
unsafe fn owner(this: *mut *const Method) -> *mut Device {
    let offset = if unsafe { is_four(this) } {
        offset_of!(Device, draw4)
    } else {
        offset_of!(Device, draw7)
    };
    unsafe { this.byte_sub(offset).cast() }
}
interface!();
#[cfg(target_arch = "x86")]
mod three;
pub(super) use clipper::create_clipper;
pub(super) use surface::create_original;
use surface::create_surface;
#[cfg(target_arch = "x86")]
pub(super) use three::dx6::dx5::{D3D2, Handles, TWO_TABLE};

pub(super) static DRAW_TABLE: [Method; 30] = draw_table();
pub(super) static FOUR_TABLE: [Method; 30] = draw_table();

const fn draw_table() -> [Method; 30] {
    table!(
        query_interface,
        retain,
        drop_interface,
        no1,
        create_clipper,
        no5,
        create_surface,
        no3,
        no5,
        no5,
        no1,
        no3,
        get_mode,
        no3,
        no2,
        no2,
        no2,
        no2,
        no2,
        no1,
        set_level,
        no6,
        no3,
        no4,
        no3,
        no1,
        test_level,
        no3,
        no4,
        no3
    )
}

unsafe extern "system" fn set_level(this: *mut *const Method, window: Handle, flags: u32) -> i32 {
    if flags != 8 {
        return UNSUPPORTED;
    }
    unsafe { cooperative(owner(this), window, flags) }
}
unsafe extern "system" fn test_level(this: *mut *const Method) -> i32 {
    if unsafe { (*owner(this)).exclusive.load(Ordering::Acquire) } {
        UNSUPPORTED
    } else {
        0
    }
}
unsafe extern "system" fn get_mode(this: *mut *const Method, out: *mut SurfaceDesc2) -> i32 {
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<SurfaceDesc2>() {
        return INVALID;
    }
    let mode = unsafe { display(&*owner(this)) };
    unsafe {
        out.write(SurfaceDesc2 {
            size: size_of::<SurfaceDesc2>() as u32,
            flags: mode.flags,
            height: mode.height,
            width: mode.width,
            pitch: mode.pitch,
            refresh: mode.refresh,
            format: mode.format,
            ..Default::default()
        })
    };
    0
}
