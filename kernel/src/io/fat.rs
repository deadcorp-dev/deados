//! Native Rust FAT12/16/32 owner for the bounded whole-device test profile.
//! File allocation is traversed and checked at mount. Root directory edits
//! and data replacements are planned before the first write. FAT16/32
//! dirty bits stay cleared until metadata and data have both been flushed;
//! a failed mutation poisons the mount (FAT12 has no standard dirty bit).
mod directory;
mod format;
use super::{
    Basic,
    foreign::{Entry, FILES, Format, ID_BASE, Layout, Name},
    storage::{Block, Error, SECTOR},
};
use directory::Root;
use format::*;

#[derive(Clone, Copy)]
struct File {
    entry: Entry,
    first: u32,
    start: usize,
    slots: usize,
    alias: [u8; 11],
}

/// Large per-disk caches are explicitly donated by the mount owner rather
/// than copied through the boot stack with every Storage owner enum.
pub struct FatStorage {
    occupied: Bitmap,
    root: Root,
}
impl FatStorage {
    pub const fn new() -> Self {
        Self {
            occupied: [0; BITMAP_BYTES],
            root: Root::empty(),
        }
    }
}

pub struct FatVolume<'a, D> {
    device: D,
    pub layout: Layout,
    letter: u16,
    geometry: Geometry,
    storage: &'a mut FatStorage,
    files: [Option<File>; FILES],
    sequence: u64,
    poisoned: bool,
}

fn admit(
    device: &mut impl Block,
    layout: Layout,
    letter: u16,
) -> Result<(Geometry, Bitmap, Root, [Option<File>; FILES]), Error> {
    let g = Geometry::read(device, layout)?;
    let occupied = Reader::new(device, g).scan()?;
    let mut claimed = [0; BITMAP_BYTES];
    let root = Root::read(device, g, &mut claimed)?;
    let files = root.records(g, letter)?;
    let mut reader = Reader::new(device, g);
    let mut chain = [0; MAX_CHAIN];
    for file in files.iter().flatten() {
        let count = reader.chain(file.first, &mut chain, &mut claimed)?;
        if count != file.entry.length.div_ceil(g.bytes()) {
            return Err(Error::Corrupt);
        }
    }
    if claimed != occupied {
        // No unreferenced allocations, bad clusters, subdirectories or
        // crosslinks in this admitted profile. Never reclaim another owner.
        return Err(Error::Unsupported);
    }
    Ok((g, occupied, root, files))
}

impl<'a, D: Block> FatVolume<'a, D> {
    pub fn mount(
        mut device: D,
        layout: Layout,
        letter: u16,
        storage: &'a mut FatStorage,
    ) -> Result<Self, (D, Error)> {
        match admit(&mut device, layout, letter) {
            Ok((geometry, occupied, root, files)) => {
                storage.occupied = occupied;
                storage.root = root;
                Ok(Self {
                    device,
                    layout,
                    letter,
                    geometry,
                    storage,
                    files,
                    sequence: FILES as u64 + 1,
                    poisoned: false,
                })
            }
            Err(e) => Err((device, e)),
        }
    }
    pub fn entries(&self) -> impl Iterator<Item = Entry> + '_ {
        self.files.iter().flatten().map(|f| f.entry)
    }
    pub fn healthy(&self) -> bool {
        !self.poisoned
    }
    pub fn device_mut(&mut self) -> &mut D {
        &mut self.device
    }
    pub fn into_device(self) -> D {
        self.device
    }
    fn ready(&self) -> Result<(), Error> {
        if self.poisoned {
            Err(Error::Poisoned)
        } else {
            Ok(())
        }
    }
    fn slot(&self, id: u64) -> Result<usize, Error> {
        self.files
            .iter()
            .position(|f| f.is_some_and(|f| f.entry.id == id))
            .ok_or(Error::Missing)
    }
    fn named(&self, name: Name) -> Option<usize> {
        self.files.iter().position(|f| {
            f.is_some_and(|f| {
                f.entry.name.as_str().eq_ignore_ascii_case(name.as_str())
                    || directory::decode_short(&f.alias, 0)
                        .is_ok_and(|n| n.as_str().eq_ignore_ascii_case(name.as_str()))
            })
        })
    }
    fn clean(&mut self, on: bool) -> Result<(), Error> {
        let g = self.geometry;
        if g.format == Format::Fat12 {
            return Ok(());
        }
        let old = Reader::new(&mut self.device, g).entry(1)?;
        let mask = g.clean_mask();
        if (old & mask != 0) == on {
            return Err(Error::Corrupt);
        }
        let value = if on { old | mask } else { old & !mask };
        g.write_fat(&mut self.device, 1, value)?;
        self.device.flush()
    }
    fn mutate<T>(
        &mut self,
        action: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.ready()?;
        let result = (|| {
            self.clean(false)?;
            let value = action(self)?;
            self.geometry
                .update_fsinfo(&mut self.device, &self.storage.occupied)?;
            self.device.flush()?;
            self.clean(true)?;
            Ok(value)
        })();
        if result.is_err() {
            self.poisoned = true;
        }
        result
    }
    fn save_root(&mut self, root: Root) -> Result<(), Error> {
        root.commit(
            &mut self.device,
            self.geometry,
            &self.storage.root,
            &mut self.storage.occupied,
        )?;
        self.storage.root = root;
        Ok(())
    }
    fn file_chain(&mut self, file: File, chain: &mut [u32; MAX_CHAIN]) -> Result<usize, Error> {
        let mut claimed = [0; BITMAP_BYTES];
        let count =
            Reader::new(&mut self.device, self.geometry).chain(file.first, chain, &mut claimed)?;
        if count != file.entry.length.div_ceil(self.geometry.bytes())
            || chain[..count]
                .iter()
                .any(|&n| !bit(&self.storage.occupied, n))
        {
            return Err(Error::Corrupt);
        }
        Ok(count)
    }
    fn allocate(&self, length: usize, chain: &mut [u32; MAX_CHAIN]) -> Result<usize, Error> {
        let needed = length.div_ceil(self.geometry.bytes());
        if needed > chain.len() {
            return Err(Error::Full);
        }
        if needed == 0 {
            return Ok(0);
        }
        let mut count = 0;
        for cluster in 2..=self.geometry.count + 1 {
            if !bit(&self.storage.occupied, cluster) {
                chain[count] = cluster;
                count += 1;
                if count == needed {
                    return Ok(count);
                }
            }
        }
        Err(Error::Full)
    }
    fn write_data(&mut self, chain: &[u32], data: &[u8]) -> Result<(), Error> {
        let g = self.geometry;
        let mut at = 0;
        for &cluster in chain {
            let first = g.sector(cluster)?;
            for i in 0..g.spc {
                let mut bytes = [0; SECTOR];
                let count = (data.len() - at).min(SECTOR);
                bytes[..count].copy_from_slice(&data[at..at + count]);
                at += count;
                self.device.write(first + i as u64, &bytes)?;
            }
        }
        if at != data.len() {
            return Err(Error::Corrupt);
        }
        self.device.flush()?;
        for (i, &cluster) in chain.iter().enumerate() {
            g.write_fat(
                &mut self.device,
                cluster,
                chain.get(i + 1).copied().unwrap_or(g.mask()),
            )?;
            set(&mut self.storage.occupied, cluster, true);
        }
        self.device.flush()
    }
    fn release(&mut self, chain: &[u32]) -> Result<(), Error> {
        for &cluster in chain {
            self.geometry.write_fat(&mut self.device, cluster, 0)?;
            set(&mut self.storage.occupied, cluster, false);
        }
        self.device.flush()
    }
    pub fn load(&mut self, id: u64, output: &mut [u8]) -> Result<usize, Error> {
        self.ready()?;
        let file = self.files[self.slot(id)?].unwrap();
        let bytes = output.get_mut(..file.entry.length).ok_or(Error::Full)?;
        let mut chain = [0; MAX_CHAIN];
        let count = self.file_chain(file, &mut chain)?;
        let mut at = 0;
        for &cluster in &chain[..count] {
            let first = self.geometry.sector(cluster)?;
            for i in 0..self.geometry.spc {
                if at == bytes.len() {
                    break;
                }
                let mut sector = [0; SECTOR];
                self.device.read(first + i as u64, &mut sector)?;
                let n = (bytes.len() - at).min(SECTOR);
                bytes[at..at + n].copy_from_slice(&sector[..n]);
                at += n;
            }
        }
        Ok(at)
    }
    pub fn create(&mut self, name: Name, basic: Basic) -> Result<u64, Error> {
        self.ready()?;
        if basic.attributes & !32 != 0 {
            return Err(Error::Unsupported);
        }
        if self.named(name).is_some() {
            return Err(Error::Duplicate);
        }
        let slot = self
            .files
            .iter()
            .position(Option::is_none)
            .ok_or(Error::Full)?;
        let id = ID_BASE | (u64::from(self.letter) << 48) | self.sequence;
        let next = self
            .sequence
            .checked_add(1)
            .filter(|n| *n < 1 << 48)
            .ok_or(Error::Full)?;
        let mut root = self.storage.root;
        let file = root.insert(
            self.geometry,
            &self.storage.occupied,
            File {
                entry: Entry {
                    name,
                    id,
                    length: 0,
                    basic,
                },
                first: 0,
                start: 0,
                slots: 0,
                alias: [0; 11],
            },
            &self.files,
        )?;
        self.mutate(|s| s.save_root(root))?;
        self.files[slot] = Some(file);
        self.sequence = next;
        Ok(id)
    }
    pub fn replace_data(&mut self, id: u64, data: &[u8], basic: Basic) -> Result<(), Error> {
        self.ready()?;
        if basic.attributes & !32 != 0 || data.len() > super::fs::CAPACITY {
            return Err(Error::Unsupported);
        }
        let slot = self.slot(id)?;
        let mut file = self.files[slot].unwrap();
        let mut old = [0; MAX_CHAIN];
        let old_count = self.file_chain(file, &mut old)?;
        let mut chain = [0; MAX_CHAIN];
        let count = self.allocate(data.len(), &mut chain)?;
        file.first = if count == 0 { 0 } else { chain[0] };
        file.entry.length = data.len();
        file.entry.basic = basic;
        let mut root = self.storage.root;
        root.update(self.geometry, file);
        self.mutate(|s| {
            s.write_data(&chain[..count], data)?;
            s.save_root(root)?;
            s.release(&old[..old_count])
        })?;
        self.files[slot] = Some(file);
        Ok(())
    }
    pub fn rename(&mut self, id: u64, name: Name) -> Result<(), Error> {
        self.ready()?;
        let slot = self.slot(id)?;
        if self.named(name).is_some_and(|i| i != slot) {
            return Err(Error::Duplicate);
        }
        let mut file = self.files[slot].unwrap();
        let mut root = self.storage.root;
        root.erase(file);
        file.entry.name = name;
        let mut aliases = self.files;
        aliases[slot] = None;
        let file = root.insert(self.geometry, &self.storage.occupied, file, &aliases)?;
        self.mutate(|s| s.save_root(root))?;
        self.files[slot] = Some(file);
        Ok(())
    }
    pub fn remove(&mut self, id: u64) -> Result<(), Error> {
        self.ready()?;
        let slot = self.slot(id)?;
        let file = self.files[slot].unwrap();
        let mut chain = [0; MAX_CHAIN];
        let count = self.file_chain(file, &mut chain)?;
        let mut root = self.storage.root;
        root.erase(file);
        self.mutate(|s| {
            s.save_root(root)?;
            s.release(&chain[..count])
        })?;
        self.files[slot] = None;
        Ok(())
    }
    pub fn replace_file(
        &mut self,
        source: u64,
        destination: u64,
        backup: Name,
    ) -> Result<Basic, Error> {
        self.ready()?;
        if source == destination {
            return Err(Error::Range);
        }
        if self.named(backup).is_some() {
            return Err(Error::Duplicate);
        }
        let src = self.slot(source)?;
        let dst = self.slot(destination)?;
        let mut a = self.files[src].unwrap();
        let mut b = self.files[dst].unwrap();
        let mut root = self.storage.root;
        root.erase(a);
        root.erase(b);
        a.entry.name = b.entry.name;
        a.entry.basic.times[0] = b.entry.basic.times[0];
        b.entry.name = backup;
        let mut aliases = self.files;
        aliases[src] = None;
        aliases[dst] = None;
        // Reserve the replacement target's long name while assigning the
        // backup alias, then reserve the backup while inserting the target.
        aliases[src] = Some(a);
        let b = root.insert(self.geometry, &self.storage.occupied, b, &aliases)?;
        aliases[src] = None;
        aliases[dst] = Some(b);
        let a = root.insert(self.geometry, &self.storage.occupied, a, &aliases)?;
        self.mutate(|s| s.save_root(root))?;
        self.files[src] = Some(a);
        self.files[dst] = Some(b);
        Ok(a.entry.basic)
    }
    pub fn flush(&mut self) -> Result<(), Error> {
        self.ready()?;
        self.device.flush().inspect_err(|_| self.poisoned = true)
    }
}

#[cfg(test)]
mod tests;
