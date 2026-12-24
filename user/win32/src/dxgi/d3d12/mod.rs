//! Direct3D 12 software adapter. A single scheduler lock protects the
//! device registry, internal pins and command streams. Never call client
//! code or perform a fence wait while holding it.
use super::{Guid, Method, NO_INTERFACE, NOT_FOUND, This, UNKNOWN, UNSUPPORTED};
use crate::dxgi::d3d11::Color8;
use crate::{Handle, guid};
use alloc::alloc::{Layout, alloc, dealloc};
use alloc::vec::Vec;
use core::{ffi::c_void, ptr};
use deados_bindings::{SrwLock, d3d12::*, d3dkmt::Luid};

mod commands;
mod constants;
mod fence;
mod graphics;
mod indirect;
mod pipeline;
mod resource;
pub(super) mod swap;
mod tables;
mod views;
use commands::{Allocator, List, Queue};
use fence::Fence;
use pipeline::{Pipeline, Root};
use resource::{Mips, Resource};
use tables::*;
use views::DescriptorHeap;

const ARG: i32 = 0x80070057u32 as i32;
const MEMORY: i32 = 0x8007000eu32 as i32;
const FAIL: i32 = 0x80004005u32 as i32;
const UNEXPECTED: i32 = 0x8000ffffu32 as i32;
const REMOVED: i32 = 0x887a0005u32 as i32;
const SIGNATURE: Guid = guid(0xc36a797c_ec80_4f0a_8985_a7b2475082d1);
const ROOT: Guid = guid(0xc54a6b66_72df_4ee8_8be5_a946a1429214);
const PIPELINE: Guid = guid(0x765a30f3_f624_4c6f_a828_ace948622445);
const OBJECT: Guid = guid(0xc4fec28f_7966_4e95_9f94_f431cb56c3b8);
const CHILD: Guid = guid(0x905db94b_a00c_4140_9df5_2b64ca9ea357);
const PAGEABLE: Guid = guid(0x63ee58fb_1268_4835_86da_f008ce62f0d6);
const DEVICE: Guid = guid(0x189819f1_1db6_4b57_be54_1821339b85f7);
const QUEUE: Guid = guid(0x0ec870a6_5d7e_4c22_8cfc_5baae07616ed);
const ALLOCATOR: Guid = guid(0x6102dee4_af59_4b09_b999_b44d73f09b24);
const FENCE: Guid = guid(0x0a753dcf_c4d8_4b91_adf6_be5a60d95a76);
const DESCRIPTORS: Guid = guid(0x8efb471d_616c_4f49_90f7_127bb763fa51);
const RESOURCE: Guid = guid(0x696442be_a72e_4059_bc79_5b5c98040fad);
const BASE_LIST: Guid = guid(0x7116d91c_e7e4_47ce_b8c6_ec8168f437e5);
const LIST: Guid = guid(0x5b160d0f_ac1b_4185_8ba8_b3ae42a5a455);

static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut CURRENT: *mut Device = ptr::null_mut();
struct Guard;
fn lock() -> Guard {
    unsafe { crate::AcquireSRWLockExclusive(&raw mut LOCK) }
    Guard
}
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe { crate::ReleaseSRWLockExclusive(&raw mut LOCK) }
    }
}

type Out = *mut *mut Header;

#[repr(C)]
struct Header {
    table: *const Method,
    iid: Guid,
    refs: u32,
    pins: usize,
    owner: *mut Device,
    data: Vec<(Guid, Vec<u8>)>,
}

impl Header {
    fn new(d: *mut Device, iid: Guid, table: &'static [Method]) -> Self {
        Self {
            table: table.as_ptr(),
            iid,
            refs: 1,
            pins: 0,
            owner: d,
            data: Vec::new(),
        }
    }
}
#[repr(C)]
struct Device {
    header: Header,
    luid: Luid,
    failure: i32,
    frames: resource::frame::Stats,
    // These are non-owning. Final destruction removes each entry.
    queues: Vec<*mut Queue>,
    heaps: Vec<*mut DescriptorHeap>,
    buffers: Vec<*mut Resource>,
    fences: Vec<*mut Fence>,
    flip_windows: Vec<Handle>,
}

fn supports(kind: Guid, iid: Guid) -> bool {
    kind == iid
        || matches!(iid, UNKNOWN | OBJECT)
        || (kind != DEVICE
            && (iid == CHILD
                || if kind == LIST {
                    iid == BASE_LIST
                } else {
                    kind != ROOT && iid == PAGEABLE
                }))
}

// Only inspect the COM vtable until the input is recognized as ours.
unsafe fn belongs<T>(object: *mut T, table: &'static [Method], d: *mut Device) -> bool {
    unsafe {
        !object.is_null()
            && object.cast::<*const Method>().read() == table.as_ptr()
            && (*object.cast::<Header>()).owner == d
    }
}

// All objects have a repr(C) header at offset zero. Each child owns its
// device until the last public or recorded use has gone away.
unsafe fn publish<T>(value: T, out: Out) -> i32 {
    unsafe {
        let p = alloc(Layout::new::<T>()).cast::<T>();
        if p.is_null() {
            return MEMORY;
        }
        p.write(value);
        let h = p.cast::<Header>();
        if !(*h).owner.is_null() {
            (*(*h).owner).header.refs += 1;
        }
        out.write(h);
        0
    }
}

unsafe fn destroy<T>(p: *mut Header) {
    unsafe {
        ptr::drop_in_place(p.cast::<T>());
        dealloc(p.cast(), Layout::new::<T>())
    }
}
unsafe fn retire(h: *mut Header) {
    unsafe {
        if (*h).refs != 0 || (*h).pins != 0 {
            return;
        }
        let d = (*h).owner;
        match (*h).iid {
            DEVICE => {
                CURRENT = ptr::null_mut();
                destroy::<Device>(h);
                return;
            }
            QUEUE => {
                (*d).queues.retain(|p| p.cast::<Header>() != h);
                destroy::<Queue>(h);
            }
            FENCE => {
                (*d).fences.retain(|p| p.cast::<Header>() != h);
                destroy::<Fence>(h);
            }
            ALLOCATOR => destroy::<Allocator>(h),
            DESCRIPTORS => {
                (*d).heaps.retain(|p| p.cast::<Header>() != h);
                destroy::<DescriptorHeap>(h);
            }
            SIGNATURE => destroy::<indirect::Signature>(h),
            ROOT => destroy::<Root>(h),
            PIPELINE => destroy::<Pipeline>(h),
            RESOURCE => {
                if (*h.cast::<Resource>()).desc.dimension == 1 {
                    (*d).buffers.retain(|p| p.cast::<Header>() != h);
                }
                views::forget(d, h.cast());
                destroy::<Resource>(h);
            }
            LIST => destroy::<List>(h),
            _ => unreachable!(),
        }
        (*d).header.refs -= 1;
        retire(d.cast());
    }
}

// Lists and queued batches need stable allocations without changing
// application-visible COM reference counts. Pins never escape the lock.
struct Pin<T>(*mut T);
impl<T> Pin<T> {
    unsafe fn new(p: *mut T) -> Self {
        unsafe {
            (*p.cast::<Header>()).pins += 1;
        }
        Self(p)
    }
}
impl<T> Clone for Pin<T> {
    fn clone(&self) -> Self {
        unsafe { Self::new(self.0) }
    }
}
impl<T> Drop for Pin<T> {
    fn drop(&mut self) {
        unsafe {
            let h = self.0.cast::<Header>();
            (*h).pins -= 1;
            retire(h);
        }
    }
}

unsafe fn identify(p: *mut Header, iid: *const Guid, out: Out) -> i32 {
    if out.is_null() {
        return 0x80004003u32 as i32;
    }
    unsafe {
        out.write(ptr::null_mut());
        if iid.is_null() || !supports((*p).iid, iid.read_unaligned()) {
            return NO_INTERFACE;
        }
        (*p).refs += 1;
        out.write(p);
    }
    0
}
unsafe extern "system" fn query(p: *mut Header, iid: *const Guid, out: Out) -> i32 {
    let _guard = lock();
    unsafe { identify(p, iid, out) }
}
unsafe extern "system" fn add(p: *mut Header) -> u32 {
    let _guard = lock();
    unsafe {
        (*p).refs += 1;
        (*p).refs
    }
}
unsafe extern "system" fn release(p: *mut Header) -> u32 {
    let _guard = lock();
    unsafe {
        (*p).refs -= 1;
        let n = (*p).refs;
        retire(p);
        n
    }
}
unsafe extern "system" fn parent(p: *mut Header, iid: *const Guid, out: Out) -> i32 {
    let _guard = lock();
    unsafe { identify((*p).owner.cast(), iid, out) }
}

unsafe extern "system" fn get_data(
    p: *mut Header,
    key: *const Guid,
    size: *mut u32,
    out: *mut u8,
) -> i32 {
    let _guard = lock();
    if key.is_null() || size.is_null() {
        return ARG;
    }
    unsafe {
        let id = key.read_unaligned();
        let Some((_, bytes)) = (*p).data.iter().find(|e| e.0 == id) else {
            size.write_unaligned(0);
            return NOT_FOUND;
        };
        let capacity = if out.is_null() {
            0
        } else {
            size.read_unaligned() as usize
        };
        size.write_unaligned(bytes.len() as u32);
        if !out.is_null() {
            if capacity < bytes.len() {
                return 0x887a0003u32 as i32;
            }
            ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len());
        }
    }
    0
}
unsafe extern "system" fn set_data(
    p: *mut Header,
    key: *const Guid,
    n: u32,
    data: *const u8,
) -> i32 {
    let _guard = lock();
    if key.is_null() {
        return ARG;
    }
    unsafe {
        let id = key.read_unaligned();
        let store = &mut (*p).data;
        let index = store.iter().position(|e| e.0 == id);
        if data.is_null() {
            if let Some(i) = index {
                store.swap_remove(i);
                return 0;
            }
            return 1;
        }
        let mut bytes = Vec::new();
        if bytes.try_reserve_exact(n as usize).is_err() {
            return MEMORY;
        }
        ptr::copy_nonoverlapping(data, bytes.as_mut_ptr(), n as usize);
        bytes.set_len(n as usize);
        if let Some(i) = index {
            store[i].1 = bytes;
        } else {
            if store.try_reserve(1).is_err() {
                return MEMORY;
            }
            store.push((id, bytes));
        }
    }
    0
}
unsafe extern "system" fn set_name(p: *mut Header, name: *const u16) -> i32 {
    const KEY: Guid = guid(0x4cca5fd8_921f_42c8_8566_70caf2a9b741);
    if name.is_null() {
        return ARG;
    }
    unsafe {
        let mut n = 0usize;
        while name.add(n).read_unaligned() != 0 {
            n += 1;
            if n >= (isize::MAX as usize).min(u32::MAX as usize) / 2 {
                return ARG;
            }
        }
        set_data(p, &KEY, ((n + 1) * 2) as u32, name.cast())
    }
}
unsafe extern "system" fn set_interface(_: *mut Header, _: *const Guid, _: *mut c_void) -> i32 {
    UNSUPPORTED
}

// The registry exposes one render-only adapter. A null adapter denotes
// DXGI adapter zero, which can be a display-only device on DeadOS.
unsafe fn select(adapter: This) -> Result<Luid, i32> {
    if adapter.is_null() {
        let mut f = ptr::null_mut();
        let mut a = ptr::null_mut();
        unsafe {
            let hr = super::CreateDXGIFactory1(&super::FACTORY1, &mut f);
            if hr != 0 {
                return Err(hr);
            }
            let hr = super::enumerate(f, 0, &mut a);
            super::release(f);
            if hr != 0 {
                return Err(hr);
            }
            let result = select(a);
            super::release(a);
            return result;
        }
    }
    unsafe {
        if adapter.cast::<*const Method>().read() != super::ADAPTER_METHODS.as_ptr()
            || !(*adapter).software
        {
            return Err(UNSUPPORTED);
        }
        Ok((*adapter).luid)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub(crate) unsafe extern "system" fn D3D12CreateDevice(
    adapter: This,
    level: u32,
    iid: *const Guid,
    result: *mut *mut c_void,
) -> i32 {
    let out = result.cast::<*mut Header>();
    if !out.is_null() {
        unsafe { out.write(ptr::null_mut()) };
    }
    // Accept the base D3D12 creation requests on the CPU test adapter.
    // Do not advertise a complete feature level or shader model.
    match level {
        0x1000 | 0xb000 => (),
        0xb100 | 0xc000 | 0xc100 | 0xc200 => return UNSUPPORTED,
        _ => return ARG,
    }
    let luid = match unsafe { select(adapter) } {
        Ok(l) => l,
        Err(e) => return e,
    };
    if iid.is_null() || !supports(DEVICE, unsafe { iid.read_unaligned() }) {
        return NO_INTERFACE;
    }
    let _guard = lock();
    unsafe {
        let d = CURRENT;
        if !d.is_null() {
            if (*d).luid.low != luid.low || (*d).luid.high != luid.high {
                return UNSUPPORTED;
            }
            if (*d).failure != 0 {
                return REMOVED;
            }
            if out.is_null() {
                return 1;
            }
            return identify(d.cast(), iid, out);
        }
        if out.is_null() {
            return 1;
        }
        let hr = publish(
            Device {
                header: Header::new(ptr::null_mut(), DEVICE, &DEVICE_TABLE),
                luid,
                failure: 0,
                frames: resource::frame::Stats::default(),
                queues: Vec::new(),
                heaps: Vec::new(),
                buffers: Vec::new(),
                fences: Vec::new(),
                flip_windows: Vec::new(),
            },
            out,
        );
        if hr == 0 {
            CURRENT = out.read().cast();
        }
        hr
    }
}

unsafe fn validate(d: *mut Device, kind: Guid, iid: *const Guid, out: Out) -> i32 {
    if unsafe { (*d).failure } != 0 {
        return REMOVED;
    }
    if iid.is_null() || !supports(kind, unsafe { iid.read_unaligned() }) {
        return NO_INTERFACE;
    }
    if out.is_null() {
        return if matches!(kind, RESOURCE | FENCE | DESCRIPTORS | ROOT | PIPELINE) {
            1
        } else {
            UNEXPECTED
        };
    }
    0
}

unsafe fn fail(d: *mut Device, hr: i32) {
    unsafe {
        if (*d).failure == 0 {
            (*d).failure = hr;
            for &f in &(*d).fences {
                fence::complete(f, u64::MAX);
            }
        }
    }
}

unsafe extern "system" fn reason(d: *mut Device) -> i32 {
    let _guard = lock();
    unsafe { (*d).failure }
}
unsafe extern "system" fn nodes(_: *mut Device) -> u32 {
    1
}
unsafe extern "system" fn luid(d: *mut Device, out: *mut Luid) -> *mut Luid {
    unsafe {
        out.write_unaligned((*d).luid);
    }
    out
}
unsafe extern "system" fn feature(_: *mut Device, kind: u32, data: *mut u8, len: u32) -> i32 {
    if data.is_null() {
        return ARG;
    }
    unsafe {
        match kind {
            1 if len as usize == size_of::<Architecture>() => {
                if data.cast::<u32>().read_unaligned() != 0 {
                    return ARG;
                }
                data.cast::<Architecture>().write_unaligned(Architecture {
                    node: 0,
                    tiled: 0,
                    uma: 1,
                    coherent: 1,
                });
            }
            5 if len as usize == size_of::<FormatInfo>() => {
                let info = data.cast::<FormatInfo>();
                let format = (&raw const (*info).format).read_unaligned();
                if !resource::depth_format(format) && !resource::sample_format(format) {
                    return ARG;
                }
                (&raw mut (*info).planes).write(resource::planes(format) as u8);
            }
            20 if len as usize == size_of::<QueuePriority>() => {
                let q = data.cast::<QueuePriority>();
                let kind = (&raw const (*q).kind).read_unaligned();
                let priority = (&raw const (*q).priority).read_unaligned();
                (&raw mut (*q).supported)
                    .write_unaligned(i32::from(commands::supported(kind) && priority == 0));
            }
            _ => return ARG,
        }
    }
    0
}
