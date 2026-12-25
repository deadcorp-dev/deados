//! Memory DCs and selected bitmaps. Keep pixel storage stable for the entire
//! DIB section lifetime, independent of DC selection or table growth.
use super::*;
use alloc::vec::Vec;
use core::{
    ffi::c_void,
    sync::atomic::{AtomicU32, Ordering},
};
use deados_bindings::{Bitmap, RgbQuad};
mod alpha;
mod bits;
mod display_dc;
mod metafile;
pub use display_dc::CreateDCW;
mod lettering;
mod shapes;
pub use lettering::*;
pub use shapes::*;
mod raster;
mod resource;
pub use bits::*;
pub use raster::*;
pub(super) use resource::resource_bitmap;

const FIRST: Handle = 0x60000000;
const END: Handle = 0x61000000;
const MAX_PIXELS: usize = 16 * 1024 * 1024;
pub(super) fn local(h: Handle) -> bool {
    (FIRST..END).contains(&h)
}
fn error<T: Default>(code: u32) -> T {
    unsafe { SetLastError(code) };
    T::default()
}
pub(crate) fn resource_count() -> Option<u32> {
    access(|t| {
        // Count each DC in place of its private stock bitmap.
        let images = t.images.iter().flatten().count();
        Ok(Some((images + t.tools.len() + t.meta.len()) as u32))
    })
}
fn valid(dc: Handle) -> bool {
    if local(dc) {
        access(|t| t.dc(dc).map(|_| true))
    } else {
        dc != 0 && unsafe { GetCurrentObject(dc, 6) } != 0
    }
}

#[derive(Clone, Copy)]
struct MemoryDc {
    handle: Handle,
    stock: Handle,
    selected: Handle,
    font: Handle,
    background_mode: i32,
    stretch: i32,
}
struct Image {
    handle: Handle,
    width: usize,
    height: usize,
    depth: u16,
    top_down: bool,
    section: bool,
    palette: Vec<RgbQuad>,
    data: Vec<u32>,
    mapping: Option<bits::DibView>,
}
#[derive(Clone, Copy)]
enum SavedDc {
    Memory(MemoryDc),
    Display(abi::DcAttributes),
}

impl SavedDc {
    fn font(self) -> Handle {
        match self {
            Self::Memory(d) => d.font,
            Self::Display(d) => d.font as Handle,
        }
    }

    fn selects(self, h: Handle) -> bool {
        matches!(self, Self::Memory(d) if d.selected == h)
    }
}

struct Table {
    next: Handle,
    dc: [Option<MemoryDc>; 64],
    images: [Option<Image>; 192],
    styles: Vec<shapes::Style>,
    saved: Vec<(SavedDc, shapes::Style)>,
    tools: Vec<(Handle, shapes::Tool)>,
    meta: Vec<(Handle, Vec<u32>)>,
    fonts: Vec<(Handle, abi::LogicalFont)>,
}
static mut TABLE: Table = Table {
    next: FIRST,
    dc: [None; 64],
    images: [const { None }; 192],
    styles: Vec::new(),
    saved: Vec::new(),
    tools: Vec::new(),
    meta: Vec::new(),
    fonts: Vec::new(),
};
static OWNER: AtomicU32 = AtomicU32::new(0);

// Never call application code with this table borrowed. A bitmap upload can
// span several time slices. Give the other thread a chance to finish without
// blocking indefinitely on a suspended owner or reentering the table.
fn acquire_table() -> bool {
    let tid = unsafe { GetCurrentThreadId() };
    if tid == 0 {
        return false;
    }
    let claim = || OWNER.compare_exchange(0, tid, Ordering::Acquire, Ordering::Relaxed);
    let Err(mut owner) = claim() else { return true };
    let start = unsafe { GetTickCount64() };
    while owner != tid && unsafe { GetTickCount64() }.wrapping_sub(start) < 1000 {
        unsafe { Sleep(1) };
        match claim() {
            Ok(_) => return true,
            Err(current) => owner = current,
        }
    }
    false
}

fn access<T: Default>(f: impl FnOnce(&mut Table) -> Result<T, u32>) -> T {
    if !acquire_table() {
        return error(170);
    }
    let result = f(unsafe { &mut *(&raw mut TABLE) });
    OWNER.store(0, Ordering::Release);
    result.unwrap_or_else(error)
}
impl Table {
    fn id(&mut self) -> Result<Handle, u32> {
        if self.next == END {
            return Err(8);
        }
        let h = self.next;
        self.next += 1;
        Ok(h)
    }
    fn dc(&mut self, h: Handle) -> Result<&mut MemoryDc, u32> {
        self.dc
            .iter_mut()
            .flatten()
            .find(|dc| dc.handle == h)
            .ok_or(6)
    }
    fn image(&mut self, h: Handle) -> Result<&mut Image, u32> {
        self.images
            .iter_mut()
            .flatten()
            .find(|b| b.handle == h)
            .ok_or(6)
    }
    fn surface(&mut self, h: Handle) -> Result<&mut Image, u32> {
        let id = self.dc(h)?.selected;
        self.image(id)
    }
    fn surface_index(&self, h: Handle) -> Result<usize, u32> {
        let id = self
            .dc
            .iter()
            .flatten()
            .find(|dc| dc.handle == h)
            .ok_or(6u32)?
            .selected;
        self.images
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|b| b.handle == id))
            .ok_or(6u32)
    }
    fn in_use(&self, h: Handle) -> bool {
        self.dc
            .iter()
            .flatten()
            .any(|d| d.selected == h || d.stock == h)
    }
    fn remove(&mut self, h: Handle) -> Result<(), u32> {
        let slot = self
            .images
            .iter_mut()
            .find(|s| s.as_ref().is_some_and(|b| b.handle == h))
            .ok_or(6u32)?;
        *slot = None;
        Ok(())
    }
    fn add(&mut self, mut b: Image) -> Result<Handle, u32> {
        let h = self.id()?;
        let slot = self.images.iter_mut().find(|s| s.is_none()).ok_or(8u32)?;
        b.handle = h;
        *slot = Some(b);
        Ok(h)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateCompatibleDC(source: Handle) -> Handle {
    if source != 0 && !valid(source) {
        return error(6);
    }
    access(|t| {
        let i = t.dc.iter().position(Option::is_none).ok_or(8u32)?;
        let handle = t.id()?;
        let stock = t.add(Image::new(1, 1, 1, false, false, &[])?)?;
        t.dc[i] = Some(MemoryDc {
            handle,
            stock,
            selected: stock,
            font: unsafe { GetStockObject(13) },
            background_mode: 2,
            stretch: 1,
        });
        Ok(handle)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteDC(dc: Handle) -> i32 {
    if !local(dc) {
        if native(abi::DELETE_DISPLAY_DC, dc as u64, 0, 0) != 1 {
            return error(6);
        }
        release_style(dc);
        return 1;
    }
    access(|t| {
        let index =
            t.dc.iter()
                .position(|v| v.is_some_and(|d| d.handle == dc))
                .ok_or(6u32)?;
        let record = t.dc[index].take().unwrap();
        t.remove(record.stock)?;
        t.saved.retain(|(_, style)| style.dc != dc);
        t.styles.retain(|s| s.dc != dc);
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateCompatibleBitmap(
    dc: Handle,
    width: i32,
    height: i32,
) -> Handle {
    if !valid(dc) {
        return error(6);
    }
    access(|t| {
        let bitmap = if width == 0 || height == 0 {
            Image::new(1, 1, 1, false, false, &[])?
        } else if local(dc) {
            let b = t.surface(dc)?;
            Image::new(width, height, b.depth, b.top_down, b.section, &b.palette)?
        } else {
            Image::new(width, height, 32, false, false, &[])?
        };
        t.add(bitmap)
    })
}
pub(super) fn select(dc: Handle, h: Handle) -> Handle {
    access(|t| {
        let old = *t.dc(dc)?;
        if !local(h) {
            let mut details = abi::FontDetails::default();
            if h == 0 || native(abi::FONT_DETAILS, h as u64, 0, (&raw mut details) as u64) != 1 {
                return Err(6);
            }
            t.dc(dc)?.font = h;
            return Ok(old.font);
        }
        if h != old.selected && h != old.stock {
            t.image(h)?;
            if t.in_use(h)
                || t.saved
                    .iter()
                    .any(|(d, style)| style.dc != dc && d.selects(h))
            {
                return Err(170);
            }
        }
        t.dc(dc)?.selected = h;
        Ok(old.selected)
    })
}
pub(super) fn current(dc: Handle, kind: u32) -> Handle {
    access(|t| {
        let d = t.dc(dc)?;
        match kind {
            7 => Ok(d.selected),
            6 => Ok(d.font),
            _ => Err(50),
        }
    })
}
pub(super) fn delete(h: Handle) -> i32 {
    access(|t| {
        if t.in_use(h) || t.saved.iter().any(|(d, _)| d.selects(h)) {
            return Err(170);
        }
        t.remove(h)?;
        Ok(1)
    })
}
#[repr(C)]
struct DibSection {
    bitmap: Bitmap,
    header: deados_bindings::BitmapInfoHeader,
    masks: [u32; 3],
    section: Handle,
    offset: u32,
}
const _: () = {
    let wide = size_of::<Handle>() == 8;
    assert!(size_of::<DibSection>() == if wide { 104 } else { 84 });
    assert!(core::mem::offset_of!(DibSection, header) == if wide { 32 } else { 24 });
    assert!(core::mem::offset_of!(DibSection, section) == if wide { 88 } else { 76 });
    assert!(core::mem::offset_of!(DibSection, offset) == if wide { 96 } else { 80 });
};

pub(super) unsafe fn describe(h: Handle, count: i32, out: *mut c_void) -> i32 {
    access(|t| {
        let b = t.image(h)?;
        let size = size_of::<Bitmap>() as i32;
        if !out.is_null() {
            if count < size {
                return Ok(0);
            }
            let pitch = if b.section {
                b.stride()
            } else {
                (b.width * b.depth as usize).div_ceil(16) * 2
            };
            unsafe {
                let bitmap = Bitmap {
                    kind: 0,
                    width: b.width as i32,
                    height: b.height as i32,
                    width_bytes: pitch as i32,
                    planes: 1,
                    bits_pixel: b.depth,
                    bits: if b.section {
                        b.pixel_ptr().cast()
                    } else {
                        core::ptr::null_mut()
                    },
                };
                if b.section && count >= size_of::<DibSection>() as i32 {
                    let mut header = deados_bindings::BitmapInfoHeader::top_down_32(
                        b.width as i32,
                        b.height as i32,
                    );
                    // GetObjectW reports a positive height for both orientations.
                    header.height = b.height as i32;
                    header.bit_count = b.depth;
                    header.size_image = (pitch * b.height) as u32;
                    let (section, offset) = b
                        .mapping
                        .as_ref()
                        .map_or((0, 0), |view| (view.section, view.offset));
                    out.cast::<DibSection>().write_unaligned(DibSection {
                        bitmap,
                        header,
                        masks: [0; 3],
                        section,
                        offset,
                    });
                    return Ok(size_of::<DibSection>() as i32);
                }
                out.cast::<Bitmap>().write_unaligned(bitmap);
            }
        }
        Ok(size)
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDeviceCaps(dc: Handle, index: i32) -> i32 {
    if !valid(dc) {
        return error(6);
    }
    match index {
        2 => 1, // DT_RASDISPLAY
        8 | 118 => unsafe { GetSystemMetrics(0) },
        10 | 117 => unsafe { GetSystemMetrics(1) },
        12 => 32,
        14 => 1,
        24 => -1,
        38 => 1 | 0x80 | 0x200 | 0x800, // Raster transfer capabilities, no RC_PALETTE.
        88 | 90 => 96,
        _ => error(50),
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetStretchBltMode(dc: Handle, mode: i32) -> i32 {
    if !(1..=3).contains(&mode) {
        return error(87);
    }
    if local(dc) {
        return access(|t| Ok(core::mem::replace(&mut t.dc(dc)?.stretch, mode)));
    }
    match native(abi::STRETCH_MODE, dc as u64, mode as u64, 0) {
        1 => 1,
        2 => 2,
        3 => 3,
        _ => error(6),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateBitmap(
    width: i32,
    height: i32,
    planes: u32,
    bits: u32,
    init: *const u8,
) -> Handle {
    if planes != 1 || !matches!(bits, 1 | 8 | 24 | 32) {
        return error(50);
    }
    access(|t| {
        if width == 0 || height == 0 {
            return t.add(Image::new(1, 1, 1, false, false, &[])?);
        }
        let mut image = Image::new(width, height, bits as u16, false, false, &[])?;
        if !init.is_null() {
            // DDB source rows start on WORD boundaries and run top down.
            let pitch = (image.width * bits as usize).div_ceil(16) * 2;
            let stride = image.stride();
            let pixels = image.pixel_ptr().cast::<u8>();
            for y in 0..image.height {
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        init.add(y * pitch),
                        pixels.add((image.height - 1 - y) * stride),
                        pitch,
                    )
                }
            }
        }
        t.add(image)
    })
}

// Snapshot an image strip while the bitmap table is reserved. The caller
// can delete either source bitmap immediately after ImageList_Add.
pub(super) fn image_strip(bitmap: Handle, mask: Handle) -> Option<Vec<[u32; 256]>> {
    access(|t| {
        let b = t.image(bitmap)?;
        if b.height != 16 || b.width % 16 != 0 || b.width > 1024 {
            return Err(87);
        }
        let width = b.width;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(width / 16).map_err(|_| 8u32)?;
        for index in 0..width / 16 {
            pixels.push(core::array::from_fn(|i| {
                b.read(index * 16 + i % 16, i / 16) & 0xffffff
            }));
        }
        if mask != 0 {
            let m = t.image(mask)?;
            if m.depth != 1 || m.width != width || m.height != 16 {
                return Err(87);
            }
            for (index, image) in pixels.iter_mut().enumerate() {
                for (i, pixel) in image.iter_mut().enumerate() {
                    if m.read(index * 16 + i % 16, i / 16) != 0 {
                        *pixel = 0x1000000
                    }
                }
            }
        }
        Ok(Some(pixels))
    })
}

// MM_TEXT preserves pixel size. Keep the two origins distinct because
// callers can query, offset or replace either one independently.
#[derive(Clone, Copy, Default)]
pub(super) struct Mapping {
    window: Point,
    viewport: Point,
}

impl Mapping {
    fn offset(self) -> Point {
        Point {
            x: self.viewport.x.wrapping_sub(self.window.x),
            y: self.viewport.y.wrapping_sub(self.window.y),
        }
    }

    pub(super) fn device(self, x: i32, y: i32) -> (i32, i32) {
        let d = self.offset();
        (x.wrapping_add(d.x), y.wrapping_add(d.y))
    }

    pub(super) fn rect(self, r: Rect) -> Rect {
        let (left, top) = self.device(r.left, r.top);
        let (right, bottom) = self.device(r.right, r.bottom);
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    fn inverse(self) -> Self {
        Self {
            window: self.viewport,
            viewport: self.window,
        }
    }
}

pub(super) fn mapping(dc: Handle) -> Mapping {
    access(|t| {
        Ok(t.styles
            .iter()
            .find(|s| s.dc == dc)
            .map_or(Mapping::default(), |s| s.mapping))
    })
}

unsafe fn convert(dc: Handle, points: *mut Point, count: i32, inverse: bool) -> i32 {
    if count < 0 || (count != 0 && points.is_null()) {
        return error(87);
    }
    if !valid(dc) {
        return error(6);
    }
    let map = mapping(dc);
    let map = if inverse { map.inverse() } else { map };
    for i in 0..count as usize {
        unsafe {
            let p = points.add(i);
            let Point { x, y } = p.read_unaligned();
            let (x, y) = map.device(x, y);
            p.write_unaligned(Point { x, y });
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LPtoDP(dc: Handle, points: *mut Point, count: i32) -> i32 {
    unsafe { convert(dc, points, count, false) }
}

unsafe fn origin(
    dc: Handle,
    viewport: bool,
    value: Option<Point>,
    offset: bool,
    old: *mut Point,
) -> i32 {
    if value.is_none() && old.is_null() {
        return error(87);
    }
    access(|t| {
        let map = &mut t.style(dc)?.mapping;
        let p = if viewport {
            &mut map.viewport
        } else {
            &mut map.window
        };
        if !old.is_null() {
            unsafe { old.write_unaligned(*p) };
        }
        if let Some(value) = value {
            if offset {
                p.x = p.x.wrapping_add(value.x);
                p.y = p.y.wrapping_add(value.y);
            } else {
                *p = value;
            }
        }
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetViewportOrgEx(dc: Handle, x: i32, y: i32, old: *mut Point) -> i32 {
    unsafe { origin(dc, true, Some(Point { x, y }), false, old) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWindowOrgEx(dc: Handle, x: i32, y: i32, old: *mut Point) -> i32 {
    unsafe { origin(dc, false, Some(Point { x, y }), false, old) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OffsetWindowOrgEx(
    dc: Handle,
    x: i32,
    y: i32,
    old: *mut Point,
) -> i32 {
    unsafe { origin(dc, false, Some(Point { x, y }), true, old) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetMapMode(dc: Handle, mode: i32) -> i32 {
    if !valid(dc) {
        return error(6);
    }
    match mode {
        1 => 1, // MM_TEXT, the only coordinate transform in this provider.
        2..=8 => error(50),
        _ => error(87),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DPtoLP(dc: Handle, points: *mut Point, count: i32) -> i32 {
    unsafe { convert(dc, points, count, true) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMapMode(dc: Handle) -> i32 {
    if valid(dc) { 1 } else { error(6) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetROP2(dc: Handle) -> i32 {
    if valid(dc) { 13 } else { error(6) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTextAlign(dc: Handle) -> u32 {
    if !valid(dc) {
        unsafe { SetLastError(6) };
        return u32::MAX;
    }
    access(|t| Ok(t.style(dc)?.align))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowOrgEx(dc: Handle, out: *mut Point) -> i32 {
    unsafe { origin(dc, false, None, false, out) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetViewportOrgEx(dc: Handle, out: *mut Point) -> i32 {
    unsafe { origin(dc, true, None, false, out) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OffsetViewportOrgEx(
    dc: Handle,
    x: i32,
    y: i32,
    old: *mut Point,
) -> i32 {
    unsafe { origin(dc, true, Some(Point { x, y }), true, old) }
}

pub(super) fn set_background_mode(dc: Handle, mode: i32) -> i32 {
    if !matches!(mode, 1 | 2) {
        return error(87);
    }
    access(|t| Ok(core::mem::replace(&mut t.dc(dc)?.background_mode, mode)))
}

// GetObject returns the requested LOGFONT, even if the mapper selected
// another family. Stock fonts have no creation request in this process.
pub(super) fn create_logical_font(font: abi::LogicalFont) -> Handle {
    access(|t| {
        t.fonts.try_reserve(1).map_err(|_| 8u32)?;
        let result = native(abi::CREATE_FONT, (&raw const font) as u64, 0, 0);
        if result == u64::MAX {
            return Err(87);
        }
        let handle = result as Handle;
        t.fonts.push((handle, font));
        Ok(handle)
    })
}

pub(super) fn logical_font(object: Handle) -> Option<abi::LogicalFont> {
    access(|t| {
        if let Some((_, font)) = t.fonts.iter().find(|f| f.0 == object) {
            return Ok(Some(*font));
        }
        if object == 0
            || (object != unsafe { GetStockObject(13) } && object != unsafe { GetStockObject(17) })
        {
            return Ok(None);
        }
        let mut f = abi::FontDetails::default();
        if native(abi::FONT_DETAILS, object as u64, 0, (&raw mut f) as u64) != 1 {
            return Err(6);
        }
        Ok(Some(abi::LogicalFont {
            height: f.height,
            weight: f.weight,
            face: f.name,
            ..abi::LogicalFont::default()
        }))
    })
}

pub(super) fn menu_mark(bitmap: Handle, mut put: impl FnMut(i32, i32, u32)) {
    access(|t| {
        let b = t.image(bitmap)?;
        let w = b.width.min(16);
        let h = b.height.min(16);
        for y in 0..h {
            for x in 0..w {
                put(
                    x as i32 - w as i32 / 2,
                    y as i32 - h as i32 / 2,
                    b.read(x, y) & 0xffffff,
                )
            }
        }
        Ok(())
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetLayout(dc: Handle, layout: u32) -> u32 {
    if !valid(dc) || layout != 0 {
        unsafe { SetLastError(if !valid(dc) { 6 } else { 50 }) }
        return u32::MAX;
    }
    0
}
