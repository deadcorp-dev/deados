//! Firmware-independent DeadBoot loader. No allocator or firmware pointers.
#![no_std]
#![forbid(unsafe_code)]

#[cfg(test)]
extern crate std;
#[cfg(test)]
mod tests;

use deados_bootinfo::{BootInfo, Framebuffer, Region};
pub mod video;
pub type Result<T> = core::result::Result<T, &'static str>;
pub const PAGE: usize = 4096;
pub const LARGE: usize = 2 << 20;
pub const BASE: usize = 1 << 20;
pub const INFO: usize = 256 << 10;
const IMAGE: usize = 0xffff_ffff_8000_0000;
const TABLES: usize = 8 * PAGE;

fn part(data: &[u8], at: usize, n: usize) -> Result<&[u8]> {
    data.get(at..)
        .and_then(|b| b.get(..n))
        .ok_or("truncated image")
}
fn word(data: &[u8], at: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(part(data, at, 4)?.try_into().unwrap()) as usize)
}
fn quad(data: &[u8], at: usize) -> Result<usize> {
    Ok(u64::from_le_bytes(part(data, at, 8)?.try_into().unwrap()) as usize)
}
fn aligned(n: usize) -> Result<usize> {
    n.checked_next_multiple_of(PAGE).ok_or("alignment overflow")
}
/// Find the first 2 MiB step from the requested address that fits in BIOS
/// RAM. Scan bounded candidates so an overlapping reservation cannot hide in
/// a larger usable record. Callers advance the floor past each allocation.
pub fn bios_range(map: &[Region], floor: usize, len: usize) -> Result<usize> {
    let bad = "insufficient contiguous RAM";
    if floor < BASE
        || len == 0
        || floor % PAGE != 0
        || map.iter().any(|r| r.base.checked_add(r.length).is_none())
    {
        return Err(bad);
    }
    let limit = (1usize << 32).checked_sub(len).ok_or(bad)?;
    (floor..=limit)
        .step_by(LARGE)
        .find(|&at| {
            let start = at as u64;
            let end = (at + len) as u64;
            map.iter()
                .any(|r| r.usable() && r.base <= start && r.end() >= end)
                && !map.iter().any(|r| !r.usable() && r.overlaps(start, end))
        })
        .ok_or(bad)
}

pub fn package_size(header: &[u8]) -> Result<usize> {
    if part(header, 0, 8)? != b"DBPK0001" {
        return Err("unknown boot package");
    }
    let size = word(header, 8)?;
    if size < 2 * PAGE || size % PAGE != 0 {
        return Err("invalid package size");
    }
    Ok(size)
}

pub struct Package<'a> {
    pub kernel: Kernel<'a>,
    pub default: &'a str,
    pub timeout: usize,
    modules: &'a [u8],
    count: usize,
}
impl<'a> Package<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        if package_size(data)? != data.len() {
            return Err("package length mismatch");
        }
        let n = word(data, 12)?;
        let count = word(data, 16)?;
        let timeout = word(data, 20)?;
        let args = &data[24..PAGE];
        let end = args
            .iter()
            .position(|&x| x == 0)
            .ok_or("unterminated options")?;
        if count == 0 || count > 8192 || timeout > 60 || end > 512 {
            return Err("bad package header");
        }
        let default = core::str::from_utf8(&args[..end]).map_err(|_| "invalid options")?;
        let kernel = Kernel::parse(part(data, PAGE, n)?)?;
        Ok(Self {
            kernel,
            default,
            timeout,
            modules: &data[PAGE + aligned(n)?..],
            count,
        })
    }

    /// Data stay in the page-aligned package. The kernel reserves exactly the
    /// donated ranges and can reclaim the loader, manifest and original ELF.
    pub fn modules(&self, out: &mut Handoff, physical: usize) -> Result<()> {
        let mut rest = self.modules;
        let mut base = physical
            .checked_add(PAGE + aligned(self.kernel.elf.len())?)
            .ok_or("package address")?;
        if base % PAGE != 0 {
            return Err("unaligned package");
        }
        for _ in 0..self.count {
            let len = word(rest, 0)?;
            let n = word(rest, 4)?;
            if n == 0 || n > PAGE - 8 || len == 0 {
                return Err("invalid module length");
            }
            let name = part(rest, 8, n)?;
            if name.contains(&0) || core::str::from_utf8(name).is_err() {
                return Err("invalid module name");
            }
            base = base.checked_add(PAGE).ok_or("module address")?;
            let end = base
                .checked_add(len)
                .filter(|&x| x <= u32::MAX as usize)
                .ok_or("module above 4 GiB")?;
            let record = out.tag(3, 8 + n + 1)?;
            record[..4].copy_from_slice(&(base as u32).to_le_bytes());
            record[4..8].copy_from_slice(&(end as u32).to_le_bytes());
            record[8..8 + n].copy_from_slice(name);
            let rounded = aligned(len)?;
            rest = rest.get(PAGE + rounded..).ok_or("truncated module")?;
            base += rounded;
        }
        if !rest.is_empty() {
            return Err("trailing module bytes");
        }
        Ok(())
    }
}

pub struct Kernel<'a> {
    elf: &'a [u8],
    headers: &'a [u8],
    pub size: usize,
    entry: usize,
    root: usize,
    mmio: usize,
}
pub struct Launch {
    pub entry: usize,
    pub root: usize,
    pub slide: usize,
}

impl<'a> Kernel<'a> {
    pub fn parse(elf: &'a [u8]) -> Result<Self> {
        if part(elf, 0, 7)? != b"\x7fELF\x02\x01\x01"
            || word(elf, 16)? != 0x003e0002
            || word(elf, 20)? != 1
            || word(elf, 52)? != 0x00380040
        {
            return Err("expected AMD64 ELF executable");
        }
        let count = word(elf, 56)? & 0xffff;
        if !(1..=64).contains(&count) {
            return Err("invalid program header count");
        }
        let headers = part(elf, quad(elf, 32)?, count * 56)?;
        let mut end = BASE;
        let mut desc = None;
        for h in headers.chunks_exact(56) {
            if word(h, 0)? != 1 {
                continue;
            }
            let addr = quad(h, 24)?;
            let vaddr = quad(h, 16)?;
            let mem = quad(h, 40)?;
            let len = quad(h, 32)?;
            let align = quad(h, 48)?;
            if align > 1 && (!align.is_power_of_two() || vaddr % align != quad(h, 8)? % align) {
                return Err("invalid segment alignment");
            }
            if addr < end
                || len > mem
                || mem == 0
                || addr >= 1 << 30
                || (vaddr != addr && vaddr != IMAGE + addr)
            {
                return Err("bad ELF mapping");
            }
            end = addr
                .checked_add(mem)
                .filter(|&v| v <= 1 << 30)
                .ok_or("kernel extent")?;
            let src = part(elf, quad(h, 8)?, len)?;
            if addr == BASE
                && vaddr == BASE
                && word(h, 4)? & 1 != 0
                && part(src, 0, 8)? == b"DEADK001"
            {
                let entry = quad(src, 8)?;
                if !(BASE + 32..BASE + len).contains(&entry) {
                    return Err("bad native entry");
                }
                desc = Some((entry, quad(src, 16)?, quad(src, 24)?));
            }
        }
        let (entry, root, mmio) = desc.ok_or("no DeadBoot kernel descriptor")?;
        let in_bss = |addr: usize, len: usize| {
            addr % PAGE == 0
                && headers.chunks_exact(56).any(|h| {
                    if word(h, 0) != Ok(1) || word(h, 4).unwrap() & 2 == 0 {
                        return false;
                    }
                    let p = quad(h, 24).unwrap();
                    addr >= p + quad(h, 32).unwrap()
                        && addr
                            .checked_add(len)
                            .is_some_and(|e| e <= p + quad(h, 40).unwrap())
                })
        };
        if !in_bss(root, TABLES) || !in_bss(mmio, PAGE) || (mmio >= root && mmio < root + TABLES) {
            return Err("invalid bootstrap tables");
        }
        Ok(Self {
            elf,
            headers,
            size: aligned(end - BASE)?,
            entry,
            root,
            mmio,
        })
    }

    pub fn load(&self, memory: &mut [u8], address: usize) -> Result<Launch> {
        let slide = address.checked_sub(BASE).ok_or("kernel placement")?;
        if slide % LARGE != 0 || address.checked_add(self.size).is_none_or(|x| x > 1 << 32) {
            return Err("invalid load address");
        }
        let memory = memory.get_mut(..self.size).ok_or("kernel allocation")?;
        memory.fill(0);
        for h in self.headers.chunks_exact(56) {
            if word(h, 0)? == 1 {
                let start = quad(h, 24)? - BASE;
                let src = part(self.elf, quad(h, 8)?, quad(h, 32)?)?;
                memory[start..start + src.len()].copy_from_slice(src);
            }
        }
        let root = self.root + slide;
        let tables = &mut memory[self.root - BASE..self.root - BASE + TABLES];
        let mut set = |page: usize, index: usize, value: usize| {
            let at = page * PAGE + index * 8;
            tables[at..at + 8].copy_from_slice(&value.to_le_bytes());
        };
        // Same permanent supervisor links as the kernel's page-table owner.
        // Page 7 backs the image independently of the direct physical window.
        let nx = 1usize << 63;
        set(0, 0, (root + PAGE) | 3);
        set(0, 256, (root + PAGE) | nx | 3);
        set(0, 509, (self.mmio + slide) | nx | 3);
        set(0, 511, (root + 2 * PAGE) | 3);
        set(2, 510, (root + 7 * PAGE) | 3);
        for i in 0..4 {
            set(1, i, (root + (3 + i) * PAGE) | 3)
        }
        for i in 0..2048 {
            set(3 + i / 512, i % 512, (i * LARGE) | 0x83)
        }
        for i in 0..(BASE + self.size).div_ceil(LARGE) {
            set(7, i, (slide + i * LARGE) | 0x83)
        }
        Ok(Launch {
            entry: self.entry + slide,
            root,
            slide,
        })
    }
}

pub struct Handoff<'a> {
    buf: &'a mut [u8],
    used: usize,
}
impl<'a> Handoff<'a> {
    pub fn new(
        buf: &'a mut [u8],
        command: &str,
        frame: Framebuffer,
        firmware: deados_bootinfo::Firmware,
        rsdp: Option<&[u8]>,
    ) -> Result<Self> {
        let mut out = Self { buf, used: 8 };
        if command.contains('\0') {
            return Err("bad boot command");
        }
        out.tag(1, command.len() + 1)?[..command.len()].copy_from_slice(command.as_bytes());
        out.tag(deados_bootinfo::FIRMWARE_TAG, 4)?
            .copy_from_slice(&(firmware as u32).to_le_bytes());
        let fb = out.tag(8, 30)?;
        fb[..8].copy_from_slice(&frame.address.to_le_bytes());
        fb[8..12].copy_from_slice(&frame.pitch.to_le_bytes());
        fb[12..16].copy_from_slice(&frame.width.to_le_bytes());
        fb[16..20].copy_from_slice(&frame.height.to_le_bytes());
        fb[20..].copy_from_slice(&[32, 1, 0, 0, 16, 8, 8, 8, 0, 8]);
        if frame.rgb {
            fb.swap(24, 28);
        }
        if let Some(data) = rsdp {
            if !matches!(data.len(), 20 | 36) {
                return Err("invalid RSDP length");
            }
            out.tag(if data.len() == 20 { 14 } else { 15 }, data.len())?
                .copy_from_slice(data);
        }
        Ok(out)
    }
    pub fn desktop(&mut self, (width, height): video::Size) -> Result<()> {
        let data = self.tag(deados_bootinfo::DESKTOP_TAG, 8)?;
        data[..4].copy_from_slice(&width.to_le_bytes());
        data[4..].copy_from_slice(&height.to_le_bytes());
        Ok(())
    }
    fn tag(&mut self, kind: u32, len: usize) -> Result<&mut [u8]> {
        let size = len.checked_add(8).ok_or("tag overflow")?;
        let start = self.used;
        self.used = start
            .checked_add(size)
            .and_then(|n| n.checked_next_multiple_of(8))
            .ok_or("tag extent")?;
        let tag = self.buf.get_mut(start..self.used).ok_or("handoff full")?;
        tag.fill(0);
        tag[..4].copy_from_slice(&kind.to_le_bytes());
        tag[4..8].copy_from_slice(&(size as u32).to_le_bytes());
        Ok(&mut tag[8..size])
    }

    /// Rebuild the tail when firmware invalidates a memory-map key.
    pub fn finish(&mut self, regions: impl ExactSizeIterator<Item = Region>) -> Result<usize> {
        let start = self.used;
        let length = regions
            .len()
            .checked_mul(24)
            .and_then(|n| n.checked_add(8))
            .ok_or("map size")?;
        let map = self.tag(6, length)?;
        map[..4].copy_from_slice(&24u32.to_le_bytes());
        for (r, entry) in regions.zip(map[8..].chunks_exact_mut(24)) {
            entry[..8].copy_from_slice(&r.base.to_le_bytes());
            entry[8..16].copy_from_slice(&r.length.to_le_bytes());
            entry[16..20].copy_from_slice(&r.kind.to_le_bytes());
        }
        self.tag(0, 0)?;
        let n = self.used;
        self.buf[..4].copy_from_slice(&(n as u32).to_le_bytes());
        self.buf[4..8].copy_from_slice(&deados_bootinfo::VERSION.to_le_bytes());
        self.used = start;
        BootInfo::native(&self.buf[..n]).map_err(|_| "invalid boot handoff")?;
        Ok(n)
    }
}
