//! RPC UUID and allocated string declarations from rpcdce.h and guiddef.h.

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Uuid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

const _: () = {
    assert!(core::mem::size_of::<Uuid>() == 16);
    assert!(core::mem::align_of::<Uuid>() == 4);
    assert!(core::mem::offset_of!(Uuid, data2) == 4);
    assert!(core::mem::offset_of!(Uuid, data3) == 6);
    assert!(core::mem::offset_of!(Uuid, data4) == 8);
};

#[cfg_attr(
    target_arch = "x86",
    link(name = "rpcrt4", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "rpcrt4", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn UuidCreate(uuid: *mut Uuid) -> i32;
    pub fn UuidFromStringW(text: *const u16, uuid: *mut Uuid) -> i32;
    pub fn UuidToStringW(uuid: *const Uuid, text: *mut *mut u16) -> i32;
    pub fn RpcStringFreeW(text: *mut *mut u16) -> i32;
}
