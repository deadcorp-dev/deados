//! The stopped session owner serializes byte locks and pipe transfers.
//! Callers retry a pending synchronous operation outside the service.
use super::{Context, FileDescription, Handle, HandleFlags, Node, World, file, granted};
use deados_abi as abi;
use deados_kernel::{
    io::Kind,
    objects::Secured,
    security::{Descriptor, GenericMapping, Sid},
};
const CHANNELS: usize = 16;
const CAPACITY: usize = 4096;

#[derive(Clone, Copy)]
pub(crate) struct Endpoint {
    channel: Option<usize>,
    writer: bool,
    level: u32,
}
impl Endpoint {
    pub(crate) fn is_null_device(&self) -> bool {
        self.channel.is_none()
    }
}
impl Secured for Endpoint {
    fn write_level(&self) -> u32 {
        self.level
    }
    fn descriptor(&self) -> Descriptor<'_> {
        Descriptor {
            owner: Sid::LOCAL_SYSTEM,
            dacl: None,
        }
    }
    fn mapping(&self) -> GenericMapping {
        GenericMapping {
            read: 1,
            write: 2,
            execute: 0,
            all: 3,
        }
    }
    fn valid_access(&self) -> u32 {
        if self.is_null_device() {
            3
        } else if self.writer {
            2
        } else {
            1
        }
    }
}
struct Buffer {
    bytes: [u8; CAPACITY],
    used: usize,
}
#[derive(Clone, Copy)]
struct Lock {
    node: Node<'static>,
    description: u64,
    start: u64,
    last: u64,
    exclusive: bool,
}
impl Lock {
    fn overlaps(&self, node: Node<'static>, start: u64, last: u64) -> bool {
        self.node.same_file(node) && self.start <= last && start <= self.last
    }
}

pub(crate) struct Streams {
    buffers: [Buffer; CHANNELS],
    locks: [Option<Lock>; 128],
}
impl Streams {
    pub(crate) const fn new() -> Self {
        Self {
            buffers: [const {
                Buffer {
                    bytes: [0; CAPACITY],
                    used: 0,
                }
            }; CHANNELS],
            locks: [None; 128],
        }
    }
    pub(crate) fn retire(&mut self, description: u64) {
        for lock in &mut self.locks {
            if lock.is_some_and(|l| l.description == description) {
                *lock = None;
            }
        }
    }
    pub(crate) fn unlocked(&self) -> bool {
        self.locks.iter().all(Option::is_none)
    }
    pub(super) fn check_io(
        &self,
        open: &FileDescription<'static>,
        start: u64,
        count: usize,
        write: bool,
    ) -> Result<(), u32> {
        let end = start.checked_add(count as u64).ok_or(super::INVALID)?;
        if count != 0
            && self.locks.iter().flatten().any(|l| {
                l.overlaps(open.node(), start, end - 1)
                    && if l.exclusive {
                        l.description != open.description_id()
                    } else {
                        write
                    }
            })
        {
            return Err(0xc0000054);
        }
        Ok(())
    }
}

fn range(world: &mut World, slot: usize, f: &Context) -> Result<u64, u32> {
    let description = file(world, slot, f.arg(1), 0).map_err(|_| 6u32)?;
    let node = description.node();
    if node.kind() != Kind::File || granted(world, slot, f.arg(1)).map_err(|_| 6u32)? & 3 == 0 {
        return Err(5);
    }
    if description.options() & 0x30 == 0 {
        return Err(50);
    }
    let description = description.description_id();
    let start = f.arg(2);
    // LockFileEx takes an unsigned length. Whole-file locks may cover
    // u64::MAX bytes, including ranges ending at the last byte.
    let last = start
        .checked_add(f.arg(3).checked_sub(1).ok_or(87u32)?)
        .ok_or(87u32)?;
    let locks = &mut world.streams.locks;
    if f.arg(0) == abi::RANGE_UNLOCK {
        let found = locks
            .iter_mut()
            .find(|l| {
                l.is_some_and(|v| {
                    v.description == description && v.start == start && v.last == last
                })
            })
            .ok_or(158u32)?;
        *found = None;
        return Ok(0);
    }
    let exclusive = f.arg(0) == abi::RANGE_EXCLUSIVE;
    // The owning open may layer a shared lock over its own exclusive lock.
    if locks.iter().flatten().any(|l| {
        l.overlaps(node, start, last)
            && (exclusive || (l.exclusive && l.description != description))
    }) {
        return Err(33);
    }
    let free = locks.iter_mut().find(|v| v.is_none()).ok_or(8u32)?;
    *free = Some(Lock {
        node,
        description,
        start,
        last,
        exclusive,
    });
    Ok(0)
}

fn create(world: &mut World, slot: usize, inherit: bool) -> Result<u64, u32> {
    let channel = (0..CHANNELS)
        .find(|&i| !world.stream_objects.bodies().any(|e| e.channel == Some(i)))
        .ok_or(8u32)?;
    world.streams.buffers[channel].used = 0;
    let token = world.effective_token(slot).clone();
    let level = world.creator_level(slot);
    let process = world
        .processes
        .inspect_mut(world.process_refs[slot].as_ref().unwrap())
        .unwrap();
    let book = process.handles_mut();
    let objects = &mut world.stream_objects;
    let mut open = |writer| {
        let endpoint = Endpoint {
            channel: Some(channel),
            writer,
            level,
        };
        let reference = objects.create(endpoint).map_err(|_| 8u32)?;
        let result = book.open(
            objects,
            &reference,
            &token,
            endpoint.valid_access(),
            HandleFlags {
                inherit,
                protect_close: false,
            },
        );
        let _ = objects.release(reference).expect("pipe creator reference");
        result.map_err(|_| 8u32)
    };
    let reader = open(false)?;
    let writer = match open(true) {
        Ok(handle) => handle,
        Err(error) => {
            let _ = book.close(objects, reader).expect("unpublished pipe");
            return Err(error);
        }
    };
    Ok(u64::from(reader.raw()) | (u64::from(writer.raw()) << 32))
}

fn open_null(world: &mut World, slot: usize, inherit: bool, access: u32) -> Result<u64, u32> {
    let token = world.effective_token(slot).clone();
    let process = world
        .processes
        .inspect_mut(world.process_refs[slot].as_ref().unwrap())
        .unwrap();
    let objects = &mut world.stream_objects;
    let reference = objects
        .create(Endpoint {
            channel: None,
            writer: false,
            level: 0,
        })
        .map_err(|_| 8u32)?;
    let opened = process.handles_mut().open(
        objects,
        &reference,
        &token,
        access,
        HandleFlags {
            inherit,
            protect_close: false,
        },
    );
    let _ = objects
        .release(reference)
        .expect("null device creator reference");
    opened.map(|handle| u64::from(handle.raw())).map_err(|_| 8)
}

fn transfer(world: &mut World, slot: usize, f: &Context) -> Result<u64, u32> {
    let handle = Handle::from_raw(u32::try_from(f.arg(1)).map_err(|_| 6u32)?);
    let book = world
        .processes
        .inspect(world.process_refs[slot].as_ref().unwrap())
        .unwrap()
        .handles();
    let reference = book.reference(handle, 0).map_err(|_| 6u32)?;
    let endpoint = *world.stream_objects.inspect(reference).map_err(|_| 6u32)?;
    if f.arg(0) == abi::PIPE_QUERY {
        return Ok(1);
    }
    let writing = f.arg(0) == abi::PIPE_WRITE;
    let Some(channel) = endpoint.channel else {
        if f.arg(0) == abi::PIPE_PEEK {
            return Err(1);
        }
        book.reference(handle, if writing { 2 } else { 1 })
            .map_err(|_| 5u32)?;
        let bytes = u32::try_from(f.arg(3)).map_err(|_| 87u32)?;
        if writing && bytes != 0 {
            world
                .prepare_user_access(
                    slot,
                    f.arg(2),
                    bytes.into(),
                    deados_kernel::memory::Access::Read,
                )
                .map_err(|_| 998u32)?;
        }
        return Ok(if writing { bytes.into() } else { 0 });
    };
    if endpoint.writer != writing || book.reference(handle, endpoint.valid_access()).is_err() {
        return Err(5);
    }
    let peer = world
        .stream_objects
        .bodies()
        .any(|v| v.channel == endpoint.channel && v.writer != writing);
    let used = world.streams.buffers[channel].used;
    let size = usize::try_from(f.arg(3)).map_err(|_| 87u32)?;
    let mut temp = [0u8; CAPACITY];
    if writing {
        if !peer {
            return Err(232);
        }
        let count = size.min(CAPACITY - used);
        if count == 0 && size > 0 {
            return Ok(abi::STREAM_WAIT);
        }
        if count != 0 {
            world
                .capture_user(slot, f.arg(2), &mut temp[..count])
                .map_err(|_| 998u32)?;
            let buffer = &mut world.streams.buffers[channel];
            buffer.bytes[used..used + count].copy_from_slice(&temp[..count]);
            buffer.used += count;
        }
        return Ok(count as u64);
    }
    if used == 0 {
        if !peer {
            return Err(109);
        }
        if f.arg(0) == abi::PIPE_READ && size != 0 {
            return Ok(abi::STREAM_WAIT);
        }
    }
    let count = size.min(used);
    if count != 0 {
        temp[..count].copy_from_slice(&world.streams.buffers[channel].bytes[..count]);
        world
            .copy_to_user(slot, f.arg(2), &temp[..count])
            .map_err(|_| 998u32)?;
        if f.arg(0) == abi::PIPE_READ {
            let buffer = &mut world.streams.buffers[channel];
            buffer.bytes.copy_within(count..used, 0);
            buffer.used -= count;
        }
    }
    Ok(((used as u64) << 32) | count as u64)
}
pub(crate) fn call(world: &mut World, slot: usize, f: &Context) -> u64 {
    match f.arg(0) {
        abi::STREAM_OPEN_NULL if f.arg(1) <= 1 && f.arg(2) <= 3 => {
            open_null(world, slot, f.arg(1) != 0, f.arg(2) as u32)
        }
        abi::PIPE_CREATE if f.arg(1) <= 1 => create(world, slot, f.arg(1) != 0),
        abi::PIPE_QUERY | abi::PIPE_READ | abi::PIPE_WRITE | abi::PIPE_PEEK => {
            transfer(world, slot, f)
        }
        abi::RANGE_SHARED | abi::RANGE_EXCLUSIVE | abi::RANGE_UNLOCK => range(world, slot, f),
        _ => Err(87),
    }
    .unwrap_or_else(|e| abi::STREAM_ERROR | u64::from(e))
}
