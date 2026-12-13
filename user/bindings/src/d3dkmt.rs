//! GDI32 kernel-mode graphics thunks. Native pointer-width declarations
//! from the published d3dkmthk.h and d3dukmdt.h interfaces. Opaque storage
//! preserves unions whose other variants the software driver does not use.
use crate::Rect;
use core::{
    ffi::c_void,
    mem::{align_of, offset_of, size_of},
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Luid {
    pub low: u32,
    pub high: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct AdapterInfo {
    pub adapter: u32,
    pub luid: Luid,
    pub sources: u32,
    pub precise: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct EnumAdapters {
    pub count: u32,
    pub adapters: [AdapterInfo; 16],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct EnumAdapters2 {
    pub count: u32,
    pub adapters: *mut AdapterInfo,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct OpenAdapterFromLuid {
    pub luid: Luid,
    pub adapter: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CloseAdapter {
    pub adapter: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct QueryAdapterInfo {
    pub adapter: u32,
    pub kind: u32,
    pub data: *mut c_void,
    pub size: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union DeviceAdapter {
    pub handle: u32,
    pub pointer: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CreateDevice {
    pub adapter: DeviceAdapter,
    pub flags: u32,
    pub device: u32,
    pub commands: *mut c_void,
    pub command_size: u32,
    pub allocations: *mut c_void,
    pub allocation_count: u32,
    pub patches: *mut c_void,
    pub patch_count: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DestroyDevice {
    pub device: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CreateContext {
    pub device: u32,
    pub node: u32,
    pub affinity: u32,
    pub flags: u32,
    pub private: *const c_void,
    pub private_size: u32,
    pub hint: u32,
    pub context: u32,
    pub commands: *mut c_void,
    pub command_size: u32,
    pub allocations: *mut c_void,
    pub allocation_count: u32,
    pub patches: *mut c_void,
    pub patch_count: u32,
    pub gpu_address: u64,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DestroyContext {
    pub context: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AllocationInfo {
    pub allocation: u32,
    pub system_memory: *const c_void,
    pub private: *mut c_void,
    pub private_size: u32,
    pub source_id: u32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CreateAllocation {
    pub device: u32,
    pub resource: u32,
    pub global_share: u32,
    pub runtime: *const c_void,
    pub runtime_size: u32,
    pub private: *const c_void,
    pub private_size: u32,
    pub count: u32,
    pub info: *mut AllocationInfo,
    pub flags: u32,
    pub runtime_resource: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DestroyAllocation {
    pub device: u32,
    pub resource: u32,
    pub allocations: *const u32,
    pub count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SyncInfo2 {
    pub kind: u32,
    pub flags: u32,
    pub data: [u64; 8],
    pub shared: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CreateSynchronizationObject2 {
    pub device: u32,
    pub info: SyncInfo2,
    pub object: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DestroySynchronizationObject {
    pub object: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WaitForSynchronizationObject2 {
    pub context: u32,
    pub count: u32,
    pub objects: [u32; 32],
    pub data: [u64; 8],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SignalSynchronizationObject2 {
    pub context: u32,
    pub count: u32,
    pub objects: [u32; 32],
    pub flags: u32,
    pub broadcast_count: u32,
    pub broadcast: [u32; 64],
    pub data: [u64; 8],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Render {
    pub context: u32,
    pub offset: u32,
    pub length: u32,
    pub allocation_count: u32,
    pub patch_count: u32,
    pub commands: *mut c_void,
    pub command_size: u32,
    pub allocations: *mut c_void,
    pub new_allocation_count: u32,
    pub patches: *mut c_void,
    pub new_patch_count: u32,
    pub flags: u32,
    pub history: u64,
    pub broadcast_count: u32,
    pub broadcast: [u32; 64],
    pub queued: u32,
    pub gpu_address: u64,
    pub private: *mut c_void,
    pub private_size: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Present {
    pub context: u32,
    pub window: *mut c_void,
    pub source_id: u32,
    pub source: u32,
    pub destination: u32,
    pub color: u32,
    pub dst: Rect,
    pub src: Rect,
    pub sub_count: u32,
    pub sub_rects: *const Rect,
    pub count: u32,
    pub interval: u32,
    pub flags: u32,
    pub broadcast_count: u32,
    pub broadcast: [u32; 64],
    pub limit: *mut c_void,
    pub history: [u64; 135],
    pub regions: *mut c_void,
    pub adapter: u32,
    pub duration: u32,
    pub broadcast_src: *mut u32,
    pub broadcast_dst: *mut u32,
    pub private_size: u32,
    pub private: *mut c_void,
    pub optimize: u8,
}

// SDK 10.0.26100.0, native AMD64 and x86 targets, default packing.
macro_rules! layout {
    ($ty:ty,$wide:expr,$narrow:expr,$align:expr,$($field:ident:$x64:literal/$x86:literal),*) => {
        const _: () = {
            let wide = cfg!(target_pointer_width="64");
            assert!(size_of::<$ty>() == if wide {$wide} else {$narrow});
            assert!(align_of::<$ty>() == $align);
            $(assert!(offset_of!($ty,$field) == if wide {$x64} else {$x86});)*
        };
    };
}
const PTR: usize = align_of::<usize>();
layout!(Luid,8,8,4,high:4/4);
layout!(AdapterInfo,20,20,4,luid:4/4,sources:12/12,precise:16/16);
layout!(EnumAdapters,324,324,4,adapters:4/4);
layout!(EnumAdapters2,16,8,PTR,adapters:8/4);
layout!(OpenAdapterFromLuid,12,12,4,adapter:8/8);
layout!(CloseAdapter,4,4,4,adapter:0/0);
layout!(QueryAdapterInfo,24,16,PTR,data:8/8,size:16/12);
layout!(CreateDevice,64,36,PTR,flags:8/4,device:12/8,commands:16/12,patch_count:56/32);
layout!(DestroyDevice,4,4,4,device:0/0);
layout!(CreateContext,96,64,8,private:16/16,context:32/28,commands:40/32,gpu_address:88/56);
layout!(DestroyContext,4,4,4,context:0/0);
layout!(AllocationInfo,40,24,PTR,system_memory:8/4,private:16/8,flags:32/20);
layout!(CreateAllocation,72,44,PTR,private:32/20,count:44/28,info:48/32,flags:56/36);
layout!(DestroyAllocation,24,16,PTR,allocations:8/8,count:16/12);
layout!(SyncInfo2,80,80,8,data:8/8,shared:72/72);
layout!(CreateSynchronizationObject2,96,96,8,info:8/8,object:88/88);
layout!(DestroySynchronizationObject,4,4,4,object:0/0);
layout!(WaitForSynchronizationObject2,200,200,8,objects:8/8,data:136/136);
layout!(SignalSynchronizationObject2,464,464,8,flags:136/136,broadcast:144/144,data:400/400);
layout!(Render,368,336,8,commands:24/20,flags:68/44,queued:340/316,private:352/328);
layout!(Present,1496,1456,8,window:8/4,source:20/12,dst:32/24,src:48/40,flags:88/72,history:360/344,private:1480/1448);

#[cfg_attr(
    target_arch = "x86",
    link(name = "gdi32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "gdi32", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn D3DKMTEnumAdapters(p: *const EnumAdapters) -> i32;
    pub fn D3DKMTEnumAdapters2(p: *const EnumAdapters2) -> i32;
    pub fn D3DKMTOpenAdapterFromLuid(p: *const OpenAdapterFromLuid) -> i32;
    pub fn D3DKMTCloseAdapter(p: *const CloseAdapter) -> i32;
    pub fn D3DKMTQueryAdapterInfo(p: *const QueryAdapterInfo) -> i32;
    pub fn D3DKMTCreateDevice(p: *mut CreateDevice) -> i32;
    pub fn D3DKMTDestroyDevice(p: *const DestroyDevice) -> i32;
    pub fn D3DKMTCreateContext(p: *mut CreateContext) -> i32;
    pub fn D3DKMTDestroyContext(p: *const DestroyContext) -> i32;
    pub fn D3DKMTCreateAllocation(p: *mut CreateAllocation) -> i32;
    pub fn D3DKMTDestroyAllocation(p: *const DestroyAllocation) -> i32;
    pub fn D3DKMTCreateSynchronizationObject2(p: *mut CreateSynchronizationObject2) -> i32;
    pub fn D3DKMTDestroySynchronizationObject(p: *const DestroySynchronizationObject) -> i32;
    pub fn D3DKMTSignalSynchronizationObject2(p: *const SignalSynchronizationObject2) -> i32;
    pub fn D3DKMTWaitForSynchronizationObject2(p: *const WaitForSynchronizationObject2) -> i32;
    pub fn D3DKMTRender(p: *mut Render) -> i32;
    pub fn D3DKMTPresent(p: *mut Present) -> i32;
}
