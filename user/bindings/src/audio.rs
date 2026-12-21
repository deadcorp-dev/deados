//! MMDevice and WASAPI declarations from mmdeviceapi.h, audioclient.h and mmreg.h.
use crate::{ole32::UnknownVtable, rpcrt4::Uuid};
use core::{ffi::c_void, mem::offset_of};

pub const AUDCLNT_STREAMFLAGS_EVENTCALLBACK: u32 = 0x00040000;
pub const AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM: u32 = 0x80000000;
pub const CLSID_ENUMERATOR: Uuid = Uuid {
    data1: 0xbcde0395,
    data2: 0xe52f,
    data3: 0x467c,
    data4: [0x8e, 0x3d, 0xc4, 0x57, 0x92, 0x91, 0x69, 0x2e],
};
pub const IID_ENUMERATOR: Uuid = Uuid {
    data1: 0xa95664d2,
    data2: 0x9614,
    data3: 0x4f35,
    data4: [0xa7, 0x46, 0xde, 0x8d, 0xb6, 0x36, 0x17, 0xe6],
};
pub const IID_COLLECTION: Uuid = Uuid {
    data1: 0x0bd7a1be,
    data2: 0x7a1a,
    data3: 0x44db,
    data4: [0x83, 0x97, 0xcc, 0x53, 0x92, 0x38, 0x7b, 0x5e],
};
pub const IID_DEVICE: Uuid = Uuid {
    data1: 0xd666063f,
    data2: 0x1587,
    data3: 0x4e43,
    data4: [0x81, 0xf1, 0xb9, 0x48, 0xe8, 0x7, 0x36, 0x3f],
};
pub const IID_CLIENT: Uuid = Uuid {
    data1: 0x1cb9ad4c,
    data2: 0xdbfa,
    data3: 0x4c32,
    data4: [0xb1, 0x78, 0xc2, 0xf5, 0x68, 0xa7, 0x3, 0xb2],
};
pub const AUDIOCLOCK_CHARACTERISTIC_FIXED_FREQ: u32 = 1;
pub const IID_CLOCK: Uuid = Uuid {
    data1: 0xcd63314f,
    data2: 0x3fba,
    data3: 0x4a1b,
    data4: [0x81, 0x2c, 0xef, 0x96, 0x35, 0x87, 0x28, 0xe7],
};
pub const IID_STREAM_VOLUME: Uuid = Uuid {
    data1: 0x93014887,
    data2: 0x242d,
    data3: 0x4068,
    data4: [0x8a, 0x15, 0xcf, 0x5e, 0x93, 0xb9, 0x0f, 0xe3],
};
pub const IID_CAPTURE: Uuid = Uuid {
    data1: 0xc8adbd64,
    data2: 0xe71e,
    data3: 0x48a0,
    data4: [0xa4, 0xde, 0x18, 0x5c, 0x39, 0x5c, 0xd3, 0x17],
};
pub const IID_RENDER: Uuid = Uuid {
    data1: 0xf294acfc,
    data2: 0x3146,
    data3: 0x4483,
    data4: [0xa7, 0xbf, 0xad, 0xdc, 0xa7, 0xc2, 0x60, 0xe2],
};
pub const IID_UNKNOWN: Uuid = Uuid {
    data1: 0x00000000,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xc0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x46],
};
pub const SUBTYPE_PCM: Uuid = Uuid {
    data1: 0x00000001,
    data2: 0x0000,
    data3: 0x0010,
    data4: [0x80, 0x0, 0x0, 0xaa, 0x0, 0x38, 0x9b, 0x71],
};

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct WaveFormat {
    pub tag: u16,
    pub channels: u16,
    pub rate: u32,
    pub bytes_per_second: u32,
    pub block: u16,
    pub bits: u16,
    pub extra: u16,
}
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct WaveExtensible {
    pub format: WaveFormat,
    pub valid_bits: u16,
    pub mask: u32,
    pub subtype: Uuid,
}
type Object = *mut c_void;
type Output = *mut Object;
type Simple = unsafe extern "system" fn(Object) -> i32;
#[repr(C)]
pub struct EnumeratorVtable {
    pub unknown: UnknownVtable,
    pub endpoints: unsafe extern "system" fn(Object, i32, u32, Output) -> i32,
    pub default_endpoint: unsafe extern "system" fn(Object, i32, i32, Output) -> i32,
    pub device: unsafe extern "system" fn(Object, *const u16, Output) -> i32,
    pub register: unsafe extern "system" fn(Object, Object) -> i32,
    pub unregister: unsafe extern "system" fn(Object, Object) -> i32,
}
#[repr(C)]
pub struct CollectionVtable {
    pub unknown: UnknownVtable,
    pub count: unsafe extern "system" fn(Object, *mut u32) -> i32,
    pub item: unsafe extern "system" fn(Object, u32, Output) -> i32,
}
#[repr(C)]
pub struct DeviceVtable {
    pub unknown: UnknownVtable,
    pub activate: unsafe extern "system" fn(Object, *const Uuid, u32, Object, Output) -> i32,
    pub properties: unsafe extern "system" fn(Object, u32, Output) -> i32,
    pub id: unsafe extern "system" fn(Object, *mut *mut u16) -> i32,
    pub state: unsafe extern "system" fn(Object, *mut u32) -> i32,
}
#[repr(C)]
pub struct ClientVtable {
    pub unknown: UnknownVtable,
    pub initialize: unsafe extern "system" fn(
        Object,
        i32,
        u32,
        i64,
        i64,
        *const WaveFormat,
        *const Uuid,
    ) -> i32,
    pub size: unsafe extern "system" fn(Object, *mut u32) -> i32,
    pub latency: unsafe extern "system" fn(Object, *mut i64) -> i32,
    pub padding: unsafe extern "system" fn(Object, *mut u32) -> i32,
    pub supported:
        unsafe extern "system" fn(Object, i32, *const WaveFormat, *mut *mut WaveFormat) -> i32,
    pub mix: unsafe extern "system" fn(Object, *mut *mut WaveFormat) -> i32,
    pub period: unsafe extern "system" fn(Object, *mut i64, *mut i64) -> i32,
    pub start: Simple,
    pub stop: Simple,
    pub reset: Simple,
    pub event: unsafe extern "system" fn(Object, Object) -> i32,
    pub service: unsafe extern "system" fn(Object, *const Uuid, Output) -> i32,
}
#[repr(C)]
pub struct ClockVtable {
    pub unknown: UnknownVtable,
    pub frequency: unsafe extern "system" fn(Object, *mut u64) -> i32,
    pub position: unsafe extern "system" fn(Object, *mut u64, *mut u64) -> i32,
    pub characteristics: unsafe extern "system" fn(Object, *mut u32) -> i32,
}
#[repr(C)]
pub struct CaptureVtable {
    pub unknown: UnknownVtable,
    pub get: unsafe extern "system" fn(
        Object, *mut *mut u8, *mut u32, *mut u32, *mut u64, *mut u64,
    ) -> i32,
    pub release: unsafe extern "system" fn(Object, u32) -> i32,
    pub next: unsafe extern "system" fn(Object, *mut u32) -> i32,
}
#[repr(C)]
pub struct RenderVtable {
    pub unknown: UnknownVtable,
    pub get: unsafe extern "system" fn(Object, u32, *mut *mut u8) -> i32,
    pub release: unsafe extern "system" fn(Object, u32, u32) -> i32,
}
#[repr(C)]
pub struct StreamVolumeVtable {
    pub unknown: UnknownVtable,
    pub count: unsafe extern "system" fn(Object, *mut u32) -> i32,
    pub set: unsafe extern "system" fn(Object, u32, f32) -> i32,
    pub get: unsafe extern "system" fn(Object, u32, *mut f32) -> i32,
    pub set_all: unsafe extern "system" fn(Object, u32, *const f32) -> i32,
    pub get_all: unsafe extern "system" fn(Object, u32, *mut f32) -> i32,
}
const _: () = {
    const P: usize = size_of::<usize>();
    assert!(size_of::<StreamVolumeVtable>() == 8 * P && offset_of!(StreamVolumeVtable, set_all) == 6 * P);
    assert!(size_of::<WaveFormat>() == 18 && offset_of!(WaveFormat, extra) == 16);
    assert!(size_of::<WaveExtensible>() == 40 && offset_of!(WaveExtensible, subtype) == 24);
    assert!(
        size_of::<EnumeratorVtable>() == 8 * P
            && offset_of!(EnumeratorVtable, default_endpoint) == 4 * P
    );
    assert!(size_of::<CollectionVtable>() == 5 * P && offset_of!(CollectionVtable, item) == 4 * P);
    assert!(size_of::<DeviceVtable>() == 7 * P && offset_of!(DeviceVtable, activate) == 3 * P);
    assert!(size_of::<ClientVtable>() == 15 * P && offset_of!(ClientVtable, service) == 14 * P);
    assert!(size_of::<ClockVtable>() == 6 * P && offset_of!(ClockVtable, position) == 4 * P);
    assert!(size_of::<CaptureVtable>() == 6 * P && offset_of!(CaptureVtable, get) == 3 * P);
    assert!(offset_of!(CaptureVtable, release) == 4 * P && offset_of!(CaptureVtable, next) == 5 * P);
    assert!(size_of::<RenderVtable>() == 5 * P && offset_of!(RenderVtable, get) == 3 * P);
};
