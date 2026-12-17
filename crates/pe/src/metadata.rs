//! Compact metadata is a packed set of original raw-file pages. No slice
//! may span bytes that were not retained; the recorded file length remains
//! distinct from the packed payload length.
use crate::{Error, File, span};
use core::{
    cell::{Cell, RefCell},
    fmt,
};
const PAGE: usize = 4096;

#[derive(Clone, Copy, Debug)]
pub(super) enum Backing<'a> {
    Full(&'a [u8]),
    Staged {
        bytes: &'a [u8],
        bitmap: &'a [u8],
    },
    Compact {
        length: usize,
        bitmap: &'a [u8],
        payload: &'a [u8],
    },
}
fn marked(bitmap: &[u8], page: usize) -> bool {
    bitmap
        .get(page / 8)
        .is_some_and(|b| b & (1 << (page % 8)) != 0)
}
fn rank(bitmap: &[u8], page: usize) -> usize {
    let whole: usize = bitmap[..page / 8]
        .iter()
        .map(|b| b.count_ones() as usize)
        .sum();
    whole + (bitmap[page / 8] & ((1 << (page % 8)) - 1)).count_ones() as usize
}
impl<'a> Backing<'a> {
    pub(super) fn length(self) -> usize {
        match self {
            Self::Full(bytes) | Self::Staged { bytes, .. } => bytes.len(),
            Self::Compact { length, .. } => length,
        }
    }
    pub(super) fn same(self, other: Self) -> bool {
        match (self, other) {
            (Self::Full(a), Self::Full(b)) => core::ptr::eq(a, b),
            (
                Self::Compact {
                    length: a,
                    bitmap: ab,
                    payload: ap,
                },
                Self::Compact {
                    length: b,
                    bitmap: bb,
                    payload: bp,
                },
            ) => a == b && core::ptr::eq(ab, bb) && core::ptr::eq(ap, bp),
            (
                Self::Staged {
                    bytes: a,
                    bitmap: ab,
                },
                Self::Staged {
                    bytes: b,
                    bitmap: bb,
                },
            ) => core::ptr::eq(a, b) && core::ptr::eq(ab, bb),
            _ => false,
        }
    }
    pub(super) fn read(self, offset: usize, length: usize) -> Result<&'a [u8], Error> {
        let range = span(offset, length, self.length())?;
        match self {
            Self::Full(bytes) => Ok(&bytes[range]),
            Self::Staged { bytes, bitmap } => {
                if length != 0
                    && !(offset / PAGE..range.end.div_ceil(PAGE)).all(|page| marked(bitmap, page))
                {
                    return Err(Error::Storage);
                }
                Ok(&bytes[range])
            }
            Self::Compact {
                bitmap, payload, ..
            } => {
                if length == 0 {
                    return Ok(&[]);
                }
                let first = offset / PAGE;
                let end = range.end.div_ceil(PAGE);
                if !(first..end).all(|page| marked(bitmap, page)) {
                    return Err(Error::Storage);
                }
                let start = rank(bitmap, first) * PAGE + offset % PAGE;
                Ok(&payload[span(start, length, payload.len())?])
            }
        }
    }
}
#[derive(Clone, Copy)]
pub(super) struct Trace<'a>(pub(super) &'a dyn Fn(usize, usize));
impl fmt::Debug for Trace<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("metadata trace")
    }
}
pub(super) fn read_traced<'a>(
    source: Backing<'a>,
    trace: Option<Trace<'a>>,
    offset: usize,
    length: usize,
) -> Result<&'a [u8], Error> {
    let result = source.read(offset, length);
    // Missing but in-bounds bytes are a real request during discovery.
    if result.is_ok() || matches!(result, Err(Error::Storage)) {
        if let Some(trace) = trace {
            (trace.0)(offset, length);
        }
    }
    result
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscoveryError {
    Need { offset: usize, length: usize },
    Header(Error),
    Imports(Error),
    Relocations(Error),
    Exports(Error),
    Tls(Error),
}
fn valid_bitmap(bitmap: &[u8], length: usize) -> bool {
    let pages = length.div_ceil(PAGE);
    bitmap.len() == pages.div_ceil(8) && (pages..bitmap.len() * 8).all(|page| !marked(bitmap, page))
}
fn packed_size(bitmap: &[u8]) -> Result<usize, Error> {
    let pages: usize = bitmap.iter().map(|b| b.count_ones() as usize).sum();
    pages
        .checked_mul(PAGE)
        .and_then(|bytes| bytes.checked_add(bitmap.len()))
        .ok_or(Error::Storage)
}
/// Discover only raw pages actually needed by the checked PE decoders.
/// The caller fills each requested range's whole raw pages and marks them
/// before retrying. Unmarked staging bytes are never returned to a decoder.
/// The final selection includes relocations as well as runtime metadata.
pub fn discover_metadata(bytes: &[u8], bitmap: &[u8]) -> Result<usize, DiscoveryError> {
    if !valid_bitmap(bitmap, bytes.len()) {
        return Err(DiscoveryError::Header(Error::Storage));
    }
    let missing = Cell::new(None);
    let source = Backing::Staged { bytes, bitmap };
    let trace = |offset: usize, length: usize| {
        if length != 0
            && !(offset / PAGE..(offset + length).div_ceil(PAGE)).all(|page| marked(bitmap, page))
        {
            missing.set(Some(DiscoveryError::Need { offset, length }));
        }
    };
    let result = (|| {
        let file = File::parse_backing(source, false, Some(Trace(&trace)))
            .map_err(DiscoveryError::Header)?;
        file.imports(|_, _, _| Ok(()))
            .map_err(DiscoveryError::Imports)?;
        file.validate_relocations()
            .map_err(DiscoveryError::Relocations)?;
        file.discover_exports().map_err(DiscoveryError::Exports)?;
        file.static_tls().map_err(DiscoveryError::Tls)?;
        packed_size(bitmap).map_err(DiscoveryError::Header)
    })();
    missing.get().map_or(result, Err)
}
/// Copy the selected raw pages out of borrowed staging; no unmarked bytes
/// become retained metadata. Last-page padding is explicitly initialized.
pub fn pack_discovered_metadata(
    bytes: &[u8],
    bitmap: &[u8],
    output: &mut [u8],
) -> Result<(), Error> {
    if !valid_bitmap(bitmap, bytes.len()) || output.len() != packed_size(bitmap)? {
        return Err(Error::Storage);
    }
    output[..bitmap.len()].copy_from_slice(bitmap);
    let mut next = bitmap.len();
    for (index, page) in bytes.chunks(PAGE).enumerate() {
        if marked(bitmap, index) {
            output[next..next + page.len()].copy_from_slice(page);
            output[next + page.len()..next + PAGE].fill(0);
            next += PAGE;
        }
    }
    if next != output.len() {
        return Err(Error::Storage);
    }
    Ok(())
}
impl<'a> File<'a> {
    /// Parse the independently owned packed metadata and validate the
    /// original file geometry, without needing a complete raw byte slice.
    pub fn parse_compact(packed: &'a [u8], length: usize) -> Result<Self, Error> {
        let (bitmap, payload) = packed
            .split_at_checked(length.div_ceil(PAGE).div_ceil(8))
            .ok_or(Error::Storage)?;
        if !valid_bitmap(bitmap, length) || packed.len() != packed_size(bitmap)? {
            return Err(Error::Storage);
        }
        Self::parse_backing(
            Backing::Compact {
                length,
                bitmap,
                payload,
            },
            false,
            None,
        )
    }
    fn reback<'b>(
        &self,
        source: Backing<'b>,
        headers: &'b [u8],
        trace: Option<Trace<'b>>,
    ) -> File<'b> {
        File {
            source,
            headers,
            trace,
            table: self.table,
            count: self.count,
            directories: self.directories,
            directory_count: self.directory_count,
            machine: self.machine,
            sorted_exports: false,
            preferred_base: self.preferred_base,
            image_bytes: self.image_bytes,
            header_bytes: self.header_bytes,
            entry_rva: self.entry_rva,
            subsystem: self.subsystem,
            stack_reserve: self.stack_reserve,
            stack_commit: self.stack_commit,
            characteristics: self.characteristics,
        }
    }
    pub fn metadata_bitmap_bytes(&self) -> usize {
        self.raw_length().div_ceil(PAGE).div_ceil(8)
    }

    /// Record all raw ranges that later catalogue import/export operations
    /// can access, using the same checked decoders as ordinary resolution.
    /// If discovery fails, the caller keeps the complete backing unchanged.
    pub fn select_metadata(&self, bitmap: &mut [u8]) -> Result<usize, Error> {
        let bytes = self.full_bytes().ok_or(Error::Storage)?;
        if bitmap.len() != self.metadata_bitmap_bytes() {
            return Err(Error::Storage);
        }
        bitmap.fill(0);
        let marks = RefCell::new(bitmap);
        let mark = |offset: usize, length: usize| {
            if length == 0 {
                return;
            }
            for page in offset / PAGE..(offset + length).div_ceil(PAGE) {
                marks.borrow_mut()[page / 8] |= 1 << (page % 8);
            }
        };
        mark(0, self.header_bytes as usize);
        let traced = self.reback(Backing::Full(bytes), self.headers, Some(Trace(&mark)));
        traced.imports(|_, _, _| Ok(()))?;
        traced.trace_exports()?;
        traced.static_tls()?;
        let bitmap = marks.borrow();
        Ok(bitmap.len()
            + bitmap
                .iter()
                .map(|b| b.count_ones() as usize)
                .sum::<usize>()
                * PAGE)
    }

    pub fn pack_metadata(&self, bitmap: &[u8], output: &mut [u8]) -> Result<(), Error> {
        let bytes = self.full_bytes().ok_or(Error::Storage)?;
        if bitmap.len() != self.metadata_bitmap_bytes()
            || output.len()
                != bitmap.len()
                    + bitmap
                        .iter()
                        .map(|b| b.count_ones() as usize)
                        .sum::<usize>()
                        * PAGE
        {
            return Err(Error::Storage);
        }
        output[..bitmap.len()].copy_from_slice(bitmap);
        let mut next = bitmap.len();
        for (index, page) in bytes.chunks(PAGE).enumerate() {
            if marked(bitmap, index) {
                output[next..next + page.len()].copy_from_slice(page);
                output[next + page.len()..next + PAGE].fill(0);
                next += PAGE;
            }
        }
        if next != output.len() {
            return Err(Error::Storage);
        }
        Ok(())
    }
    /// Rebase checked metadata onto an independently owned packed copy.
    /// Verify every retained byte and the complete header before reusing
    /// the original parsed scalar fields. The sparse view is never mapped.
    pub fn metadata_view<'b>(&self, packed: &'b [u8]) -> Result<File<'b>, Error> {
        let bytes = self.full_bytes().ok_or(Error::Storage)?;
        let (bitmap, payload) = packed
            .split_at_checked(self.metadata_bitmap_bytes())
            .ok_or(Error::Storage)?;
        if payload.len()
            != bitmap
                .iter()
                .map(|b| b.count_ones() as usize)
                .sum::<usize>()
                * PAGE
        {
            return Err(Error::Storage);
        }
        let source = Backing::Compact {
            length: bytes.len(),
            bitmap,
            payload,
        };
        let mut count = 0;
        for (index, page) in bytes.chunks(PAGE).enumerate() {
            if marked(bitmap, index) {
                if source.read(index * PAGE, page.len())? != page {
                    return Err(Error::Storage);
                }
                count += PAGE;
            }
        }
        if count != payload.len() {
            return Err(Error::Storage);
        }
        let headers = source.read(0, self.header_bytes as usize)?;
        Ok(self.reback(source, headers, None))
    }
}
