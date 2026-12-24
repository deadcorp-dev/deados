//! DXGI adapter discovery and windowed presentation. The boot graphics registry has stable LUIDs
//! and no hotplug. D3D11 and D3D12 can bind the software adapter.
pub(crate) mod d3d11;
mod d3d12;
use crate::{d3dkmt::call, guid};
use alloc::alloc::{Layout, alloc, dealloc};
use core::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicU32, Ordering},
};
use deados_abi::graphics as op;
use deados_bindings::d3dkmt::Luid;

mod color;
mod factory;
mod window;
use color::unorm;

type Guid = [u8; 16];
type This = *mut Object;
type Out = *mut This;
const UNKNOWN: Guid = guid(0x00000000_0000_0000_c000_000000000046);
const OBJECT: Guid = guid(0xaec22fb8_76f3_4639_9be0_28eb43a67a2e);
const FACTORY: Guid = guid(0x7b7166ec_21c7_44ae_b21a_c9ae321ae369);
const FACTORY1: Guid = guid(0x770aae78_f26f_4dba_a829_253c83d1b387);
const FACTORY2: Guid = guid(0x50c83a1c_e072_4c48_87b0_3630fa36a6d0);
const FACTORY3: Guid = guid(0x25483823_cd46_4c7d_86ca_47aa95b837bd);
const FACTORY4: Guid = guid(0x1bc6ea02_ef36_464f_bf0c_21ca39e5168a);
const ADAPTER: Guid = guid(0x2411e7e1_12ac_4ccf_bd14_9798e8534dc0);
const ADAPTER1: Guid = guid(0x29038f61_3839_4626_91fd_086879011a05);
const INVALID: i32 = 0x887a0001u32 as i32;
const NOT_FOUND: i32 = 0x887a0002u32 as i32;
const UNSUPPORTED: i32 = 0x887a0004u32 as i32;
const NO_INTERFACE: i32 = 0x80004002u32 as i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct Description {
    name: [u16; 128],
    vendor: u32,
    device: u32,
    subsystem: u32,
    revision: u32,
    video: usize,
    dedicated: usize,
    shared: usize,
    luid: Luid,
}
#[repr(C)]
struct Description1 {
    desc: Description,
    flags: u32,
}

#[repr(transparent)]
struct Method(*const ());
// SAFETY: immutable vtables contain only static system-ABI functions.
unsafe impl Sync for Method {}
#[repr(C)]
pub(crate) struct Object {
    table: *const Method,
    refs: AtomicU32,
    parent: This,
    count: u32,
    luid: Luid,
    software: bool,
}
const _: () = {
    assert!(core::mem::offset_of!(Object, table) == 0);
    assert!(size_of::<Method>() == size_of::<This>());
    assert!(core::mem::offset_of!(Description, luid) == 272 + 3 * size_of::<usize>());
    assert!(size_of::<Description>() == 280 + 3 * size_of::<usize>());
    assert!(core::mem::offset_of!(Description1, flags) == size_of::<Description>());
    assert!(size_of::<Description1>() == if size_of::<usize>() == 8 { 312 } else { 296 });
};

unsafe extern "system" fn add(this: This) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
unsafe extern "system" fn release(this: This) -> u32 {
    unsafe {
        let n = (*this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if n == 0 {
            let parent = (*this).parent;
            dealloc(this.cast(), Layout::new::<Object>());
            if !parent.is_null() {
                release(parent);
            }
        }
        n
    }
}
fn supports(factory: bool, id: Guid) -> bool {
    matches!(id, UNKNOWN | OBJECT)
        || if factory {
            matches!(id, FACTORY | FACTORY1 | FACTORY2 | FACTORY3 | FACTORY4)
        } else {
            matches!(id, ADAPTER | ADAPTER1)
        }
}
unsafe extern "system" fn query(this: This, id: *const Guid, out: Out) -> i32 {
    if out.is_null() {
        return 0x80004003u32 as i32;
    }
    unsafe {
        out.write(ptr::null_mut());
        if id.is_null() || !supports((*this).parent.is_null(), id.read()) {
            return NO_INTERFACE;
        }
        add(this);
        out.write(this);
        0
    }
}
unsafe extern "system" fn parent(this: This, id: *const Guid, out: Out) -> i32 {
    unsafe {
        let p = (*this).parent;
        if p.is_null() {
            if !out.is_null() {
                out.write(ptr::null_mut());
            }
            return NO_INTERFACE;
        }
        query(p, id, out)
    }
}
unsafe extern "system" fn set_data(_: This, _: *const Guid, _: u32, _: *const c_void) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn set_interface(_: This, _: *const Guid, _: This) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn get_data(_: This, _: *const Guid, _: *mut u32, _: *mut c_void) -> i32 {
    NOT_FOUND
}

unsafe fn create(out: Out, parent: This, count: u32, luid: Luid, software: bool) -> i32 {
    unsafe {
        let obj = alloc(Layout::new::<Object>()).cast::<Object>();
        if obj.is_null() {
            return 0x8007000eu32 as i32;
        }
        let table = if parent.is_null() {
            FACTORY_METHODS.as_ptr()
        } else {
            add(parent);
            ADAPTER_METHODS.as_ptr()
        };
        obj.write(Object {
            table,
            refs: AtomicU32::new(1),
            parent,
            count,
            luid,
            software,
        });
        out.write(obj);
    }
    0
}

unsafe extern "system" fn enumerate(this: This, index: u32, out: Out) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if index >= (*this).count {
            return NOT_FOUND;
        }
        let read = |field| call(op::INFO, &[index, field]);
        let (Ok(low), Ok(high), Ok(sources)) = (read(0), read(1), read(2)) else {
            return UNSUPPORTED;
        };
        create(
            out,
            this,
            0,
            Luid {
                low,
                high: high as i32,
            },
            sources == 0,
        )
    }
}
unsafe extern "system" fn associate(_: This, window: usize, flags: u32) -> i32 {
    if window == 0 && flags == 0 {
        0
    } else {
        UNSUPPORTED
    }
}
unsafe extern "system" fn association(_: This, out: *mut usize) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(0) }
    0
}
unsafe fn reject(out: Out) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) }
    UNSUPPORTED
}
unsafe extern "system" fn software(_: This, _: usize, out: Out) -> i32 {
    unsafe { reject(out) }
}
unsafe extern "system" fn current(this: This) -> i32 {
    i32::from(call(op::COUNT, &[]) == Ok(unsafe { (*this).count }))
}
unsafe extern "system" fn outputs(this: This, _: u32, out: Out) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if (*this).software {
            NOT_FOUND
        } else {
            UNSUPPORTED
        }
    }
}
fn describe(obj: &Object) -> Description {
    let label = if obj.software {
        "DeadOS Basic Render"
    } else {
        "DeadOS Basic Display"
    };
    let mut name = [0u16; 128];
    for (unit, c) in name.iter_mut().zip(label.encode_utf16()) {
        *unit = c;
    }
    Description {
        name,
        vendor: 0,
        device: 0,
        subsystem: 0,
        revision: 0,
        video: 0,
        dedicated: 0,
        shared: 0,
        luid: obj.luid,
    }
}
unsafe extern "system" fn desc(this: This, out: *mut Description) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(describe(&*this)) }
    0
}
unsafe extern "system" fn desc1(this: This, out: *mut Description1) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(Description1 {
            desc: describe(&*this),
            flags: if (*this).software { 2 } else { 0 },
        });
    }
    0
}
unsafe extern "system" fn check(_: This, _: *const Guid, _: *mut i64) -> i32 {
    UNSUPPORTED
}
macro_rules! table {
    ($($method:path),*)=>{[
        Method(query as _),Method(add as _),Method(release as _),
        Method(set_data as _),Method(set_interface as _),Method(get_data as _),Method(parent as _),
        $(Method($method as _)),*
    ]}
}
static FACTORY_METHODS: [Method; 28] = table!(
    enumerate,
    associate,
    association,
    factory::legacy,
    software,
    enumerate,
    current,
    factory::zero,
    d3d12::swap::create,
    factory::core_window,
    factory::shared,
    factory::watch_window,
    factory::watch_event,
    factory::unregister,
    factory::watch_window,
    factory::watch_event,
    factory::unregister,
    factory::composition,
    factory::zero,
    factory::by_luid,
    factory::warp
);
static ADAPTER_METHODS: [Method; 11] = table!(outputs, desc, check, desc1);

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateDXGIFactory1(id: *const Guid, out: Out) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if id.is_null() || !supports(true, id.read()) {
            return NO_INTERFACE;
        }
        let Ok(count) = call(op::COUNT, &[]) else {
            return UNSUPPORTED;
        };
        create(out, ptr::null_mut(), count, Luid::default(), false)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateDXGIFactory(id: *const Guid, out: Out) -> i32 {
    unsafe { CreateDXGIFactory1(id, out) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateDXGIFactory2(flags: u32, id: *const Guid, out: Out) -> i32 {
    unsafe {
        if flags != 0 {
            return reject(out);
        }
        CreateDXGIFactory1(id, out)
    }
}
