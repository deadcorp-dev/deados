//! The Shell and COM task allocator use the same process heap as PIDLs.
use crate::{
    CoTaskMemAlloc, CoTaskMemFree, GetProcessHeap, HeapCompact, HeapReAlloc, HeapSize, HeapValidate,
};
use core::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicU32, Ordering},
};
use deados_bindings::{
    ole32::{MallocVtable, UnknownVtable},
    rpcrt4::Uuid,
};

type Object = *mut c_void;
const POINTER: i32 = 0x80004003u32 as i32;
const UNKNOWN: Uuid = Uuid {
    data1: 0,
    data2: 0,
    data3: 0,
    data4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46],
};
const MALLOC: Uuid = Uuid {
    data1: 2,
    ..UNKNOWN
};

// One process-lifetime object. Dropping the last caller's reference must not
// retire either the underlying heap or any outstanding Shell allocation.
#[repr(C)]
struct Allocator {
    methods: &'static MallocVtable,
    refs: AtomicU32,
}
const _: () = assert!(core::mem::offset_of!(Allocator, methods) == 0);
static ALLOCATOR: Allocator = Allocator {
    methods: &MallocVtable {
        unknown: UnknownVtable {
            query,
            add_ref,
            release,
        },
        alloc,
        realloc,
        free,
        get_size,
        did_alloc,
        heap_minimize,
    },
    refs: AtomicU32::new(1),
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetMalloc(out: *mut Object) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    let obj = ptr::addr_of!(ALLOCATOR).cast_mut().cast();
    unsafe {
        add_ref(obj);
        out.write(obj);
    }
    0
}
unsafe extern "system" fn query(this: Object, iid: *const Uuid, out: *mut Object) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(ptr::null_mut());
        if iid.is_null() {
            return POINTER;
        }
        if !matches!(*iid, UNKNOWN | MALLOC) {
            return 0x80004002u32 as i32;
        }
        add_ref(this);
        out.write(this);
    }
    0
}
unsafe extern "system" fn add_ref(_: Object) -> u32 {
    ALLOCATOR.refs.fetch_add(1, Ordering::Relaxed) + 1
}
unsafe extern "system" fn release(_: Object) -> u32 {
    ALLOCATOR.refs.fetch_sub(1, Ordering::Relaxed) - 1
}
unsafe extern "system" fn alloc(_: Object, bytes: usize) -> Object {
    unsafe { CoTaskMemAlloc(bytes) }
}
unsafe extern "system" fn realloc(_: Object, block: Object, bytes: usize) -> Object {
    unsafe {
        if block.is_null() {
            return CoTaskMemAlloc(bytes);
        }
        if bytes == 0 {
            CoTaskMemFree(block);
            return ptr::null_mut();
        }
        HeapReAlloc(GetProcessHeap(), 0, block, bytes)
    }
}
unsafe extern "system" fn free(_: Object, block: Object) {
    unsafe { CoTaskMemFree(block) }
}
unsafe extern "system" fn get_size(_: Object, block: Object) -> usize {
    if block.is_null() {
        return usize::MAX;
    }
    unsafe { HeapSize(GetProcessHeap(), 0, block) }
}
unsafe extern "system" fn did_alloc(_: Object, block: Object) -> i32 {
    if block.is_null() {
        return -1;
    }
    unsafe { HeapValidate(GetProcessHeap(), 0, block) }
}
unsafe extern "system" fn heap_minimize(_: Object) {
    unsafe {
        HeapCompact(GetProcessHeap(), 0);
    }
}
