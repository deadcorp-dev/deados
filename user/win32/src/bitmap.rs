//! Memory DCs and selected bitmaps. Keep pixel storage stable for the entire
//! DIB section lifetime, independent of DC selection or table growth.
use super::*;
use alloc::vec::Vec;
use core::{
    ffi::c_void,
    sync::atomic::{AtomicBool, Ordering},
};
use deados_bindings::{Bitmap, RgbQuad};
mod bits;
mod display_dc;
pub use display_dc::CreateDCW;
mod lettering;
mod shapes;
pub use lettering::*;
pub use shapes::*;
mod raster;
mod resource;
pub(super) use resource::resource_bitmap;
pub use bits::*;
pub use raster::*;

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
        Ok(Some((images + t.tools.len()) as u32))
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
struct Table {
    next: Handle,
    dc: [Option<MemoryDc>; 64],
    images: [Option<Image>; 192],
    styles: Vec<shapes::Style>,
    tools: Vec<(Handle, shapes::Tool)>,
}
static mut TABLE: Table = Table {
    next: FIRST,
    dc: [None; 64],
    images: [const { None }; 192],
    styles: Vec::new(),
    tools: Vec::new(),
};
static BUSY: AtomicBool = AtomicBool::new(false);

// Never call application code with this table borrowed. A concurrent caller
// receives ERROR_BUSY rather than waiting on a suspended GUI thread.
fn access<T: Default>(f: impl FnOnce(&mut Table) -> Result<T, u32>) -> T {
    if BUSY.swap(true, Ordering::Acquire) {
        return error(170);
    }
    let result = f(unsafe { &mut *(&raw mut TABLE) });
    BUSY.store(false, Ordering::Release);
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
        if h != old.selected && h != old.stock {
            t.image(h)?;
            if t.in_use(h) {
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
            6 => Ok(unsafe { GetStockObject(13) }),
            _ => Err(50),
        }
    })
}
pub(super) fn delete(h: Handle) -> i32 {
    access(|t| {
        if t.in_use(h) {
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
                        b.width as i32, b.height as i32,
                    );
                    // GetObjectW reports a positive height for both orientations.
                    header.height = b.height as i32;
                    header.bit_count = b.depth;
                    header.size_image = (pitch * b.height) as u32;
                    let (section, offset) = b.mapping.as_ref()
                        .map_or((0, 0), |view| (view.section, view.offset));
                    out.cast::<DibSection>().write_unaligned(DibSection {
                        bitmap, header, masks: [0; 3], section, offset,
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
    if planes != 1 || !matches!(bits, 1 | 8 | 32) {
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
