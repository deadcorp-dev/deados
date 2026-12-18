//! Graphics resource backing and inactive process address spaces. The BSP
//! serializes changes. Never install a table while the engine can use it.
//! See SNB PRM vol. 1 part 2 sections 2.3.1–2.3.4.
use super::{Error, Handle, Owner, PAGE, Pool, Result, SLOTS};
use crate::graphics::intel_blt::scratch::entry;

const WORDS: usize = PAGE / 4;
// Keep process addresses disjoint from the entire 512 MiB global range.
// A resource retains its address (and an invalid trailing page) on eviction.
const FIRST: usize = (512 << 20) / PAGE;
const END: usize = (1024 << 20) / PAGE;

pub trait Backing: AsRef<[u8]> + AsMut<[u8]> {
    /// Physical base of an exclusive, contiguous system memory loan.
    fn physical(&self) -> u64;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Vertex {
        bytes: usize,
    },
    Index16 {
        count: usize,
    },
    Index32 {
        count: usize,
    },
    Texture {
        width: u32,
        height: u32,
        levels: u32,
    },
    Color {
        width: u32,
        height: u32,
    },
    DepthStencil {
        width: u32,
        height: u32,
    },
}

impl Kind {
    // Linear CPU copies. Hardware tiling and format conversion belong in
    // the miniport. Mip levels are tightly packed, including the last 1x1.
    fn bytes(self) -> Option<usize> {
        let n = match self {
            Self::Vertex { bytes } => bytes,
            Self::Index16 { count } => count.checked_mul(2)?,
            Self::Index32 { count } => count.checked_mul(4)?,
            Self::Color { width, height } | Self::DepthStencil { width, height } => Self::Texture {
                width,
                height,
                levels: 1,
            }
            .bytes()?,
            Self::Texture {
                width,
                height,
                levels,
            } => {
                if width == 0
                    || height == 0
                    || levels == 0
                    || levels > width.max(height).ilog2() + 1
                {
                    return None;
                }
                let mut bytes = 0usize;
                for i in 0..levels {
                    let row = ((width >> i).max(1) as usize).checked_mul(4)?;
                    bytes = bytes.checked_add(row.checked_mul((height >> i).max(1) as usize)?)?;
                }
                bytes
            }
        };
        (n != 0).then_some(n)
    }
}

struct Resource<B> {
    owner: Owner,
    handle: Handle,
    kind: Kind,
    bytes: usize,
    first: usize,
    backing: B,
    // Zero denotes an evicted resource. The system copy survives eviction.
    used: u64,
    pin: Option<u64>,
    closing: bool,
}

impl<B> Resource<B> {
    fn pages(&self) -> usize {
        self.bytes.div_ceil(PAGE)
    }
}

pub type Resources<B> = ResourceSet<B, SLOTS>;

pub struct ResourceSet<B, const N: usize> {
    slots: [Option<Resource<B>>; N],
    serial: Handle,
    sequence: u64,
    budget: usize,
    capacity: usize,
}

impl<B: Backing, const N: usize> ResourceSet<B, N> {
    /// Capacity bounds system backing. Budget bounds the working set in
    /// GPU pages. Both limits are in bytes and rounded down to whole pages.
    pub fn new(capacity: usize, budget: usize) -> Self {
        Self {
            slots: [const { None }; N],
            serial: 0,
            sequence: 0,
            capacity: capacity / PAGE,
            budget: budget / PAGE,
        }
    }

    fn live(&self) -> impl Iterator<Item = &Resource<B>> {
        self.slots.iter().flatten()
    }

    fn index(&self, owner: Owner, id: Handle) -> Result<usize> {
        self.slots
            .iter()
            .position(|s| {
                s.as_ref()
                    .is_some_and(|r| r.owner == owner && r.handle == id && !r.closing)
            })
            .ok_or(Error::InvalidHandle)
    }

    pub fn create(&mut self, ram: &mut impl Pool<B>, owner: Owner, kind: Kind) -> Result<Handle> {
        let bytes = kind
            .bytes()
            .filter(|_| owner != 0)
            .ok_or(Error::InvalidParameter)?;
        let pages = bytes.div_ceil(PAGE);
        let id = self.serial.checked_add(1).ok_or(Error::NoMemory)?;
        let slot = self
            .slots
            .iter()
            .position(Option::is_none)
            .ok_or(Error::NoMemory)?;
        let mut total = pages;
        let mut local = pages;
        let mut count = 1;
        for r in self.live() {
            total = total.checked_add(r.pages()).ok_or(Error::NoMemory)?;
            if r.owner == owner {
                local = local.checked_add(r.pages()).ok_or(Error::NoMemory)?;
                count += 1;
            }
        }
        if total > self.capacity
            || local > self.capacity / 2
            || count > N / 2
            || pages > self.budget
        {
            return Err(Error::NoMemory);
        }
        let mut first = FIRST;
        loop {
            let end = first
                .checked_add(pages)
                .filter(|&p| p < END)
                .ok_or(Error::NoMemory)?;
            let Some(other) = self
                .live()
                .find(|r| r.owner == owner && first <= r.first + r.pages() && r.first <= end)
            else {
                break;
            };
            first = other.first + other.pages() + 1;
        }
        let mut backing = ram.reserve(pages).ok_or(Error::NoMemory)?;
        let address = backing.physical();
        if backing.as_ref().len() != pages * PAGE
            || entry(address).is_none()
            || address + (pages * PAGE) as u64 > 1 << 40
        {
            ram.release(backing);
            return Err(Error::NoMemory);
        }
        backing.as_mut().fill(0);
        self.slots[slot] = Some(Resource {
            owner,
            handle: id,
            kind,
            bytes,
            first,
            backing,
            used: 0,
            pin: None,
            closing: false,
        });
        self.serial = id;
        Ok(id)
    }

    pub fn upload(&mut self, owner: Owner, id: Handle, offset: usize, data: &[u8]) -> Result<()> {
        let i = self.index(owner, id)?;
        let r = self.slots[i].as_mut().unwrap();
        if r.pin.is_some() {
            return Err(Error::Busy);
        }
        let end = offset
            .checked_add(data.len())
            .filter(|&n| n <= r.bytes)
            .ok_or(Error::InvalidParameter)?;
        r.backing.as_mut()[offset..end].copy_from_slice(data);
        r.used = 0;
        Ok(())
    }

    /// Pin the whole working set atomically. No eviction or new pin is
    /// visible on failure. Only idle mappings may be displaced.
    pub fn pin(&mut self, owner: Owner, ids: &[Handle]) -> Result<u64> {
        if ids.is_empty() || ids.len() > N {
            return Err(Error::InvalidParameter);
        }
        let next = self.sequence.checked_add(1).ok_or(Error::Lost)?;
        let mut requested = [false; N];
        for &id in ids {
            let i = self.index(owner, id)?;
            if self.slots[i].as_ref().unwrap().pin.is_some() {
                return Err(Error::Busy);
            }
            requested[i] = true;
        }
        let mut required = 0;
        let mut idle = 0;
        for (i, slot) in self.slots.iter().enumerate() {
            let Some(r) = slot else { continue };
            if requested[i] || r.pin.is_some() {
                required += r.pages();
            } else if r.used != 0 {
                idle += r.pages();
            }
        }
        if required > self.budget {
            return Err(Error::NoMemory);
        }
        while required + idle > self.budget {
            let victim = self
                .slots
                .iter_mut()
                .enumerate()
                .filter_map(|(i, s)| {
                    s.as_mut()
                        .filter(|r| !requested[i] && r.pin.is_none() && r.used != 0)
                })
                .min_by_key(|r| r.used)
                .expect("idle resident");
            idle -= victim.pages();
            victim.used = 0;
        }
        for (i, selected) in requested.into_iter().enumerate() {
            if selected {
                let r = self.slots[i].as_mut().unwrap();
                r.used = next;
                r.pin = Some(next);
            }
        }
        self.sequence = next;
        Ok(next)
    }

    /// Direct guest DMA uses the backing address, independent of the Gen6 VA.
    /// The caller must keep this ticket pinned until completion or reset.
    pub fn pinned_physical(&self, owner: Owner, id: Handle, ticket: u64) -> Result<u64> {
        let r = self.slots[self.index(owner, id)?].as_ref().unwrap();
        if r.pin != Some(ticket) {
            return Err(Error::Busy);
        }
        Ok(r.backing.physical())
    }

    /// Only kernel submission code holding the pin can borrow the bytes.
    pub fn view(&self, owner: Owner, id: Handle, ticket: u64) -> Result<(Kind, u32, &[u8])> {
        let r = self.slots[self.index(owner, id)?].as_ref().unwrap();
        if r.pin != Some(ticket) {
            return Err(Error::Busy);
        }
        Ok((
            r.kind,
            (r.first * PAGE) as u32,
            &r.backing.as_ref()[..r.bytes],
        ))
    }

    pub fn destroy(&mut self, ram: &mut impl Pool<B>, owner: Owner, id: Handle) -> Result<()> {
        let i = self.index(owner, id)?;
        self.close(ram, i);
        Ok(())
    }

    fn close(&mut self, ram: &mut impl Pool<B>, i: usize) {
        let r = self.slots[i].as_mut().unwrap();
        if r.pin.is_some() {
            r.closing = true;
        } else {
            ram.release(self.slots[i].take().unwrap().backing);
        }
    }

    pub fn terminate(&mut self, ram: &mut impl Pool<B>, owner: Owner) {
        for i in 0..N {
            if self.slots[i].as_ref().is_some_and(|r| r.owner == owner) {
                self.close(ram, i);
            }
        }
    }

    /// Only after completion or a confirmed cancellation. A lost engine
    /// cannot authorize reuse merely by returning a timeout.
    pub fn retire(&mut self, ram: &mut impl Pool<B>, owner: Owner, ticket: u64) -> Result<()> {
        let mut found = false;
        for i in 0..N {
            let Some(r) = &mut self.slots[i] else {
                continue;
            };
            if r.owner == owner && r.pin == Some(ticket) {
                found = true;
                r.pin = None;
                if r.closing {
                    self.close(ram, i);
                }
            }
        }
        found.then_some(()).ok_or(Error::InvalidHandle)
    }

    /// Build a private directory image and a packed set of inactive page
    /// tables. SNB PRM 1.2 section 2.3.1 reserves bits 11:8 in the PDE,
    /// so table pages are below 64 GiB even for higher data pages. The
    /// directory itself would need separate publication via GTTADR.
    /// Never expose partial entries, or lend the block past the pins.
    pub fn stage_tables(
        &self,
        owner: Owner,
        ticket: u64,
        tables: &mut B,
        directory: &mut [u32; WORDS],
    ) -> Result<usize> {
        directory.fill(0);
        let address = tables.physical();
        let output = tables.as_mut();
        output.fill(0);
        let mut needed = [false; END / WORDS];
        for r in self
            .live()
            .filter(|r| r.owner == owner && r.pin == Some(ticket))
        {
            if r.closing {
                return Err(Error::InvalidHandle);
            }
            needed[r.first / WORDS..=(r.first + r.pages() - 1) / WORDS].fill(true);
        }
        let count = needed.iter().filter(|&&used| used).count();
        if count == 0 {
            return Err(Error::InvalidHandle);
        }
        if address == 0
            || address % PAGE as u64 != 0
            || address > (1 << 36) - (count * PAGE) as u64
            || output.len() < count * PAGE
        {
            return Err(Error::NoMemory);
        }
        let mut offset = 0;
        for (index, used) in needed.into_iter().enumerate() {
            if !used {
                continue;
            }
            let mut page = [0; WORDS];
            self.table(owner, ticket, index, &mut page)
                .expect("pinned directory");
            let physical = address + offset as u64;
            directory[index] = (physical as u32) | ((physical >> 32) as u32) << 4 | 1;
            for (dst, entry) in output[offset..offset + PAGE].chunks_exact_mut(4).zip(page) {
                dst.copy_from_slice(&entry.to_le_bytes());
            }
            offset += PAGE;
        }
        Ok(count)
    }

    // Include only this submission's pages. Leave holes, guards and
    // unrelated mappings invalid.
    fn table(
        &self,
        owner: Owner,
        ticket: u64,
        directory: usize,
        out: &mut [u32; WORDS],
    ) -> Result<()> {
        out.fill(0);
        if !(FIRST / WORDS..END / WORDS).contains(&directory) {
            return Err(Error::InvalidParameter);
        }
        let start = directory * WORDS;
        let mut found = false;
        for r in self
            .live()
            .filter(|r| r.owner == owner && r.pin == Some(ticket) && !r.closing)
        {
            let begin = r.first.max(start);
            let end = (r.first + r.pages()).min(start + WORDS);
            for p in begin..end {
                let physical = r.backing.physical() + ((p - r.first) * PAGE) as u64;
                out[p - start] = entry(physical).expect("validated physical loan");
                found = true;
            }
        }
        found.then_some(()).ok_or(Error::InvalidHandle)
    }
}

#[cfg(test)]
mod tests;
