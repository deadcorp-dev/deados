//! BI_RGB scan lines. Rows are DWORD aligned. A positive height is bottom-up.
use super::*;
use deados_bindings::BitmapInfoHeader as Header;

pub(super) fn rgb(value: u32) -> u32 {
    (value & 0xff00) | ((value & 255) << 16) | ((value >> 16) & 255)
}
fn entry(q: RgbQuad) -> u32 {
    u32::from_le_bytes([q.blue, q.green, q.red, 0])
}
// Own the view, never the caller's section handle. The pixel address
// can be DWORD-aligned inside a view with a 64 KiB-aligned file offset.
pub(super) struct DibView {
    base: *mut c_void,
    pixels: *mut u32,
    pub(super) section: Handle,
    pub(super) offset: u32,
}

impl DibView {
    fn map(section: Handle, offset: u32, bytes: usize) -> Result<Self, u32> {
        if offset & 3 != 0 {
            return Err(87);
        }
        let delta = (offset & 65535) as usize;
        let mut start = i64::from(offset & !65535);
        let mut size = bytes.checked_add(delta).ok_or(87u32)?;
        let mut base = core::ptr::null_mut();
        let status = unsafe {
            crate::sections::NtMapViewOfSection(
                section, usize::MAX, &mut base, 0, 0, &mut start, &mut size, 2, 0, 4,
            )
        };
        if status < 0 {
            return Err(if status as u32 == 0xc000001f {
                87
            } else {
                crate::files::status_error(status)
            });
        }
        Ok(Self {
            base,
            pixels: unsafe { base.cast::<u8>().add(delta).cast() },
            section,
            offset,
        })
    }
}
impl Drop for DibView {
    fn drop(&mut self) {
        unsafe { crate::sections::UnmapViewOfFile(self.base) };
    }
}

impl Image {
    pub(super) fn new(
        width: i32,
        height: i32,
        depth: u16,
        top_down: bool,
        section: bool,
        colors: &[RgbQuad],
    ) -> Result<Self, u32> {
        Self::with_mapping(width, height, depth, top_down, section, colors, 0, 0)
    }
    fn with_mapping(
        width: i32,
        height: i32,
        depth: u16,
        top_down: bool,
        section: bool,
        colors: &[RgbQuad],
        handle: Handle,
        offset: u32,
    ) -> Result<Self, u32> {
        if !(1..=8192).contains(&width)
            || !(1..=8192).contains(&height)
            || !matches!(depth, 1 | 8 | 24 | 32)
        {
            return Err(50);
        }
        let (width, height) = (width as usize, height as usize);
        if width * height > MAX_PIXELS {
            return Err(8);
        }
        let words = (width * depth as usize).div_ceil(32) * height;
        let mut data = Vec::new();
        let mapping = if handle == 0 {
            data.try_reserve_exact(words).map_err(|_| 8u32)?;
            data.resize(words, 0);
            None
        } else {
            Some(DibView::map(handle, offset, words * 4)?)
        };
        let mut palette = Vec::new();
        if depth <= 8 {
            let n = 1usize << depth;
            if colors.len() > n {
                return Err(87);
            }
            palette.try_reserve_exact(n).map_err(|_| 8u32)?;
            palette.resize(n, RgbQuad::default());
            if colors.is_empty() && depth == 1 {
                palette[1] = RgbQuad {
                    blue: 255,
                    green: 255,
                    red: 255,
                    reserved: 0,
                };
            }
            palette[..colors.len()].copy_from_slice(colors);
        }
        Ok(Self {
            handle: 0,
            width,
            height,
            depth,
            top_down,
            section,
            palette,
            data,
            mapping,
        })
    }
    pub(super) fn stride(&self) -> usize {
        (self.width * self.depth as usize).div_ceil(32) * 4
    }
    // Never form a Vec or a Rust slice over storage shared with a caller.
    pub(super) fn pixel_ptr(&mut self) -> *mut u32 {
        match &self.mapping {
            Some(view) => view.pixels,
            None => self.data.as_mut_ptr(),
        }
    }
    pub(super) fn pixels(&self) -> *const u32 {
        match &self.mapping {
            Some(view) => view.pixels,
            None => self.data.as_ptr(),
        }
    }
    #[inline(always)]
    pub(super) fn row_words(&self, y: usize) -> usize {
        debug_assert_eq!(self.depth, 32);
        debug_assert!(y < self.height);
        (if self.top_down {
            y
        } else {
            self.height - 1 - y
        }) * self.width
    }
    fn row(&self, y: usize) -> usize {
        (if self.top_down {
            y
        } else {
            self.height - 1 - y
        }) * self.stride()
    }
    pub(super) fn read(&self, x: usize, y: usize) -> u32 {
        assert!(x < self.width && y < self.height);
        let at = self.row(y);
        if self.depth == 32 {
            return unsafe { self.pixels().add(at / 4 + x).read() };
        }
        if self.depth == 24 {
            // Packed BGR triples can end exactly at the scanline boundary.
            let p = unsafe { self.pixels().cast::<u8>().add(at + x * 3) };
            let [b, g, r] = unsafe { p.cast::<[u8; 3]>().read() };
            return u32::from_le_bytes([b, g, r, 0]);
        }
        let b = unsafe {
            self.pixels()
                .cast::<u8>()
                .add(at + x * self.depth as usize / 8)
                .read()
        };
        let index = if self.depth == 1 {
            (b >> (7 - x % 8)) & 1
        } else {
            b
        };
        entry(self.palette[index as usize])
    }
    pub(super) fn write(&mut self, x: usize, y: usize, value: u32) {
        assert!(x < self.width && y < self.height);
        let at = self.row(y);
        if self.depth == 32 {
            unsafe { self.pixel_ptr().add(at / 4 + x).write(value) };
            return;
        }
        if self.depth == 24 {
            let p = unsafe { self.pixel_ptr().cast::<u8>().add(at + x * 3) };
            let [b, g, r, _] = value.to_le_bytes();
            unsafe { p.cast::<[u8; 3]>().write([b, g, r]) };
            return;
        }
        let index = self
            .palette
            .iter()
            .enumerate()
            .min_by_key(|(_, q)| {
                let a = entry(**q).to_le_bytes();
                let b = value.to_le_bytes();
                (0..3)
                    .map(|i| (i32::from(a[i]) - i32::from(b[i])).pow(2))
                    .sum::<i32>()
            })
            .unwrap()
            .0 as u8;
        let p = unsafe {
            self.pixel_ptr()
                .cast::<u8>()
                .add(at + x * self.depth as usize / 8)
        };
        unsafe {
            if self.depth == 1 {
                let shift = 7 - x % 8;
                p.write((p.read() & !(1 << shift)) | (index << shift));
            } else {
                p.write(index);
            }
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateDIBSection(
    dc: Handle,
    info: *const deados_bindings::BitmapInfoHeader,
    usage: u32,
    bits: *mut *mut c_void,
    section: Handle,
    offset: u32,
) -> Handle {
    if bits.is_null() || info.is_null() {
        return error(87);
    }
    unsafe {
        bits.write(core::ptr::null_mut());
    }
    let h = unsafe { &*info };
    if usage != 0 || h.planes != 1 || !matches!(h.bit_count, 1 | 8 | 24 | 32) {
        return error(50);
    }
    let extended = matches!(h.size, 108 | 124) && h.bit_count == 32;
    if h.size != 40 && !extended {
        return error(50);
    }
    // The RGB masks follow BITMAPINFOHEADER or occupy the same offsets
    // inside BITMAPV4HEADER and BITMAPV5HEADER. Native BGRA pixels can
    // retain the alpha byte for consumers such as CreateIconIndirect.
    match (h.compression, h.bit_count) {
        (0, _) => {}
        (3, 32) => {
            let masks = unsafe { info.add(1).cast::<[u32; 3]>().read_unaligned() };
            if extended {
                let alpha = unsafe { info.add(1).cast::<u32>().add(3).read_unaligned() };
                if !matches!(alpha, 0 | 0xff000000) {
                    return error(50);
                }
            }
            if masks != [0x00ff0000, 0x0000ff00, 0x000000ff] {
                return error(50);
            }
        }
        _ => return error(50),
    }
    if dc != 0 && !valid(dc) {
        return error(6);
    }
    let colors = if h.bit_count <= 8 {
        let n = 1usize << h.bit_count;
        let count = if h.colors_used == 0 {
            n
        } else {
            h.colors_used as usize
        };
        if count > n {
            return error(87);
        }
        unsafe { core::slice::from_raw_parts(info.add(1).cast::<RgbQuad>(), count) }
    } else {
        &[]
    };
    access(|t| {
        let mut image = Image::with_mapping(
            h.width,
            h.height.checked_abs().ok_or(87u32)?,
            h.bit_count,
            h.height < 0,
            true,
            colors,
            section,
            offset,
        )?;
        let p = image.pixel_ptr();
        let id = t.add(image)?;
        unsafe {
            bits.write(p.cast());
        }
        Ok(id)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDIBColorTable(
    dc: Handle,
    start: u32,
    count: u32,
    output: *mut deados_bindings::RgbQuad,
) -> u32 {
    if output.is_null() {
        return error(87);
    }
    access(|t| {
        let b = t.surface(dc)?;
        if !b.section {
            return Err(87);
        }
        let Some(colors) = b.palette.get(start as usize..) else {
            return Ok(0);
        };
        let n = colors.len().min(count as usize);
        unsafe {
            core::ptr::copy_nonoverlapping(colors.as_ptr(), output, n);
        }
        Ok(n as u32)
    })
}

// A transfer buffer holds only the requested scan lines. Its orientation
// is independent of the selected bitmap's internal storage.
unsafe fn transfer(
    b: &mut Image,
    h: &Header,
    start: u32,
    count: u32,
    p: *mut u8,
    write: bool,
) -> Result<i32, u32> {
    if h.size != 40
        || h.compression != 0
        || h.planes != 1
        || h.width as usize != b.width
        || h.height.unsigned_abs() as usize != b.height
        || h.bit_count != b.depth
    {
        return Err(50);
    }
    let stride = b.stride();
    let n = (count as usize).min(b.height.saturating_sub(start as usize));
    for row in 0..n {
        let line = start as usize + row;
        let y = if h.height < 0 {
            line
        } else {
            b.height - 1 - line
        };
        let at = b.row(y);
        unsafe {
            let local = b.pixel_ptr().cast::<u8>().add(at);
            let caller = p.add(row * stride);
            if write {
                core::ptr::copy(caller, local, stride);
            } else {
                core::ptr::copy(local, caller, stride);
            }
        }
    }
    Ok(n as i32)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDIBits(
    dc: Handle,
    bitmap: Handle,
    start: u32,
    count: u32,
    bits: *mut c_void,
    info: *mut deados_bindings::BitmapInfoHeader,
    usage: u32,
) -> i32 {
    if info.is_null() || usage != 0 || !valid(dc) {
        return error(87);
    }
    access(|t| {
        let b = t.image(bitmap)?;
        let h = unsafe { &mut *info };
        if h.size != 40 {
            return Err(50);
        }
        let header_only = bits.is_null() && h.bit_count == 0;
        let result = if bits.is_null() {
            if h.bit_count == 0 {
                *h = Header::top_down_32(b.width as i32, b.height as i32);
                h.height = b.height as i32;
                h.bit_count = b.depth;
            }
            if h.bit_count != b.depth {
                return Err(50);
            }
            1
        } else {
            unsafe { transfer(b, h, start, count, bits.cast(), false)? }
        };
        h.size_image = (b.stride() * b.height) as u32;
        if !header_only && !b.palette.is_empty() {
            let n = if h.colors_used == 0 {
                b.palette.len()
            } else {
                b.palette.len().min(h.colors_used as usize)
            };
            unsafe {
                core::ptr::copy_nonoverlapping(
                    b.palette.as_ptr(),
                    info.add(1).cast::<RgbQuad>(),
                    n,
                );
            }
        }
        Ok(result)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetDIBits(
    dc: Handle,
    bitmap: Handle,
    start: u32,
    count: u32,
    bits: *const c_void,
    info: *const deados_bindings::BitmapInfoHeader,
    usage: u32,
) -> i32 {
    if info.is_null() || bits.is_null() || usage != 0 || !valid(dc) {
        return error(87);
    }
    access(|t| unsafe {
        transfer(
            t.image(bitmap)?,
            &*info,
            start,
            count,
            bits.cast_mut().cast(),
            true,
        )
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetBitmapBits(
    bitmap: Handle,
    count: u32,
    bits: *const c_void,
) -> i32 {
    if bits.is_null() {
        return error(87);
    }
    access(|t| {
        let image = t.image(bitmap)?;
        // DDB scanlines are WORD aligned. Our backing rows are DWORD aligned.
        let stride = (image.width * usize::from(image.depth)).div_ceil(16) * 2;
        let rows = (count as usize / stride).min(image.height);
        for y in 0..rows {
            let offset = image.row(y);
            // The input can be a view of DIB storage. Copy one complete row at
            // a time, keeping the private padding out of the byte count.
            unsafe {
                core::ptr::copy(
                    bits.cast::<u8>().add(y * stride),
                    image.pixel_ptr().cast::<u8>().add(offset),
                    stride,
                );
            }
        }
        Ok((rows * stride) as i32)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetICMMode(dc: Handle, mode: i32) -> i32 {
    if !valid(dc) {
        return error(6);
    }
    match mode {
        1 | 3 => 1, // ICM_OFF and ICM_QUERY on an unmanaged DC
        2 | 4 => error(50),
        _ => error(87),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetDIBColorTable(
    dc: Handle,
    start: u32,
    count: u32,
    input: *const RgbQuad,
) -> u32 {
    if input.is_null() {
        return error(87);
    }
    access(|t| {
        let b = t.surface(dc)?;
        if !b.section {
            return Err(87);
        }
        let Some(colors) = b.palette.get_mut(start as usize..) else {
            return Ok(0);
        };
        let n = colors.len().min(count as usize);
        unsafe {
            core::ptr::copy(input, colors.as_mut_ptr(), n);
        }
        Ok(n as u32)
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateDIBitmap(
    dc: Handle,
    header: *const Header,
    flags: u32,
    bits: *const c_void,
    info: *const Header,
    usage: u32,
) -> Handle {
    if !valid(dc) {
        return error(6);
    }
    if header.is_null()
        || flags & !4 != 0
        || usage != 0
        || (flags != 0 && (bits.is_null() || info.is_null()))
    {
        return error(87);
    }
    let h = unsafe { &*header };
    let Some(height) = h.height.checked_abs() else {
        return error(87);
    };
    if h.size != 40 || h.width <= 0 || height == 0 {
        return error(87);
    }
    access(|t| {
        let depth = if local(dc) { t.surface(dc)?.depth } else { 32 };
        let mut b = Image::new(h.width, height, depth, false, false, &[])?;
        if flags == 4 {
            unsafe {
                transfer(
                    &mut b,
                    &*info,
                    0,
                    height as u32,
                    bits.cast_mut().cast(),
                    true,
                )?;
            }
        }
        t.add(b)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetBitmapBits(bitmap: Handle, count: i32, bits: *mut c_void) -> i32 {
    access(|t| {
        let image = t.image(bitmap)?;
        let stride = (image.width * usize::from(image.depth)).div_ceil(16) * 2;
        if bits.is_null() {
            return Ok((stride * image.height) as i32);
        }
        let bytes = (count.unsigned_abs() as usize).min(stride * image.height);
        for y in 0..bytes.div_ceil(stride) {
            let offset = image.row(y);
            unsafe {
                core::ptr::copy(
                    image.pixels().cast::<u8>().add(offset),
                    bits.cast::<u8>().add(y * stride),
                    stride.min(bytes - y * stride),
                )
            }
        }
        Ok(bytes as i32)
    })
}
// This provider executes all drawing synchronously on the calling thread.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdiFlush() -> i32 {
    1
}
