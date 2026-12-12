//! OLE Automation ABI from oaidl.h and oleauto.h.
use core::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub union VariantValue {
    pub int: i32,
    pub long_long: i64,
    pub real: f64,
    pub pointer: *mut c_void,
    pub record: [usize; 2],
}
#[repr(C, align(8))]
#[derive(Clone, Copy)]
pub struct Variant {
    pub kind: u16,
    pub reserved: [u16; 3],
    pub value: VariantValue,
}
#[repr(C)]
pub struct DispParams {
    pub args: *mut Variant,
    pub ids: *mut i32,
    pub count: u32,
    pub named: u32,
}
#[repr(C)]
pub struct SafeArrayBound {
    pub count: u32,
    pub lower: i32,
}
#[repr(C)]
pub struct SafeArray {
    pub dimensions: u16,
    pub features: u16,
    pub element_size: u32,
    pub locks: u32,
    pub data: *mut c_void,
    pub bounds: [SafeArrayBound; 1],
}
const _: () = {
    let wide = cfg!(target_pointer_width = "64");
    assert!(size_of::<Variant>() == if wide { 24 } else { 16 });
    assert!(align_of::<Variant>() == 8);
    assert!(core::mem::offset_of!(Variant, value) == 8);
    assert!(size_of::<SafeArray>() == if wide { 32 } else { 24 });
    assert!(core::mem::offset_of!(SafeArray, data) == if wide { 16 } else { 12 });
    assert!(core::mem::offset_of!(SafeArray, bounds) == if wide { 24 } else { 16 });
    assert!(size_of::<SafeArrayBound>() == 8);
    assert!(size_of::<DispParams>() == if wide { 24 } else { 16 });
    assert!(core::mem::offset_of!(DispParams, count) == size_of::<usize>() * 2);
};
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "oleaut32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "oleaut32", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn SysAllocString(text: *const u16) -> *mut u16;
    pub fn SysAllocStringLen(text: *const u16, length: u32) -> *mut u16;
    pub fn SysFreeString(text: *mut u16);
    pub fn SysStringLen(text: *const u16) -> u32;
    pub fn VariantInit(value: *mut Variant);
    pub fn VariantClear(value: *mut Variant) -> i32;
    pub fn SafeArrayCreateVector(kind: u16, lower: i32, count: u32) -> *mut SafeArray;
    pub fn SafeArrayCopy(source: *mut SafeArray, output: *mut *mut SafeArray) -> i32;
    pub fn SafeArrayAccessData(array: *mut SafeArray, output: *mut *mut c_void) -> i32;
    pub fn SafeArrayUnaccessData(array: *mut SafeArray) -> i32;
    pub fn SafeArrayDestroy(array: *mut SafeArray) -> i32;
    pub fn DispGetParam(
        params: *const DispParams,
        position: u32,
        kind: u16,
        output: *mut Variant,
        error: *mut u32,
    ) -> i32;
}
