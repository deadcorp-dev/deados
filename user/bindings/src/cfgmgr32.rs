//! Read-only local Configuration Manager ABI.
use core::ffi::c_void;
pub type DevInst = u32;
pub type ConfigRet = u32;
pub const CR_SUCCESS: ConfigRet = 0;
pub const CR_OUT_OF_MEMORY: ConfigRet = 2;
pub const CR_INVALID_POINTER: ConfigRet = 3;
pub const CR_INVALID_FLAG: ConfigRet = 4;
pub const CR_NO_SUCH_DEVNODE: ConfigRet = 0x0d;
pub const CR_INVALID_DEVNODE: ConfigRet = 5;
pub const CR_INVALID_DATA: ConfigRet = 0x1f;
pub const CR_NO_SUCH_REGISTRY_KEY: ConfigRet = 0x2e;
pub const CR_FAILURE: ConfigRet = 0x13;
pub const CR_BUFFER_SMALL: ConfigRet = 0x1a;
pub const CR_NO_SUCH_VALUE: ConfigRet = 0x25;
pub const CR_INVALID_PROPERTY: ConfigRet = 0x35;
pub const CM_GETIDLIST_FILTER_PRESENT: u32 = 0x100;
pub const CM_DRP_DEVICEDESC: u32 = 1;
pub const CM_DRP_HARDWAREID: u32 = 2;
pub const CM_DRP_SERVICE: u32 = 5;
pub const CM_DRP_CLASS: u32 = 8;
pub const DN_STARTED: u32 = 8;
pub const DN_HAS_PROBLEM: u32 = 0x400;
#[link(name = "cfgmgr32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn CM_Get_Device_ID_List_SizeW(
        length: *mut u32,
        filter: *const u16,
        flags: u32,
    ) -> ConfigRet;
    pub fn CM_Get_Device_ID_ListW(
        filter: *const u16,
        buffer: *mut u16,
        length: u32,
        flags: u32,
    ) -> ConfigRet;
    pub fn CM_Locate_DevNodeW(node: *mut DevInst, instance: *const u16, flags: u32) -> ConfigRet;
    pub fn CM_Get_Parent(out: *mut DevInst, id: DevInst, flags: u32) -> ConfigRet;
    pub fn CM_Get_DevNode_Status(
        status: *mut u32,
        problem: *mut u32,
        node: DevInst,
        flags: u32,
    ) -> ConfigRet;
    pub fn CM_Get_DevNode_Registry_PropertyW(
        node: DevInst,
        property: u32,
        kind: *mut u32,
        buffer: *mut c_void,
        bytes: *mut u32,
        flags: u32,
    ) -> ConfigRet;
}
