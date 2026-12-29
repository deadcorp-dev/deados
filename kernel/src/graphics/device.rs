//! Graphics handles live in a single session namespace. They are never
//! pointers. An exhausted serial fails closed instead of recycling a handle.
use super::{
    adapter::Adapter,
    memory::{Access, Memory},
    scheduler::Scheduler,
};

pub type Handle = u32;
pub type Owner = u32;
pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Error {
    InvalidHandle,
    Access,
    InvalidParameter,
    Unsupported,
    NoMemory,
    Busy,
    Retry,
    Timeout,
    Lost,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Object {
    Adapter(Adapter),
    Device(Adapter),
    Context(usize),
    Allocation {
        index: usize,
        access: Access,
    },
    Mapping {
        index: usize,
        allocation: Handle,
        access: Access,
    },
    Fence(u64),
}

#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub id: Handle,
    pub owner: Owner,
    /// Zero for adapters and devices. A device retains the adapter identity
    /// independently of the caller's enumeration handle.
    pub device: Handle,
    pub object: Object,
}

pub(super) struct Handles {
    slots: [Option<Entry>; 256],
    serial: u32,
}

impl Handles {
    pub fn all(&self) -> impl Iterator<Item = Entry> + '_ {
        self.slots.iter().flatten().copied()
    }
    pub fn get(&self, owner: Owner, id: Handle) -> Result<Entry> {
        self.all()
            .find(|e| e.owner == owner && e.id == id)
            .ok_or(Error::InvalidHandle)
    }
    pub fn device(&self, owner: Owner, id: Handle) -> Result<Adapter> {
        match self.get(owner, id)?.object {
            Object::Device(a) => Ok(a),
            _ => Err(Error::InvalidHandle),
        }
    }
    pub fn insert(&mut self, owner: Owner, device: Handle, object: Object) -> Result<Handle> {
        if owner == 0 {
            return Err(Error::InvalidParameter);
        }
        // Preserve room for another client even under handle pressure.
        if self.all().filter(|e| e.owner == owner).count() >= self.slots.len() / 2 {
            return Err(Error::NoMemory);
        }
        let slot = self
            .slots
            .iter_mut()
            .find(|s| s.is_none())
            .ok_or(Error::NoMemory)?;
        let id = self.serial.checked_add(1).ok_or(Error::NoMemory)?;
        self.serial = id;
        *slot = Some(Entry {
            id,
            owner,
            device,
            object,
        });
        Ok(id)
    }
    pub fn remove(&mut self, id: Handle) {
        let slot = self
            .slots
            .iter_mut()
            .find(|s| s.is_some_and(|e| e.id == id))
            .expect("validated graphics handle");
        *slot = None;
    }
    pub fn fence_mut(&mut self, owner: Owner, id: Handle) -> Result<&mut u64> {
        let entry = self
            .slots
            .iter_mut()
            .flatten()
            .find(|e| e.owner == owner && e.id == id)
            .ok_or(Error::InvalidHandle)?;
        match &mut entry.object {
            Object::Fence(n) => Ok(n),
            _ => Err(Error::InvalidHandle),
        }
    }
}

pub struct Graphics<B> {
    pub(super) handles: Handles,
    pub(super) memory: Memory<B>,
    pub(super) scheduler: Scheduler,
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> Graphics<B> {
    pub fn new(limits: super::memory::Limits) -> Self {
        Self {
            handles: Handles {
                slots: [None; 256],
                serial: 0,
            },
            memory: Memory::new(limits),
            scheduler: Scheduler::new(),
        }
    }

    pub fn open(&mut self, owner: Owner, adapter: Adapter) -> Result<Handle> {
        self.handles.insert(owner, 0, Object::Adapter(adapter))
    }
    pub fn close(&mut self, owner: Owner, adapter: Handle) -> Result<()> {
        self.adapter(owner, adapter)?;
        self.handles.remove(adapter);
        Ok(())
    }
    pub fn adapter(&self, owner: Owner, adapter: Handle) -> Result<Adapter> {
        match self.handles.get(owner, adapter)?.object {
            Object::Adapter(a) => Ok(a),
            _ => Err(Error::InvalidHandle),
        }
    }

    pub fn create_device(&mut self, owner: Owner, adapter: Handle) -> Result<Handle> {
        let a = self.adapter(owner, adapter)?;
        if !a.software_render() {
            return Err(Error::Unsupported);
        }
        self.handles.insert(owner, 0, Object::Device(a))
    }

    pub fn handle_count(&self, owner: Owner) -> usize {
        self.handles.all().filter(|e| e.owner == owner).count()
    }

    pub fn destroy_device(
        &mut self,
        ram: &mut impl super::memory::Pool<B>,
        owner: Owner,
        device: Handle,
    ) -> Result<()> {
        self.handles.device(owner, device)?;
        // Cancel before freeing anything the queues can name. Explicitly
        // imported surfaces keep their backing through independent references.
        for phase in 0..4 {
            while let Some(entry) = self.next_child(device, phase) {
                match entry.object {
                    Object::Context(_) => self.destroy_context(owner, entry.id)?,
                    Object::Mapping { .. } => self.unmap(owner, entry.id)?,
                    Object::Allocation { .. } => {
                        self.destroy_allocation(ram, owner, device, entry.id)?
                    }
                    Object::Fence(_) => self.destroy_fence(owner, entry.id)?,
                    _ => unreachable!(),
                }
            }
        }
        self.handles.remove(device);
        Ok(())
    }

    fn next_child(&self, device: Handle, phase: u8) -> Option<Entry> {
        self.handles.all().find(|e| {
            e.device == device
                && matches!(
                    (phase, e.object),
                    (0, Object::Context(_))
                        | (1, Object::Mapping { .. })
                        | (2, Object::Allocation { .. })
                        | (3, Object::Fence(_))
                )
        })
    }

    pub fn terminate(&mut self, ram: &mut impl super::memory::Pool<B>, owner: Owner) {
        loop {
            let next = self
                .handles
                .all()
                .find(|e| e.owner == owner && e.device == 0);
            let Some(entry) = next else { break };
            match entry.object {
                Object::Adapter(_) => self.handles.remove(entry.id),
                Object::Device(_) => self
                    .destroy_device(ram, owner, entry.id)
                    .expect("live graphics device"),
                _ => unreachable!(),
            }
        }
    }
}
