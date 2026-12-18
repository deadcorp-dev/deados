//! Resident system segment. Only the display miniport maps framebuffer
//! memory. Clients can map bounded views of their own system allocations.
use super::{
    device::{Error, Graphics, Handle, Object, Owner, Result},
    surface::{Layout, Rect, Surface},
};

pub mod gpu;

pub trait Pool<B> {
    /// Return exclusive page-aligned resident storage, or no loan on failure.
    fn reserve(&mut self, pages: usize) -> Option<B>;
    fn release(&mut self, block: B);
}

const PAGE: usize = 4096;
const SLOTS: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    Read,
    ReadWrite,
}

#[derive(Clone, Copy)]
pub struct Limits {
    pub resident: usize,
    pub per_owner: usize,
    pub stall_ms: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            resident: 64 << 20,
            per_owner: 32 << 20,
            stall_ms: 2000,
        }
    }
}

#[derive(Default, Debug, Eq, PartialEq)]
pub struct Usage {
    pub allocations: usize,
    pub resident: usize,
    pub mappings: usize,
    pub pins: usize,
}

pub(super) struct Allocation<B> {
    pub layout: Layout,
    owner: Owner,
    pub backing: B,
    pub pins: usize,
    references: usize,
    mapped: bool,
    pub dirty: Option<Rect>,
}

impl<B> Allocation<B> {
    pub fn damage(&mut self, r: Rect) {
        if let Some(r) = r.clipped(self.layout.dimensions()) {
            self.dirty = Some(match self.dirty {
                None => r,
                Some(d) => Rect {
                    left: d.left.min(r.left),
                    top: d.top.min(r.top),
                    right: d.right.max(r.right),
                    bottom: d.bottom.max(r.bottom),
                },
            });
        }
    }
    fn busy(&self) -> bool {
        self.mapped || self.pins != 0
    }
}

pub(super) struct Memory<B> {
    pub slots: [Option<Allocation<B>>; SLOTS],
    pub limits: Limits,
}

fn charge(layout: Layout) -> Result<usize> {
    layout
        .bytes()
        .checked_add(PAGE - 1)
        .map(|n| n & !(PAGE - 1))
        .ok_or(Error::InvalidParameter)
}

pub(super) fn full(layout: Layout) -> Rect {
    let (w, h) = layout.dimensions();
    Rect {
        left: 0,
        top: 0,
        right: w as i32,
        bottom: h as i32,
    }
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> Memory<B> {
    pub fn new(limits: Limits) -> Self {
        Self {
            slots: [const { None }; SLOTS],
            limits,
        }
    }
    pub fn get(&self, index: usize) -> &Allocation<B> {
        self.slots[index].as_ref().expect("live allocation")
    }
    pub fn get_mut(&mut self, index: usize) -> &mut Allocation<B> {
        self.slots[index].as_mut().expect("live allocation")
    }

    pub(super) fn reserve(
        &self,
        ram: &mut impl Pool<B>,
        owner: Owner,
        layout: Layout,
    ) -> Result<B> {
        let bytes = charge(layout)?;
        let mut total = bytes;
        let mut process = bytes;
        for a in self.slots.iter().flatten() {
            let n = charge(a.layout)?;
            total = total.checked_add(n).ok_or(Error::NoMemory)?;
            if a.owner == owner {
                process = process.checked_add(n).ok_or(Error::NoMemory)?;
            }
        }
        if total > self.limits.resident || process > self.limits.per_owner {
            return Err(Error::NoMemory);
        }
        let mut block = ram.reserve(bytes / PAGE).ok_or(Error::NoMemory)?;
        if block.as_ref().len() != bytes {
            ram.release(block);
            return Err(Error::NoMemory);
        }
        block.as_mut().fill(0);
        Ok(block)
    }
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> Graphics<B> {
    pub fn usage(&self) -> Usage {
        let mut out = Usage::default();
        for a in self.memory.slots.iter().flatten() {
            out.allocations += 1;
            out.resident += a.backing.as_ref().len();
            out.mappings += usize::from(a.mapped);
            out.pins += a.pins;
        }
        out
    }

    pub fn allocate(
        &mut self,
        ram: &mut impl Pool<B>,
        owner: Owner,
        device: Handle,
        layout: Layout,
        alignment: usize,
    ) -> Result<Handle> {
        self.handles.device(owner, device)?;
        if !(4..=PAGE).contains(&alignment) || !alignment.is_power_of_two() {
            return Err(Error::InvalidParameter);
        }
        if self
            .memory
            .slots
            .iter()
            .flatten()
            .filter(|a| a.owner == owner)
            .count()
            >= SLOTS / 2
        {
            return Err(Error::NoMemory);
        }
        let index = self
            .memory
            .slots
            .iter()
            .position(Option::is_none)
            .ok_or(Error::NoMemory)?;
        let backing = self.memory.reserve(ram, owner, layout)?;
        let id = self.handles.insert(
            owner,
            device,
            Object::Allocation {
                index,
                access: Access::ReadWrite,
            },
        );
        if id.is_err() {
            ram.release(backing);
            return id;
        }
        self.memory.slots[index] = Some(Allocation {
            layout,
            owner,
            backing,
            references: 1,
            mapped: false,
            pins: 0,
            dirty: Some(full(layout)),
        });
        id
    }

    pub(super) fn resolve(
        &self,
        owner: Owner,
        device: Handle,
        id: Handle,
        requested: Access,
    ) -> Result<usize> {
        let entry = self.handles.get(owner, id)?;
        let Object::Allocation { index, access } = entry.object else {
            return Err(Error::InvalidHandle);
        };
        if entry.device != device {
            return Err(Error::InvalidHandle);
        }
        if access == Access::Read && requested != Access::Read {
            return Err(Error::Access);
        }
        Ok(index)
    }

    pub fn layout(&self, owner: Owner, device: Handle, id: Handle) -> Result<Layout> {
        Ok(self
            .memory
            .get(self.resolve(owner, device, id, Access::Read)?)
            .layout)
    }

    /// The caller of this kernel interface supplies an authenticated target
    /// process and device. An importer cannot delegate the creator's rights.
    pub fn grant(
        &mut self,
        owner: Owner,
        device: Handle,
        id: Handle,
        recipient: Owner,
        target: Handle,
        access: Access,
    ) -> Result<Handle> {
        let index = self.resolve(owner, device, id, Access::ReadWrite)?;
        if self.memory.get(index).owner != owner {
            return Err(Error::Access);
        }
        self.handles.device(recipient, target)?;
        let shared =
            self.handles
                .insert(recipient, target, Object::Allocation { index, access })?;
        self.memory.get_mut(index).references += 1;
        Ok(shared)
    }

    pub fn destroy_allocation(
        &mut self,
        ram: &mut impl Pool<B>,
        owner: Owner,
        device: Handle,
        id: Handle,
    ) -> Result<()> {
        let index = self.resolve(owner, device, id, Access::Read)?;
        if self.scheduler.references(id)
            || self
                .handles
                .all()
                .any(|e| matches!(e.object, Object::Mapping {allocation,..} if allocation == id))
        {
            return Err(Error::Busy);
        }
        self.handles.remove(id);
        let a = self.memory.get_mut(index);
        a.references -= 1;
        if a.references == 0 {
            debug_assert!(!a.busy());
            ram.release(self.memory.slots[index].take().unwrap().backing);
        }
        Ok(())
    }

    /// Preserve the intersection, including across pitch changes. Both
    /// blocks count towards peak limits until the replacement commits.
    pub fn resize(
        &mut self,
        ram: &mut impl Pool<B>,
        owner: Owner,
        device: Handle,
        id: Handle,
        layout: Layout,
    ) -> Result<()> {
        let index = self.resolve(owner, device, id, Access::ReadWrite)?;
        let old = self.memory.get(index);
        if old.busy() || old.references != 1 {
            return Err(Error::Busy);
        }
        if old.layout.format() != layout.format() {
            return Err(Error::InvalidParameter);
        }
        if old.layout == layout {
            return Ok(());
        }
        let mut new = self.memory.reserve(ram, owner, layout)?;
        let (w, h) = old.layout.dimensions();
        let (nw, nh) = layout.dimensions();
        let row = w.min(nw) as usize * 4;
        for y in 0..h.min(nh) as usize {
            let dst = y * layout.pitch();
            let src = y * old.layout.pitch();
            new.as_mut()[dst..dst + row].copy_from_slice(&old.backing.as_ref()[src..src + row]);
        }
        let a = self.memory.get_mut(index);
        a.layout = layout;
        a.dirty = Some(full(layout));
        ram.release(core::mem::replace(&mut a.backing, new));
        Ok(())
    }

    /// Exclusive CPU view. No mapping exposes page slack or an address.
    pub fn map(
        &mut self,
        owner: Owner,
        device: Handle,
        id: Handle,
        access: Access,
    ) -> Result<Handle> {
        let index = self.resolve(owner, device, id, access)?;
        if self.memory.get(index).busy() {
            return Err(Error::Busy);
        }
        let token = self.handles.insert(
            owner,
            device,
            Object::Mapping {
                index,
                allocation: id,
                access,
            },
        )?;
        self.memory.get_mut(index).mapped = true;
        Ok(token)
    }
    pub fn read(&self, owner: Owner, token: Handle) -> Result<&[u8]> {
        let Object::Mapping { index, .. } = self.handles.get(owner, token)?.object else {
            return Err(Error::InvalidHandle);
        };
        let a = self.memory.get(index);
        Ok(&a.backing.as_ref()[..a.layout.bytes()])
    }
    pub fn write(&mut self, owner: Owner, token: Handle) -> Result<Surface<'_>> {
        let Object::Mapping { index, access, .. } = self.handles.get(owner, token)?.object else {
            return Err(Error::InvalidHandle);
        };
        if access != Access::ReadWrite {
            return Err(Error::Access);
        }
        let a = self.memory.get_mut(index);
        a.dirty = Some(full(a.layout));
        Surface::bind(a.backing.as_mut(), a.layout).map_err(|_| Error::Lost)
    }
    pub fn unmap(&mut self, owner: Owner, token: Handle) -> Result<()> {
        let Object::Mapping { index, .. } = self.handles.get(owner, token)?.object else {
            return Err(Error::InvalidHandle);
        };
        self.handles.remove(token);
        self.memory.get_mut(index).mapped = false;
        Ok(())
    }

    pub(super) fn available(
        &self,
        owner: Owner,
        device: Handle,
        id: Handle,
        access: Access,
    ) -> Result<usize> {
        let index = self.resolve(owner, device, id, access)?;
        if self.memory.get(index).mapped {
            return Err(Error::Busy);
        }
        Ok(index)
    }
}
