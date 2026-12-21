//! ACPI 6.6 chapters 7, 19 and 20. Bounded root namespace for power
//! control. Method bodies borrow checked, immutable definition blocks.
//! Only a platform owner may validate a declared region against its memory map.
//! No interpreted instruction can choose a physical address or a port.
mod bus;
mod eval;
pub use eval::ec::EcPower;
pub use eval::smi::probe_smi;
pub use eval::thermal::Thermal;
mod lid;
pub use lid::Lid;
#[cfg(test)]
mod tests;

use crate::drivers::acpi::Physical;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Table,
    Truncated,
    Encoding,
    Duplicate,
    Limit,
    Unsupported(u8),
    Unbound([u8; 4]),
    Arity,
    Type,
    SleepStatus,
}
type Result<T> = core::result::Result<T, Error>;
type Name = [u8; 4];

/// Capture one complete definition block while the firmware owner is
/// immutable. Keep the physical reader's 256-byte transfer bound.
pub fn capture(
    memory: &impl Physical,
    address: u64,
    out: &mut [u8],
    signature: Name,
) -> Result<usize> {
    let head = out.get_mut(..36).ok_or(Error::Limit)?;
    memory.read(address, head).map_err(|_| Error::Table)?;
    let size = u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize;
    if size < 36 || head[..4] != signature || address.checked_add(size as u64).is_none() {
        return Err(Error::Table);
    }
    let bytes = out.get_mut(..size).ok_or(Error::Limit)?;
    for (i, chunk) in bytes[36..].chunks_mut(256).enumerate() {
        memory
            .read(address + 36 + (i * 256) as u64, chunk)
            .map_err(|_| Error::Table)?;
    }
    block(bytes, signature)?;
    Ok(size)
}

fn block(bytes: &[u8], signature: Name) -> Result<&[u8]> {
    if bytes.len() < 36
        || bytes[..4] != signature
        || u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize != bytes.len()
        || bytes.iter().copied().fold(0u8, u8::wrapping_add) != 0
    {
        return Err(Error::Table);
    }
    Ok(&bytes[36..])
}

/// Region-relative metadata only. Never expose a firmware physical
/// address to a method or use one to service a field request.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Field {
    pub region: Name,
    pub space: u8,
    pub flags: u8,
    pub bit: u64,
    pub width: u64,
}

struct Cursor<'a>(&'a [u8]);
impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n).ok_or(Error::Truncated)?;
        self.0 = rest;
        Ok(head)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn peek(&self) -> Result<u8> {
        self.0.first().copied().ok_or(Error::Truncated)
    }
    fn consume(&mut self, op: u8) -> bool {
        if self.0.first() == Some(&op) {
            self.0 = &self.0[1..];
            true
        } else {
            false
        }
    }
    fn length(&mut self) -> Result<usize> {
        let lead = self.byte()?;
        let n = (lead >> 6) as usize;
        if n > 0 && lead & 0x30 != 0 {
            return Err(Error::Encoding);
        }
        let mut len = usize::from(lead & if n == 0 { 63 } else { 15 });
        for i in 0..n {
            len |= usize::from(self.byte()?) << (4 + 8 * i);
        }
        Ok(len)
    }
    // Container lengths include their encoding. Field widths use
    // the same encoding but count bits without any prefix adjustment.
    fn package(&mut self) -> Result<Self> {
        let start = self.0.len();
        let length = self.length()?;
        let prefix = start - self.0.len();
        Ok(Self(self.take(
            length.checked_sub(prefix).ok_or(Error::Encoding)?,
        )?))
    }
    // All interpreted methods are root methods or use absolute paths.
    // Return the concatenated four-byte names, without the path prefix.
    fn path(&mut self) -> Result<&'a [u8]> {
        let absolute = self.consume(b'\\');
        let count = match self.peek()? {
            0 if absolute => {
                self.byte()?;
                0
            }
            b'.' => {
                self.byte()?;
                2
            }
            b'/' => {
                self.byte()?;
                let n = self.byte()?;
                if n == 0 {
                    return Err(Error::Encoding);
                }
                n as usize
            }
            _ => 1,
        };
        let path = self.take(count * 4)?;
        for seg in path.chunks_exact(4) {
            if seg[0].is_ascii_digit()
                || !seg
                    .iter()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_')
            {
                return Err(Error::Encoding);
            }
        }
        Ok(path)
    }
    fn integer(&mut self, mask: u64) -> Result<u64> {
        let n = match self.byte()? {
            0 => return Ok(0),
            1 => return Ok(1),
            255 => return Ok(mask),
            0x0a => 1,
            0x0b => 2,
            0x0c => 4,
            0x0e => 8,
            op => return Err(Error::Unsupported(op)),
        };
        let mut buf = [0; 8];
        buf[..n].copy_from_slice(self.take(n)?);
        Ok(u64::from_le_bytes(buf) & mask)
    }
    fn pair(&mut self, mask: u64, sleep: bool) -> Result<[u64; 2]> {
        let mut p = self.package()?;
        let n = p.byte()?;
        if n != 2 && !(sleep && matches!(n, 3 | 4)) {
            return Err(Error::Type);
        }
        let pair = [p.integer(mask)?, p.integer(mask)?];
        for _ in 2..n {
            p.integer(mask)?;
        }
        if !p.0.is_empty() {
            return Err(Error::Encoding);
        }
        Ok(pair)
    }
}

#[derive(Clone, Copy)]
enum Object<'a> {
    Integer,
    Package { first: usize, count: usize },
    Zone,
    LocalMutex,
    Method(u8, &'a [u8]),
    Sleep([u8; 2]),
    Region { space: u8, base: u64, bytes: u64 },
    Opaque,
}
#[derive(Clone, Copy)]
struct Entry<'a> {
    name: Name,
    object: Object<'a>,
}
const MAX: usize = 64;
const _: () = assert!(MAX <= u64::BITS as usize);
// Slots grow from opposite ends. A private hook copy includes package
// contents and an initialization bit per element, never a reference.
#[derive(Clone, Copy)]
struct State([u64; MAX], u64);
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Root,
    Supplement,
    EmbeddedController,
    Thermal,
}
pub struct Namespace<'a> {
    entries: [Entry<'a>; MAX],
    count: usize,
    first_element: usize,
    thermal: Result<Option<&'a [u8]>>,
    state: State,
    mask: u64,
    lid: Result<Option<Lid>>,
    services: Result<bus::Services<'a>>,
    fields: [&'a [u8]; 16],
}

impl<'a> Namespace<'a> {
    fn empty(revision: u8) -> Self {
        Self {
            entries: [Entry {
                name: [0; 4],
                object: Object::Opaque,
            }; MAX],
            count: 0,
            first_element: MAX,
            thermal: Ok(None),
            lid: Ok(None),
            services: Ok(bus::Services::default()),
            fields: [&[]; 16],
            state: State([0; MAX], 0),
            mask: if revision < 2 {
                u32::MAX as u64
            } else {
                u64::MAX
            },
        }
    }
    pub fn dsdt(bytes: &'a [u8]) -> Result<Self> {
        let code = block(bytes, *b"DSDT")?;
        let mut ns = Self::empty(bytes[8]);
        ns.load(Cursor(code), Scope::Root, 0)?;
        Ok(ns)
    }
    // Supplemental blocks can supply integer data, flat packages, private
    // mutexes and methods. Never publish a partial namespace on failure.
    pub fn extend(mut self, bytes: &'a [u8]) -> Result<Self> {
        self.load(Cursor(block(bytes, *b"SSDT")?), Scope::Supplement, 0)?;
        Ok(self)
    }
    fn find(&self, path: &[u8]) -> Option<usize> {
        self.entries[..self.count]
            .iter()
            .position(|e| e.name == path)
    }
    fn insert(&mut self, path: &[u8], object: Object<'a>) -> Result<usize> {
        let name = path.try_into().map_err(|_| Error::Encoding)?;
        if self.find(path).is_some() {
            return Err(Error::Duplicate);
        }
        let i = self.count;
        if i >= self.first_element {
            return Err(Error::Limit);
        }
        self.entries[i] = Entry { name, object };
        self.count += 1;
        Ok(i)
    }
    fn integers(&mut self, name: &[u8], mut body: Cursor<'_>) -> Result<()> {
        let count = usize::from(body.byte()?);
        let first = self.first_element.checked_sub(count).ok_or(Error::Limit)?;
        if count == 0 || first <= self.count {
            return Err(Error::Limit);
        }
        self.insert(name, Object::Package { first, count })?;
        for slot in first..self.first_element {
            if body.0.is_empty() {
                break;
            }
            self.state.0[slot] = body.integer(self.mask)?;
            self.state.1 |= 1u64 << slot;
        }
        if !body.0.is_empty() {
            return Err(Error::Encoding);
        }
        self.first_element = first;
        Ok(())
    }

    fn load(&mut self, mut c: Cursor<'a>, scope_kind: Scope, depth: usize) -> Result<()> {
        let extra = scope_kind == Scope::Supplement;
        if depth > 8 {
            return Err(Error::Limit);
        }
        while !c.0.is_empty() {
            match c.byte()? {
                0x10 => {
                    let mut scope = c.package()?;
                    let name = scope.path()?;
                    if name.is_empty() {
                        self.load(scope, scope_kind, depth + 1)?
                    } else if extra {
                        return Err(Error::Unsupported(0x10));
                    } else if name == b"_TZ_" && scope_kind == Scope::Root {
                        self.thermal = match self.thermal {
                            Ok(None) => Ok(Some(scope.0)),
                            _ => Err(Error::Duplicate),
                        };
                    } else if name == b"_SB_" && scope_kind == Scope::Root {
                        self.system_bus(scope);
                    }
                }
                0x14 => {
                    let mut body = c.package()?;
                    let path = body.path()?;
                    let flags = body.byte()?;
                    if scope_kind == Scope::Thermal
                        && !matches!(
                            path,
                            b"RETD" | b"INTM" | b"ECTI" | b"OTHI" | b"NTHS" | b"GFRM"
                        )
                    {
                        continue;
                    }
                    if scope_kind == Scope::EmbeddedController
                        && !matches!(
                            path,
                            b"GACS" | b"UPAD" | b"GBAP" | b"PWUP" | b"BTDR" | b"ITLB"
                        )
                    {
                        continue;
                    }
                    if path.len() == 4 {
                        self.insert(path, Object::Method(flags, body.0))?;
                    } else if extra || path.is_empty() {
                        return Err(Error::Encoding);
                    }
                }
                0x08 => {
                    let path = c.path()?;
                    match c.peek()? {
                        0x12 if matches!(path, b"_S3_" | b"_S5_") && !extra => {
                            c.byte()?;
                            let [a, b] = c.pair(self.mask, true)?;
                            if a > 7 || b > 7 {
                                return Err(Error::Type);
                            }
                            self.insert(path, Object::Sleep([a as u8, b as u8]))?;
                        }
                        0x12 if (extra && !matches!(path, b"_S3_" | b"_S5_"))
                            || (scope_kind == Scope::Thermal
                                && matches!(path, b"LARE" | b"LARP" | b"CUZO" | b"LATR")) =>
                        {
                            c.byte()?;
                            self.integers(path, c.package()?)?;
                        }
                        0x11..=0x13 if !extra => {
                            c.byte()?;
                            c.package()?;
                            self.insert(path, Object::Opaque)?;
                        }
                        0x0d if !extra => {
                            let len = c.0.iter().position(|b| *b == 0).ok_or(Error::Truncated)?;
                            c.take(len + 1)?;
                            self.insert(path, Object::Opaque)?;
                        }
                        _ => {
                            let value = c.integer(self.mask)?;
                            let i = self.insert(path, Object::Integer)?;
                            self.state.0[i] = value;
                        }
                    }
                }
                0x5b => match c.byte()? {
                    0x01 if extra => {
                        let name = c.path()?;
                        if name == b"_GL_" || c.byte()? != 0 {
                            return Err(Error::Type);
                        }
                        self.insert(name, Object::LocalMutex)?;
                    }
                    _ if extra => return Err(Error::Unsupported(0x5b)),
                    0x01 => {
                        let name = c.path()?;
                        c.byte()?;
                        self.insert(name, Object::Opaque)?;
                    }
                    0x80 => {
                        let name = c.path()?;
                        let space = c.byte()?;
                        let base = c.integer(self.mask)?;
                        let bytes = c.integer(self.mask)?;
                        base.checked_add(bytes).ok_or(Error::Encoding)?;
                        self.insert(name, Object::Region { space, base, bytes })?;
                    }
                    0x81 => {
                        let body = c.package()?;
                        if body.0.is_empty() {
                            return Err(Error::Encoding);
                        }
                        *self
                            .fields
                            .iter_mut()
                            .find(|f| f.is_empty())
                            .ok_or(Error::Limit)? = body.0;
                    }
                    0x85 if scope_kind == Scope::Thermal => {
                        let mut zone = c.package()?;
                        self.insert(zone.path()?, Object::Zone)?;
                    }
                    0x82..=0x87 => {
                        c.package()?;
                    }
                    op => return Err(Error::Unsupported(op)),
                },
                0xa3 => (),
                op => return Err(Error::Unsupported(op)),
            }
        }
        Ok(())
    }
    /// Resolve a root FieldUnit in a constant OperationRegion. Reject
    /// dynamic access changes, ambiguous names and out-of-range fields.
    pub fn field(&self, name: Name) -> Result<Option<Field>> {
        let mut found = None;
        for &body in self.fields.iter().take_while(|b| !b.is_empty()) {
            let mut list = Cursor(body);
            let reg = list.path()?;
            let entry = self.entries[self.find(reg).ok_or(Error::Encoding)?];
            let Object::Region { space, bytes, .. } = entry.object else {
                return Err(Error::Type);
            };
            let flags = list.byte()?;
            if flags & 0x80 != 0 || flags & 15 > 5 || flags & 0x60 == 0x60 {
                return Err(Error::Encoding);
            }
            let mut bit = 0u64;
            while !list.0.is_empty() {
                let named = if list.consume(0) {
                    false
                } else {
                    if !matches!(list.peek()?, b'A'..=b'Z' | b'_') {
                        return Err(Error::Unsupported(list.peek()?));
                    }
                    list.path()? == name
                };
                let width = list.length()? as u64;
                let end = bit.checked_add(width).ok_or(Error::Encoding)?;
                if width == 0 || end > bytes.checked_mul(8).ok_or(Error::Encoding)? {
                    return Err(Error::Encoding);
                }
                if named {
                    if found.is_some() || self.find(&name).is_some() {
                        return Err(Error::Duplicate);
                    }
                    found = Some(Field {
                        region: entry.name,
                        space,
                        flags,
                        bit,
                        width,
                    });
                }
                bit = end;
            }
        }
        Ok(found)
    }
    pub fn lid(&self) -> Result<Option<Lid>> {
        self.lid
    }
    pub fn sleep_types(&self, state: u8) -> Option<[u8; 2]> {
        let key = match state {
            3 => b"_S3_",
            5 => b"_S5_",
            _ => return None,
        };
        match self.entries[self.find(key)?].object {
            Object::Sleep(v) => Some(v),
            _ => None,
        }
    }
    pub fn methods(&self) -> (bool, bool) {
        let method = |name: &[u8]| {
            self.find(name)
                .is_some_and(|i| matches!(self.entries[i].object, Object::Method(..)))
        };
        (method(b"_PTS"), method(b"_WAK"))
    }
}
