//! Read-only IPropertyStore for the active analog endpoints.
use super::*;
use deados_bindings::oleaut32::{Variant, VariantValue};
const DENIED: i32 = 0x80070005u32 as i32;
const IID_STORE: Uuid = Uuid {
    data1: 0x886d8eeb,
    data2: 0x8cf2,
    data3: 0x4446,
    data4: [0x8d, 2, 0xcd, 0xba, 0x1d, 0xbd, 0xcf, 0x99],
};
#[derive(Copy, Clone, PartialEq)]
#[repr(C)]
struct Key {
    format: [u8; 16],
    pid: u32,
}
const DEVICE_KEY: [u8; 16] = crate::guid(0xa45c254e_df1c_4efd_8020_67d146a850e0);
const KEYS: [Key; 5] = [
    Key {
        format: DEVICE_KEY,
        pid: 14,
    },
    Key {
        format: DEVICE_KEY,
        pid: 2,
    },
    Key {
        format: crate::guid(0x026e516e_b814_414b_83cd_856d6fef4822),
        pid: 2,
    },
    Key {
        format: crate::guid(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e),
        pid: 0,
    },
    Key {
        format: crate::guid(0xf19f064d_082c_4e27_bc73_6882a1bb8e4c),
        pid: 0,
    },
];
#[repr(C)]
struct Methods {
    unknown: UnknownVtable,
    count: unsafe extern "system" fn(Obj, *mut u32) -> i32,
    at: unsafe extern "system" fn(Obj, u32, *mut Key) -> i32,
    get: unsafe extern "system" fn(Obj, *const Key, *mut Variant) -> i32,
    set: unsafe extern "system" fn(Obj, *const Key, *const Variant) -> i32,
    commit: unsafe extern "system" fn(Obj) -> i32,
}
const _: () = {
    assert!(size_of::<Key>() == 20 && core::mem::offset_of!(Key, pid) == 16);
    assert!(
        size_of::<Methods>() == 8 * size_of::<usize>()
            && core::mem::offset_of!(Methods, get) == 5 * size_of::<usize>()
    );
    assert!(size_of::<Variant>() == if size_of::<usize>() == 8 { 24 } else { 16 });
    assert!(core::mem::offset_of!(Variant, value) == 8);
};
static STORE: Methods = Methods {
    unknown: UNKNOWN,
    count,
    at,
    get,
    set,
    commit,
};
pub(super) unsafe fn open(mode: u32, capture: bool, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(null_mut());
        match mode {
            0 => directional(&STORE, IID_STORE, capture, out),
            1 | 2 => DENIED,
            _ => INVALID,
        }
    }
}
unsafe extern "system" fn count(_: Obj, out: *mut u32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(KEYS.len() as u32);
    }
    0
}
unsafe extern "system" fn at(_: Obj, index: u32, out: *mut Key) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    let Some(key) = KEYS.get(index as usize) else {
        return INVALID;
    };
    unsafe {
        out.write(*key);
    }
    0
}
unsafe extern "system" fn get(obj: Obj, key: *const Key, out: *mut Variant) -> i32 {
    if key.is_null() || out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(core::mem::zeroed());
        let input = (*obj.cast::<Object>()).capture;
        match KEYS.iter().position(|k| *k == *key) {
            Some(n @ 0..=2) => {
                let label = if input {
                    [
                        "Microphone (DeadOS HD Audio)",
                        "Microphone",
                        "DeadOS HD Audio",
                    ][n]
                } else {
                    ["Speakers (DeadOS HD Audio)", "Speakers", "DeadOS HD Audio"][n]
                };
                let text = CoTaskMemAlloc((label.len() + 1) * 2).cast::<u16>();
                if text.is_null() {
                    return MEMORY;
                }
                for (i, c) in label.encode_utf16().chain(core::iter::once(0)).enumerate() {
                    text.add(i).write(c);
                }
                (*out).kind = 31;
                (*out).value = VariantValue {
                    pointer: text.cast(),
                };
            }
            Some(3) => {
                (*out).kind = 19;
                (*out).value = VariantValue {
                    int: if input { 4 } else { 1 },
                };
            }
            Some(4) => {
                let size = size_of::<WaveExtensible>();
                let data = CoTaskMemAlloc(size).cast::<WaveExtensible>();
                if data.is_null() {
                    return MEMORY;
                }
                data.write_unaligned(MIX);
                // VT_BLOB places its pointer after a naturally aligned ULONG size.
                (*out).kind = 65;
                (*out).value = VariantValue {
                    record: [size, data as usize],
                };
            }
            _ => {} // Unknown keys return VT_EMPTY.
        }
    }
    0
}
unsafe extern "system" fn set(_: Obj, _: *const Key, _: *const Variant) -> i32 {
    DENIED
}
unsafe extern "system" fn commit(_: Obj) -> i32 {
    DENIED
}
