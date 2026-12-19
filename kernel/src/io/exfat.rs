//! exFAT geometry and the bounded writable whole-device root-file owner.
//! Read-only directory trees use the same checked metadata parser.
//! Microsoft exFAT specification sections 3, 5, 6 and 7.
mod tree;
use super::{
    Basic,
    foreign::{Entry, FILES, Format, ID_BASE, Layout, Name},
    storage::{
        Block, Error, ReplacementSource, SECTOR, StreamError, read_old_extent, stream_replacement,
    },
};
pub use tree::{ExfatReadStorage, TreeExfat};

const MAX_CLUSTER: usize = 4096;
const DIR_ENTRY: usize = 32;
fn w(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}
fn d(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn q(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn put64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}
fn checksum(set: &[u8]) -> u16 {
    set.iter()
        .enumerate()
        .filter(|(i, _)| !matches!(i, 2 | 3))
        .fold(0u16, |sum, (_, &b)| {
            sum.rotate_right(1).wrapping_add(u16::from(b))
        })
}
fn hash(name: Name) -> u16 {
    name.as_str()
        .bytes()
        .flat_map(|b| [b.to_ascii_uppercase(), 0])
        .fold(0u16, |sum, b| {
            sum.rotate_right(1).wrapping_add(u16::from(b))
        })
}
fn pack(time: i64) -> (u32, u8) {
    let Some(t) = u64::try_from(time).ok().and_then(deados_time::decode) else {
        return (0, 0);
    };
    if !(1980..=2107).contains(&t.year) {
        return (0, 0);
    }
    let date = (u32::from(t.year - 1980) << 9) | (u32::from(t.month) << 5) | u32::from(t.day);
    let clock = (u32::from(t.hour) << 11) | (u32::from(t.minute) << 5) | u32::from(t.second / 2);
    (
        (date << 16) | clock,
        (t.second % 2 * 100 + t.milliseconds / 10) as u8,
    )
}
fn unpack(time: u32, increment: u8, zone: u8) -> i64 {
    let t = deados_abi::SystemTime {
        year: 1980 + (time >> 25) as u16,
        month: ((time >> 21) & 15) as u16,
        day: ((time >> 16) & 31) as u16,
        weekday: 0,
        hour: ((time >> 11) & 31) as u16,
        minute: ((time >> 5) & 63) as u16,
        second: ((time & 31) * 2 + u32::from(increment / 100)) as u16,
        milliseconds: u16::from(increment % 100) * 10,
    };
    let Some(value) = deados_time::encode(&t) else {
        return 0;
    };
    let offset = if zone & 128 != 0 {
        ((zone << 1) as i8 >> 1) as i64 * 15 * 60 * 10_000_000
    } else {
        0
    };
    (value as i64).checked_sub(offset).unwrap_or(0)
}
#[derive(Clone, Copy)]
struct File {
    entry: Entry,
    start: usize,
    slots: usize,
    cluster: u32,
}
#[derive(Clone, Copy)]
struct Geometry {
    sectors: u64,
    spc: u64,
    fat: u64,
    heap: u64,
    count: u32,
    root: u32,
}
impl Geometry {
    fn admit(device: &mut impl Block, layout: Layout, read_only: bool) -> Result<Self, Error> {
        if layout.format != Format::Exfat || super::foreign::probe(device)? != layout {
            return Err(Error::Unsupported);
        }
        let boot = verify_boot(device, 0)?;
        let backup = verify_boot(device, 12)?;
        if boot[3..106] != backup[3..106]
            || backup[510..] != [0x55, 0xaa]
            || w(&boot, 104) != 0x100
            // A read-only mount accepts VolumeDirty: reading changes nothing.
            || w(&boot, 106) & if read_only { !2 } else { !0 } != 0
            || boot[109] > if read_only { 8 } else { 3 }
            || boot[110] != 1
            || boot[108] != 9
            || q(&boot, 64) != 0 && q(&boot, 64) != device.media_offset()
        {
            return Err(Error::Unsupported);
        }
        let geo = Self {
            sectors: layout.sectors,
            spc: 1 << boot[109],
            fat: u64::from(d(&boot, 80)),
            heap: u64::from(d(&boot, 88)),
            count: d(&boot, 92),
            root: d(&boot, 96),
        };
        if geo.count == 0
            || geo.count > 0xffff_fff5
            || (!read_only && u64::from(geo.count).div_ceil(8) > geo.bytes() as u64)
            || (read_only && tree::claim_size(geo).is_err())
            || (u64::from(geo.count) + 2) * 4 > u64::from(d(&boot, 84)) * 512
        {
            return Err(Error::Unsupported);
        }
        geo.lba(geo.root)?;
        Ok(geo)
    }
    fn bytes(self) -> usize {
        self.spc as usize * SECTOR
    }
    fn lba(self, cluster: u32) -> Result<u64, Error> {
        if !(2..=self.count + 1).contains(&cluster) {
            return Err(Error::Corrupt);
        }
        let lba = self.heap + u64::from(cluster - 2) * self.spc;
        if lba + self.spc > self.sectors {
            return Err(Error::Corrupt);
        }
        Ok(lba)
    }
    fn chain(self, device: &mut impl Block, cluster: u32) -> Result<u32, Error> {
        self.lba(cluster)?;
        let mut b = [0; SECTOR];
        let at = u64::from(cluster) * 4;
        device.read(self.fat + at / 512, &mut b)?;
        Ok(d(&b, at as usize % 512))
    }
    fn read(
        self,
        device: &mut impl Block,
        cluster: u32,
        output: &mut [u8; MAX_CLUSTER],
    ) -> Result<(), Error> {
        let lba = self.lba(cluster)?;
        for (i, dst) in output
            .get_mut(..self.bytes())
            .ok_or(Error::Unsupported)?
            .chunks_exact_mut(SECTOR)
            .enumerate()
        {
            device.read(lba + i as u64, dst.try_into().unwrap())?;
        }
        Ok(())
    }
    fn write(
        self,
        device: &mut impl Block,
        cluster: u32,
        input: &[u8; MAX_CLUSTER],
    ) -> Result<(), Error> {
        let lba = self.lba(cluster)?;
        device.write_sectors(lba, input.get(..self.bytes()).ok_or(Error::Unsupported)?)
    }
}
fn verify_boot(device: &mut impl Block, offset: u64) -> Result<[u8; SECTOR], Error> {
    let mut boot = [0; SECTOR];
    device.read(offset, &mut boot)?;
    let mut sum = 0u32;
    for n in 0..11 {
        let mut sector = [0; SECTOR];
        device.read(offset + n, &mut sector)?;
        for (i, &b) in sector.iter().enumerate() {
            if n != 0 || !matches!(i, 106 | 107 | 112) {
                sum = sum.rotate_right(1).wrapping_add(u32::from(b));
            }
        }
    }
    let mut sector = [0; SECTOR];
    device.read(offset + 11, &mut sector)?;
    if sector
        .chunks_exact(4)
        .any(|b| u32::from_le_bytes(b.try_into().unwrap()) != sum)
    {
        return Err(Error::Corrupt);
    }
    Ok(boot)
}
fn bit(bitmap: &[u8], cluster: u32) -> bool {
    let at = cluster as usize - 2;
    bitmap[at / 8] & (1 << (at % 8)) != 0
}
fn set_bit(bitmap: &mut [u8], cluster: u32, value: bool) {
    let at = cluster as usize - 2;
    if value {
        bitmap[at / 8] |= 1 << (at % 8);
    } else {
        bitmap[at / 8] &= !(1 << (at % 8));
    }
}
#[derive(Clone, Copy)]
struct Parsed {
    file: File,
    valid: usize,
    contiguous: bool,
}

/// Parse and validate the mandatory File/Stream/Name entry set. No data
/// allocation is admitted until the filesystem owner checks its bitmap.
fn parse_file(
    record: &[u8],
    geo: Geometry,
    id: u64,
    start: usize,
    read_only: bool,
) -> Result<Parsed, Error> {
    let slots = record.len() / DIR_ENTRY;
    if !(3..=19).contains(&slots) || record.len() % DIR_ENTRY != 0 {
        return Err(Error::Corrupt);
    }
    let item = &record[..32];
    let stream = &record[32..64];
    let length = q(stream, 24);
    let valid = q(stream, 8);
    let cluster = d(stream, 20);
    let units = usize::from(stream[3]);
    let attributes = w(item, 4);
    let directory = attributes & 16 != 0;
    if item[0] != 0x85
        || usize::from(item[1]) + 1 != slots
        || w(item, 2) != checksum(record)
        || stream[0] != 0xc0
        || units == 0
        || slots != 2 + units.div_ceil(15)
    {
        return Err(Error::Corrupt);
    }
    if attributes & !(if read_only { 0x37 } else { 0x20 }) != 0
        || valid > length
        // Read-only volumes admit any length; mount checks its clusters.
        || (!read_only && length > super::foreign::CAPACITY as u64)
        || (length == 0 && (cluster != 0 || stream[1] != 1))
        || (length != 0 && (cluster < 2 || !matches!(stream[1], 1 | 3)))
        || (!read_only && (valid != length || length != 0 && stream[1] != 3))
        || (directory && (valid != length || length % geo.bytes() as u64 != 0))
    {
        return Err(Error::Unsupported);
    }
    let mut name = [0; 255];
    for (j, chunk) in record[64..].chunks_exact(32).enumerate() {
        if chunk[0] != 0xc1 || chunk[1] != 0 {
            return Err(Error::Corrupt);
        }
        for k in 0..15 {
            if j * 15 + k < units {
                name[j * 15 + k] = w(chunk, 2 + k * 2);
            }
        }
    }
    let name = Name::new(&name[..units])?;
    if hash(name) != w(stream, 4) {
        return Err(Error::Corrupt);
    }
    let written = unpack(d(item, 12), item[21], item[23]);
    Ok(Parsed {
        file: File {
            entry: Entry {
                links: 1,
                name,
                id,
                length: length as usize,
                basic: Basic {
                    times: [
                        unpack(d(item, 8), item[20], item[22]),
                        unpack(d(item, 16), 0, item[24]),
                        written,
                        written,
                    ],
                    attributes: if !read_only {
                        32
                    } else if attributes == 0 {
                        0x80
                    } else {
                        u32::from(attributes)
                    },
                },
            },
            start,
            slots,
            cluster,
        },
        valid: valid as usize,
        contiguous: stream[1] == 3,
    })
}

fn verify_upcase(
    device: &mut impl Block,
    geo: Geometry,
    (mut cluster, mut length, expected): (u32, u64, u32),
    mut claim: impl FnMut(u32) -> Result<(), Error>,
) -> Result<(), Error> {
    if length == 0 || length > 131072 || length & 1 != 0 {
        return Err(Error::Corrupt);
    }
    let mut sum = 0u32;
    let mut codepoint = 0u32;
    let mut skip = false;
    while length != 0 {
        claim(cluster)?;
        let take = length.min(geo.bytes() as u64) as usize;
        let lba = geo.lba(cluster)?;
        let mut buf = [0; SECTOR];
        for offset in (0..take).step_by(SECTOR) {
            device.read(lba + (offset / SECTOR) as u64, &mut buf)?;
            let n = (take - offset).min(SECTOR);
            for chunk in buf[..n].chunks_exact(2) {
                for &b in chunk {
                    sum = sum.rotate_right(1).wrapping_add(u32::from(b));
                }
                let unit = u16::from_le_bytes(chunk.try_into().unwrap());
                if skip {
                    if unit == 0
                        || codepoint < 128
                            && (b'a' as u32..=b'z' as u32)
                                .any(|c| (codepoint..codepoint + u32::from(unit)).contains(&c))
                    {
                        return Err(Error::Unsupported);
                    }
                    codepoint += u32::from(unit);
                    skip = false;
                } else if unit == 0xffff && codepoint != 65535 {
                    skip = true;
                } else {
                    if codepoint < 128 && unit != u16::from((codepoint as u8).to_ascii_uppercase())
                    {
                        return Err(Error::Unsupported);
                    }
                    codepoint += 1;
                }
                if codepoint > 65536 {
                    return Err(Error::Corrupt);
                }
            }
        }
        length -= take as u64;
        let next = geo.chain(device, cluster)?;
        if length == 0 && next != u32::MAX {
            return Err(Error::Unsupported);
        }
        cluster = next;
    }
    if sum != expected || codepoint != 65536 || skip {
        return Err(Error::Corrupt);
    }
    Ok(())
}
pub struct ExfatVolume<D> {
    device: D,
    pub layout: Layout,
    letter: u16,
    geo: Geometry,
    bitmap_cluster: u32,
    root: [u8; MAX_CLUSTER],
    bitmap: [u8; MAX_CLUSTER],
    entries: [Option<File>; FILES],
    sequence: u64,
    poisoned: bool,
}
impl<D: Block> ExfatVolume<D> {
    pub fn mount(mut device: D, layout: Layout, letter: u16) -> Result<Self, (D, Error)> {
        let result = (|| {
            let geo = Geometry::admit(&mut device, layout, false)?;
            if geo.chain(&mut device, geo.root)? != u32::MAX {
                return Err(Error::Unsupported);
            }
            let mut root = [0; MAX_CLUSTER];
            geo.read(&mut device, geo.root, &mut root)?;
            let mut bitmap_cluster = 0;
            let mut upcase = None;
            let mut entries = [None; FILES];
            let mut label = [0u16; 32];
            let mut i = 0;
            while i < geo.bytes() / DIR_ENTRY {
                let item = &root[i * 32..i * 32 + 32];
                match item[0] {
                    0 => break,
                    ty if ty & 128 == 0 => {
                        i += 1;
                        continue;
                    }
                    0x81 if bitmap_cluster == 0 => {
                        if item[1] != 0 || q(item, 24) != u64::from(geo.count).div_ceil(8) {
                            return Err(Error::Unsupported);
                        }
                        bitmap_cluster = d(item, 20);
                    }
                    0x82 if upcase.is_none() => {
                        upcase = Some((d(item, 20), q(item, 24), d(item, 4)));
                    }
                    0x83 => {
                        let count = usize::from(item[1]);
                        if count > 11 {
                            return Err(Error::Corrupt);
                        }
                        for (j, out) in label[..count].iter_mut().enumerate() {
                            let c = w(item, 2 + 2 * j);
                            if !(32..127).contains(&c) {
                                return Err(Error::Unsupported);
                            }
                            *out = c;
                        }
                    }
                    0x85 => {
                        let slots = usize::from(item[1]) + 1;
                        if !(3..=19).contains(&slots) || i + slots > geo.bytes() / 32 {
                            return Err(Error::Corrupt);
                        }
                        let record = &root[i * 32..(i + slots) * 32];
                        let index = entries
                            .iter()
                            .position(Option::is_none)
                            .ok_or(Error::Full)?;
                        let parsed = parse_file(
                            record,
                            geo,
                            ID_BASE | (u64::from(letter) << 48) | index as u64 + 1,
                            i,
                            false,
                        )?;
                        entries[index] = Some(parsed.file);
                        i += slots;
                        continue;
                    }
                    _ => return Err(Error::Unsupported),
                }
                i += 1;
            }
            if bitmap_cluster == 0 || geo.chain(&mut device, bitmap_cluster)? != u32::MAX {
                return Err(Error::Unsupported);
            }
            let mut bitmap = [0; MAX_CLUSTER];
            geo.read(&mut device, bitmap_cluster, &mut bitmap)?;
            let mut owned = [0u8; MAX_CLUSTER];
            let mut claim = |cluster: u32| -> Result<(), Error> {
                geo.lba(cluster)?;
                if bit(&owned, cluster) || !bit(&bitmap, cluster) {
                    return Err(Error::Corrupt);
                }
                set_bit(&mut owned, cluster, true);
                Ok(())
            };
            claim(geo.root)?;
            claim(bitmap_cluster)?;
            verify_upcase(&mut device, geo, upcase.ok_or(Error::Corrupt)?, &mut claim)?;
            for file in entries.iter().flatten() {
                let count = file.entry.length.div_ceil(geo.bytes()) as u32;
                for n in 0..count {
                    claim(file.cluster.checked_add(n).ok_or(Error::Corrupt)?)?;
                }
            }
            Ok::<_, Error>((geo, bitmap_cluster, root, bitmap, entries, label))
        })();
        match result {
            Ok((geo, bitmap_cluster, root, bitmap, entries, label)) => Ok(Self {
                device,
                layout: Layout { label, ..layout },
                letter,
                geo,
                bitmap_cluster,
                root,
                bitmap,
                entries,
                sequence: FILES as u64 + 1,
                poisoned: false,
            }),
            Err(error) => Err((device, error)),
        }
    }
    pub fn entries(&self) -> impl Iterator<Item = Entry> + '_ {
        self.entries.iter().flatten().map(|f| f.entry)
    }
    pub fn space(&self) -> (u32, u32, u32) {
        let count = self.geo.count;
        let used = super::foreign::used_clusters(&self.bitmap, count);
        (count, count - used, self.geo.spc as u32)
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
    fn slot(&self, id: u64) -> Result<usize, Error> {
        self.entries
            .iter()
            .position(|f| f.is_some_and(|f| f.entry.id == id))
            .ok_or(Error::Missing)
    }
    fn named(&self, name: Name) -> Option<usize> {
        self.entries.iter().position(|f| {
            f.is_some_and(|f| f.entry.name.as_str().eq_ignore_ascii_case(name.as_str()))
        })
    }
    fn flags(&mut self, dirty: bool) -> Result<(), Error> {
        let mut boot = [0; SECTOR];
        self.device.read(0, &mut boot)?;
        put16(&mut boot, 106, if dirty { 2 } else { 0 });
        boot[112] = 0xff;
        self.device.write(0, &boot)?;
        self.device.flush()
    }
    fn mutate(&mut self, action: impl FnOnce(&mut Self) -> Result<(), Error>) -> Result<(), Error> {
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        let result = self
            .flags(true)
            .and_then(|()| action(self))
            .and_then(|()| self.device.flush())
            .and_then(|()| self.flags(false));
        if result.is_err() {
            self.poisoned = true;
        }
        result
    }
    fn publish_root(&mut self, root: &[u8; MAX_CLUSTER]) -> Result<(), Error> {
        self.geo.write(&mut self.device, self.geo.root, root)?;
        self.device.flush()?;
        self.root = *root;
        Ok(())
    }
    fn publish_bitmap(&mut self, bitmap: &[u8; MAX_CLUSTER]) -> Result<(), Error> {
        self.geo
            .write(&mut self.device, self.bitmap_cluster, bitmap)?;
        self.device.flush()?;
        self.bitmap = *bitmap;
        Ok(())
    }
    fn mark(&self, root: &mut [u8; MAX_CLUSTER], f: File) {
        for i in f.start..f.start + f.slots {
            root[i * 32] &= 0x7f;
        }
    }
    fn encode(&self, root: &mut [u8; MAX_CLUSTER], mut f: File) -> Result<File, Error> {
        let name = f.entry.name.as_str().as_bytes();
        f.slots = 2 + name.len().div_ceil(15);
        let slots = self.geo.bytes() / 32;
        let end = (0..slots).find(|i| root[i * 32] == 0).unwrap_or(slots);
        root[end * 32..self.geo.bytes()].fill(0);
        f.start = (0..=slots.checked_sub(f.slots).ok_or(Error::Full)?)
            .find(|&i| (i..i + f.slots).all(|j| root[j * 32] & 128 == 0))
            .ok_or(Error::Full)?;
        let set = &mut root[f.start * 32..(f.start + f.slots) * 32];
        set.fill(0);
        set[0] = 0x85;
        set[1] = f.slots as u8 - 1;
        put16(set, 4, 32);
        let (created, create_inc) = pack(f.entry.basic.times[0]);
        let (written, write_inc) = pack(f.entry.basic.times[2]);
        let (accessed, _) = pack(f.entry.basic.times[1]);
        put32(set, 8, created);
        put32(set, 12, written);
        put32(set, 16, accessed);
        set[20] = create_inc;
        set[21] = write_inc;
        set[22..25].fill(0x80);
        set[32] = 0xc0;
        set[33] = if f.cluster == 0 { 1 } else { 3 };
        set[35] = name.len() as u8;
        put16(set, 36, hash(f.entry.name));
        put64(set, 40, f.entry.length as u64);
        put32(set, 52, f.cluster);
        put64(set, 56, f.entry.length as u64);
        for (j, chunk) in name.chunks(15).enumerate() {
            let at = 64 + j * 32;
            set[at] = 0xc1;
            for (i, &b) in chunk.iter().enumerate() {
                put16(set, at + 2 + i * 2, u16::from(b));
            }
        }
        let sum = checksum(set);
        put16(set, 2, sum);
        Ok(f)
    }
    fn allocate(&self, count: u32) -> Result<u32, Error> {
        if count == 0 {
            return Ok(0);
        }
        let mut run = 0;
        for n in 2..=self.geo.count + 1 {
            if bit(&self.bitmap, n) {
                run = 0;
            } else {
                run += 1;
            }
            if run == count {
                return Ok(n + 1 - count);
            }
        }
        Err(Error::Full)
    }
    pub fn load(&mut self, id: u64, output: &mut [u8]) -> Result<usize, Error> {
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        let f = self.entries[self.slot(id)?].unwrap();
        let out = output.get_mut(..f.entry.length).ok_or(Error::Full)?;
        let mut buf = [0; MAX_CLUSTER];
        for (i, dst) in out.chunks_mut(self.geo.bytes()).enumerate() {
            self.geo
                .read(&mut self.device, f.cluster + i as u32, &mut buf)?;
            dst.copy_from_slice(&buf[..dst.len()]);
        }
        Ok(out.len())
    }
    /// Hold the admitted contiguous extent throughout a batch of reads.
    pub fn with_reader<T>(
        &mut self,
        id: u64,
        action: impl FnOnce(
            usize,
            &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
        ) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        let file = self.entries[self.slot(id)?].unwrap();
        let length = file.entry.length;
        let base = if length == 0 {
            0
        } else {
            self.geo.lba(file.cluster)? * SECTOR as u64
        };
        action(length, &mut |offset, output| {
            read_old_extent(&mut self.device, base, length, offset, output)
        })
    }
    pub fn read_at(&mut self, id: u64, offset: usize, output: &mut [u8]) -> Result<usize, Error> {
        self.with_reader(id, |length, read| {
            let count = length.saturating_sub(offset).min(output.len());
            if count != 0 {
                read(offset, &mut output[..count])?;
            }
            Ok(count)
        })
    }
    pub fn create(&mut self, name: Name, basic: Basic) -> Result<u64, Error> {
        if basic.attributes & !32 != 0 {
            return Err(Error::Unsupported);
        }
        if self.named(name).is_some() {
            return Err(Error::Duplicate);
        }
        let index = self
            .entries
            .iter()
            .position(Option::is_none)
            .ok_or(Error::Full)?;
        let id = ID_BASE | (u64::from(self.letter) << 48) | self.sequence;
        let next = self
            .sequence
            .checked_add(1)
            .filter(|s| *s < 1 << 48)
            .ok_or(Error::Full)?;
        let mut root = self.root;
        let f = self.encode(
            &mut root,
            File {
                entry: Entry {
                    links: 1,
                    name,
                    id,
                    length: 0,
                    basic,
                },
                start: 0,
                slots: 0,
                cluster: 0,
            },
        )?;
        self.mutate(|s| s.publish_root(&root))?;
        self.entries[index] = Some(f);
        self.sequence = next;
        Ok(id)
    }
    pub fn replace_data(&mut self, id: u64, mut data: &[u8], basic: Basic) -> Result<(), Error> {
        self.replace_from(id, data.len(), basic, &mut data)
    }
    pub fn replace_from(
        &mut self,
        id: u64,
        length: usize,
        basic: Basic,
        source: &mut impl ReplacementSource,
    ) -> Result<(), Error> {
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        if basic.attributes & !32 != 0 || length > super::foreign::CAPACITY {
            return Err(Error::Unsupported);
        }
        let index = self.slot(id)?;
        let old = self.entries[index].unwrap();
        let g = self.geo;
        let count = length.div_ceil(g.bytes()) as u32;
        let cluster = self.allocate(count)?;
        let old_base = if old.entry.length == 0 {
            0
        } else {
            g.lba(old.cluster)? * SECTOR as u64
        };
        let new_base = if count == 0 { 0 } else { g.lba(cluster)? };
        let mut next = old;
        next.cluster = cluster;
        next.entry.length = length;
        next.entry.basic = basic;
        let mut root = self.root;
        self.mark(&mut root, old);
        let next = self.encode(&mut root, next)?;
        let mut bitmap = self.bitmap;
        for n in 0..count {
            set_bit(&mut bitmap, cluster + n, true);
        }
        let mut refused = None;
        self.mutate(|s| {
            match stream_replacement(
                &mut s.device,
                length,
                count as usize * g.spc as usize,
                |device, offset, out| {
                    read_old_extent(device, old_base, old.entry.length, offset, out)
                },
                |sector| Ok(new_base + sector as u64),
                source,
                |_| {},
            ) {
                Ok(()) => {}
                Err(StreamError::Source(error)) => {
                    refused = Some(error);
                    return Ok(());
                }
                Err(StreamError::Device(error)) => return Err(error),
            }
            s.publish_bitmap(&bitmap)?;
            s.publish_root(&root)?;
            for n in 0..old.entry.length.div_ceil(g.bytes()) as u32 {
                set_bit(&mut bitmap, old.cluster + n, false);
            }
            s.publish_bitmap(&bitmap)
        })?;
        if let Some(error) = refused {
            return Err(error);
        }
        self.entries[index] = Some(next);
        Ok(())
    }
    pub fn rename(&mut self, id: u64, name: Name) -> Result<(), Error> {
        let index = self.slot(id)?;
        if self.named(name).is_some_and(|i| i != index) {
            return Err(Error::Duplicate);
        }
        let mut f = self.entries[index].unwrap();
        let mut root = self.root;
        self.mark(&mut root, f);
        f.entry.name = name;
        let f = self.encode(&mut root, f)?;
        self.mutate(|s| s.publish_root(&root))?;
        self.entries[index] = Some(f);
        Ok(())
    }
    pub fn remove(&mut self, id: u64) -> Result<(), Error> {
        let index = self.slot(id)?;
        let f = self.entries[index].unwrap();
        let mut root = self.root;
        self.mark(&mut root, f);
        let mut bitmap = self.bitmap;
        for n in 0..f.entry.length.div_ceil(self.geo.bytes()) as u32 {
            set_bit(&mut bitmap, f.cluster + n, false);
        }
        self.mutate(|s| {
            s.publish_root(&root)?;
            s.publish_bitmap(&bitmap)
        })?;
        self.entries[index] = None;
        Ok(())
    }
    pub fn replace_file(
        &mut self,
        source: u64,
        destination: u64,
        backup: Name,
    ) -> Result<Basic, Error> {
        if source == destination {
            return Err(Error::Range);
        }
        if self.named(backup).is_some() {
            return Err(Error::Duplicate);
        }
        let src = self.slot(source)?;
        let dst = self.slot(destination)?;
        let mut a = self.entries[src].unwrap();
        let mut b = self.entries[dst].unwrap();
        let mut root = self.root;
        self.mark(&mut root, a);
        self.mark(&mut root, b);
        a.entry.name = b.entry.name;
        a.entry.basic.times[0] = b.entry.basic.times[0];
        b.entry.name = backup;
        let a = self.encode(&mut root, a)?;
        let b = self.encode(&mut root, b)?;
        self.mutate(|s| s.publish_root(&root))?;
        self.entries[src] = Some(a);
        self.entries[dst] = Some(b);
        Ok(a.entry.basic)
    }
    pub fn flush(&mut self) -> Result<(), Error> {
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        self.device.flush().inspect_err(|_| self.poisoned = true)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    struct Memory {
        bytes: std::vec::Vec<[u8; SECTOR]>,
        fail: bool,
        /// When present, every write and (as `None`) every flush.
        log: Option<std::vec::Vec<Option<(u64, [u8; SECTOR])>>>,
    }
    impl Block for Memory {
        fn sectors(&self) -> u64 {
            self.bytes.len() as u64
        }
        fn read(&mut self, sector: u64, b: &mut [u8; SECTOR]) -> Result<(), Error> {
            *b = *self.bytes.get(sector as usize).ok_or(Error::Range)?;
            Ok(())
        }
        fn write(&mut self, sector: u64, b: &[u8; SECTOR]) -> Result<(), Error> {
            if self.fail {
                return Err(Error::Device);
            }
            *self.bytes.get_mut(sector as usize).ok_or(Error::Range)? = *b;
            if let Some(log) = &mut self.log {
                log.push(Some((sector, *b)));
            }
            Ok(())
        }
        fn flush(&mut self) -> Result<(), Error> {
            if let Some(log) = &mut self.log {
                log.push(None);
            }
            Ok(())
        }
    }
    fn image() -> Memory {
        let mut bytes = std::vec![[0; SECTOR]; 512];
        let mut boot = [0; SECTOR];
        boot[..11].copy_from_slice(b"\xeb\x76\x90EXFAT   ");
        put64(&mut boot, 72, 512);
        put32(&mut boot, 80, 24);
        put32(&mut boot, 84, 1);
        put32(&mut boot, 88, 32);
        put32(&mut boot, 92, 60);
        put32(&mut boot, 96, 2);
        put32(&mut boot, 100, 1234);
        put16(&mut boot, 104, 0x100);
        boot[108] = 9;
        boot[109] = 3;
        boot[110] = 1;
        boot[510..].copy_from_slice(&[0x55, 0xaa]);
        for start in [0, 12] {
            bytes[start] = boot;
            let mut sum = 0u32;
            for n in 0..11 {
                for (i, &b) in bytes[start + n].iter().enumerate() {
                    if n != 0 || !matches!(i, 106 | 107 | 112) {
                        sum = sum.rotate_right(1).wrapping_add(u32::from(b));
                    }
                }
            }
            for word in bytes[start + 11].chunks_exact_mut(4) {
                word.copy_from_slice(&sum.to_le_bytes());
            }
        }
        for cluster in 2..=4 {
            put32(&mut bytes[24], cluster * 4, u32::MAX);
        }
        bytes[32][0] = 0x81;
        put32(&mut bytes[32], 20, 3);
        put64(&mut bytes[32], 24, 8);
        let mut upcase = [0u8; 260];
        for i in 0..128 {
            put16(
                &mut upcase,
                i * 2,
                u16::from((i as u8).to_ascii_uppercase()),
            );
        }
        put16(&mut upcase, 256, 0xffff);
        put16(&mut upcase, 258, 65408);
        let sum = upcase
            .iter()
            .fold(0u32, |s, &b| s.rotate_right(1).wrapping_add(u32::from(b)));
        bytes[32][32] = 0x82;
        put32(&mut bytes[32], 36, sum);
        put32(&mut bytes[32], 52, 4);
        put64(&mut bytes[32], 56, 260);
        bytes[40][0] = 7;
        bytes[48][..260].copy_from_slice(&upcase);
        Memory {
            bytes,
            fail: false,
            log: None,
        }
    }
    fn name(n: &str) -> Name {
        Name::new(&n.encode_utf16().collect::<std::vec::Vec<_>>()).unwrap()
    }
    const BASIC: Basic = Basic {
        times: [134098848000000000; 4],
        attributes: 32,
    };

    // Construct a multi-cluster root, a fragmented directory, and a
    // fragmented file with initialized data shorter than its allocation.
    fn file_set(
        name: &str,
        attributes: u16,
        flags: u8,
        first: u32,
        length: u64,
        valid: u64,
    ) -> std::vec::Vec<u8> {
        let mut set = std::vec![0; (2 + name.len().div_ceil(15)) * 32];
        set[0] = 0x85;
        set[1] = (set.len() / 32 - 1) as u8;
        put16(&mut set, 4, attributes);
        set[32] = 0xc0;
        set[33] = flags;
        set[35] = name.len() as u8;
        let n = Name::new(&name.encode_utf16().collect::<std::vec::Vec<_>>()).unwrap();
        put16(&mut set, 36, hash(n));
        put64(&mut set, 40, valid);
        put32(&mut set, 52, first);
        put64(&mut set, 56, length);
        for (j, part) in name.as_bytes().chunks(15).enumerate() {
            set[64 + j * 32] = 0xc1;
            for (k, &byte) in part.iter().enumerate() {
                put16(&mut set, 66 + j * 32 + k * 2, u16::from(byte));
            }
        }
        let sum = checksum(&set);
        put16(&mut set, 2, sum);
        set
    }
    fn copy_clusters(disk: &mut Memory, chain: &[u32], data: &[u8]) {
        assert_eq!(data.len(), chain.len() * MAX_CLUSTER);
        for (&cluster, data) in chain.iter().zip(data.chunks_exact(MAX_CLUSTER)) {
            let start = 32 + (cluster as usize - 2) * 8;
            for (dst, src) in disk.bytes[start..start + 8]
                .iter_mut()
                .zip(data.chunks_exact(SECTOR))
            {
                dst.copy_from_slice(src);
            }
        }
    }
    fn tree_image() -> Memory {
        let mut disk = image();
        for (cluster, next) in [
            (2, 10),
            (10, u32::MAX),
            (5, 7),
            (7, u32::MAX),
            (8, 12),
            (12, 9),
            (9, u32::MAX),
        ] {
            put32(&mut disk.bytes[24], cluster as usize * 4, next);
        }
        for cluster in [2, 3, 4, 5, 6, 7, 8, 9, 10, 12] {
            set_bit(&mut disk.bytes[40], cluster, true);
        }
        // NoFatChain for cluster 6: stale FAT contents must not be read.
        put32(&mut disk.bytes[24], 6 * 4, 6);
        let mut root = [0; MAX_CLUSTER * 2];
        root[..64].copy_from_slice(&disk.bytes[32][..64]);
        let docs = file_set("Docs", 0x10, 1, 5, 8192, 8192);
        root[64..64 + docs.len()].copy_from_slice(&docs);
        for entry in root[64 + docs.len()..MAX_CLUSTER - 32].chunks_exact_mut(32) {
            entry[0] = 0x05;
        }
        let archive = file_set("Archive", 0x10, 1, 0, 0, 0);
        root[MAX_CLUSTER - 32..MAX_CLUSTER - 32 + archive.len()].copy_from_slice(&archive);
        copy_clusters(&mut disk, &[2, 10], &root);
        let mut directory = [0; MAX_CLUSTER * 2];
        let empty = file_set("Read me.txt", 0, 1, 0, 0, 0);
        directory[..empty.len()].copy_from_slice(&empty);
        for entry in directory[empty.len()..MAX_CLUSTER - 32].chunks_exact_mut(32) {
            entry[0] = 0x05;
        }
        let reports = file_set("Reports", 0x12, 3, 6, 4096, 4096);
        directory[MAX_CLUSTER - 32..MAX_CLUSTER - 32 + reports.len()].copy_from_slice(&reports);
        copy_clusters(&mut disk, &[5, 7], &directory);
        let mut directory = [0; MAX_CLUSTER];
        let note = file_set("Read me.txt", 0x27, 1, 8, 8195, 4101);
        directory[..note.len()].copy_from_slice(&note);
        copy_clusters(&mut disk, &[6], &directory);
        copy_clusters(&mut disk, &[8], &[b'A'; MAX_CLUSTER]);
        copy_clusters(&mut disk, &[12], &[b'B'; MAX_CLUSTER]);
        copy_clusters(&mut disk, &[9], &[b'C'; MAX_CLUSTER]);
        disk
    }

    // Sparse synthetic volume: the root, directory and data use cluster
    // numbers that could not fit the previous 16-bit parent identity.
    fn large_image() -> (Sparse, u32, u64) {
        let seed = image();
        let count = 70_003u32;
        let heap = 24 + (u64::from(count) + 2).div_ceil(128);
        let sectors = heap + u64::from(count) * 8;
        let mut disk = Sparse {
            sectors,
            data: std::collections::BTreeMap::new(),
        };
        let mut boot = seed.bytes[0];
        put64(&mut boot, 72, sectors);
        put32(&mut boot, 84, (heap - 24) as u32);
        put32(&mut boot, 88, heap as u32);
        put32(&mut boot, 92, count);
        put32(&mut boot, 96, 65_540);
        for base in [0, 12] {
            disk.data.insert(base, boot);
            let sum = boot
                .iter()
                .enumerate()
                .filter(|(i, _)| !matches!(i, 106 | 107 | 112))
                .fold(0u32, |s, (_, &b)| {
                    s.rotate_right(1).wrapping_add(u32::from(b))
                })
                .rotate_right(5120 % 32);
            let mut checksum = [0; SECTOR];
            for word in checksum.chunks_exact_mut(4) {
                word.copy_from_slice(&sum.to_le_bytes());
            }
            disk.data.insert(base + 11, checksum);
        }
        let lba = |c: u32| heap + u64::from(c - 2) * 8;
        let bitmap_chain = [3, 61_000, 68_000];
        for (c, next) in [
            (65_540, u32::MAX),
            (3, 61_000),
            (61_000, 68_000),
            (68_000, u32::MAX),
            (4, u32::MAX),
        ] {
            put32(
                disk.data
                    .entry(24 + u64::from(c as u32 / 128))
                    .or_insert([0; SECTOR]),
                (c % 128) as usize * 4,
                next,
            );
        }
        let mut bitmap = std::vec![0; (count as usize).div_ceil(8)];
        for c in [65_540, 3, 61_000, 68_000, 4, 69_000, 70_000] {
            set_bit(&mut bitmap, c, true);
        }
        for (&c, cluster) in bitmap_chain.iter().zip(bitmap.chunks(MAX_CLUSTER)) {
            for (n, bytes) in cluster.chunks(SECTOR).enumerate() {
                let mut sector = [0; SECTOR];
                sector[..bytes.len()].copy_from_slice(bytes);
                disk.data.insert(lba(c) + n as u64, sector);
            }
        }
        let mut root = seed.bytes[32];
        put64(&mut root, 24, bitmap.len() as u64);
        let docs = file_set("Docs", 16, 3, 69_000, 4096, 4096);
        root[64..64 + docs.len()].copy_from_slice(&docs);
        disk.data.insert(lba(65_540), root);
        disk.data.insert(lba(4), seed.bytes[48]);
        let mut child = [0; SECTOR];
        let file = file_set("Note.txt", 32, 3, 70_000, 4, 4);
        child[..file.len()].copy_from_slice(&file);
        disk.data.insert(lba(69_000), child);
        let mut contents = [0; SECTOR];
        contents[..4].copy_from_slice(b"test");
        disk.data.insert(lba(70_000), contents);
        (disk, count, lba(68_000))
    }
    struct Sparse {
        sectors: u64,
        data: std::collections::BTreeMap<u64, [u8; SECTOR]>,
    }
    impl Block for Sparse {
        fn sectors(&self) -> u64 {
            self.sectors
        }
        fn read(&mut self, n: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
            if n >= self.sectors {
                return Err(Error::Range);
            }
            *out = self.data.get(&n).copied().unwrap_or([0; SECTOR]);
            Ok(())
        }
        fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> Result<(), Error> {
            panic!("read-only fixture")
        }
        fn flush(&mut self) -> Result<(), Error> {
            Ok(())
        }
    }

    #[test]
    fn readonly_reads_fat_linked_stream_beyond_the_writable_limit() {
        let (mut disk, _, tail) = large_image();
        let heap = tail - (68_000 - 2) * 8;
        let lba = |c: u32| heap + u64::from(c - 2) * 8;
        // Two FAT-linked runs of 4 KiB clusters past the 8 MiB writable cap.
        let length = super::super::foreign::CAPACITY as u64 + 1024 * 1024 + 100;
        let chain: std::vec::Vec<u32> = (10..1210).chain(2000..3105).collect();
        assert_eq!(chain.len() as u64, length.div_ceil(4096));
        let last = *chain.last().unwrap();
        for (i, &c) in chain.iter().enumerate() {
            let next = chain.get(i + 1).copied().unwrap_or(u32::MAX);
            let sector = disk
                .data
                .entry(24 + u64::from(c / 128))
                .or_insert([0; SECTOR]);
            put32(sector, (c % 128) as usize * 4, next);
        }
        let mut bitmap = std::vec![0; MAX_CLUSTER];
        for n in 0..8 {
            let sector = disk.data.get(&(lba(3) + n)).copied().unwrap_or([0; SECTOR]);
            bitmap[n as usize * SECTOR..][..SECTOR].copy_from_slice(&sector);
        }
        for &c in &chain {
            set_bit(&mut bitmap, c, true);
        }
        for (n, sector) in bitmap.chunks_exact(SECTOR).enumerate() {
            disk.data
                .insert(lba(3) + n as u64, sector.try_into().unwrap());
        }
        for (logical, fill) in [(1199, 1u8), (1200, 2), (2304, 3)] {
            for n in 0..8 {
                disk.data.insert(lba(chain[logical]) + n, [fill; SECTOR]);
            }
        }
        let big = file_set("Big.bin", 32, 1, 10, length, length);
        let directory = disk.data.get_mut(&lba(69_000)).unwrap();
        directory[96..96 + big.len()].copy_from_slice(&big);

        let layout = super::super::foreign::probe(&mut disk).unwrap();
        let mut storage = ExfatReadStorage::new();
        let bytes = TreeExfat::claim_bytes(&mut disk, layout).unwrap();
        let mut volume = TreeExfat::mount(disk, layout, 71, &mut storage, &mut std::vec![0; bytes])
            .map_err(|(_, e)| e)
            .unwrap();
        let (entry, _) = volume
            .lookup(
                &r"DOCS\BIG.BIN".encode_utf16().collect::<std::vec::Vec<_>>(),
                true,
                &mut [0; 512],
            )
            .unwrap();
        assert_eq!(entry.length as u64, length);
        assert_eq!(last, 3104);
        let mut out = std::vec![0; 300];
        let at = 1199 * 4096 + 4000;
        assert_eq!(volume.read_at(entry.id, at, &mut out), Ok(300));
        assert_eq!(&out[..96], &[1; 96]);
        assert_eq!(&out[96..], &[2; 204]);
        let end = 2304 * 4096;
        assert_eq!(volume.read_at(entry.id, end, &mut out), Ok(100));
        assert_eq!(&out[..100], &[3; 100]);
    }

    #[test]
    fn larger_geometry_checks_fragmented_bitmap_and_high_directory_ids() {
        let mut storage = ExfatReadStorage::new();
        for bad in [false, true] {
            let (mut disk, count, tail) = large_image();
            if bad {
                // Clear the allocated data cluster bit in the third bitmap cluster.
                let index = (70_000usize - 2) / 8 - 8192;
                disk.data
                    .get_mut(&(tail + (index / SECTOR) as u64))
                    .unwrap()[index % SECTOR] &= !(1 << ((70_000 - 2) % 8));
            }
            let layout = super::super::foreign::probe(&mut disk).unwrap();
            assert!(Geometry::admit(&mut disk, layout, false).is_err());
            let bytes = TreeExfat::claim_bytes(&mut disk, layout).unwrap();
            assert_eq!(bytes, (count as usize).div_ceil(8));
            let mut scratch = std::vec![0xa5; bytes];
            let result = TreeExfat::mount(disk, layout, 71, &mut storage, &mut scratch);
            if bad {
                assert!(matches!(result, Err((_, Error::Corrupt))));
                continue;
            }
            let mut volume = result.map_err(|(_, e)| e).unwrap();
            drop(scratch);
            assert_eq!(volume.space(), (count, count - 7, 8));
            let (entry, _) = volume
                .lookup(
                    &r"DOCS\NOTE.TXT"
                        .encode_utf16()
                        .collect::<std::vec::Vec<_>>(),
                    true,
                    &mut [0; 512],
                )
                .unwrap();
            let mut contents = [0; 4];
            assert_eq!(volume.read_at(entry.id, 0, &mut contents), Ok(4));
            assert_eq!(&contents, b"test");
        }
    }

    #[test]
    #[ignore = "requires a clean independently formatted large exFAT image (DEADOS_EXFAT_LARGE_IMAGE)"]
    fn readonly_large_geometry_image() {
        use std::io::{Read, Seek, SeekFrom};
        struct Image(std::fs::File, u64);
        impl Block for Image {
            fn sectors(&self) -> u64 {
                self.1
            }
            fn read(&mut self, n: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
                self.read_sectors(n, out)
            }
            fn read_sectors(&mut self, n: u64, out: &mut [u8]) -> Result<(), Error> {
                self.0
                    .seek(SeekFrom::Start(n * SECTOR as u64))
                    .map_err(|_| Error::Device)?;
                self.0.read_exact(out).map_err(|_| Error::Device)
            }
            fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> Result<(), Error> {
                panic!("read-only fixture")
            }
            fn flush(&mut self) -> Result<(), Error> {
                Ok(())
            }
        }
        let f = std::fs::File::open(std::env::var_os("DEADOS_EXFAT_LARGE_IMAGE").unwrap()).unwrap();
        let sectors = f.metadata().unwrap().len() / SECTOR as u64;
        let mut disk = Image(f, sectors);
        let layout = super::super::foreign::probe(&mut disk).unwrap();
        let bytes = TreeExfat::claim_bytes(&mut disk, layout).unwrap();
        assert!(bytes > MAX_CLUSTER);
        assert!(Geometry::admit(&mut disk, layout, false).is_err());
        let mut claims = std::vec![0xa5; bytes];
        let mut storage = ExfatReadStorage::new();
        let mut volume = TreeExfat::mount(disk, layout, 71, &mut storage, &mut claims)
            .map_err(|(_, e)| e)
            .unwrap();
        assert_eq!(volume.count(), 3);
        drop(claims);
        let (entry, _) = volume
            .lookup(
                &r"docs\large.bin"
                    .encode_utf16()
                    .collect::<std::vec::Vec<_>>(),
                true,
                &mut [0; 512],
            )
            .unwrap();
        let mut data = [0; 8193];
        assert_eq!(volume.read_at(entry.id, 0, &mut data), Ok(data.len()));
        assert!(data.iter().enumerate().all(|(i, &b)| b == (i % 251) as u8));
    }

    #[test]
    fn readonly_tree_checks_fragmented_directories_streams_and_uninitialized_tail() {
        let mut disk = tree_image();
        let before = disk.bytes.clone();
        let layout = super::super::foreign::probe(&mut disk).unwrap();
        let (disk, error) = match ExfatVolume::mount(disk, layout, 71) {
            Ok(_) => panic!("writable tree"),
            Err(pair) => pair,
        };
        assert_eq!(error, Error::Unsupported);
        let mut storage = ExfatReadStorage::new();
        let mut fs = TreeExfat::mount(disk, layout, 71, &mut storage, &mut [0; MAX_CLUSTER])
            .map_err(|(_, e)| e)
            .unwrap();
        assert_eq!(fs.count(), 5);
        let mut path = [0; 512];
        let (note, len) = fs
            .lookup(
                &"docs\\reports\\read me.txt"
                    .encode_utf16()
                    .collect::<std::vec::Vec<_>>(),
                true,
                &mut path,
            )
            .unwrap();
        assert_eq!(
            std::string::String::from_utf16(&path[..len]).unwrap(),
            "\\Device\\BootVolume\\Volumes\\G\\Docs\\Reports\\Read me.txt"
        );
        assert_eq!(note.basic.attributes, 0x27);
        assert_eq!(note.length, 8195);
        let (empty, _) = fs
            .lookup(
                &"Docs\\Read me.txt"
                    .encode_utf16()
                    .collect::<std::vec::Vec<_>>(),
                false,
                &mut path,
            )
            .unwrap();
        assert_ne!(note.id, empty.id);
        assert_eq!(fs.read_at(empty.id, 0, &mut [0; 1]), Ok(0));
        let (directory, _) = fs
            .lookup(
                &"Docs\\Reports".encode_utf16().collect::<std::vec::Vec<_>>(),
                false,
                &mut path,
            )
            .unwrap();
        assert_eq!(directory.basic.attributes, 0x12);
        assert_eq!(
            fs.read_at(directory.id, 0, &mut [0; 1]),
            Err(Error::Unsupported)
        );
        let mut actual = [0xa5; 8196];
        assert_eq!(fs.read_at(note.id, 0, &mut actual), Ok(8195));
        assert_eq!(&actual[..4096], &[b'A'; 4096]);
        assert_eq!(&actual[4096..4101], &[b'B'; 5]);
        assert!(actual[4101..8195].iter().all(|&b| b == 0));
        assert_eq!(actual[8195], 0xa5);
        let mut range = [0xa5; 17];
        assert_eq!(fs.read_at(note.id, 4093, &mut range), Ok(17));
        assert_eq!(&range[..3], &[b'A'; 3]);
        assert_eq!(&range[3..8], &[b'B'; 5]);
        assert_eq!(&range[8..], &[0; 9]);
        fs.flush().unwrap();
        assert_eq!(fs.into_device().bytes, before);
    }
    #[test]
    fn readonly_mount_and_metadata_do_not_read_regular_stream_payloads() {
        struct PayloadFailure(Memory);
        impl Block for PayloadFailure {
            fn sectors(&self) -> u64 {
                self.0.sectors()
            }
            fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
                let cluster = if sector >= 32 {
                    2 + (sector - 32) / 8
                } else {
                    0
                };
                if matches!(cluster, 8 | 12 | 9) {
                    return Err(Error::Device);
                }
                self.0.read(sector, out)
            }
            fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> Result<(), Error> {
                panic!("immutable filesystem attempted a write")
            }
            fn flush(&mut self) -> Result<(), Error> {
                Ok(())
            }
        }
        let mut disk = PayloadFailure(tree_image());
        let layout = super::super::foreign::probe(&mut disk).unwrap();
        let mut storage = ExfatReadStorage::new();
        let mut fs = TreeExfat::mount(disk, layout, 71, &mut storage, &mut [0; MAX_CLUSTER])
            .map_err(|(_, e)| e)
            .unwrap();
        let (entry, _) = fs
            .lookup(
                &"Docs\\Reports\\Read me.txt"
                    .encode_utf16()
                    .collect::<std::vec::Vec<_>>(),
                true,
                &mut [0; 512],
            )
            .unwrap();
        assert_eq!(entry.length, 8195);
        assert_eq!(fs.read_at(entry.id, 0, &mut [0; 1]), Err(Error::Device));
        // Even an unreadable physical tail need not be accessed for zero fill.
        let mut bytes = [0xa5; 17];
        assert_eq!(fs.read_at(entry.id, 4110, &mut bytes), Ok(17));
        assert_eq!(bytes, [0; 17]);
    }

    fn large_root(duplicate: bool) -> Memory {
        let mut disk = tree_image();
        let mut root = [0; MAX_CLUSTER * 2];
        root[..64].copy_from_slice(&disk.bytes[32][..64]);
        let mut at = 64;
        for set in [
            file_set("Docs", 16, 1, 5, 8192, 8192),
            file_set("Archive", 16, 1, 0, 0, 0),
        ] {
            root[at..at + set.len()].copy_from_slice(&set);
            at += set.len();
        }
        for n in 0..70 {
            let name = if duplicate && n == 69 {
                std::format!("file{:04}.txt", 4)
            } else {
                std::format!("FILE{n:04}.TXT")
            };
            let set = file_set(&name, 32, 1, 0, 0, 0);
            root[at..at + set.len()].copy_from_slice(&set);
            at += set.len();
        }
        copy_clusters(&mut disk, &[2, 10], &root);
        disk
    }

    #[test]
    fn readonly_large_root_keeps_independent_cursors_and_fragmented_parent_ids() {
        let mut disk = large_root(false);
        let layout = super::super::foreign::probe(&mut disk).unwrap();
        let mut storage = ExfatReadStorage::new();
        let mut fs = TreeExfat::mount(disk, layout, 71, &mut storage, &mut [0; MAX_CLUSTER])
            .map_err(|(_, e)| e)
            .unwrap();
        assert_eq!(fs.count(), 75);
        let mut path = [0; 512];
        let lookup = |fs: &mut TreeExfat<'_, Memory>, name: &str, out: &mut [u16; 512]| {
            fs.lookup(
                &name.encode_utf16().collect::<std::vec::Vec<_>>(),
                true,
                out,
            )
            .unwrap()
            .0
        };
        let docs = lookup(&mut fs, "docs", &mut path);
        let empty = lookup(&mut fs, "archive", &mut path);
        assert!(fs.directory_next(Some(empty.id), 0).unwrap().is_none());
        let (first, next, allocation) = fs.directory_next(None, 0).unwrap().unwrap();
        assert_eq!(first.id, docs.id);
        assert_eq!((first.length, allocation), (0, 0));
        let (nested, nested_next, _) = fs.directory_next(Some(docs.id), 0).unwrap().unwrap();
        assert_eq!(nested.name.as_str(), "Read me.txt");
        let mut cursor = next;
        let mut count = 1;
        while let Some((entry, next, _)) = fs.directory_next(None, cursor).unwrap() {
            assert!(next > cursor);
            let again = lookup(&mut fs, entry.name.as_str(), &mut path);
            assert_eq!(again.id, entry.id);
            // Fragmented directory contains a second set across its cluster
            // boundary. Its identity must remain usable after root scans.
            let (reports, _, _) = fs
                .directory_next(Some(docs.id), nested_next)
                .unwrap()
                .unwrap();
            assert_eq!(reports.id, lookup(&mut fs, "Docs\\Reports", &mut path).id);
            let (note, _, allocation) = fs.directory_next(Some(reports.id), 0).unwrap().unwrap();
            assert_eq!(note.length, 8195);
            assert_eq!(allocation, 12288);
            let mut bytes = [1; 17];
            assert_eq!(fs.read_at(note.id, 4093, &mut bytes), Ok(17));
            assert_eq!(&bytes[..8], b"AAABBBBB");
            assert!(bytes[8..].iter().all(|&b| b == 0));
            count += 1;
            cursor = next;
        }
        assert_eq!(count, 72);
        assert!(matches!(
            fs.lookup(
                &"docs".encode_utf16().collect::<std::vec::Vec<_>>(),
                false,
                &mut path
            ),
            Err(super::super::foreign::LookupError::MissingName)
        ));
        assert!(matches!(
            fs.lookup(
                &"NOPE\\FILE".encode_utf16().collect::<std::vec::Vec<_>>(),
                true,
                &mut path
            ),
            Err(super::super::foreign::LookupError::MissingPath)
        ));
        let mut duplicate = large_root(true);
        let layout = super::super::foreign::probe(&mut duplicate).unwrap();
        assert!(matches!(
            TreeExfat::mount(duplicate, layout, 71, &mut storage, &mut [0; MAX_CLUSTER]),
            Err((_, Error::Corrupt))
        ));
    }

    #[test]
    fn readonly_tree_rejects_bad_extent_bitmap_checksum_and_cycles_without_modification() {
        let mut storage = ExfatReadStorage::new();
        for case in 0..6 {
            let mut disk = tree_image();
            match case {
                0 => put32(&mut disk.bytes[24], 10 * 4, 2), // root cycle
                1 => put32(&mut disk.bytes[24], 9 * 4, 8),  // overlong/cyclic stream
                2 => set_bit(&mut disk.bytes[40], 12, false), // missing allocation
                3 => set_bit(&mut disk.bytes[40], 15, true), // orphan allocation
                4 => disk.bytes[64][2] ^= 1,                // nested file-set checksum
                _ => {
                    // File allocation overlaps the ancestor directory.
                    let set = file_set("Read me.txt", 32, 3, 5, 4096, 4096);
                    disk.bytes[64][..set.len()].copy_from_slice(&set);
                }
            }
            let before = disk.bytes.clone();
            let layout = super::super::foreign::probe(&mut disk).unwrap();
            let (disk, err) =
                match TreeExfat::mount(disk, layout, 71, &mut storage, &mut [0; MAX_CLUSTER]) {
                    Ok(_) => panic!("invalid tree {case}"),
                    Err(pair) => pair,
                };
            assert_eq!(
                err,
                if case == 3 {
                    Error::Unsupported
                } else {
                    Error::Corrupt
                }
            );
            assert_eq!(disk.bytes, before);
        }
    }
    #[test]
    fn contiguous_write_replace_and_remount_preserve_bytes_and_release_clusters() {
        let mut image = image();
        let layout = super::super::foreign::probe(&mut image).unwrap();
        let mut fs = ExfatVolume::mount(image, layout, 71)
            .map_err(|(_, e)| e)
            .unwrap();
        let old = fs.create(name("old note.txt"), BASIC).unwrap();
        let bytes = [0x5a; 6000];
        fs.replace_data(old, &bytes, BASIC).unwrap();
        let new = fs.create(name("new note.txt"), BASIC).unwrap();
        fs.replace_data(new, b"hello\r\n", BASIC).unwrap();
        fs.replace_file(new, old, name("backup.txt")).unwrap();
        fs.remove(old).unwrap();
        let device = fs.into_device();
        let mut fs = ExfatVolume::mount(device, layout, 71)
            .map_err(|(_, e)| e)
            .unwrap();
        let entries: std::vec::Vec<_> = fs.entries().collect();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name.as_str(), "old note.txt");
        let mut out = [0; 10];
        assert_eq!(fs.load(entries[0].id, &mut out), Ok(7));
        assert_eq!(&out[..7], b"hello\r\n");
        assert_eq!(fs.bitmap.iter().map(|b| b.count_ones()).sum::<u32>(), 4);
        assert_eq!(fs.space(), (fs.geo.count, fs.geo.count - 4, 8));
    }
    #[test]
    fn streamed_ranges_abort_and_retry_on_exfat() {
        use crate::io::storage::test_source::Patch;
        let mut disk = image();
        let layout = super::super::foreign::probe(&mut disk).unwrap();
        let mut fs = ExfatVolume::mount(disk, layout, 71)
            .map_err(|(_, e)| e)
            .unwrap();
        let id = fs.create(name("stream.bin"), BASIC).unwrap();
        let old = [0x39; 8195];
        fs.replace_data(id, &old, BASIC).unwrap();
        let mut source = Patch::new(old.len(), 12295, 4093, b"new bytes");
        source.fail_at = Some(4096);
        assert_eq!(
            fs.replace_from(id, 12295, BASIC, &mut source),
            Err(Error::Device)
        );
        assert!(fs.healthy());
        let mut read = [0; 12295];
        assert_eq!(fs.load(id, &mut read), Ok(old.len()));
        assert_eq!(&read[..old.len()], &old);
        let mut fs = ExfatVolume::mount(fs.into_device(), layout, 71)
            .map_err(|(_, e)| e)
            .unwrap();
        let id = fs
            .entries()
            .find(|e| e.name.as_str() == "stream.bin")
            .unwrap()
            .id;
        let mut source = Patch::new(old.len(), read.len(), 4093, b"new bytes");
        fs.replace_from(id, read.len(), BASIC, &mut source).unwrap();
        let mut fs = ExfatVolume::mount(fs.into_device(), layout, 71)
            .map_err(|(_, e)| e)
            .unwrap();
        let id = fs
            .entries()
            .find(|e| e.name.as_str() == "stream.bin")
            .unwrap()
            .id;
        let mut expected = [0; 12295];
        expected[..old.len()].copy_from_slice(&old);
        expected[4093..4102].copy_from_slice(b"new bytes");
        assert_eq!(fs.load(id, &mut read), Ok(read.len()));
        assert_eq!(read, expected);
    }
    #[test]
    fn range_reads_cross_clusters_and_follow_current_contiguous_extent() {
        let mut disk = image();
        let layout = super::super::foreign::probe(&mut disk).unwrap();
        let mut fs = ExfatVolume::mount(disk, layout, 71)
            .map_err(|(_, e)| e)
            .unwrap();
        let id = fs.create(name("range.bin"), BASIC).unwrap();
        let data: [u8; 8195] = core::array::from_fn(|i| (i % 251) as u8);
        fs.replace_data(id, &data, BASIC).unwrap();
        let mut out = [0xa5; 4096];
        assert_eq!(fs.read_at(id, 4093, &mut out), Ok(4096));
        assert_eq!(&out, &data[4093..8189]);
        let changed = [0x71; 8195];
        fs.replace_data(id, &changed, BASIC).unwrap();
        out.fill(0xa5);
        assert_eq!(fs.read_at(id, 8190, &mut out), Ok(5));
        assert_eq!(&out[..5], &[0x71; 5]);
        assert!(out[5..].iter().all(|&b| b == 0xa5));
        assert_eq!(fs.read_at(id, 8195, &mut out), Ok(0));
        fs.poisoned = true;
        assert_eq!(fs.read_at(id, 0, &mut out), Err(Error::Poisoned));
    }
    #[test]
    fn rejects_bad_boot_checksum_and_poisoned_mutation() {
        let mut bad = image();
        bad.bytes[11][0] ^= 1;
        let layout = super::super::foreign::probe(&mut bad).unwrap();
        assert!(matches!(
            ExfatVolume::mount(bad, layout, 71),
            Err((_, Error::Corrupt))
        ));
        let mut fs = ExfatVolume::mount(image(), layout, 71)
            .map_err(|(_, e)| e)
            .unwrap();
        let id = fs.create(name("test.txt"), BASIC).unwrap();
        fs.device_mut().fail = true;
        assert_eq!(fs.replace_data(id, b"data", BASIC), Err(Error::Device));
        assert!(!fs.healthy());
        assert_eq!(fs.replace_data(id, b"data", BASIC), Err(Error::Poisoned));
        assert_eq!(fs.load(id, &mut [0; 16]), Err(Error::Poisoned));
    }

    fn units(path: &str) -> std::vec::Vec<u16> {
        path.encode_utf16().collect()
    }
    const DIRECTORY: Basic = Basic {
        times: [134098848000000000; 4],
        attributes: 16,
    };
    fn writable(mut disk: Memory) -> TreeExfat<'static, Memory> {
        let layout = super::super::foreign::probe(&mut disk).unwrap();
        let storage = std::boxed::Box::leak(std::boxed::Box::new(ExfatReadStorage::new()));
        let bytes = TreeExfat::claim_bytes(&mut disk, layout).unwrap();
        let map = std::boxed::Box::leak(std::vec![0u8; bytes].into_boxed_slice());
        TreeExfat::mount_writable(disk, layout, 71, storage, map)
            .map_err(|(_, e)| e)
            .unwrap()
    }
    /// Let the volume settle clean, then remount read-only, which checks
    /// every entry set, chain and bitmap bit.
    fn checked(mut fs: TreeExfat<'static, Memory>) -> TreeExfat<'static, Memory> {
        fs.settle(5000, 1000);
        fs.settle(5999, 1000);
        fs.settle(6000, 1000);
        let mut disk = fs.into_device();
        assert_eq!(w(&disk.bytes[0], 106), 0, "volume left dirty");
        let layout = super::super::foreign::probe(&mut disk).unwrap();
        let storage = std::boxed::Box::leak(std::boxed::Box::new(ExfatReadStorage::new()));
        let bytes = TreeExfat::claim_bytes(&mut disk, layout).unwrap();
        let claims = std::boxed::Box::leak(std::vec![0u8; bytes].into_boxed_slice());
        TreeExfat::mount(disk, layout, 71, storage, claims)
            .map_err(|(_, e)| e)
            .unwrap()
    }
    fn find(fs: &mut TreeExfat<'static, Memory>, path: &str) -> Option<Entry> {
        let mut canonical = [0; 512];
        fs.lookup(&units(path), true, &mut canonical)
            .ok()
            .map(|(e, _)| e)
    }
    fn contents(fs: &mut TreeExfat<'static, Memory>, id: u64) -> std::vec::Vec<u8> {
        let mut out = std::vec![0; 65536];
        let n = fs.read_at(id, 0, &mut out).unwrap();
        out.truncate(n);
        out
    }
    #[test]
    fn writable_tree_creates_writes_and_remounts_clean() {
        let mut fs = writable(tree_image());
        let free = fs.space().1;
        fs.create(&units("Saves"), true, DIRECTORY).unwrap();
        let file = fs
            .create(&units("Saves\\Profile.ini"), false, BASIC)
            .unwrap();
        assert_eq!(
            fs.create(&units("saves\\PROFILE.INI"), false, BASIC),
            Err(Error::Duplicate)
        );
        assert_eq!(
            fs.create(&units("Missing\\x"), false, BASIC),
            Err(Error::Missing)
        );
        let data: std::vec::Vec<u8> = (0..9000u32).map(|i| (i * 7) as u8).collect();
        fs.replace_from(file, data.len(), BASIC, &mut &data[..])
            .unwrap();
        assert_eq!(fs.space().1, free - 1 - 3);
        assert_eq!(contents(&mut fs, file), data);
        // The empty directory gets its first cluster.
        let note = fs
            .create(&units("Archive\\Note.txt"), false, BASIC)
            .unwrap();
        fs.replace_from(note, 3, BASIC, &mut &b"hey"[..]).unwrap();
        // Shrinking frees clusters; attributes and times are kept.
        let small = Basic {
            attributes: 0x21,
            ..BASIC
        };
        fs.replace_from(file, 5000, small, &mut &data[..5000])
            .unwrap();
        assert_eq!(fs.space().1, free - 1 - 2 - 1 - 1);
        let mut fs = checked(fs);
        let entry = find(&mut fs, "saves\\profile.ini").unwrap();
        assert_eq!((entry.length, entry.basic.attributes), (5000, 0x21));
        assert_eq!(entry.basic.times[2], BASIC.times[2]);
        assert_eq!(contents(&mut fs, entry.id), &data[..5000]);
        let note = find(&mut fs, "Archive\\Note.txt").unwrap();
        assert_eq!(contents(&mut fs, note.id), b"hey");
        assert_eq!(fs.count(), 8);
    }
    #[test]
    fn writable_tree_stays_marked_until_quiet_and_dirty_volumes_mount_read_only() {
        let mut fs = writable(tree_image());
        let file = fs.create(&units("Log.txt"), false, BASIC).unwrap();
        fs.settle(0, 1000);
        fs.replace_from(file, 3, BASIC, &mut &b"one"[..]).unwrap();
        // A later transaction restarts the quiet interval.
        fs.settle(1500, 1000);
        fs.settle(2400, 1000);
        let mut disk = fs.into_device();
        assert_eq!(
            w(&disk.bytes[0], 106),
            2,
            "a recent write leaves the volume marked"
        );
        let layout = super::super::foreign::probe(&mut disk).unwrap();
        let bytes = TreeExfat::claim_bytes(&mut disk, layout).unwrap();
        let map = std::boxed::Box::leak(std::vec![0u8; bytes].into_boxed_slice());
        let storage = std::boxed::Box::leak(std::boxed::Box::new(ExfatReadStorage::new()));
        let (disk, error) = TreeExfat::mount_writable(disk, layout, 71, storage, map)
            .err()
            .unwrap();
        assert_eq!(error, Error::Unsupported);
        let storage = std::boxed::Box::leak(std::boxed::Box::new(ExfatReadStorage::new()));
        let claims = std::boxed::Box::leak(std::vec![0u8; bytes].into_boxed_slice());
        let mut fs = TreeExfat::mount(disk, layout, 71, storage, claims)
            .map_err(|(_, e)| e)
            .unwrap();
        let entry = find(&mut fs, "log.txt").unwrap();
        assert_eq!(contents(&mut fs, entry.id), b"one");
        // Flushing marks a writable volume clean at once.
        let mut disk = fs.into_device();
        put16(&mut disk.bytes[0], 106, 0);
        let mut fs = writable(disk);
        let file = fs.create(&units("Two.txt"), false, BASIC).unwrap();
        fs.replace_from(file, 3, BASIC, &mut &b"two"[..]).unwrap();
        fs.flush().unwrap();
        assert_eq!(w(&fs.into_device().bytes[0], 106), 0);
    }
    #[test]
    fn writable_data_and_fat_links_are_flushed_before_the_entry_refers_to_them() {
        // Fragment the free space so the new stream needs FAT links.
        let mut fs = writable(image());
        let mut ids = std::vec::Vec::new();
        for i in 0..20 {
            let id = fs
                .create(&units(&std::format!("f{i}")), false, BASIC)
                .unwrap();
            fs.replace_from(id, 1, BASIC, &mut &[i as u8][..]).unwrap();
            ids.push(id);
        }
        let filler = fs.create(&units("filler"), false, BASIC).unwrap();
        let rest = fs.space().1 as usize * MAX_CLUSTER - MAX_CLUSTER;
        fs.replace_from(filler, rest, BASIC, &mut &std::vec![1; rest][..])
            .unwrap();
        fs.create(&units("Ordered.bin"), false, BASIC).unwrap();
        for &id in ids.iter().step_by(2) {
            fs.remove(id).unwrap();
        }
        let mut disk = checked(fs).into_device();
        let fat = u64::from(d(&disk.bytes[0], 80))
            ..u64::from(d(&disk.bytes[0], 80) + d(&disk.bytes[0], 84));
        disk.log = Some(std::vec::Vec::new());
        let mut fs = writable(disk);
        let file = find(&mut fs, "ordered.bin").unwrap().id;
        let data: std::vec::Vec<u8> = (0..3 * MAX_CLUSTER as u32 - 5)
            .map(|i| (i * 3 + 1) as u8)
            .collect();
        fs.replace_from(file, data.len(), BASIC, &mut &data[..])
            .unwrap();
        let log = fs.into_device().log.unwrap();
        let name: std::vec::Vec<u8> = "Ordered.bin"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let writes = |test: &dyn Fn(u64, &[u8; SECTOR]) -> bool| {
            log.iter()
                .enumerate()
                .filter_map(|(i, op)| op.filter(|(n, b)| test(*n, b)).map(|_| i))
                .collect::<std::vec::Vec<_>>()
        };
        let stored = writes(&|_, b| data.chunks(SECTOR).any(|c| b.starts_with(c)));
        let links = writes(&|n, _| fat.contains(&n));
        let entry = writes(&|_, b| b.windows(name.len()).any(|w| w == name))[0];
        assert_eq!(stored.len(), data.len().div_ceil(SECTOR));
        assert!(!links.is_empty(), "the stream is FAT-linked");
        let last = stored.iter().chain(&links).copied().max().unwrap();
        assert!(last < entry);
        assert!(
            log[last..entry].contains(&None),
            "no flush before the entry"
        );
    }
    #[test]
    fn writable_tree_replaces_files_with_and_without_backup() {
        let mut fs = writable(tree_image());
        fs.create(&units("Prefs"), true, DIRECTORY).unwrap();
        let old_basic = Basic {
            times: [133_000_000_000_000_000; 4],
            attributes: 0x20,
        };
        let target = fs
            .create(&units("Prefs\\notes.ini"), false, old_basic)
            .unwrap();
        fs.replace_from(target, 3, old_basic, &mut &b"old"[..])
            .unwrap();
        let temp = fs
            .create(&units("Prefs\\.deados-36-12345.tmp"), false, BASIC)
            .unwrap();
        fs.replace_from(temp, 3, BASIC, &mut &b"new"[..]).unwrap();
        // An existing backup name refuses the replacement and changes nothing.
        let taken = fs.create(&units("Prefs\\taken.bak"), false, BASIC).unwrap();
        assert_eq!(
            fs.replace_file(
                temp,
                target,
                &units("Prefs\\notes.ini"),
                Some(&units("Prefs\\taken.bak"))
            ),
            Err(Error::Duplicate)
        );
        let basic = fs
            .replace_file(
                temp,
                target,
                &units("Prefs\\notes.ini"),
                Some(&units("Prefs\\.deados-36-12345.tmp.bak")),
            )
            .unwrap();
        assert_eq!(basic.times[0], 133_000_000_000_000_000);
        assert_eq!(basic.times[2], BASIC.times[2]);
        // Without a backup the destination is removed.
        let second = fs
            .create(&units("Prefs\\second.tmp"), false, BASIC)
            .unwrap();
        fs.replace_from(second, 6, BASIC, &mut &b"newest"[..])
            .unwrap();
        fs.replace_file(second, temp, &units("Prefs\\notes.ini"), None)
            .unwrap();
        fs.remove(taken).unwrap();
        let mut fs = checked(fs);
        let notes = find(&mut fs, "prefs\\notes.ini").unwrap();
        assert_eq!(contents(&mut fs, notes.id), b"newest");
        assert_eq!(notes.basic.times[0], 133_000_000_000_000_000);
        let backup = find(&mut fs, "prefs\\.deados-36-12345.tmp.bak").unwrap();
        assert_eq!(contents(&mut fs, backup.id), b"old");
        assert!(find(&mut fs, "prefs\\.deados-36-12345.tmp").is_none());
        assert!(find(&mut fs, "prefs\\second.tmp").is_none());
    }
    #[test]
    fn writable_tree_renames_moves_and_removes_with_stable_ids() {
        let mut fs = writable(tree_image());
        let file = fs.create(&units("a.tmp"), false, BASIC).unwrap();
        fs.replace_from(file, 4, BASIC, &mut &b"new!"[..]).unwrap();
        let old = fs.create(&units("a.dat"), false, BASIC).unwrap();
        fs.replace_from(old, 3, BASIC, &mut &b"old"[..]).unwrap();
        assert_eq!(
            fs.rename(file, &units("a.dat"), None),
            Err(Error::Duplicate)
        );
        fs.rename(file, &units("a.dat"), Some(old)).unwrap();
        assert_eq!(contents(&mut fs, file), b"new!");
        assert_eq!(find(&mut fs, "A.DAT").unwrap().id, file);
        // A longer name in another directory moves the entry set.
        let long = "Docs\\Reports\\A rather longer saved game name.dat";
        fs.rename(file, &units(long), None).unwrap();
        assert_eq!(contents(&mut fs, file), b"new!");
        assert_eq!(find(&mut fs, long).unwrap().id, file);
        assert!(find(&mut fs, "a.dat").is_none());
        // A new entry in the vacated slot does not take the moved identity.
        let other = fs.create(&units("b.dat"), false, BASIC).unwrap();
        assert_ne!(other, file);
        assert_eq!(contents(&mut fs, other), b"");
        assert_eq!(contents(&mut fs, file), b"new!");
        // A shorter name stays in place.
        fs.rename(file, &units("Docs\\Reports\\B.dat"), None)
            .unwrap();
        assert_eq!(find(&mut fs, "docs\\reports\\b.dat").unwrap().id, file);
        let docs = find(&mut fs, "Docs").unwrap().id;
        assert_eq!(fs.directory_empty(docs), Ok(false));
        assert_eq!(fs.remove(docs), Err(Error::Unsupported));
        let reports = find(&mut fs, "Docs\\Reports").unwrap().id;
        fs.rename(reports, &units("Moved"), None).unwrap();
        let note = find(&mut fs, "Moved\\Read me.txt").unwrap();
        assert_eq!(note.length, 8195);
        assert_eq!(find(&mut fs, "moved").unwrap().basic.attributes, 0x12);
        fs.set_basic(
            file,
            Basic {
                attributes: 0x23,
                ..BASIC
            },
        )
        .unwrap();
        let mut fs = checked(fs);
        assert_eq!(
            find(&mut fs, "Moved\\B.dat").unwrap().basic.attributes,
            0x23
        );
        let mut fs = writable(fs.into_device());
        let note = find(&mut fs, "Moved\\Read me.txt").unwrap().id;
        let file = find(&mut fs, "Moved\\B.dat").unwrap().id;
        let reports = find(&mut fs, "Moved").unwrap().id;
        fs.remove(note).unwrap();
        fs.remove(file).unwrap();
        assert_eq!(fs.directory_empty(reports), Ok(true));
        fs.remove(reports).unwrap();
        let mut fs = checked(fs);
        assert!(find(&mut fs, "Moved").is_none());
        assert_eq!(fs.count(), 4);
    }
    #[test]
    fn writable_directories_grow_and_keep_entry_ids() {
        let mut fs = writable(image());
        fs.create(&units("Many"), true, DIRECTORY).unwrap();
        // A file right after the directory's cluster forces a FAT chain.
        let blocker = fs.create(&units("blocker"), false, BASIC).unwrap();
        fs.replace_from(blocker, 1, BASIC, &mut &b"x"[..]).unwrap();
        let mut ids = std::vec::Vec::new();
        for i in 0..100 {
            let path = std::format!("Many\\file{i:03}.txt");
            ids.push(fs.create(&units(&path), false, BASIC).unwrap());
        }
        // The root grows too: it holds 128 entries per cluster.
        for i in 0..50 {
            let path = std::format!("root{i:02}");
            ids.push(fs.create(&units(&path), false, BASIC).unwrap());
        }
        for &id in &ids {
            assert_eq!(fs.read_at(id, 0, &mut [0; 1]), Ok(0));
        }
        let last = *ids.last().unwrap();
        fs.replace_from(last, 2, BASIC, &mut &b"ok"[..]).unwrap();
        let mut fs = checked(fs);
        let many = find(&mut fs, "Many").unwrap().id;
        let mut cursor = 0;
        let mut seen = 0;
        while let Some((_, next, _)) = fs.directory_next(Some(many), cursor).unwrap() {
            cursor = next;
            seen += 1;
        }
        assert_eq!(seen, 100);
        let entry = find(&mut fs, "root49").unwrap();
        assert_eq!(contents(&mut fs, entry.id), b"ok");
        let blocker = find(&mut fs, "blocker").unwrap().id;
        assert_eq!(contents(&mut fs, blocker), b"x");
    }
    #[test]
    fn writable_replacement_uses_fat_chains_and_refusal_changes_nothing() {
        struct Refuse;
        impl ReplacementSource for Refuse {
            fn fill(
                &mut self,
                _: usize,
                _: &mut [u8],
                _: &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
            ) -> Result<(), Error> {
                Err(Error::Range)
            }
        }
        let mut fs = writable(image());
        let mut ids = std::vec::Vec::new();
        for i in 0..20 {
            let id = fs
                .create(&units(&std::format!("f{i}")), false, BASIC)
                .unwrap();
            fs.replace_from(id, 1, BASIC, &mut &[i as u8][..]).unwrap();
            ids.push(id);
        }
        let filler = fs.create(&units("filler"), false, BASIC).unwrap();
        let rest = fs.space().1 as usize * MAX_CLUSTER;
        fs.replace_from(filler, rest, BASIC, &mut &std::vec![1; rest][..])
            .unwrap();
        assert_eq!(fs.space().1, 0);
        let full = fs.create(&units("full"), false, BASIC).unwrap();
        assert_eq!(
            fs.replace_from(full, 1, BASIC, &mut &b"x"[..]),
            Err(Error::Full)
        );
        assert!(fs.healthy());
        for &id in ids.iter().step_by(2) {
            fs.remove(id).unwrap();
        }
        let data: std::vec::Vec<u8> = (0..3 * MAX_CLUSTER as u32 - 5).map(|i| i as u8).collect();
        fs.replace_from(full, data.len(), BASIC, &mut &data[..])
            .unwrap();
        assert_eq!(contents(&mut fs, full), data);
        let free = fs.space().1;
        assert_eq!(
            fs.replace_from(full, 5000, BASIC, &mut Refuse),
            Err(Error::Range)
        );
        assert!(fs.healthy());
        assert_eq!(fs.space().1, free);
        assert_eq!(contents(&mut fs, full), data);
        let mut fs = checked(fs);
        let entry = find(&mut fs, "full").unwrap();
        assert_eq!(contents(&mut fs, entry.id), data);
        let kept = find(&mut fs, "f1").unwrap().id;
        assert_eq!(contents(&mut fs, kept), [1]);
    }
}
