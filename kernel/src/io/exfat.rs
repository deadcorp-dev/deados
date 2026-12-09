//! First exFAT mount profile: standard 512-byte sectors, single-cluster
//! root and allocation bitmap, ordinary ASCII root files with contiguous
//! extents. Refuse other layouts rather than guess at allocation ownership.
//! Microsoft exFAT specification sections 3, 5, 6 and 7.
use super::{
    Basic,
    foreign::{Entry, FILES, Format, ID_BASE, Layout, Name},
    storage::{
        Block, Error, ReplacementSource, SECTOR, StreamError, read_old_extent, stream_replacement,
    },
};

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
        for (i, dst) in output[..self.bytes()].chunks_exact_mut(SECTOR).enumerate() {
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
        device.write_sectors(lba, &input[..self.bytes()])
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
            if layout.format != Format::Exfat || layout.sectors > device.sectors() {
                return Err(Error::Unsupported);
            }
            let boot = verify_boot(&mut device, 0)?;
            let backup = verify_boot(&mut device, 12)?;
            if boot[3..106] != backup[3..106]
                || w(&boot, 104) != 0x100
                || w(&boot, 106) != 0
                || boot[109] > 3
                || boot[110] != 1
                || boot[108] != 9
                || q(&boot, 64) != 0
            {
                return Err(Error::Unsupported);
            }
            let geo = Geometry {
                sectors: layout.sectors,
                spc: 1 << boot[109],
                fat: u64::from(d(&boot, 80)),
                heap: u64::from(d(&boot, 88)),
                count: d(&boot, 92),
                root: d(&boot, 96),
            };
            if geo.count == 0
                || u64::from(geo.count).div_ceil(8) > geo.bytes() as u64
                || u64::from(geo.count + 2) * 4 > u64::from(d(&boot, 84)) * 512
                || geo.chain(&mut device, geo.root)? != u32::MAX
            {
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
                        let stream = &record[32..64];
                        let length = q(stream, 24);
                        let cluster = d(stream, 20);
                        let units = usize::from(stream[3]);
                        if w(item, 2) != checksum(record)
                            || w(item, 4) & !0x20 != 0
                            || stream[0] != 0xc0
                            || units == 0
                            || slots != 2 + units.div_ceil(15)
                            || q(stream, 8) != length
                            || length > super::foreign::CAPACITY as u64
                            || (length == 0 && (cluster != 0 || stream[1] != 1))
                            || (length != 0 && (cluster < 2 || stream[1] != 3))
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
                        let index = entries
                            .iter()
                            .position(Option::is_none)
                            .ok_or(Error::Full)?;
                        let written = unpack(d(item, 12), item[21], item[23]);
                        entries[index] = Some(File {
                            entry: Entry {
                                name,
                                id: ID_BASE | (u64::from(letter) << 48) | index as u64 + 1,
                                length: length as usize,
                                basic: Basic {
                                    times: [
                                        unpack(d(item, 8), item[20], item[22]),
                                        unpack(d(item, 16), 0, item[24]),
                                        written,
                                        written,
                                    ],
                                    attributes: 32,
                                },
                            },
                            start: i,
                            slots,
                            cluster,
                        });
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
            let (mut cluster, mut length, expected) = upcase.ok_or(Error::Corrupt)?;
            if length == 0 || length > 131072 || length & 1 != 0 {
                return Err(Error::Corrupt);
            }
            let mut sum = 0u32;
            let mut codepoint = 0u32;
            let mut skip = false;
            while length != 0 {
                claim(cluster)?;
                let mut buf = [0; MAX_CLUSTER];
                geo.read(&mut device, cluster, &mut buf)?;
                let take = length.min(geo.bytes() as u64) as usize;
                for chunk in buf[..take].chunks_exact(2) {
                    for &b in chunk {
                        sum = sum.rotate_right(1).wrapping_add(u32::from(b));
                    }
                    let unit = u16::from_le_bytes(chunk.try_into().unwrap());
                    if skip {
                        if codepoint < 128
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
                        if codepoint < 128
                            && unit != u16::from((codepoint as u8).to_ascii_uppercase())
                        {
                            return Err(Error::Unsupported);
                        }
                        codepoint += 1;
                    }
                    if codepoint > 65536 {
                        return Err(Error::Corrupt);
                    }
                }
                length -= take as u64;
                let next = geo.chain(&mut device, cluster)?;
                if length == 0 && next != u32::MAX {
                    return Err(Error::Unsupported);
                }
                cluster = next;
            }
            if sum != expected || codepoint != 65536 || skip {
                return Err(Error::Corrupt);
            }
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
            Ok(())
        }
        fn flush(&mut self) -> Result<(), Error> {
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
        Memory { bytes, fail: false }
    }
    fn name(n: &str) -> Name {
        Name::new(&n.encode_utf16().collect::<std::vec::Vec<_>>()).unwrap()
    }
    const BASIC: Basic = Basic {
        times: [134098848000000000; 4],
        attributes: 32,
    };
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
}
