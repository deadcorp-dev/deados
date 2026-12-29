//! OpenGL 4.6 section 6.3. Mappings belong to the store across binding changes.
use super::storage::{ACCESS, READ, WRITE};
use super::{
    Buffer, BufferTarget, Buffers, Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE,
};
use core::{ops::Range, ptr::null_mut};

const INVALIDATE: u32 = 4 | 8;
const FLUSH: u32 = 16;
const UNSYNCHRONIZED: u32 = 32;

#[derive(Clone, Copy)]
pub(super) struct Mapping {
    pub offset: usize,
    pub length: usize,
    pub flags: u32,
}

pub(super) fn checked_range(
    offset: isize,
    length: isize,
    size: usize,
) -> Result<Range<usize>, u32> {
    let start = usize::try_from(offset).map_err(|_| INVALID_VALUE)?;
    let len = usize::try_from(length).map_err(|_| INVALID_VALUE)?;
    if start > size || len > size - start {
        return Err(INVALID_VALUE);
    }
    Ok(start..start + len)
}

impl Buffer {
    fn mapped_pointer(&mut self) -> *mut u8 {
        match self.mapping {
            Some(m) => self.bytes.as_mut_ptr().wrapping_add(m.offset),
            None => null_mut(),
        }
    }

    fn map(&mut self, offset: isize, length: isize, flags: u32) -> Result<*mut u8, u32> {
        let range = checked_range(offset, length, self.bytes.len())?;
        if flags & !(ACCESS | INVALIDATE | FLUSH | UNSYNCHRONIZED) != 0 {
            return Err(INVALID_VALUE);
        }
        if self.mapping.is_some()
            || flags & ACCESS & !self.flags != 0
            || range.is_empty()
            || flags & (READ | WRITE) == 0
            || (flags & READ != 0 && flags & (INVALIDATE | UNSYNCHRONIZED) != 0)
            || (flags & WRITE == 0 && flags & FLUSH != 0)
        {
            return Err(INVALID_OPERATION);
        }
        self.access = match flags & (READ | WRITE) {
            READ => 0x88b8,
            WRITE => 0x88b9,
            _ => 0x88ba,
        };
        self.mapping = Some(Mapping {
            offset: range.start,
            length: range.len(),
            flags,
        });
        Ok(self.mapped_pointer())
    }
}

impl Buffers {
    fn copy_index(&mut self, target: impl Into<BufferTarget>) -> Result<usize, u32> {
        let index = self.index(target)?;
        if self.objects[index].busy() {
            return Err(INVALID_OPERATION);
        }
        Ok(index)
    }

    fn copy(
        &mut self,
        read: impl Into<BufferTarget>,
        write: impl Into<BufferTarget>,
        src: isize,
        dst: isize,
        size: isize,
    ) -> Result<(), u32> {
        let from = self.copy_index(read)?;
        let to = self.copy_index(write)?;
        let objects = &mut self.objects;
        let src = checked_range(src, size, objects[from].bytes.len())?;
        let dst = checked_range(dst, size, objects[to].bytes.len())?;
        if from == to && src.start < dst.end && dst.start < src.end {
            return Err(INVALID_VALUE);
        }
        if src.is_empty() {
            return Ok(());
        }
        if (src.start | dst.start | src.len()) % 4 == 0
            && let Some(old) = objects[to].bytes.pending.take()
        {
            let merge = |input: &crate::stream::Stream| {
                old.copy_range(
                    0,
                    old.words(),
                    dst.start / 4,
                    input,
                    src.start / 4,
                    src.len() / 4,
                )
            };
            let next = if from == to {
                merge(&old)
            } else {
                objects[from]
                    .bytes
                    .pending
                    .get_mut()
                    .as_ref()
                    .and_then(merge)
            };
            if let Some(next) = next {
                objects[to].bytes.pending.set(Some(next));
                return Ok(());
            }
            objects[to].bytes.pending.set(Some(old));
        }
        if from == to {
            objects[from].bytes.copy_within(src, dst.start);
        } else {
            let (left, right) = objects.split_at_mut(from.max(to));
            let (source, destination) = if from < to {
                (&left[from], &mut right[0])
            } else {
                (&right[0], &mut left[to])
            };
            destination
                .bytes
                .get_mut(dst)
                .unwrap()
                .copy_from_slice(source.bytes.get(src).unwrap());
        }
        Ok(())
    }
}

impl Context {
    pub(super) fn with_buffer<T>(
        &mut self,
        target: impl Into<BufferTarget>,
        f: impl FnOnce(&mut Buffer) -> Result<T, u32>,
    ) -> Option<T> {
        if !self.outside() {
            return None;
        }
        match self.buffers.object(target).and_then(f) {
            Ok(value) => Some(value),
            Err(error) => {
                self.error(error);
                None
            }
        }
    }

    /// Client access must respect the mapped range and flags. The pointer expires
    /// at unmap, store replacement, object deletion or context destruction.
    pub fn map_buffer_range(
        &mut self,
        target: impl Into<BufferTarget>,
        offset: isize,
        length: isize,
        flags: u32,
    ) -> *mut u8 {
        self.with_buffer(target, |b| b.map(offset, length, flags))
            .unwrap_or(null_mut())
    }

    /// Whole-store variant with the same lifetime as map_buffer_range.
    pub fn map_buffer(&mut self, target: impl Into<BufferTarget>, access: u32) -> *mut u8 {
        self.with_buffer(target, |b| {
            let flags = match access {
                0x88b8 => READ,
                0x88b9 => WRITE,
                0x88ba => READ | WRITE,
                _ => return Err(INVALID_ENUM),
            };
            b.map(0, b.bytes.len() as isize, flags)
        })
        .unwrap_or(null_mut())
    }

    pub fn buffer_pointer(
        &mut self,
        target: impl Into<BufferTarget>,
        pname: u32,
    ) -> Option<*mut u8> {
        self.with_buffer(target, |b| {
            if pname != 0x88bd {
                return Err(INVALID_ENUM);
            }
            Ok(b.mapped_pointer())
        })
    }

    pub fn unmap_buffer(&mut self, target: impl Into<BufferTarget>) -> bool {
        self.with_buffer(target, |b| b.mapping.take().ok_or(INVALID_OPERATION))
            .is_some()
    }

    pub fn flush_mapped_buffer_range(
        &mut self,
        target: impl Into<BufferTarget>,
        offset: isize,
        length: isize,
    ) {
        self.with_buffer(target, |b| {
            let m = b
                .mapping
                .filter(|m| m.flags & FLUSH != 0)
                .ok_or(INVALID_OPERATION)?;
            // Direct CPU storage is already coherent. Flush offsets are relative
            // to the mapping, not the beginning of the store.
            checked_range(offset, length, m.length).map(|_| ())
        });
    }

    pub fn copy_buffer_sub_data(
        &mut self,
        read: impl Into<BufferTarget>,
        write: impl Into<BufferTarget>,
        src: isize,
        dst: isize,
        size: isize,
    ) {
        if self.outside() {
            if let Err(e) = self.buffers.copy(read, write, src, dst, size) {
                self.error(e);
            }
        }
    }
}
