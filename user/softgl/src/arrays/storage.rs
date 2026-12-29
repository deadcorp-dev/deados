//! OpenGL 4.6 sections 6.2 and 6.3. Storage belongs to the object.
//! Only a bound call resolves its destination through a context binding.
use super::{Buffer, Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, OUT_OF_MEMORY};
use alloc::vec::Vec;
use core::{ops::Range, ptr, slice};

#[derive(Clone, Copy)]
pub enum BufferTarget {
    Bound(u32),
    Named(u32),
}

impl From<u32> for BufferTarget {
    fn from(target: u32) -> Self {
        Self::Bound(target)
    }
}

// The returned mapping minus its byte offset must be aligned. Only the
// requested byte count is visible to validation, even in the final block.
#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct Block([u8; 64]);
pub(crate) const ALIGNMENT: usize = align_of::<Block>();
const _: () = assert!(size_of::<Block>() == 64);

#[derive(Default)]
pub(super) struct Store {
    blocks: Vec<core::cell::UnsafeCell<Block>>,
    pub(super) pending: core::cell::Cell<Option<crate::stream::Stream>>,
    len: usize,
}

impl Store {
    pub(super) fn len(&self) -> usize {
        self.len
    }

    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        self.blocks.capacity() * size_of::<Block>()
    }

    fn resize(&mut self, len: usize) -> Result<(), u32> {
        let n = len.div_ceil(size_of::<Block>());
        self.blocks
            .try_reserve_exact(n.saturating_sub(self.blocks.len()))
            .map_err(|_| OUT_OF_MEMORY)?;
        self.pending.take();
        self.blocks
            .resize_with(n, || core::cell::UnsafeCell::new(Block([0; 64])));
        self.len = len;
        Ok(())
    }

    pub(super) fn stream_input<'a>(
        &'a self,
        resident: Option<&'a crate::stream::Stream>,
        first: usize,
        len: usize,
    ) -> crate::stream::Input<'a> {
        if let Some(stream) = resident {
            return crate::stream::Input::Resident(stream, first);
        }
        let bytes = self.get(first * 4..(first + len) * 4).unwrap();
        // SAFETY: the checked range starts on a word boundary within a
        // 64-byte aligned block. All u32 bit patterns are valid.
        crate::stream::Input::Host(unsafe { slice::from_raw_parts(bytes.as_ptr().cast(), len) })
    }

    pub(super) fn as_mut_ptr(&mut self) -> *mut u8 {
        self.resolve();
        self.blocks.as_mut_ptr().cast()
    }

    fn resolve(&self) {
        if let Some(stream) = self.pending.take() {
            // SAFETY: only exclusive access to an unmapped store can
            // install a job. No CPU slice or mapping is exposed before
            // this first access takes it. Blocks are 64-byte aligned.
            let dst = unsafe {
                slice::from_raw_parts_mut(
                    self.blocks.as_ptr().cast_mut().cast::<u32>(),
                    self.len / 4,
                )
            };
            stream.resolve(dst);
        }
    }

    // The Vec never moves its allocation during a mapping. All subranges
    // derive directly from its raw pointer. In particular a write must
    // not borrow unrelated bytes which a persistent client may be using.
    pub(super) fn get(&self, range: Range<usize>) -> Option<&[u8]> {
        self.resolve();
        if range.start > range.end || range.end > self.len {
            return None;
        }
        // SAFETY: all blocks, including the last, contain initialized
        // bytes without padding. len is bounded by the allocation.
        Some(unsafe {
            slice::from_raw_parts(
                self.blocks.as_ptr().cast::<u8>().add(range.start),
                range.len(),
            )
        })
    }

    pub(super) fn get_mut(&mut self, range: Range<usize>) -> Option<&mut [u8]> {
        if range.start > range.end || range.end > self.len {
            return None;
        }
        // SAFETY: same bounds as get. The application must synchronize
        // conflicting accesses with GL while a persistent map is live.
        Some(unsafe { slice::from_raw_parts_mut(self.as_mut_ptr().add(range.start), range.len()) })
    }

    pub(super) fn copy_within(&mut self, src: Range<usize>, dst: usize) {
        assert!(src.start <= src.end && src.end <= self.len && dst <= self.len - src.len());
        let p = self.as_mut_ptr();
        // SAFETY: the source and destination above lie inside the store.
        unsafe { ptr::copy(p.add(src.start), p.add(dst), src.len()) }
    }
}

pub(super) const READ: u32 = 1;
pub(super) const WRITE: u32 = 2;
pub(super) const PERSISTENT: u32 = 0x40;
const COHERENT: u32 = 0x80;
const DYNAMIC: u32 = 0x100;
const CLIENT: u32 = 0x200;
pub(super) const ACCESS: u32 = READ | WRITE | PERSISTENT | COHERENT;

impl Buffer {
    pub(super) fn busy(&self) -> bool {
        self.mapping.is_some_and(|m| m.flags & PERSISTENT == 0)
    }

    fn replace(
        &mut self,
        size: usize,
        immutable: bool,
        usage: u32,
        flags: u32,
        fill: impl FnOnce(&mut [u8]),
    ) -> Result<(), u32> {
        if self.immutable {
            return Err(INVALID_OPERATION);
        }
        // Keep the old map valid until allocation succeeds. The client
        // could also supply the old mapping as initialization data.
        if self.mapping.is_some() {
            let mut store = Store::default();
            store.resize(size)?;
            fill(store.get_mut(0..size).unwrap());
            self.bytes = store;
        } else {
            self.bytes.resize(size)?;
            fill(self.bytes.get_mut(0..size).unwrap());
        }
        self.mapping = None;
        self.access = 0x88ba;
        self.usage = usage;
        self.immutable = immutable;
        self.flags = flags;
        Ok(())
    }
}

impl Context {
    pub fn memory_barrier(&mut self, flags: u32) {
        if !self.outside() {
            return;
        }
        // OpenGL 4.6 section 7.13. Bit 4 is reserved. The device queue
        // orders storage, vertex and image consumers with GPU barriers.
        // CPU access resolves pending writes at the point of use.
        if flags != u32::MAX && flags & !0xffef != 0 {
            return self.error(INVALID_VALUE);
        }
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
    }

    pub fn buffer_data(
        &mut self,
        target: impl Into<BufferTarget>,
        size: isize,
        usage: u32,
        fill: impl FnOnce(&mut [u8]),
    ) {
        self.with_buffer(target, |b| {
            if size < 0 {
                return Err(INVALID_VALUE);
            }
            if !matches!(usage,0x88e0..=0x88e2|0x88e4..=0x88e6|0x88e8..=0x88ea) {
                return Err(INVALID_ENUM);
            }
            b.replace(size as usize, false, usage, READ | WRITE | DYNAMIC, fill)
        });
    }

    pub fn buffer_storage(
        &mut self,
        target: impl Into<BufferTarget>,
        size: isize,
        flags: u32,
        fill: impl FnOnce(&mut [u8]),
    ) {
        self.with_buffer(target, |b| {
            if size <= 0
                || flags & !(ACCESS | DYNAMIC | CLIENT) != 0
                || flags & PERSISTENT != 0 && flags & (READ | WRITE) == 0
                || flags & COHERENT != 0 && flags & PERSISTENT == 0
            {
                return Err(INVALID_VALUE);
            }
            b.replace(size as usize, true, 0x88e8, flags, fill)
        });
    }

    pub fn buffer_parameter64(
        &mut self,
        target: impl Into<BufferTarget>,
        pname: u32,
    ) -> Option<i64> {
        self.with_buffer(target, |b| {
            Ok(match pname {
                0x8764 => b.bytes.len() as i64,
                0x8765 => b.usage as i64,
                0x821f => b.immutable as i64,
                0x8220 => b.flags as i64,
                0x88bb => b.access as i64,
                0x88bc => b.mapping.is_some() as i64,
                0x911f => b.mapping.map_or(0, |m| m.flags as i64),
                0x9120 => b.mapping.map_or(0, |m| m.length as i64),
                0x9121 => b.mapping.map_or(0, |m| m.offset as i64),
                _ => return Err(INVALID_ENUM),
            })
        })
    }

    pub fn buffer_parameter(&mut self, target: impl Into<BufferTarget>, pname: u32) -> Option<i32> {
        self.buffer_parameter64(target, pname)
            .map(|n| n.min(i32::MAX as i64) as i32)
    }

    pub fn buffer_sub_data(
        &mut self,
        target: impl Into<BufferTarget>,
        start: isize,
        size: isize,
        fill: impl FnOnce(&mut [u8]),
    ) {
        self.with_buffer(target, |b| {
            let range = super::mapping::checked_range(start, size, b.bytes.len())?;
            if b.busy() || b.immutable && b.flags & DYNAMIC == 0 {
                return Err(INVALID_OPERATION);
            }
            if range.is_empty() {
                return Ok(fill(&mut []));
            }
            if range.len() == b.bytes.len() {
                b.bytes.pending.take();
            } else if range.start % 4 == 0
                && range.len() % 4 == 0
                && let Some(src) = b.bytes.pending.take()
            {
                let mut bytes = Vec::new();
                if bytes.try_reserve_exact(range.len()).is_ok() {
                    bytes.resize(range.len(), 0);
                    fill(&mut bytes);
                    let data = alloc::sync::Arc::new(bytes);
                    if let Some(next) = src.patch(0, src.words(), range.start / 4, data.clone()) {
                        b.bytes.pending.set(Some(next));
                    } else {
                        // fill may be called only once. Materialize the old
                        // generation before applying the captured bytes.
                        b.bytes.pending.set(Some(src));
                        b.bytes.get_mut(range).unwrap().copy_from_slice(&data);
                    }
                    return Ok(());
                }
                b.bytes.pending.set(Some(src));
            }
            Ok(fill(b.bytes.get_mut(range).unwrap()))
        });
    }

    pub fn get_buffer_sub_data(
        &mut self,
        target: impl Into<BufferTarget>,
        start: isize,
        size: isize,
        read: impl FnOnce(&[u8]),
    ) {
        self.with_buffer(target, |b| {
            let range = super::mapping::checked_range(start, size, b.bytes.len())?;
            if b.busy() {
                return Err(INVALID_OPERATION);
            }
            Ok(read(b.bytes.get(range).unwrap()))
        });
    }
}
