//! COM and OLE declarations from combaseapi.h, objbase.h and ole2.h.
use crate::{Handle, rpcrt4::Uuid};
use core::ffi::c_void;

#[repr(C)]
pub struct UnknownVtable {
    pub query: unsafe extern "system" fn(*mut c_void, *const Uuid, *mut *mut c_void) -> i32,
    pub add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    pub release: unsafe extern "system" fn(*mut c_void) -> u32,
}
#[repr(C)]
pub struct MallocVtable {
    pub unknown: UnknownVtable,
    pub alloc: unsafe extern "system" fn(*mut c_void, usize) -> *mut c_void,
    pub realloc: unsafe extern "system" fn(*mut c_void, *mut c_void, usize) -> *mut c_void,
    pub free: unsafe extern "system" fn(*mut c_void, *mut c_void),
    pub get_size: unsafe extern "system" fn(*mut c_void, *mut c_void) -> usize,
    pub did_alloc: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    pub heap_minimize: unsafe extern "system" fn(*mut c_void),
}
const _: () = {
    assert!(size_of::<MallocVtable>() == 9 * size_of::<usize>());
    assert!(core::mem::offset_of!(MallocVtable, free) == 5 * size_of::<usize>());
};
#[repr(C)]
pub struct ClassFactoryVtable {
    pub unknown: UnknownVtable,
    pub create:
        unsafe extern "system" fn(*mut c_void, *mut c_void, *const Uuid, *mut *mut c_void) -> i32,
    pub lock: unsafe extern "system" fn(*mut c_void, i32) -> i32,
}
const _: () = {
    assert!(core::mem::size_of::<UnknownVtable>() == 3 * size_of::<usize>());
    assert!(core::mem::offset_of!(ClassFactoryVtable, create) == 3 * size_of::<usize>());
    assert!(core::mem::size_of::<ClassFactoryVtable>() == 5 * size_of::<usize>());
};
#[cfg_attr(
    target_arch = "x86",
    link(name = "ole32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "ole32", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn RegisterDragDrop(window: Handle, target: *mut c_void) -> i32;
    pub fn RevokeDragDrop(window: Handle) -> i32;
    pub fn CoInitialize(reserved: *mut c_void) -> i32;
    pub fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
    pub fn CoUninitialize();
    pub fn OleInitialize(reserved: *mut c_void) -> i32;
    pub fn OleUninitialize();
    pub fn CoTaskMemAlloc(size: usize) -> *mut c_void;
    pub fn CoTaskMemFree(memory: *mut c_void);
    pub fn CoCreateGuid(id: *mut Uuid) -> i32;
    pub fn StringFromGUID2(id: *const Uuid, buffer: *mut u16, count: i32) -> i32;
    pub fn CoRegisterClassObject(
        class: *const Uuid,
        object: *mut c_void,
        context: u32,
        flags: u32,
        cookie: *mut u32,
    ) -> i32;
    pub fn CoRevokeClassObject(cookie: u32) -> i32;
    pub fn CoCreateInstance(
        class: *const Uuid,
        outer: *mut c_void,
        context: u32,
        iid: *const Uuid,
        output: *mut *mut c_void,
    ) -> i32;
    pub fn CoGetObject(
        name: *const u16,
        options: *mut c_void,
        iid: *const Uuid,
        output: *mut *mut c_void,
    ) -> i32;
}
