//! IDirectDrawSurface for a software indexed or RGB565 front buffer and off-screen pages.
use super::*;
use crate::Rect;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use palette::Palette;

const IID: [u8; 16] = guid(0x6c14db81_a733_11ce_a521_0020af0be560);
const PRIMARY: u32 = 0x200;
const BACK: u32 = 4;
const COMPLEX: u32 = 8;
const FLIP: u32 = 16;
const FRONT: u32 = 32;
const OFFSCREEN: u32 = 64;
const SYSTEM: u32 = 0x800;
const BUSY: i32 = dd(430);
const LOST: i32 = dd(450);
const NOT_FOUND: i32 = dd(255);
const BAD_RECT: i32 = dd(150);
const FREE: usize = 0;
const RESERVED: usize = 1;

#[repr(C)]
pub(super) struct Surface {
    table: *const Method,
    refs: AtomicU32,
    device: *mut Device,
    desc: SurfaceDesc,
    back: *mut Surface,
    palette: UnsafeCell<*mut Palette>,
    key: AtomicU32,
    // A caller lock owns the pixels until Unlock. Internal copies and presentation
    // reserve both endpoints, so a client cannot lock a page during a flip.
    state: AtomicUsize,
    pixels: UnsafeCell<Vec<u8>>,
    // The primary reuses its DIB conversion space under the same reservation.
    staging: UnsafeCell<Vec<u32>>,
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            let palette = *self.palette.get_mut();
            if !palette.is_null() {
                palette::drop_palette(palette);
            }
            if !self.back.is_null() {
                drop_ref(self.back);
            }
            if self.desc.caps & PRIMARY != 0 {
                (*self.device).primary.store(false, Ordering::Release)
            }
            release(self.device);
        }
    }
}
unsafe extern "system" fn query_surface(
    p: *mut Surface,
    iid: *const [u8; 16],
    out: *mut *mut Surface,
) -> i32 {
    if out.is_null() || iid.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if !matches!(iid.read_unaligned(), IUNKNOWN | IID) {
            return NO_INTERFACE;
        }
        retain(p);
        out.write(p)
    }
    0
}
unsafe extern "system" fn retain(p: *mut Surface) -> u32 {
    unsafe { (*p).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
unsafe extern "system" fn drop_ref(p: *mut Surface) -> u32 {
    // Final release and promotion of a palette's weak primary link are serialized.
    let guard = palette::guard();
    let n = unsafe { (*p).refs.fetch_sub(1, Ordering::AcqRel) } - 1;
    if n == 0 {
        unsafe {
            detach(&*p);
        }
    }
    drop(guard);
    if n == 0 {
        unsafe { destroy(p) }
    }
    n
}
fn pixels(w: u32, h: u32, bits: u32) -> Result<Vec<u8>, i32> {
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return Err(INVALID);
    }
    let bytes = (w * (bits / 8)).next_multiple_of(4) as usize * h as usize;
    let mut v = Vec::new();
    v.try_reserve_exact(bytes).map_err(|_| MEMORY)?;
    v.resize(bytes, 0);
    Ok(v)
}
unsafe fn page(
    device: *mut Device,
    mut d: SurfaceDesc,
    data: Vec<u8>,
    back: *mut Surface,
    out: *mut *mut Surface,
) -> i32 {
    d.flags = 0x100f;
    d.pitch = (d.width * (d.format.bits / 8)).next_multiple_of(4) as i32;
    d.refresh = 0;
    d.caps |= SYSTEM;
    if !back.is_null() {
        d.flags |= 0x20;
        d.back_buffers = 1
    }
    unsafe {
        add(device);
        object(
            Surface {
                table: TABLE.as_ptr(),
                refs: AtomicU32::new(1),
                device,
                desc: d,
                back,
                palette: UnsafeCell::new(ptr::null_mut()),
                key: AtomicU32::new(u32::MAX),
                state: AtomicUsize::new(FREE),
                pixels: UnsafeCell::new(data),
                staging: UnsafeCell::new(Vec::new()),
            },
            out,
        )
    }
}
pub(super) unsafe extern "system" fn create(
    p: *mut Device,
    desc: *const SurfaceDesc,
    out: *mut *mut Surface,
    outer: Handle,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) }
    if desc.is_null() || unsafe { (*desc).size } as usize != size_of::<SurfaceDesc>() {
        return INVALID;
    }
    let input = unsafe { &*desc };
    if outer != 0 || input.flags & !0x1027 != 0 {
        return UNSUPPORTED;
    }
    if input.flags & 1 == 0 {
        return INVALID;
    }
    let device = unsafe { &*p };
    // Normal mode can create 32-bit pages in the shared DirectDraw HAL
    // store. Preserve the original indexed and RGB565 software paths.
    if device.cooperative.load(Ordering::Acquire)
        && !device.exclusive.load(Ordering::Acquire)
        && (input.flags & 0x1000 == 0 || input.format.bits == 32)
    {
        return unsafe { seven::create_original(p, input, out.cast(), outer) };
    }
    let caps = input.caps;
    let primary = caps & PRIMARY != 0;
    let chain = caps & FLIP != 0;
    let mut d = display(device);
    if primary {
        if !device.exclusive.load(Ordering::Acquire) {
            return dd(225);
        }
        if caps & !(PRIMARY | COMPLEX | FLIP | SYSTEM) != 0 {
            return dd(100);
        }
        if chain != (caps & COMPLEX != 0) || chain != (input.flags & 32 != 0) {
            return dd(100);
        }
        if chain && input.back_buffers != 1 {
            return UNSUPPORTED;
        }
        if input.flags & 0x1006 != 0 {
            return INVALID;
        }
        d.caps = caps | if chain { FRONT } else { 0 };
    } else {
        if caps & !(OFFSCREEN | SYSTEM) != 0 || input.flags & 6 != 6 {
            return dd(100);
        }
        d.width = input.width;
        d.height = input.height;
        d.caps = caps | OFFSCREEN;
        if input.flags & 0x1000 != 0 {
            let f = input.format;
            if f.size != 32
                || !matches!(
                    (f.flags, f.bits, f.red, f.green, f.blue),
                    (0x40, 16, 0xf800, 0x7e0, 0x1f) | (0x60, 8, 0, 0, 0)
                )
            {
                return dd(145);
            }
            d.format = f;
        }
    }
    if !matches!(d.format.bits, 8 | 16) {
        return dd(145);
    }
    let data = match pixels(d.width, d.height, d.format.bits) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let mut back = ptr::null_mut();
    if chain {
        let other = match pixels(d.width, d.height, d.format.bits) {
            Ok(v) => v,
            Err(e) => return e,
        };
        let mut bd = d;
        bd.caps = BACK | FLIP | COMPLEX;
        let result = unsafe { page(p, bd, other, ptr::null_mut(), &mut back) };
        if result != 0 {
            return result;
        }
    }
    if primary && device.primary.swap(true, Ordering::AcqRel) {
        if !back.is_null() {
            unsafe {
                drop_ref(back);
            }
        }
        return dd(564);
    }
    unsafe { page(p, d, data, back, out) }
}
unsafe extern "system" fn attached(
    p: *mut Surface,
    caps: *const u32,
    out: *mut *mut Surface,
) -> i32 {
    if caps.is_null() || out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        let b = (*p).back;
        let requested = caps.read();
        if b.is_null() || requested == 0 || (*b).desc.caps & requested != requested {
            return NOT_FOUND;
        }
        retain(b);
        out.write(b);
    }
    0
}
unsafe extern "system" fn caps(p: *mut Surface, out: *mut u32) -> i32 {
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
unsafe extern "system" fn description(p: *mut Surface, out: *mut SurfaceDesc) -> i32 {
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<SurfaceDesc>() {
        return INVALID;
    }
    let mut desc = unsafe { (*p).desc };
    let key = unsafe { (*p).key.load(Ordering::Acquire) };
    if key != u32::MAX {
        desc.flags |= 0x10000;
        desc.keys[3] = [key, key];
    }
    unsafe { out.write(desc) };
    0
}
struct Access<'a>(&'a Surface);
impl Drop for Access<'_> {
    fn drop(&mut self) {
        self.0.state.store(FREE, Ordering::Release)
    }
}
impl Surface {
    fn reserve(&self) -> Result<Access<'_>, i32> {
        self.state
            .compare_exchange(FREE, RESERVED, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| BUSY)?;
        Ok(Access(self))
    }
    fn stride(&self) -> usize {
        self.desc.pitch as usize
    }
    fn bpp(&self) -> usize {
        self.desc.format.bits as usize / 8
    }
    fn region(&self, r: Option<&Rect>) -> Result<(usize, usize, usize, usize), i32> {
        let w = self.desc.width as i32;
        let h = self.desc.height as i32;
        let Some(r) = r else {
            return Ok((0, 0, w as usize, h as usize));
        };
        if r.left < 0
            || r.top < 0
            || r.right > w
            || r.bottom > h
            || r.right <= r.left
            || r.bottom <= r.top
        {
            return Err(BAD_RECT);
        }
        Ok((
            r.left as usize,
            r.top as usize,
            (r.right - r.left) as usize,
            (r.bottom - r.top) as usize,
        ))
    }
}
impl Access<'_> {
    fn present(&self, area: Option<Area>) -> i32 {
        let s = self.0;
        if s.desc.caps & PRIMARY == 0 {
            return 0;
        }
        let window = unsafe { (*s.device).window.load(Ordering::Acquire) };
        if window == 0 {
            return LOST;
        }
        let (x, y, w, h) = area.unwrap_or((0, 0, s.desc.width as usize, s.desc.height as usize));
        // SAFETY: Access holds the only reservation and the application
        // cannot lock the pixels during presentation.
        let rgb = unsafe { &mut *s.staging.get() };
        rgb.clear();
        if rgb.try_reserve_exact(w * h).is_err() {
            return MEMORY;
        }
        let data = unsafe { &*s.pixels.get() };
        let rows = data.chunks_exact(s.stride()).skip(y).take(h);
        if s.bpp() == 1 {
            let Some(pal) = (unsafe { (*s.palette.get()).as_ref() }) else {
                return 0;
            };
            let colors = pal.colors();
            for row in rows {
                rgb.extend(row[x..x + w].iter().map(|&index| colors[index as usize]));
            }
        } else {
            for row in rows {
                rgb.extend(row[2 * x..2 * (x + w)].chunks_exact(2).map(|pair| {
                    let v = u16::from_le_bytes([pair[0], pair[1]]);
                    let r = (v >> 11) as u32;
                    let g = ((v >> 5) & 63) as u32;
                    let b = (v & 31) as u32;
                    0xff000000
                        | (r << 19)
                        | (r >> 2) << 16
                        | (g << 10)
                        | (g >> 4) << 8
                        | (b << 3)
                        | (b >> 2)
                }));
            }
        }
        unsafe {
            let dc = crate::GetDC(window);
            if dc == 0 {
                return LOST;
            }
            let done = crate::dib(dc, x as i32, y as i32, w, h, rgb);
            crate::ReleaseDC(window, dc);
            if done == 0 { LOST } else { 0 }
        }
    }
}
unsafe extern "system" fn lock(
    p: *mut Surface,
    r: *const Rect,
    d: *mut SurfaceDesc,
    flags: u32,
    event: Handle,
) -> i32 {
    if d.is_null() || unsafe { (*d).size } as usize != size_of::<SurfaceDesc>() {
        return INVALID;
    }
    if event != 0 || flags & !0x7831 != 0 {
        return UNSUPPORTED;
    }
    let s = unsafe { &*p };
    let (x, y, _, _) = match s.region(unsafe { r.as_ref() }) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let Ok(access) = s.reserve() else { return BUSY };
    let mut result = s.desc;
    result.flags |= 0x800;
    result.surface = unsafe {
        (*s.pixels.get())
            .as_mut_ptr()
            .add(y * s.stride() + x * s.bpp())
            .cast()
    };
    unsafe { d.write(result) }
    core::mem::forget(access);
    s.state.store(result.surface.addr(), Ordering::Release);
    0
}
unsafe extern "system" fn unlock(p: *mut Surface, at: *const u8) -> i32 {
    let s = unsafe { &*p };
    let state = s.state.load(Ordering::Acquire);
    if state <= RESERVED {
        return dd(584);
    }
    if !at.is_null() && at.addr() != state {
        return INVALID;
    }
    if s.state
        .compare_exchange(state, RESERVED, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return BUSY;
    }
    Access(s).present(None)
}
unsafe extern "system" fn flip(p: *mut Surface, target: *mut Surface, flags: u32) -> i32 {
    let s = unsafe { &*p };
    if s.back.is_null() || (!target.is_null() && target != s.back) {
        return dd(100);
    }
    if flags & !0x29 != 0 {
        return UNSUPPORTED;
    }
    let Ok(front) = s.reserve() else { return BUSY };
    let back = unsafe { &*s.back };
    let Ok(_other) = back.reserve() else {
        return BUSY;
    };
    unsafe { ptr::swap(s.pixels.get(), back.pixels.get()) }
    front.present(None)
}
unsafe extern "system" fn lost(p: *mut Surface) -> i32 {
    let s = unsafe { &*p };
    if s.desc.caps & (PRIMARY | BACK) != 0
        && unsafe { (*s.device).mode.load(Ordering::Acquire) }
            != mode_id(s.desc.width, s.desc.height, s.desc.format.bits)
    {
        LOST
    } else {
        0
    }
}
unsafe extern "system" fn no6(_: usize, _: usize, _: usize, _: usize, _: usize, _: usize) -> i32 {
    UNSUPPORTED
}
static TABLE: [Method; 36] = table!(
    query_surface,
    retain,
    drop_ref,
    no2,
    no2,
    blt,
    no4,
    fast,
    no3,
    no3,
    no4,
    flip,
    attached,
    no2,
    caps,
    no2,
    get_key,
    no2,
    no2,
    no3,
    get_palette,
    format,
    description,
    no3,
    lost,
    lock,
    no2,
    lost,
    no2,
    set_key,
    no3,
    set_palette,
    unlock,
    no6,
    no2,
    no3
);

unsafe extern "system" fn set_key(p: *mut Surface, flags: u32, key: *const [u32; 2]) -> i32 {
    if flags != 8 {
        return UNSUPPORTED;
    }
    let value = if key.is_null() {
        u32::MAX
    } else {
        unsafe { (*key)[0] & 65535 }
    };
    unsafe { (*p).key.store(value, Ordering::Release) };
    0
}
unsafe extern "system" fn get_key(p: *mut Surface, flags: u32, out: *mut [u32; 2]) -> i32 {
    if flags != 8 {
        return UNSUPPORTED;
    }
    if out.is_null() {
        return INVALID;
    }
    let key = unsafe { (*p).key.load(Ordering::Acquire) };
    if key == u32::MAX {
        return dd(215);
    }
    unsafe { out.write([key, key]) };
    0
}
unsafe extern "system" fn blt(
    p: *mut Surface,
    to: *const Rect,
    from: *mut Surface,
    rect: *const Rect,
    flags: u32,
    _fx: *const c_void,
) -> i32 {
    if flags & !0x09008000 != 0 {
        return UNSUPPORTED;
    }
    if from.is_null() || unsafe { (*from).table != TABLE.as_ptr() } {
        return INVALID;
    }
    let dst = unsafe { &*p };
    let src = unsafe { &*from };
    let area = match dst.region(unsafe { to.as_ref() }) {
        Ok(r) => r,
        Err(e) => return e,
    };
    let source = match src.region(unsafe { rect.as_ref() }) {
        Ok(r) => r,
        Err(e) => return e,
    };
    copy(dst, area, src, source, flags & 0x8000 != 0)
}
unsafe extern "system" fn fast(
    p: *mut Surface,
    x: u32,
    y: u32,
    from: *mut Surface,
    rect: *const Rect,
    flags: u32,
) -> i32 {
    if flags & !0x31 != 0 {
        return UNSUPPORTED;
    }
    if from.is_null() || unsafe { (*from).table != TABLE.as_ptr() } {
        return INVALID;
    }
    let dst = unsafe { &*p };
    let src = unsafe { &*from };
    let source = match src.region(unsafe { rect.as_ref() }) {
        Ok(r) => r,
        Err(e) => return e,
    };
    let (_, _, w, h) = source;
    if x.saturating_add(w as u32) > dst.desc.width || y.saturating_add(h as u32) > dst.desc.height {
        return dd(574);
    }
    copy(
        dst,
        (x as usize, y as usize, w, h),
        src,
        source,
        flags & 1 != 0,
    )
}
type Area = (usize, usize, usize, usize);
fn copy(dst: &Surface, area: Area, src: &Surface, source: Area, keyed: bool) -> i32 {
    let (x, y, w, h) = area;
    let (sx, sy, sw, sh) = source;
    if w != sw || h != sh || dst.bpp() != src.bpp() || ptr::eq(dst, src) {
        return UNSUPPORTED;
    }
    let key = src.key.load(Ordering::Acquire);
    if keyed && key == u32::MAX {
        return dd(215);
    }
    let Ok(output) = dst.reserve() else {
        return BUSY;
    };
    let Ok(_input) = src.reserve() else {
        return BUSY;
    };
    let bytes = src.bpp();
    // Both distinct buffers are reserved. Each region has been checked
    // against its surface, including its row pitch and any padding.
    let source = unsafe { &*src.pixels.get() };
    let target = unsafe { &mut *dst.pixels.get() };
    for row in 0..h {
        let a = (sy + row) * src.stride() + sx * bytes;
        let b = (y + row) * dst.stride() + x * bytes;
        let read = &source[a..a + w * bytes];
        let write = &mut target[b..b + w * bytes];
        if keyed {
            for (pixel, value) in write.chunks_exact_mut(bytes).zip(read.chunks_exact(bytes)) {
                if value != &key.to_le_bytes()[..bytes] {
                    pixel.copy_from_slice(value)
                }
            }
        } else {
            write.copy_from_slice(read)
        }
    }
    output.present(Some(area))
}

// The surface owns its palette. The reverse link is weak, and only
// published while the primary is alive and has this palette selected.
unsafe fn detach(s: &Surface) {
    if s.desc.caps & PRIMARY != 0 {
        if let Some(old) = unsafe { (*s.palette.get()).as_ref() } {
            old.primary.store(ptr::null_mut(), Ordering::Release);
        }
    }
}
pub(super) unsafe fn refresh(pal: &Palette) -> i32 {
    let p = {
        let _guard = palette::guard();
        let p = pal.primary.load(Ordering::Acquire);
        if p.is_null() {
            return 0;
        }
        unsafe {
            retain(p);
        }
        p
    };
    // Locked primaries present the new colors on Unlock.
    let result = unsafe { &*p }
        .reserve()
        .map_or(0, |access| access.present(None));
    unsafe {
        drop_ref(p);
    }
    result
}
unsafe extern "system" fn get_palette(p: *mut Surface, out: *mut *mut Palette) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    let _guard = palette::guard();
    unsafe {
        let pal = *(*p).palette.get();
        out.write(pal);
        if pal.is_null() {
            return dd(572);
        }
        palette::retain(pal);
    }
    0
}
unsafe extern "system" fn set_palette(p: *mut Surface, pal: *mut Palette) -> i32 {
    let s = unsafe { &*p };
    if s.bpp() != 1 {
        return dd(589);
    }
    if !pal.is_null() && unsafe { (*pal).device } != s.device {
        return INVALID;
    }
    let Ok(access) = s.reserve() else { return BUSY };
    let old = {
        let _guard = palette::guard();
        unsafe {
            detach(s);
            if !pal.is_null() {
                palette::retain(pal);
                if s.desc.caps & PRIMARY != 0 {
                    (*pal).primary.store(p, Ordering::Release)
                }
            }
            s.palette.get().replace(pal)
        }
    };
    if !old.is_null() {
        unsafe {
            palette::drop_palette(old);
        }
    }
    access.present(None)
}
