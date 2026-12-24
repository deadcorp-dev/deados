//! Explicit depth attachments. A surface holds a COM reference to its
//! attachment. A 3D device captures the current plane separately at creation.
use super::*;
use surface::{Surface, drop_surface};

pub(super) const ZBUFFER: u32 = 0x20000;
pub(super) const D16: PixelFormat = PixelFormat {
    size: 32,
    flags: 0x400,
    fourcc: 0,
    bits: 16,
    red: 0,
    green: 0xffff,
    blue: 0,
    alpha: 0,
};
// In DDPIXELFORMAT the RGB masks alias stencil depth, Z mask and stencil
// mask. The Windows HAL enumerates these masks but exposes a lock with
// stencil in the high byte, matching the private rasterizer representation.
pub(super) const D24S8: PixelFormat = PixelFormat {
    size: 32,
    flags: 0x4400,
    fourcc: 0,
    bits: 32,
    red: 8,
    green: 0xffffff00,
    blue: 0xff,
    alpha: 0,
};

pub(super) fn format(p: PixelFormat) -> Result<PixelFormat, i32> {
    for f in [D16, D24S8] {
        if (p.size, p.flags, p.bits, p.red, p.green, p.blue)
            == (f.size, f.flags, f.bits, f.red, f.green, f.blue)
        {
            return Ok(f);
        }
    }
    Err(dd(145))
}

pub(super) unsafe extern "system" fn attach(p: *mut Surface, z: *mut Surface) -> i32 {
    let target = unsafe { &*p };
    if !unsafe { Surface::belongs(z, target.owner) } {
        return INVALID;
    }
    let depth = unsafe { &*z };
    if target.desc.caps[0] & surface::TARGET == 0
        || depth.desc.caps[0] & ZBUFFER == 0
        || target.desc.width != depth.desc.width
        || target.desc.height != depth.desc.height
    {
        return dd(10);
    }
    let _guard = target.guard();
    let state = unsafe { &mut *target.state() };
    if state.attached == z {
        return dd(410);
    }
    if !state.attached.is_null() {
        return dd(10);
    }
    unsafe { surface::retain(z) };
    state.attached = z;
    0
}

pub(super) unsafe extern "system" fn detach(p: *mut Surface, flags: u32, z: *mut Surface) -> i32 {
    if flags != 0 || z.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = (*p).guard();
        let state = &mut *(*p).state();
        if state.attached != z {
            return dd(460);
        }
        state.attached = ptr::null_mut();
        drop_surface(z);
    }
    0
}

// Take a reference while the link is stable. Both getters transfer this
// reference to the caller, including the enumeration callback.
unsafe fn lookup(p: *mut Surface, caps: [u32; 4]) -> *mut Surface {
    unsafe {
        let _guard = (*p).guard();
        let z = (*(*p).state()).attached;
        if !z.is_null()
            && caps
                .iter()
                .zip((*z).desc.caps)
                .all(|(&want, have)| want & have == want)
        {
            surface::retain(z);
            z
        } else {
            ptr::null_mut()
        }
    }
}
pub(super) unsafe extern "system" fn get(
    p: *mut Surface,
    caps: *const [u32; 4],
    out: *mut *mut Surface,
) -> i32 {
    if out.is_null() || caps.is_null() {
        return INVALID;
    }
    let found = unsafe { lookup(p, caps.read_unaligned()) };
    unsafe { out.write(found) };
    if found.is_null() { dd(255) } else { 0 }
}
type EnumSurface = unsafe extern "system" fn(*mut Surface, *mut SurfaceDesc2, Handle) -> i32;
pub(super) unsafe extern "system" fn enumerate_attached(
    p: *mut Surface,
    ctx: Handle,
    callback: Option<EnumSurface>,
) -> i32 {
    let Some(f) = callback else {
        return INVALID;
    };
    let found = unsafe { lookup(p, [0; 4]) };
    if !found.is_null() {
        // Never call application code under the DirectDraw lock.
        let mut desc = unsafe { (*found).desc };
        unsafe { f(found, &mut desc, ctx) };
    }
    0
}

// A renderer sample occupies one u32, while a D16 Lock exposes a contiguous
// array of WORDs. Compact forward and expand backward so overlapping stores
// never overwrite unread samples. The exclusive Lock interval prevents any
// renderer access before the native layout is restored.
pub(super) fn pack(words: &mut [u32]) {
    for i in 0..words.len().div_ceil(2) {
        let lo = words[i * 2] & 0xffff;
        let hi = words.get(i * 2 + 1).copied().unwrap_or(0);
        words[i] = lo | hi << 16;
    }
}
pub(super) fn expand(words: &mut [u32]) {
    for i in (0..words.len()).rev() {
        words[i] = (words[i / 2] >> ((i & 1) * 16)) & 0xffff;
    }
}
