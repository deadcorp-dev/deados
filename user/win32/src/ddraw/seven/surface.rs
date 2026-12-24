//! Windowed color and depth surfaces. A render target lends its color storage to
//! the renderer until the last device reference is released.
use super::*;
use crate::{Point, Rect};
use alloc::vec::Vec;
use clipper::Clipper;
use core::cell::UnsafeCell;
use depth::{ZBUFFER, attach, detach, enumerate_attached, get};

const IID1: [u8; 16] = guid(0x6c14db81_a733_11ce_a521_0020af0be560);
const IID4: [u8; 16] = guid(0x0b2b8630_ad35_11d0_8ea6_00609797ea5b);
const IID: [u8; 16] = guid(0x06675a80_3b9b_11d2_b92f_00609797ea5b);
const PLAIN: u32 = 0x40;
const PRIMARY: u32 = 0x200;
pub(super) const SYSTEM: u32 = 0x800;
pub(super) const TEXTURE: u32 = 0x1000;
pub(super) const TARGET: u32 = 0x2000;
const VIDEO: u32 = 0x4000;
const LOCAL: u32 = 0x1000_0000;
pub(super) const BUSY: i32 = dd(430);
const LOST: i32 = dd(450);
// Original surface calls consume DDSCAPS and DDSURFACEDESC, including
// the lock output. Never expose a later surface vtable to this caller.
static ORIGINAL: [Method; 36] = table!(
    identify,
    retain,
    drop_surface,
    no2,
    no2,
    blt,
    no4,
    no6,
    no3,
    no3,
    no4,
    no3,
    no3,
    no2,
    original_caps,
    get_clipper,
    no3,
    no2,
    no2,
    no3,
    no2,
    format,
    original_desc,
    no3,
    lost,
    original_lock,
    no2,
    no1,
    set_clipper,
    no3,
    no3,
    no2,
    unlock,
    no6,
    no2,
    no3
);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Version {
    One,
    Four,
    Seven,
}

static METHODS: [Method; 49] = table!(
    identify,
    retain,
    drop_surface,
    attach,
    no2,
    blt,
    no4,
    no6,
    detach,
    enumerate_attached,
    no4,
    no3,
    get,
    no2,
    caps,
    get_clipper,
    no3,
    no2,
    no2,
    no3,
    no2,
    format,
    description,
    no3,
    lost,
    lock,
    no2,
    no1,
    set_clipper,
    no3,
    no3,
    no2,
    unlock,
    no6,
    no2,
    no3,
    get_draw,
    no2,
    no2,
    no3,
    no5,
    no4,
    no2,
    no2,
    no1,
    no2,
    no2,
    no2,
    no2
);

#[repr(C)]
pub(super) struct Surface {
    // IDirectDrawSurface4 has the same first 45 slots as version 7.
    table: *const Method,
    #[cfg(target_arch = "x86")]
    pub(super) texture2: *const Method,
    pub(super) version: Version,
    // Low word counts COM references. The high word protects a captured
    // depth plane after DeleteAttachedSurface drops the public reference.
    refs: AtomicU64,
    pub(super) owner: *mut Device,
    pub(super) desc: SurfaceDesc2,
    state: UnsafeCell<Storage>,
}

#[derive(Default)]
pub(super) struct Storage {
    pub(super) pixels: Vec<u32>,
    pub(super) attached: *mut Surface,
    #[cfg(target_arch = "x86")]
    pub(super) depth: Option<crate::d3d9::legacy::DepthBuffer>,
    clip: *mut Clipper,
    locked: bool,
    pub(super) lost: bool,
    pub(super) revision: u64,
    #[cfg(target_arch = "x86")]
    pub(super) renderer: Option<crate::d3d9::legacy::Renderer>,
    // The original IDirect3DDevice shares this surface's IUnknown.
    #[cfg(target_arch = "x86")]
    pub(super) original_device: *mut three::HalDevice,
    #[cfg(target_arch = "x86")]
    pub(super) textures: [*mut Surface; crate::d3d9::legacy::TEXTURE_STAGES],
}

impl Surface {
    pub(super) unsafe fn belongs(p: *mut Surface, d: *mut Device) -> bool {
        !p.is_null()
            && unsafe {
                ((*p).table == METHODS.as_ptr() || (*p).table == ORIGINAL.as_ptr())
                    && (*p).owner == d
            }
    }

    // One lock per DirectDraw object serializes blits and draws across all
    // of its surfaces. The external Lock interval is tracked separately.
    pub(super) fn guard(&self) -> crate::d3d9::Guard {
        unsafe { crate::d3d9::Guard::new(&raw const (*self.owner).surface_lock) }
    }

    /// The caller holds the owner's guard and borrows each surface once.
    pub(super) unsafe fn state(&self) -> *mut Storage {
        self.state.get()
    }
}
impl Storage {
    pub(super) fn available(&self) -> Result<(), i32> {
        if self.lost {
            Err(LOST)
        } else if self.locked {
            Err(BUSY)
        } else {
            Ok(())
        }
    }
    pub(super) fn access(&mut self, write: bool) -> Result<&mut [u32], i32> {
        self.available()?;
        if write {
            self.revision = self.revision.wrapping_add(1);
        }
        #[cfg(target_arch = "x86")]
        if let Some(renderer) = self.renderer.as_mut() {
            return renderer.pixels(write).ok_or(LOST);
        }
        #[cfg(target_arch = "x86")]
        if let Some(depth) = self.depth.as_mut() {
            return depth.pixels(write).ok_or(LOST);
        }
        Ok(&mut self.pixels)
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        let s = self.state.get_mut();
        unsafe {
            if !s.attached.is_null() {
                drop_surface(s.attached);
            }
            if !s.clip.is_null() {
                clipper::drop_clipper(s.clip);
            }
            if self.desc.caps[0] & PRIMARY != 0 {
                (*self.owner).primary.store(false, Ordering::Release);
            }
            if self.version == Version::One {
                unhold(self.owner);
            } else {
                drop_ref(self.owner, self.version == Version::Four);
            }
        }
    }
}

pub(super) unsafe extern "system" fn create_surface(
    this: *mut *const Method,
    input: *const SurfaceDesc2,
    out: *mut *mut Surface,
    outer: Handle,
) -> i32 {
    unsafe {
        let version = if is_four(this) {
            Version::Four
        } else {
            Version::Seven
        };
        allocate(owner(this), version, input, out, outer)
    }
}

pub(in crate::ddraw) unsafe fn create_original(
    d: *mut Device,
    input: &SurfaceDesc,
    out: *mut *mut c_void,
    outer: Handle,
) -> i32 {
    let request = SurfaceDesc2 {
        size: size_of::<SurfaceDesc2>() as u32,
        flags: input.flags,
        height: input.height,
        width: input.width,
        format: input.format,
        caps: [input.caps, 0, 0, 0],
        ..Default::default()
    };
    unsafe { allocate(d, Version::One, &request, out.cast(), outer) }
}

unsafe fn allocate(
    d: *mut Device,
    version: Version,
    input: *const SurfaceDesc2,
    out: *mut *mut Surface,
    outer: Handle,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    if input.is_null() || unsafe { (*input).size } as usize != size_of::<SurfaceDesc2>() {
        return INVALID;
    }
    if !unsafe { (*d).cooperative.load(Ordering::Acquire) } {
        return dd(212);
    }
    if outer != 0 || unsafe { (*d).exclusive.load(Ordering::Acquire) } {
        return UNSUPPORTED;
    }
    let req = unsafe { &*input };
    let mut flags = req.caps[0];
    if req.flags & 1 == 0 || req.flags & !0x1007 != 0 || req.caps[1..] != [0; 3] {
        return UNSUPPORTED;
    }
    let primary = flags & PRIMARY != 0;
    let mut format = rgb(32);
    let (width, height) = if primary {
        if flags != PRIMARY || req.flags != 1 {
            return UNSUPPORTED;
        }
        let mode = current();
        flags |= 0x8000;
        (mode.width, mode.height)
    } else {
        if req.flags & 6 != 6 || req.width == 0 || req.height == 0 {
            return INVALID;
        }
        if !matches!(
            flags & !(SYSTEM | VIDEO | LOCAL | TARGET),
            PLAIN | TEXTURE | ZBUFFER
        ) || flags & TARGET != 0 && flags & (TEXTURE | ZBUFFER) != 0
            || flags & SYSTEM != 0 && flags & (VIDEO | LOCAL) != 0
        {
            return dd(100);
        }
        if flags & ZBUFFER != 0 {
            if req.flags & 0x1000 == 0 {
                return INVALID;
            }
            format = match depth::format(req.format) {
                Ok(f) => f,
                Err(e) => return e,
            };
        } else if req.flags & 0x1000 != 0 {
            let f = req.format;
            if (f.size, f.flags, f.bits, f.red, f.green, f.blue)
                != (32, 0x40, 32, 0xff0000, 0xff00, 0xff)
            {
                return dd(145);
            }
        }
        (req.width, req.height)
    };
    if flags & SYSTEM == 0 {
        flags |= VIDEO | LOCAL;
    }
    let mut state = Storage::default();
    if primary {
        if unsafe { (*d).primary.swap(true, Ordering::AcqRel) } {
            return dd(564);
        }
    } else {
        if width > 8192 || height > 8192 {
            return MEMORY;
        }
        let count = width as usize * height as usize;
        if state.pixels.try_reserve_exact(count).is_err() {
            return MEMORY;
        }
        state
            .pixels
            .resize(count, if flags & ZBUFFER != 0 { 0 } else { 0xff000000 });
    }
    let desc = SurfaceDesc2 {
        size: size_of::<SurfaceDesc2>() as u32,
        flags: 0x100f,
        width,
        height,
        pitch: (format.bits / 8 * width) as i32,
        format,
        caps: [flags, 0, 0, 0],
        ..Default::default()
    };
    // object drops its input on allocation failure, undoing both the
    // primary reservation and the parent reference.
    unsafe {
        if version == Version::One {
            hold(d);
        } else {
            add_ref(d, version == Version::Four);
        }
        object(
            Surface {
                table: if version == Version::One {
                    ORIGINAL.as_ptr()
                } else {
                    METHODS.as_ptr()
                },
                #[cfg(target_arch = "x86")]
                texture2: three::dx6::TEXTURE_TABLE.as_ptr(),
                version,
                refs: AtomicU64::new(1),
                owner: d,
                desc,
                state: UnsafeCell::new(state),
            },
            out,
        )
    }
}

pub(super) unsafe extern "system" fn identify(
    p: *mut Surface,
    iid: *const [u8; 16],
    out: *mut *mut Surface,
) -> i32 {
    if iid.is_null() || out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        let interface = match iid.read_unaligned() {
            IUNKNOWN => p,
            IID1 if (*p).version == Version::One => p,
            IID4 if (*p).version == Version::Four => p,
            IID if (*p).version == Version::Seven => p,
            #[cfg(target_arch = "x86")]
            three::HAL if (*p).version == Version::One && !(*(*p).owner).extended => {
                return three::query_hal(p, out.cast());
            }
            #[cfg(target_arch = "x86")]
            three::dx6::TEXTURE2 if (*p).version != Version::Seven => {
                (&raw mut (*p).texture2).cast()
            }
            _ => return NO_INTERFACE,
        };
        retain(p);
        out.write(interface);
    }
    0
}
pub(super) unsafe extern "system" fn retain(p: *mut Surface) -> u32 {
    unsafe { ((*p).refs.fetch_add(1, Ordering::Relaxed) + 1) as u32 }
}
pub(super) unsafe extern "system" fn drop_surface(p: *mut Surface) -> u32 {
    #[cfg(target_arch = "x86")]
    unsafe {
        // Exclude draws during weak handle removal and detachment of
        // the original HAL. Release the parent outside its own guard.
        if (*p).version == Version::One && (*p).desc.caps[0] & (TEXTURE | TARGET) != 0 {
            let guard = (*p).guard();
            let n = (*p).refs.fetch_sub(1, Ordering::AcqRel) - 1;
            if n == 0 {
                if (*p).desc.caps[0] & TEXTURE != 0 {
                    three::dx6::dx5::remove_texture(p);
                }
                let device = (*(*p).state()).original_device;
                if !device.is_null() {
                    three::destroy_original(device);
                }
                drop(guard);
                destroy(p);
            }
            return n as u32;
        }
    }
    unsafe { release_ref(p, 1) }
}
#[cfg(target_arch = "x86")]
pub(super) unsafe fn hold_plane(p: *mut Surface) {
    unsafe {
        (*p).refs.fetch_add(1 << 32, Ordering::Relaxed);
    }
}
#[cfg(target_arch = "x86")]
pub(super) unsafe fn release_plane(p: *mut Surface) {
    unsafe {
        release_ref(p, 1 << 32);
    }
}
unsafe fn release_ref(p: *mut Surface, amount: u64) -> u32 {
    let n = unsafe { (*p).refs.fetch_sub(amount, Ordering::AcqRel) } - amount;
    if n == 0 {
        unsafe { destroy(p) };
    }
    n as u32
}
unsafe extern "system" fn get_draw(p: *mut Surface, out: *mut *mut Device) -> i32 {
    unsafe {
        query(
            (*p).owner,
            if (*p).version == Version::Four {
                &DRAW4
            } else {
                &DRAW7
            },
            out,
        )
    }
}
fn original(d: SurfaceDesc2) -> SurfaceDesc {
    SurfaceDesc {
        size: size_of::<SurfaceDesc>() as u32,
        flags: d.flags,
        height: d.height,
        width: d.width,
        pitch: d.pitch,
        surface: d.surface,
        format: d.format,
        caps: d.caps[0],
        ..Default::default()
    }
}
unsafe extern "system" fn original_desc(p: *mut Surface, out: *mut SurfaceDesc) -> i32 {
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<SurfaceDesc>() {
        return INVALID;
    }
    unsafe { out.write(original((*p).desc)) };
    0
}
unsafe extern "system" fn original_caps(p: *mut Surface, out: *mut u32) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write((*p).desc.caps[0]) };
    0
}
unsafe extern "system" fn original_lock(
    p: *mut Surface,
    area: *const Rect,
    out: *mut SurfaceDesc,
    flags: u32,
    event: Handle,
) -> i32 {
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<SurfaceDesc>() {
        return INVALID;
    }
    let mut desc = SurfaceDesc2 {
        size: size_of::<SurfaceDesc2>() as u32,
        ..Default::default()
    };
    let hr = unsafe { lock(p, area, &mut desc, flags, event) };
    if hr == 0 {
        unsafe { out.write(original(desc)) };
    }
    hr
}
unsafe extern "system" fn description(p: *mut Surface, out: *mut SurfaceDesc2) -> i32 {
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<SurfaceDesc2>() {
        return INVALID;
    }
    unsafe { out.write((*p).desc) };
    0
}
unsafe extern "system" fn caps(p: *mut Surface, out: *mut [u32; 4]) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write((*p).desc.caps) };
    0
}
unsafe extern "system" fn format(p: *mut Surface, out: *mut PixelFormat) -> i32 {
    if out.is_null() || unsafe { (*out).size } != 32 {
        return INVALID;
    }
    unsafe { out.write((*p).desc.format) };
    0
}
unsafe extern "system" fn lost(p: *mut Surface) -> i32 {
    unsafe {
        let _guard = (*p).guard();
        if (*(*p).state()).lost { LOST } else { 0 }
    }
}
unsafe extern "system" fn set_clipper(p: *mut Surface, clip: *mut Clipper) -> i32 {
    if unsafe { (*p).desc.caps[0] } & PRIMARY == 0 {
        return UNSUPPORTED;
    }
    unsafe {
        if !clip.is_null() {
            if !clipper::ours(clip) {
                return INVALID;
            }
            clipper::retain(clip);
        }
        let _guard = (*p).guard();
        let old = core::mem::replace(&mut (*(*p).state()).clip, clip);
        if !old.is_null() {
            clipper::drop_clipper(old);
        }
    }
    0
}
unsafe extern "system" fn get_clipper(p: *mut Surface, out: *mut *mut Clipper) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = (*p).guard();
        let clip = (*(*p).state()).clip;
        out.write(clip);
        if clip.is_null() {
            return dd(568);
        }
        clipper::retain(clip);
    }
    0
}

fn bounds(d: &SurfaceDesc2, r: Option<&Rect>) -> Option<Rect> {
    let rect = r.copied().unwrap_or(Rect {
        left: 0,
        top: 0,
        right: d.width as i32,
        bottom: d.height as i32,
    });
    (rect.left >= 0
        && rect.top >= 0
        && rect.left < rect.right
        && rect.top < rect.bottom
        && rect.right <= d.width as i32
        && rect.bottom <= d.height as i32)
        .then_some(rect)
}

unsafe extern "system" fn lock(
    p: *mut Surface,
    area: *const Rect,
    out: *mut SurfaceDesc2,
    flags: u32,
    event: Handle,
) -> i32 {
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<SurfaceDesc2>() {
        return INVALID;
    }
    let s = unsafe { &*p };
    if s.desc.caps[0] & PRIMARY != 0 || flags & !0x2831 != 0 || event != 0 {
        return UNSUPPORTED;
    }
    if flags & 0x10 != 0 && flags & 0x2020 != 0 {
        return INVALID;
    }
    let Some(rect) = bounds(&s.desc, unsafe { area.as_ref() }) else {
        return dd(150);
    };
    let _guard = s.guard();
    let state = unsafe { &mut *s.state() };
    let data = match state.access(flags & 0x10 == 0) {
        Ok(data) => data,
        Err(e) => return e,
    };
    let start = rect.top as usize * s.desc.width as usize + rect.left as usize;
    let address = if s.desc.format.bits == 16 {
        depth::pack(data);
        // start is a checked texel index inside the packed WORD array.
        unsafe { data.as_mut_ptr().cast::<u16>().add(start).cast() }
    } else {
        (&raw mut data[start]).cast()
    };
    state.locked = true;
    unsafe {
        out.write(SurfaceDesc2 {
            surface: address,
            ..s.desc
        })
    };
    0
}
unsafe extern "system" fn unlock(p: *mut Surface, _: *const Rect) -> i32 {
    unsafe {
        let _guard = (*p).guard();
        let state = &mut *(*p).state();
        if !core::mem::take(&mut state.locked) {
            return dd(584);
        }
        if (*p).desc.format.bits == 16 {
            match state.access(false) {
                Ok(words) => depth::expand(words),
                Err(e) => return e,
            }
        }
    }
    0
}

pub(super) unsafe extern "system" fn blt(
    p: *mut Surface,
    dest: *const Rect,
    src: *mut Surface,
    source: *const Rect,
    flags: u32,
    _: Handle,
) -> i32 {
    let dst = unsafe { &*p };
    if flags & !0x01000000 != 0 || p == src {
        return UNSUPPORTED;
    }
    if !unsafe { Surface::belongs(src, dst.owner) } {
        return INVALID;
    }
    let src = unsafe { &*src };
    if src.desc.caps[0] & (PRIMARY | ZBUFFER) != 0 || dst.desc.caps[0] & ZBUFFER != 0 {
        return UNSUPPORTED;
    }
    let Some(from) = bounds(&src.desc, unsafe { source.as_ref() }) else {
        return dd(150);
    };
    let Some(to) = bounds(&dst.desc, unsafe { dest.as_ref() }) else {
        return dd(150);
    };
    let width = (from.right - from.left) as usize;
    let height = (from.bottom - from.top) as usize;
    if (to.right - to.left) as usize != width || (to.bottom - to.top) as usize != height {
        return UNSUPPORTED;
    }
    let _guard = dst.guard();
    let input = unsafe { &mut *src.state() };
    let output = unsafe { &mut *dst.state() };
    if let Err(e) = input.available().and_then(|_| output.available()) {
        return e;
    }
    if dst.desc.caps[0] & PRIMARY != 0 {
        if width != src.desc.width as usize || height != src.desc.height as usize {
            return UNSUPPORTED;
        }
        let window = unsafe {
            if output.clip.is_null() {
                (*dst.owner).window.load(Ordering::Acquire)
            } else {
                (*output.clip).window.load(Ordering::Acquire)
            }
        };
        let mut client = Rect::default();
        let mut origin = Point::default();
        if window == 0
            || unsafe {
                crate::GetClientRect(window, &mut client) == 0
                    || crate::ClientToScreen(window, &mut origin) == 0
            }
        {
            return dd(569);
        }
        if (to.left, to.top, width, height)
            != (
                origin.x,
                origin.y,
                client.right as usize,
                client.bottom as usize,
            )
        {
            return UNSUPPORTED;
        }
        #[cfg(target_arch = "x86")]
        if let Some(renderer) = input.renderer.as_mut() {
            return renderer.present(window);
        }
        return unsafe { crate::d3d9::blit(window, width, height, &input.pixels) };
    }
    let a = match input.access(false) {
        Ok(data) => data,
        Err(e) => return e,
    };
    let b = match output.access(true) {
        Ok(data) => data,
        Err(e) => return e,
    };
    for y in 0..height {
        let src_start = (from.top as usize + y) * src.desc.width as usize + from.left as usize;
        let dst_start = (to.top as usize + y) * dst.desc.width as usize + to.left as usize;
        b[dst_start..dst_start + width].copy_from_slice(&a[src_start..src_start + width]);
    }
    0
}
