//! Registry owns mounted hive identity and key views. Native buffer capture,
//! handle grants and publication remain with syscall and object owners.
pub mod hive;
pub mod query;
pub mod profile;
use crate::{
    objects::Secured,
    security::{Descriptor, GenericMapping, Sid},
};
use core::sync::atomic::{AtomicU64, Ordering};
use hive::{FileValue, Hive, Key as HiveKey, Name};
static NEXT_DOMAIN: AtomicU64 = AtomicU64::new(1);
pub const READ: u32 = 0x20019;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Hive(hive::Error),
    Name,
    NotFound,
    PathNotFound,
    Unsupported,
    Capacity,
}
impl Error {
    pub fn status(self) -> u32 {
        match self {
            Self::Name => 0xc0000033,
            Self::NotFound => 0xc0000034,
            Self::PathNotFound => 0xc000003a,
            Self::Unsupported => 0xc00000bb,
            Self::Capacity => 0xc000009a,
            Self::Hive(_) => 0xc000014c,
        }
    }
}
impl From<hive::Error> for Error {
    fn from(error: hive::Error) -> Self {
        Self::Hive(error)
    }
}
#[derive(Clone, Copy, Debug)]
struct Mount<'a> {
    name: &'a [u16],
    hive: Hive<'a>,
}
#[derive(Debug)]
pub struct Registry<'a, const N: usize> {
    domain: u64,
    mounts: [Option<Mount<'a>>; N],
}
/// A checked key retains immutable storage for its entire handle lifetime.
#[derive(Clone, Copy, Debug)]
pub struct Key<'a> {
    domain: u64,
    mount: usize,
    view: HiveKey<'a>,
}
impl<'a> Key<'a> {
    pub fn view(&self) -> HiveKey<'a> {
        self.view
    }
    pub fn value(&self, name: &[u16], insensitive: bool) -> Result<FileValue<'a>, Error> {
        admit(name, insensitive)?;
        for value in self.view.file_values()? {
            let value = value?;
            if equal(value.name(), name, insensitive) {
                return Ok(value);
            }
        }
        Err(Error::NotFound)
    }
}
impl Secured for Key<'_> {
    fn descriptor(&self) -> Descriptor<'_> {
        Descriptor {
            owner: Sid::LOCAL_SYSTEM,
            dacl: None,
        }
    }
    fn mapping(&self) -> GenericMapping {
        GenericMapping {
            read: READ,
            write: 0x20006,
            execute: READ,
            all: 0xf003f,
        }
    }
    fn valid_access(&self) -> u32 {
        READ
    }
}
fn fold(value: u16) -> u16 {
    if (97..=122).contains(&value) {
        value - 32
    } else {
        value
    }
}
// Compressed hive names can contain uncased Latin-1 symbols. Compare
// them literally. Cased letters outside ASCII still require NLS tables.
fn supported_unit(unit: u16) -> bool {
    matches!(unit, 0..=0xa9 | 0xab..=0xb4 | 0xb6..=0xb9 | 0xbb..=0xbf | 0xd7 | 0xf7)
}
fn admit(name: &[u16], insensitive: bool) -> Result<(), Error> {
    if name.len() > 512 || name.contains(&0) {
        return Err(Error::Name);
    }
    if insensitive && name.iter().any(|&u| !supported_unit(u)) {
        return Err(Error::Unsupported);
    }
    Ok(())
}
fn equal(name: Name<'_>, requested: &[u16], insensitive: bool) -> bool {
    name.len() == requested.len()
        && name
            .units()
            .zip(requested)
            .all(|(a, b)| a == *b || (insensitive && fold(a) == fold(*b)))
}
fn equal_units(a: &[u16], b: &[u16], insensitive: bool) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a == b || (insensitive && fold(*a) == fold(*b)))
}
impl<'a, const N: usize> Registry<'a, N> {
    pub fn new() -> Result<Self, Error> {
        let mut current = NEXT_DOMAIN.load(Ordering::Relaxed);
        let domain = loop {
            let next = current.checked_add(1).ok_or(Error::Capacity)?;
            match NEXT_DOMAIN.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break current,
                Err(actual) => current = actual,
            }
        };
        Ok(Self {
            domain,
            mounts: [None; N],
        })
    }
    pub fn mount(&mut self, name: &'a [u16], bytes: &'a [u8]) -> Result<(), Error> {
        admit(name, true)?;
        if name.first() != Some(&92)
            || name.last() == Some(&92)
            || name.windows(2).any(|p| p == [92, 92])
        {
            return Err(Error::Name);
        }
        if self
            .mounts
            .iter()
            .flatten()
            .any(|m| equal_units(m.name, name, true))
        {
            return Err(Error::Name);
        }
        let hive = Hive::parse(bytes)?;
        hive.root()?;
        let slot = self
            .mounts
            .iter_mut()
            .find(|m| m.is_none())
            .ok_or(Error::Capacity)?;
        *slot = Some(Mount { name, hive });
        Ok(())
    }
    pub fn open(
        &self,
        root: Option<Key<'a>>,
        path: &[u16],
        insensitive: bool,
    ) -> Result<Key<'a>, Error> {
        admit(path, insensitive)?;
        let (mut key, remaining) = if let Some(root) = root {
            if root.domain != self.domain {
                return Err(Error::NotFound);
            }
            if path.first() == Some(&92) {
                return Err(Error::Name);
            }
            let mount = self
                .mounts
                .get(root.mount)
                .and_then(|m| *m)
                .ok_or(Error::NotFound)?;
            // A foreign registry's key must not gain this registry's mount identity.
            if mount.hive.bytes().as_ptr() != root.view.hive_bytes().as_ptr() {
                return Err(Error::NotFound);
            }
            (root, path)
        } else {
            if path.first() != Some(&92) {
                return Err(Error::Name);
            }
            let (index, mount) = self
                .mounts
                .iter()
                .enumerate()
                .filter_map(|(i, m)| m.map(|m| (i, m)))
                .filter(|(_, m)| {
                    path.len() >= m.name.len()
                        && equal_units(&path[..m.name.len()], m.name, insensitive)
                        && (path.len() == m.name.len() || path[m.name.len()] == 92)
                })
                .max_by_key(|(_, m)| m.name.len())
                .ok_or(Error::PathNotFound)?;
            (
                Key {
                    domain: self.domain,
                    mount: index,
                    view: mount.hive.root()?,
                },
                &path[mount.name.len()..],
            )
        };
        let remaining = if root.is_none() && remaining.first() == Some(&92) {
            &remaining[1..]
        } else {
            remaining
        };
        if remaining.is_empty() {
            return Ok(key);
        }
        for part in remaining.split(|u| *u == 92) {
            if part.is_empty() {
                return Err(Error::Name);
            }
            let mut found = None;
            for child in key.view.subkeys()? {
                let child = child?;
                if equal(child.name(), part, insensitive) {
                    found = Some(child);
                    break;
                }
            }
            key.view = found.ok_or(Error::NotFound)?;
        }
        Ok(key)
    }
    pub fn full_name(&self, key: Key<'a>, output: &mut [u16]) -> Result<usize, Error> {
        if key.domain != self.domain {
            return Err(Error::NotFound);
        }
        let mount = self.mounts[key.mount].ok_or(Error::NotFound)?;
        let root = mount.hive.header().root_cell;
        let mut chain = [None; 64];
        let mut depth = 0;
        let mut cursor = key.view;
        while cursor.cell() != root {
            if depth == chain.len()
                || chain[..depth]
                    .iter()
                    .flatten()
                    .any(|k: &HiveKey<'_>| k.cell() == cursor.cell())
            {
                return Err(Error::Capacity);
            }
            chain[depth] = Some(cursor);
            depth += 1;
            cursor = mount
                .hive
                .key(cursor.parent_cell().ok_or(Error::NotFound)?)?;
        }
        let needed = mount.name.len()
            + chain[..depth]
                .iter()
                .flatten()
                .map(|k| 1 + k.name().len())
                .sum::<usize>();
        if output.len() < needed {
            return Err(Error::Capacity);
        }
        output[..mount.name.len()].copy_from_slice(mount.name);
        let mut at = mount.name.len();
        for key in chain[..depth].iter().rev().flatten() {
            output[at] = 92;
            at += 1;
            at += key.name().copy_to(&mut output[at..])?;
        }
        Ok(at)
    }
}
