//! Pixel storage is local to the context even when a buffer is shared.
//! The last row ends immediately after its last pixel. Row padding only
//! contributes to the distance between consecutive rows.
use crate::{Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE};

pub(super) struct Store {
    swap: bool,
    lsb: bool,
    row_length: usize,
    skip_rows: usize,
    skip_pixels: usize,
    alignment: usize,
    skip_images: usize,
    image_height: usize,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            swap: false,
            lsb: false,
            row_length: 0,
            skip_rows: 0,
            skip_pixels: 0,
            alignment: 4,
            skip_images: 0,
            image_height: 0,
        }
    }
}

pub struct PixelRows {
    pub stride: usize,
    pub start: usize,
    pub extent: usize,
    pub swap: bool,
}

impl Store {
    pub(super) fn get(&self, name: u32) -> i32 {
        match name {
            0xd00 | 0xcf0 => i32::from(self.swap),
            0xd01 | 0xcf1 => i32::from(self.lsb),
            0xd02 | 0xcf2 => self.row_length as i32,
            0xd03 | 0xcf3 => self.skip_rows as i32,
            0xd04 | 0xcf4 => self.skip_pixels as i32,
            0xd05 | 0xcf5 => self.alignment as i32,
            0x806b | 0x806d => self.skip_images as i32,
            0x806c | 0x806e => self.image_height as i32,
            _ => unreachable!(),
        }
    }

    fn set(&mut self, name: u32, value: i32) -> Result<(), u32> {
        let count = || usize::try_from(value).map_err(|_| INVALID_VALUE);
        match name {
            0xd00 | 0xcf0 => self.swap = value != 0,
            0xd01 | 0xcf1 => self.lsb = value != 0,
            0xd02 | 0xcf2 => self.row_length = count()?,
            0xd03 | 0xcf3 => self.skip_rows = count()?,
            0xd04 | 0xcf4 => self.skip_pixels = count()?,
            0xd05 | 0xcf5 if matches!(value, 1 | 2 | 4 | 8) => self.alignment = value as usize,
            0xd05 | 0xcf5 => return Err(INVALID_VALUE),
            0x806b | 0x806d => self.skip_images = count()?,
            0x806c | 0x806e => self.image_height = count()?,
            _ => return Err(INVALID_ENUM),
        }
        Ok(())
    }

    // UNPACK_ROW_LENGTH counts bits for a bitmap. Skip whole bytes
    // before resolving the remaining bit offset in the first byte.
    pub(super) fn bitmap_rows(
        &self,
        width: usize,
        height: usize,
    ) -> Option<(usize, usize, usize, usize, usize, bool)> {
        let length = if self.row_length == 0 {
            width
        } else {
            self.row_length
        };
        let stride = length
            .div_ceil(8)
            .checked_next_multiple_of(self.alignment)?;
        let first = self.skip_pixels % 8;
        let bytes = first.checked_add(width)?.div_ceil(8);
        let start = self
            .skip_rows
            .checked_mul(stride)?
            .checked_add(self.skip_pixels / 8)?;
        let extent = start
            .checked_add(height.checked_sub(1)?.checked_mul(stride)?)?
            .checked_add(bytes)?;
        (extent <= isize::MAX as usize).then_some((start, stride, first, bytes, extent, self.lsb))
    }

    fn rows(&self, width: usize, height: usize, bytes: usize) -> Option<PixelRows> {
        if width == 0 || height == 0 {
            return Some(PixelRows {
                stride: 0,
                start: 0,
                extent: 0,
                swap: self.swap,
            });
        }
        let length = if self.row_length == 0 {
            width
        } else {
            self.row_length
        };
        let stride = length
            .checked_mul(bytes)?
            .checked_next_multiple_of(self.alignment)?;
        let start = self
            .skip_rows
            .checked_mul(stride)?
            .checked_add(self.skip_pixels.checked_mul(bytes)?)?;
        let extent = start
            .checked_add((height - 1).checked_mul(stride)?)?
            .checked_add(width.checked_mul(bytes)?)?;
        (extent <= isize::MAX as usize).then_some(PixelRows {
            stride,
            start,
            extent,
            swap: self.swap,
        })
    }
}

impl Context {
    pub fn pixel_store(&mut self, name: u32, value: i32) {
        if !self.outside() {
            return;
        }
        let store = match name {
            0xd00..=0xd05 | 0x806b..=0x806c => &mut self.pack,
            0xcf0..=0xcf5 | 0x806d..=0x806e => &mut self.unpack,
            _ => return self.error(INVALID_ENUM),
        };
        if let Err(e) = store.set(name, value) {
            self.error(e);
        }
    }

    pub fn pixel_rows(&mut self, pack: bool, w: i32, h: i32, bytes: usize) -> Option<PixelRows> {
        if w < 0 || h < 0 {
            self.error(INVALID_VALUE);
            return None;
        }
        let store = if pack { &self.pack } else { &self.unpack };
        let rows = store.rows(w as usize, h as usize, bytes);
        if rows.is_none() {
            let buffer = if pack {
                self.buffers.pack
            } else {
                self.buffers.unpack
            };
            self.error(if buffer == 0 {
                INVALID_VALUE
            } else {
                INVALID_OPERATION
            });
        }
        rows
    }

    /// The returned address is either the original client address or an
    /// offset resolved against the bound store. Use only under the GL lock,
    /// before the next change of buffer state. A null client pointer can
    /// request allocation without data, whereas offset zero selects byte 0.
    pub fn pixel_address(
        &mut self,
        pack: bool,
        address: *mut u8,
        bytes: usize,
        datum: usize,
        capacity: Option<i32>,
    ) -> Option<*mut u8> {
        if !self.outside() {
            return None;
        }
        if let Some(size) = capacity {
            if size < 0 {
                self.error(INVALID_VALUE);
                return None;
            }
            if bytes > size as usize {
                self.error(INVALID_OPERATION);
                return None;
            }
        }
        let ptr = self.buffers.pixel_address(pack, address, bytes, datum);
        if ptr.is_none() {
            self.error(INVALID_OPERATION);
        }
        ptr
    }
}

impl Context {
    /// Validate discarded pixel draws without taking a CPU view of the PBO.
    /// A list definition always captures its input, even under a false condition.
    pub fn draw_pixel_address(
        &mut self,
        data: *const u8,
        len: usize,
        datum: usize,
    ) -> Option<*const u8> {
        if self.recording.is_some() || !self.queries.discard_render() {
            return self
                .pixel_address(false, data.cast_mut(), len, datum, None)
                .map(|p| p.cast_const());
        }
        let slot = self.buffers.unpack;
        if len != 0 {
            if slot != 0 {
                if !(data as usize).is_multiple_of(datum)
                    || !self.buffers.covers(slot, data as usize, len)
                {
                    self.error(INVALID_OPERATION);
                }
            } else if data.is_null() {
                self.error(INVALID_VALUE);
            }
        }
        None
    }
}
