//! DirectDraw versions 1, 2, 4 and 7 share a COM identity and one primary.
use crate::{Handle, guid};
use alloc::alloc::{Layout, alloc, dealloc};
use core::sync::atomic::AtomicBool;
use core::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering},
};
use deados_bindings::ddraw::{PixelFormat, SurfaceDesc};
use seven::create_clipper;
use surface::create;
const UNSUPPORTED: i32 = 0x80004001u32 as i32;
const INVALID: i32 = 0x80070057u32 as i32;
const MEMORY: i32 = 0x8007000eu32 as i32;
const NO_INTERFACE: i32 = 0x80004002u32 as i32;
const IUNKNOWN: [u8; 16] = guid(0x00000000_0000_0000_c000_000000000046);
const DRAW: [u8; 16] = guid(0x6c14db80_a733_11ce_a521_0020af0be560);
const fn dd(n: u32) -> i32 {
    (0x88760000 | n) as i32
}

#[repr(transparent)]
struct Method(*const ());
// SAFETY: immutable COM tables contain only static function addresses.
unsafe impl Sync for Method {}
macro_rules! table {
    ($($f:ident),*) => { [$(Method($f as *const ())),*] };
}
mod palette;
mod seven;
mod two;
use palette::create_palette;
mod surface;
// Keep the number of pointer-width arguments exact for x86 stdcall.
unsafe extern "system" fn no1(_: usize) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn no2(_: usize, _: usize) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn no3(_: usize, _: usize, _: usize) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn no4(_: usize, _: usize, _: usize, _: usize) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn no5(_: usize, _: usize, _: usize, _: usize, _: usize) -> i32 {
    UNSUPPORTED
}

#[repr(C)]
struct Device {
    table: *const Method,
    draw2: *const Method,
    #[cfg(target_arch = "x86")]
    d3d: *const Method,
    #[cfg(target_arch = "x86")]
    d3d2: *const Method,
    #[cfg(target_arch = "x86")]
    d3d2_group: AtomicUsize,
    #[cfg(target_arch = "x86")]
    handles: core::cell::UnsafeCell<seven::Handles>,
    draw4: *const Method,
    #[cfg(target_arch = "x86")]
    d3d3: *const Method,
    draw7: *const Method,
    #[cfg(target_arch = "x86")]
    d3d7: *const Method,
    extended: bool,
    cooperative: AtomicBool,
    surface_lock: AtomicBool,
    // Distinct published counts share one allocation. Private holds keep
    // the parent's surface lock alive without affecting AddRef results.
    refs: [AtomicU32; 3],
    live: AtomicU32,
    window: AtomicUsize,
    exclusive: AtomicBool,
    mode: AtomicU32,
    primary: AtomicBool,
    resized: AtomicUsize,
}
unsafe fn object<T>(value: T, out: *mut *mut T) -> i32 {
    let p = unsafe { alloc(Layout::new::<T>()) }.cast::<T>();
    if p.is_null() {
        return MEMORY;
    }
    unsafe {
        p.write(value);
        out.write(p)
    }
    0
}
unsafe fn destroy<T>(p: *mut T) {
    unsafe {
        p.drop_in_place();
        dealloc(p.cast(), Layout::new::<T>())
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DirectDrawCreate(
    adapter: *const [u8; 16],
    out: *mut *mut c_void,
    outer: Handle,
) -> i32 {
    unsafe { make(adapter, out, outer, false) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DirectDrawCreateEx(
    adapter: *const [u8; 16],
    out: *mut *mut c_void,
    iid: *const [u8; 16],
    outer: Handle,
) -> i32 {
    if iid.is_null() || unsafe { iid.read_unaligned() } != seven::DRAW7 {
        if !out.is_null() {
            unsafe { out.write(ptr::null_mut()) };
        }
        return INVALID;
    }
    unsafe { make(adapter, out, outer, true) }
}

unsafe fn make(
    adapter: *const [u8; 16],
    out: *mut *mut c_void,
    outer: Handle,
    extended: bool,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) }
    if !adapter.is_null() || outer != 0 {
        return UNSUPPORTED;
    }
    unsafe {
        let hr = object(
            Device {
                table: DEVICE.as_ptr(),
                draw2: two::TABLE.as_ptr(),
                #[cfg(target_arch = "x86")]
                d3d: seven::ONE_TABLE.as_ptr(),
                #[cfg(target_arch = "x86")]
                d3d2: seven::TWO_TABLE.as_ptr(),
                #[cfg(target_arch = "x86")]
                d3d2_group: AtomicUsize::new(usize::MAX),
                #[cfg(target_arch = "x86")]
                handles: core::cell::UnsafeCell::new(seven::Handles::default()),
                draw4: seven::FOUR_TABLE.as_ptr(),
                #[cfg(target_arch = "x86")]
                d3d3: seven::THREE_TABLE.as_ptr(),
                draw7: seven::DRAW_TABLE.as_ptr(),
                #[cfg(target_arch = "x86")]
                d3d7: seven::D3D_TABLE.as_ptr(),
                extended,
                cooperative: AtomicBool::new(false),
                surface_lock: AtomicBool::new(false),
                refs: [AtomicU32::new(1), AtomicU32::new(0), AtomicU32::new(0)],
                live: AtomicU32::new(1),
                window: AtomicUsize::new(0),
                exclusive: AtomicBool::new(false),
                mode: AtomicU32::new(0),
                primary: AtomicBool::new(false),
                resized: AtomicUsize::new(0),
            },
            out.cast(),
        );
        if hr == 0 && extended {
            let device = out.read().cast::<Device>();
            out.write((&raw mut (*device).draw7).cast());
        }
        hr
    }
}
unsafe extern "system" fn query(
    p: *mut Device,
    iid: *const [u8; 16],
    out: *mut *mut Device,
) -> i32 {
    unsafe { query_from(p, iid, out, false) }
}

unsafe fn query_from(
    p: *mut Device,
    iid: *const [u8; 16],
    out: *mut *mut Device,
    _from_two: bool,
) -> i32 {
    if iid.is_null() || out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        let (interface, group) = match iid.read_unaligned() {
            IUNKNOWN | DRAW => (p, 0),
            two::IID => ((&raw mut (*p).draw2).cast(), 2),
            seven::DRAW4 => ((&raw mut (*p).draw4).cast(), 1),
            #[cfg(target_arch = "x86")]
            seven::D3D if !(*p).extended => ((&raw mut (*p).d3d).cast(), 0),
            #[cfg(target_arch = "x86")]
            seven::D3D2 if !(*p).extended => {
                // The first successful query ties IDirect3D2 to the
                // querying DirectDraw or DirectDraw2 count.
                let _ = (*p).d3d2_group.compare_exchange(
                    usize::MAX,
                    if _from_two { 2 } else { 0 },
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                );
                (
                    (&raw mut (*p).d3d2).cast(),
                    (*p).d3d2_group.load(Ordering::Relaxed),
                )
            }
            #[cfg(target_arch = "x86")]
            seven::D3D3 if !(*p).extended => ((&raw mut (*p).d3d3).cast(), 1),
            seven::DRAW7 => ((&raw mut (*p).draw7).cast(), 0),
            #[cfg(target_arch = "x86")]
            seven::D3D7 if (*p).extended => ((&raw mut (*p).d3d7).cast(), 0),
            _ => return NO_INTERFACE,
        };
        add_group(p, group);
        out.write(interface)
    };
    0
}
unsafe extern "system" fn add(p: *mut Device) -> u32 {
    unsafe { add_group(p, 0) }
}
unsafe extern "system" fn release(p: *mut Device) -> u32 {
    unsafe { drop_group(p, 0) }
}
unsafe fn add_ref(p: *mut Device, four: bool) -> u32 {
    unsafe { add_group(p, four as usize) }
}
unsafe fn drop_ref(p: *mut Device, four: bool) -> u32 {
    unsafe { drop_group(p, four as usize) }
}
unsafe fn add_group(p: *mut Device, group: usize) -> u32 {
    unsafe {
        hold(p);
        (*p).refs[group].fetch_add(1, Ordering::Relaxed) + 1
    }
}
unsafe fn drop_group(p: *mut Device, group: usize) -> u32 {
    unsafe {
        let n = (*p).refs[group].fetch_sub(1, Ordering::AcqRel) - 1;
        unhold(p);
        n
    }
}
unsafe fn hold(p: *mut Device) {
    unsafe {
        (*p).live.fetch_add(1, Ordering::Relaxed);
    }
}
unsafe fn unhold(p: *mut Device) {
    if unsafe { (*p).live.fetch_sub(1, Ordering::AcqRel) } == 1 {
        unsafe {
            restore(p);
            destroy(p)
        }
    }
}
fn rgb(bits: u32) -> PixelFormat {
    let (red, green, blue) = if bits == 8 {
        (0, 0, 0)
    } else if bits == 16 {
        (0xf800, 0x7e0, 0x1f)
    } else {
        (0xff0000, 0xff00, 0xff)
    };
    PixelFormat {
        size: 32,
        flags: if bits == 8 { 0x60 } else { 0x40 },
        bits,
        red,
        green,
        blue,
        ..Default::default()
    }
}
fn current() -> SurfaceDesc {
    let (width, height) = unsafe {
        (
            crate::GetSystemMetrics(0) as u32,
            crate::GetSystemMetrics(1) as u32,
        )
    };
    SurfaceDesc {
        size: size_of::<SurfaceDesc>() as u32,
        flags: 0x4100e,
        width,
        height,
        pitch: (4 * width) as i32,
        format: rgb(32),
        refresh: 60,
        ..Default::default()
    }
}
// Exclusive applications render to a private indexed or 16-bit display inside their
// existing top-level window. The desktop compositor stays in native colour.
const MODES: &[(u32, u32)] = &[(640, 480), (800, 600), (1024, 768)];
fn mode_id(w: u32, h: u32, bits: u32) -> u32 {
    (u32::from(bits == 8) << 31) | (w << 16) | h
}
fn software(width: u32, height: u32, bits: u32) -> SurfaceDesc {
    SurfaceDesc {
        size: size_of::<SurfaceDesc>() as u32,
        flags: 0x4100e,
        width,
        height,
        pitch: (bits / 8 * width) as i32,
        format: rgb(bits),
        refresh: 60,
        ..Default::default()
    }
}
fn display(p: &Device) -> SurfaceDesc {
    let mode = p.mode.load(Ordering::Acquire);
    if mode == 0 {
        current()
    } else {
        software(
            (mode >> 16) & 32767,
            mode & 65535,
            if mode >> 31 != 0 { 8 } else { 16 },
        )
    }
}
unsafe extern "system" fn mode(p: *mut Device, out: *mut SurfaceDesc) -> i32 {
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<SurfaceDesc>() {
        return INVALID;
    }
    unsafe { out.write(display(&*p)) }
    0
}
type Callback = unsafe extern "system" fn(*mut SurfaceDesc, Handle) -> i32;
unsafe extern "system" fn enumerate(
    _: Handle,
    flags: u32,
    filter: *const SurfaceDesc,
    ctx: Handle,
    callback: Option<Callback>,
) -> i32 {
    let Some(f) = callback else { return INVALID };
    if flags & !1 != 0 {
        return UNSUPPORTED;
    }
    for mut d in core::iter::once(current()).chain(
        MODES
            .iter()
            .flat_map(|&(w, h)| [software(w, h, 16), software(w, h, 8)]),
    ) {
        if let Some(test) = unsafe { filter.as_ref() } {
            if test.size != d.size {
                return INVALID;
            }
            if test.flags & 4 != 0 && test.width != d.width
                || test.flags & 2 != 0 && test.height != d.height
                || test.flags & 0x1000 != 0 && test.format.bits != d.format.bits
            {
                continue;
            }
        }
        if unsafe { f(&mut d, ctx) } == 0 {
            break;
        }
    }
    0
}
unsafe extern "system" fn cooperative(p: *mut Device, window: Handle, flags: u32) -> i32 {
    if flags & !0x5f != 0 {
        return UNSUPPORTED;
    }
    let exclusive = match flags & 0x19 {
        0x11 if window != 0 => true,
        8 => false,
        _ => return INVALID,
    };
    if window != 0 && unsafe { crate::IsWindow(window) } == 0 {
        return INVALID;
    }
    let device = unsafe { &*p };
    if !exclusive || window != device.window.load(Ordering::Acquire) {
        unsafe {
            restore(p);
        }
    }
    device.window.store(window, Ordering::Release);
    device.exclusive.store(exclusive, Ordering::Release);
    device.cooperative.store(true, Ordering::Release);
    0
}
unsafe extern "system" fn set_mode(p: *mut Device, w: u32, h: u32, bits: u32) -> i32 {
    let device = unsafe { &*p };
    if !device.exclusive.load(Ordering::Acquire) {
        return dd(225);
    }
    if !matches!(bits, 8 | 16) || !MODES.contains(&(w, h)) {
        return dd(120);
    }
    if device.primary.load(Ordering::Acquire) {
        return dd(430);
    }
    // A desktop-sized borderless popup would otherwise cover unrelated
    // windows outside the virtual display. Keep the display origin at (0,0)
    // for clients using screen coordinates for mouse input.
    let window = device.window.load(Ordering::Acquire);
    let mut bounds = crate::Rect::default();
    let desktop = current();
    if window != 0
        && (device.resized.load(Ordering::Acquire) == window
            || (unsafe { crate::GetWindowLongW(window, -16) } as u32 & 0xc0c00000 == 0x80000000
                && unsafe { crate::GetWindowRect(window, &mut bounds) } != 0
                && (bounds.left, bounds.top, bounds.right, bounds.bottom)
                    == (0, 0, desktop.width as i32, desktop.height as i32)
                && (w, h) != (desktop.width, desktop.height)))
    {
        if unsafe { crate::MoveWindow(window, 0, 0, w as i32, h as i32, 1) } == 0 {
            return UNSUPPORTED;
        }
        device.resized.store(window, Ordering::Release);
    }
    device.mode.store(mode_id(w, h, bits), Ordering::Release);
    0
}
unsafe extern "system" fn restore(p: *mut Device) -> i32 {
    let device = unsafe { &*p };
    device.mode.store(0, Ordering::Release);
    let window = device.resized.swap(0, Ordering::AcqRel);
    if window != 0 && unsafe { crate::IsWindow(window) } != 0 {
        let desktop = current();
        if unsafe {
            crate::MoveWindow(window, 0, 0, desktop.width as i32, desktop.height as i32, 1)
        } == 0
        {
            return UNSUPPORTED;
        }
    }
    0
}
static DEVICE: [Method; 23] = table!(
    query,
    add,
    release,
    no1,
    create_clipper,
    create_palette,
    create,
    no3,
    enumerate,
    no5,
    no1,
    no3,
    mode,
    no3,
    no2,
    no2,
    no2,
    no2,
    no2,
    restore,
    cooperative,
    set_mode,
    no3
);
