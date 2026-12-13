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
    channel: usize,
    writer: bool,
}
impl Secured for Endpoint {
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
        if self.writer { 2 } else { 1 }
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
    end: u64,
    exclusive: bool,
}
impl Lock {
    fn overlaps(&self, node: Node<'static>, start: u64, end: u64) -> bool {
        self.node.same_file(node) && self.start < end && start < self.end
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
                l.overlaps(open.node(), start, end)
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
    let description = file(world, slot, f.rdx, 0).map_err(|_| 6u32)?;
    let node = description.node();
    if node.kind() != Kind::File || granted(world, slot, f.rdx).map_err(|_| 6u32)? & 3 == 0 {
        return Err(5);
    }
    if description.options() & 0x30 == 0 {
        return Err(50);
    }
    let description = description.description_id();
    let start = f.r8;
    let end = start.checked_add(f.r9).ok_or(87u32)?;
    if start >= end || end > i64::MAX as u64 {
        return Err(87);
    }
    let locks = &mut world.streams.locks;
    if f.r10 == abi::RANGE_UNLOCK {
        let found = locks
            .iter_mut()
            .find(|l| {
                l.is_some_and(|v| v.description == description && v.start == start && v.end == end)
            })
            .ok_or(158u32)?;
        *found = None;
        return Ok(0);
    }
    let exclusive = f.r10 == abi::RANGE_EXCLUSIVE;
    // The owning open may layer a shared lock over its own exclusive lock.
    if locks.iter().flatten().any(|l| {
        l.overlaps(node, start, end) && (exclusive || (l.exclusive && l.description != description))
    }) {
        return Err(33);
    }
    let free = locks.iter_mut().find(|v| v.is_none()).ok_or(8u32)?;
    *free = Some(Lock {
        node,
        description,
        start,
        end,
        exclusive,
    });
    Ok(0)
}

fn create(world: &mut World, slot: usize, inherit: bool) -> Result<u64, u32> {
    let channel = (0..CHANNELS)
        .find(|&i| !world.stream_objects.bodies().any(|e| e.channel == i))
        .ok_or(8u32)?;
    world.streams.buffers[channel].used = 0;
    let token = world.effective_token(slot).clone();
    let process = world
        .processes
        .inspect_mut(world.process_refs[slot].as_ref().unwrap())
        .unwrap();
    let book = process.handles_mut();
    let objects = &mut world.stream_objects;
    let mut open = |writer| {
        let endpoint = Endpoint { channel, writer };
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

fn transfer(world: &mut World, slot: usize, f: &Context) -> Result<u64, u32> {
    let handle = Handle::from_raw(u32::try_from(f.rdx).map_err(|_| 6u32)?);
    let book = world
        .processes
        .inspect(world.process_refs[slot].as_ref().unwrap())
        .unwrap()
        .handles();
    let reference = book.reference(handle, 0).map_err(|_| 6u32)?;
    let endpoint = *world.stream_objects.inspect(reference).map_err(|_| 6u32)?;
    if f.r10 == abi::PIPE_QUERY {
        return Ok(1);
    }
    let writing = f.r10 == abi::PIPE_WRITE;
    if endpoint.writer != writing || book.reference(handle, endpoint.valid_access()).is_err() {
        return Err(5);
    }
    let peer = world
        .stream_objects
        .bodies()
        .any(|v| v.channel == endpoint.channel && v.writer != writing);
    let used = world.streams.buffers[endpoint.channel].used;
    let size = usize::try_from(f.r9).map_err(|_| 87u32)?;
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
                .capture_user(slot, f.r8, &mut temp[..count])
                .map_err(|_| 998u32)?;
            let buffer = &mut world.streams.buffers[endpoint.channel];
            buffer.bytes[used..used + count].copy_from_slice(&temp[..count]);
            buffer.used += count;
        }
        return Ok(count as u64);
    }
    if used == 0 {
        if !peer {
            return Err(109);
        }
        if f.r10 == abi::PIPE_READ && size != 0 {
            return Ok(abi::STREAM_WAIT);
        }
    }
    let count = size.min(used);
    if count != 0 {
        temp[..count].copy_from_slice(&world.streams.buffers[endpoint.channel].bytes[..count]);
        world
            .copy_to_user(slot, f.r8, &temp[..count])
            .map_err(|_| 998u32)?;
        if f.r10 == abi::PIPE_READ {
            let buffer = &mut world.streams.buffers[endpoint.channel];
            buffer.bytes.copy_within(count..used, 0);
            buffer.used -= count;
        }
    }
    Ok(((used as u64) << 32) | count as u64)
}
pub(crate) fn call(world: &mut World, slot: usize, f: &Context) -> u64 {
    match f.r10 {
        abi::PIPE_CREATE if f.rdx <= 1 => create(world, slot, f.rdx != 0),
        abi::PIPE_QUERY | abi::PIPE_READ | abi::PIPE_WRITE | abi::PIPE_PEEK => {
            transfer(world, slot, f)
        }
        abi::RANGE_SHARED | abi::RANGE_EXCLUSIVE | abi::RANGE_UNLOCK => range(world, slot, f),
        _ => Err(87),
    }
    .unwrap_or_else(|e| abi::STREAM_ERROR | u64::from(e))
}
