//! DirectWrite interfaces from the published dwrite.h, dwrite_1.h, dwrite_2.h and dwrite_3.h declarations.
//! A COM reference owns the object and every interface it retains. Private
//! fields follow the vtable pointer, never a caller's interface record.
use alloc::{
    alloc::{Layout, alloc, dealloc},
    vec::Vec,
};
use core::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicPtr, AtomicU32, Ordering},
};
type Guid = [u8; 16];
type This = *mut Header;
type Out = *mut This;
type Ptr = *mut c_void;
const INVALID: i32 = 0x80070057u32 as i32;
const POINTER: i32 = 0x80004003u32 as i32;
const UNSUPPORTED: i32 = 0x80004001u32 as i32;
const NO_INTERFACE: i32 = 0x80004002u32 as i32;
const MEMORY: i32 = 0x8007000eu32 as i32;
const FAIL: i32 = 0x80004005u32 as i32;
const SHORT: i32 = 0x8007007au32 as i32;
use crate::guid;
const UNKNOWN: Guid = guid(0x00000000_0000_0000_c000_000000000046);
const FACTORY1: Guid = guid(0x30572f99_dac6_41db_a16e_0486307e606a);
const FACTORY3: Guid = guid(0x9a1b41c3_d3bb_466a_87fc_fe67556a3b65);
const FACTORY2: Guid = guid(0x0439fc60_ca44_4994_8dee_3a9af7b732ec);
const FACTORY: Guid = guid(0xb859ee5a_d838_4b5b_a2e8_1adc7d93db48);

// Each immutable slot contains an extern "system" method with the SDK
// argument widths. Pointers stay pointers, including during const evaluation.
#[repr(transparent)]
struct Method(*const ());
// SAFETY: shared tables contain only static function addresses.
unsafe impl Sync for Method {}
#[repr(C)]
pub(crate) struct Header {
    methods: *const Method,
    refs: AtomicU32,
    iid: Guid,
    destroy: unsafe fn(This),
}
#[repr(C)]
struct Object<T> {
    header: Header,
    value: T,
}
const _: () = {
    assert!(core::mem::offset_of!(Header, methods) == 0);
    assert!(core::mem::offset_of!(Object<()>, header) == 0);
    assert!(size_of::<Method>() == size_of::<This>());
};
unsafe fn destroy<T>(this: This) {
    unsafe {
        ptr::drop_in_place(this.cast::<Object<T>>());
        dealloc(this.cast(), Layout::new::<Object<T>>())
    }
}
unsafe fn value<'a, T>(this: This) -> &'a T {
    unsafe { &(*this.cast::<Object<T>>()).value }
}
unsafe fn create<T>(out: Out, methods: &'static [Method], iid: Guid, v: T) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    let obj = unsafe { alloc(Layout::new::<Object<T>>()) }.cast::<Object<T>>();
    unsafe {
        out.write(obj.cast());
        if obj.is_null() {
            return MEMORY;
        }
        obj.write(Object {
            header: Header {
                methods: methods.as_ptr(),
                refs: AtomicU32::new(1),
                iid,
                destroy: destroy::<T>,
            },
            value: v,
        })
    }
    0
}
unsafe extern "system" fn query(this: This, iid: *const Guid, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(ptr::null_mut());
        if iid.is_null() {
            return INVALID;
        }
        let supported = (*this).iid;
        if *iid != UNKNOWN
            && *iid != supported
            && !(supported == FACTORY && matches!(*iid, FACTORY1 | FACTORY2 | FACTORY3))
            && !(supported == files::LOADER && *iid == files::LOCAL_LOADER)
            && !(supported == fonts::COLLECTION && *iid == fonts::COLLECTION1)
            && !(supported == fonts::FACE
                && matches!(*iid, fonts::FACE1 | fonts::FACE2 | fonts::FACE3))
            && !(supported == fonts::FAMILY && matches!(*iid, fonts::LIST | fonts::FAMILY1))
        {
            return NO_INTERFACE;
        }
        add(this);
        out.write(this)
    }
    0
}
unsafe extern "system" fn add(this: This) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
unsafe extern "system" fn release(this: This) -> u32 {
    let count = unsafe { (*this).refs.fetch_sub(1, Ordering::AcqRel) } - 1;
    if count == 0 {
        unsafe { ((*this).destroy)(this) }
    }
    count
}
macro_rules! table{
    ($name:ident,$n:literal,$($method:expr),+ $(,)?)=>{
        static $name:[Method;$n]=[
            Method(query as *const ()),Method(add as *const ()),Method(release as *const ()),
            $(Method($method as *const ())),+
        ];
    }
}
// Unimplemented methods must still pop the right argument bytes on i686.
macro_rules! unavailable{
    ($name:ident $(,$arg:ty)*)=>{
        unsafe extern "system" fn $name(_:This,$(_:$arg,)* out:Out)->i32{
            if !out.is_null(){unsafe{out.write(ptr::null_mut())}}
            UNSUPPORTED
        }
    }
}
mod files;
mod fonts;
pub(crate) use fonts::outline_bytes;
mod custom;
mod format;
unavailable!(file_reference, Ptr, Ptr);
unavailable!(interop);
unavailable!(layout, Ptr, u32, Ptr, f32, f32);
unavailable!(gdi_layout, Ptr, u32, Ptr, f32, f32, f32, Ptr, i32);
unavailable!(ellipsis, Ptr);
unavailable!(analyzer);
// Appended IDWriteFactory1 and IDWriteFactory2 slots, in SDK order.
unsafe extern "system" fn eudc(_: This, out: Out, _: i32) -> i32 {
    if !out.is_null() {
        unsafe { out.write(ptr::null_mut()) };
    }
    UNSUPPORTED
}
unavailable!(custom1, f32, f32, f32, f32, u32, u32);
unavailable!(builder);
unavailable!(color_run, f32, f32, Ptr, Ptr, u32, Ptr, u32);
unavailable!(custom2, f32, f32, f32, f32, u32, u32, u32);
unavailable!(face_ref_path, Ptr, Ptr, u32, u32);
unavailable!(from_set, Ptr);
unavailable!(download_queue);
mod raster;
table!(
    METHODS,
    40,
    fonts::collection,
    custom::collection,
    custom::register::<true>,
    custom::unregister::<true>,
    file_reference,
    custom::reference,
    fonts::file_face,
    format::rendering,
    format::monitor,
    format::custom,
    custom::register::<false>,
    custom::unregister::<false>,
    format::text,
    format::typography,
    interop,
    layout,
    gdi_layout,
    ellipsis,
    analyzer,
    fonts::fallback::substitution,
    raster::analysis,
    eudc,
    custom1,
    fonts::fallback::system,
    builder,
    color_run,
    custom2,
    raster::analysis_as::<false>,
    // IDWriteFactory3. The file overload precedes the path overload
    // in the Windows ABI even though dwrite_3.h declares the path first.
    raster::analysis_as::<true>,
    custom2,
    fonts::create_reference,
    face_ref_path,
    fonts::font_set,
    builder,
    from_set,
    fonts::collection1,
    download_queue,
);

static SHARED: AtomicPtr<Header> = AtomicPtr::new(ptr::null_mut());
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DWriteCreateFactory(kind: u32, iid: *const Guid, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if iid.is_null() || kind > 1 {
        return INVALID;
    }
    let requested = unsafe { *iid };
    if !matches!(
        requested,
        FACTORY | FACTORY1 | FACTORY2 | FACTORY3 | UNKNOWN
    ) {
        return NO_INTERFACE;
    }
    if kind == 1 {
        return unsafe { create(out, &METHODS, FACTORY, custom::Factory::default()) };
    }
    unsafe { shared::<custom::Factory>(&SHARED, out, &METHODS, FACTORY) }
}

// Each process holds the initial reference to its shared factory and
// system font loader. The caller receives a separate COM reference.
unsafe fn shared<T: Default>(
    slot: &AtomicPtr<Header>,
    out: Out,
    methods: &'static [Method],
    iid: Guid,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    let mut factory = slot.load(Ordering::Acquire);
    if factory.is_null() {
        let status = unsafe { create(&mut factory, methods, iid, T::default()) };
        if status < 0 {
            return status;
        }
        if let Err(winner) = slot.compare_exchange(
            ptr::null_mut(),
            factory,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            unsafe { release(factory) };
            factory = winner;
        }
    }
    unsafe {
        add(factory);
        out.write(factory)
    }
    0
}

unsafe fn string<'a>(s: *const u16, max: usize) -> Result<&'a [u16], i32> {
    if s.is_null() {
        return Err(INVALID);
    }
    for n in 0..=max {
        if unsafe { *s.add(n) } == 0 {
            return Ok(unsafe { core::slice::from_raw_parts(s, n) });
        }
    }
    Err(INVALID)
}
unsafe fn copy(s: &[u16], out: *mut u16, size: u32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    if size as usize <= s.len() {
        return SHORT;
    }
    unsafe {
        ptr::copy_nonoverlapping(s.as_ptr(), out, s.len());
        out.add(s.len()).write(0)
    }
    0
}
