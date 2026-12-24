//! Shared x86 and x64 D3D10/11 provider. D3D11 devices allow concurrent resource
//! creation. The caller serializes commands on each immediate context.
use super::{Guid, INVALID, Method, NO_INTERFACE, This, UNKNOWN, UNSUPPORTED};
use crate::{Handle, guid};
use alloc::alloc::{Layout, alloc, dealloc};
use core::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering},
};

mod adapter;
use adapter::{DxgiDevice, device_query};
mod pipeline;
pub(super) use pipeline::draw12;
mod program;
use pipeline::*;
mod resource;
pub(super) use resource::packed::Color8;
pub(super) use resource::unorm::{MAX16, MAX24, quantize};
pub(super) use resource::{Compression, flat_color_bytes};
mod swap;
mod tables;
use resource::*;
pub(super) use swap::create_swap;
use swap::*;
use tables::*;

const ARG: i32 = 0x80070057u32 as i32;
const MEMORY: i32 = 0x8007000eu32 as i32;
const DEVICE: Guid = guid(0xdb6f6ddb_ac77_4e88_8253_819df9bbf140);
const CONTEXT: Guid = guid(0xc0bfa96c_e089_44fb_8eaf_26f8796190da);
const CHILD: Guid = guid(0x1841e5c8_16b0_489b_bcc8_44cfb0d5deae);

fn allocate<T>(value: T) -> *mut T {
    unsafe {
        let p = alloc(Layout::new::<T>()).cast::<T>();
        if !p.is_null() {
            p.write(value);
        }
        p
    }
}

// One atomic transition decides who frees a bound object when Release
// races with unbinding. Low 32 bits count COM references, high 32 bits
// count internal pins. Pins keep the allocation alive without creating
// a device -> context -> child -> device ownership cycle.
const PIN: u64 = 1 << 32;

// Use field pointers here. A worker acquiring a reference must not borrow
// an entire object whose context-owned fields may be changing during a draw.
trait Interface: Sized {
    unsafe fn supports(this: *mut Self, id: Guid) -> bool;
    unsafe fn refs(this: *mut Self) -> *const AtomicU64;
    unsafe fn device(_: *mut Self) -> *mut Device {
        ptr::null_mut()
    }
    unsafe fn decrement(this: *mut Self, amount: u64) -> u64 {
        unsafe { (*Self::refs(this)).fetch_sub(amount, Ordering::AcqRel) }
    }
    unsafe fn destroy(this: *mut Self);
    unsafe fn retain(this: *mut Self) -> u32 {
        unsafe {
            let old = (*Self::refs(this)).fetch_add(1, Ordering::Relaxed) as u32;
            if old == 0 {
                let device = Self::device(this);
                if !device.is_null() {
                    add(device);
                }
            }
            old + 1
        }
    }
    unsafe fn drop_ref(this: *mut Self) -> u32 {
        unsafe {
            // Read the owner while this reference still protects the object.
            // Another thread may drop the last pin immediately afterwards.
            let device = Self::device(this);
            let old = Self::decrement(this, 1);
            if old == 1 {
                Self::destroy(this);
            }
            if old as u32 == 1 && !device.is_null() {
                release(device);
            }
            old as u32 - 1
        }
    }
}

unsafe extern "system" fn query<T: Interface>(
    this: *mut T,
    id: *const Guid,
    out: *mut *mut T,
) -> i32 {
    if out.is_null() {
        return 0x80004003u32 as i32;
    }
    unsafe {
        out.write(ptr::null_mut());
        if id.is_null() || !(id.read() == UNKNOWN || T::supports(this, id.read())) {
            return NO_INTERFACE;
        }
        T::retain(this);
        out.write(this);
    }
    0
}

unsafe extern "system" fn add<T: Interface>(this: *mut T) -> u32 {
    unsafe { T::retain(this) }
}
unsafe extern "system" fn release<T: Interface>(this: *mut T) -> u32 {
    unsafe { T::drop_ref(this) }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Api {
    Ten,
    TenOne,
    Eleven,
}

const TEN_CHILD: Guid = guid(0x9b7e4c00_342c_4106_a19f_4f2704f689f0);
const TEN_DEVICE: Guid = guid(0x9b7e4c0f_342c_4106_a19f_4f2704f689f0);
const TEN_DEVICE1: Guid = guid(0x9b7e4c8f_342c_4106_a19f_4f2704f689f0);

#[repr(C)]
struct Device {
    table: *const Method,
    refs: AtomicU64,
    dxgi: DxgiDevice,
    flags: u32,
    api: Api,
    level: u32,
    fault: AtomicI32,
    measuring: AtomicU32,
    context: Immediate,
    // Weak entries. Drop the context and its bindings before this list.
    states: StateCache,
}

#[repr(C)]
struct Immediate {
    table: *const Method,
    refs: AtomicU64,
    device: *mut Device,
    state: Pipeline,
    counters: Counters,
    coverage: deados_softgl::CoverageSource,
    batch: Batch,
}

impl Interface for Device {
    unsafe fn supports(this: *mut Self, id: Guid) -> bool {
        match unsafe { (*this).api } {
            Api::Eleven => id == DEVICE,
            Api::Ten | Api::TenOne => matches!(id, TEN_DEVICE | TEN_DEVICE1),
        }
    }
    unsafe fn refs(this: *mut Self) -> *const AtomicU64 {
        unsafe { &raw const (*this).refs }
    }
    unsafe fn destroy(this: *mut Self) {
        unsafe {
            ptr::drop_in_place(this);
            dealloc(this.cast(), Layout::new::<Self>())
        }
    }
}

impl Interface for Immediate {
    unsafe fn supports(_: *mut Self, id: Guid) -> bool {
        matches!(id, CONTEXT | CHILD)
    }
    unsafe fn refs(this: *mut Self) -> *const AtomicU64 {
        unsafe { &raw const (*this).refs }
    }
    unsafe fn device(this: *mut Self) -> *mut Device {
        unsafe { (*this).device }
    }
    // The context storage is embedded in the device.
    unsafe fn destroy(_: *mut Self) {}
}

pub(crate) unsafe fn create_device(
    api: Api,
    adapter: Handle,
    flags: u32,
    selected: u32,
    desc: *const c_void,
    swap: *mut Handle,
    device: *mut Handle,
    level: *mut u32,
    context: *mut Handle,
) -> i32 {
    if (api != Api::Eleven && flags & 1 == 0) || flags & !0x21 != 0 {
        return UNSUPPORTED;
    }
    if !swap.is_null() && desc.is_null() {
        return ARG;
    }
    let dxgi = match unsafe { DxgiDevice::new(api, adapter) } {
        Ok(dxgi) => dxgi,
        Err(hr) => return hr,
    };
    if device.is_null() && context.is_null() && swap.is_null() {
        if !level.is_null() {
            unsafe { level.write(selected) };
        }
        return 1; // S_FALSE, the caller requested no objects.
    }
    let d = allocate(Device {
        api,
        dxgi,
        table: if api == Api::Eleven {
            DEVICE_TABLE.as_ptr()
        } else {
            TEN_TABLE.as_ptr()
        },
        refs: AtomicU64::new(1),
        flags: if api == Api::Ten {
            flags & !0x20
        } else {
            flags
        },
        level: selected,
        fault: AtomicI32::new(0),
        measuring: AtomicU32::new(0),
        states: StateCache::new(),
        context: Immediate {
            table: CONTEXT_TABLE.as_ptr(),
            refs: AtomicU64::new(0),
            device: ptr::null_mut(),
            state: Pipeline::default(),
            counters: Counters::default(),
            batch: Batch::new(),
            coverage: crate::graphics_api::coverage::provider::<
                { crate::graphics_api::coverage::D3D },
            >(),
        },
    });
    if d.is_null() {
        return MEMORY;
    }
    unsafe {
        (*d).context.device = d;
        (*d).dxgi.device = d;
        // Hold the only external device reference until the chain and its
        // back buffer have been created. Publish no partial result on failure.
        if !swap.is_null() {
            let mut factory = ptr::null_mut();
            let mut hr = (*d).dxgi.factory(&mut factory);
            if hr == 0 {
                hr = create_swap(factory, d.cast(), desc.cast(), swap.cast());
                super::release(factory);
            }
            if hr != 0 {
                release(d);
                return hr;
            }
        }
        if !context.is_null() {
            immediate(d, context.cast());
        }
        if !level.is_null() {
            level.write(feature_level(d));
        }
        if device.is_null() {
            release(d);
        } else {
            device.write(d as Handle);
        }
    }
    0
}

unsafe extern "system" fn immediate(d: *mut Device, out: *mut *mut Immediate) {
    if !out.is_null() {
        unsafe {
            let ctx = &raw mut (*d).context;
            add(ctx);
            out.write(ctx);
        }
    }
}

unsafe fn owner(d: *mut Device, out: *mut *mut Device) {
    if !out.is_null() {
        unsafe {
            add(d);
            out.write(d);
        }
    }
}

unsafe extern "system" fn context_device(ctx: *mut Immediate, out: *mut *mut Device) {
    unsafe { owner((*ctx).device, out) }
}

unsafe extern "system" fn feature_level(d: *mut Device) -> u32 {
    unsafe { (*d).level }
}
unsafe extern "system" fn flags(d: *mut Device) -> u32 {
    unsafe { (*d).flags }
}
unsafe extern "system" fn reason(d: *mut Device) -> i32 {
    unsafe { (*d).fault.load(Ordering::Relaxed) }
}
unsafe extern "system" fn zero(_: *mut c_void) -> u32 {
    0
}
// The single-threaded context owns the binding pins until the pending
// triangles are resolved. No view or resource data may be borrowed here.
unsafe fn resolve_draws(ctx: *mut Immediate) {
    unsafe {
        if (*ctx).batch.resolve(&(*ctx).state).is_none() {
            fault(ctx);
        }
    }
}

unsafe extern "system" fn flush_commands(ctx: *mut Immediate) {
    unsafe {
        if (*ctx).batch.flush_commands(&(*ctx).state).is_none() {
            fault(ctx);
        }
    }
}

// Void commands have no HRESULT channel. Latch an error and refuse
// subsequent readback and presentation rather than displaying stale pixels.
unsafe fn fault(ctx: *mut Immediate) {
    unsafe {
        (*(*ctx).device).fault.store(INVALID, Ordering::Relaxed);
    }
}
