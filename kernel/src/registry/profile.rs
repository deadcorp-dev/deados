//! Session-owned volatile profile. Object handles retain IDs, never slot indices.
use super::{Descriptor, GenericMapping, Key, READ, Secured, Sid, equal_units};
use deados_abi::registry::MAX_DATA;

#[derive(Clone, Copy, Debug)]
pub enum Opened<'a> {
    Machine(Key<'a>),
    User(u32),
}

impl Secured for Opened<'_> {
    fn descriptor(&self) -> Descriptor<'_> {
        match self {
            Self::Machine(k) => k.descriptor(),
            Self::User(_) => Descriptor {
                owner: Sid::LOCAL_SYSTEM,
                dacl: None,
            },
        }
    }
    fn mapping(&self) -> GenericMapping {
        match self {
            Self::Machine(k) => k.mapping(),
            Self::User(_) => GenericMapping {
                read: READ,
                write: 0x20006,
                execute: READ,
                all: 0xf003f,
            },
        }
    }
    fn valid_access(&self) -> u32 {
        match self {
            Self::Machine(k) => k.valid_access(),
            Self::User(_) => 0xf003f,
        }
    }
}

pub const ROOT: u32 = 1;
const DELETED: u32 = 1018;
const FULL: u32 = 8;
const MISSING: u32 = 2;
#[derive(Clone, Copy)]
struct Name {
    text: [u16; 255],
    len: u8,
}
impl Name {
    const EMPTY: Self = Self {
        text: [0; 255],
        len: 0,
    };
    fn from_units(s: &[u16]) -> Result<Self, u32> {
        if s.len() > 255 || s.contains(&0) {
            return Err(123);
        }
        if s.iter().any(|&u| !super::supported_unit(u)) {
            return Err(50);
        }
        let mut name = Self::EMPTY;
        name.text[..s.len()].copy_from_slice(s);
        name.len = s.len() as u8;
        Ok(name)
    }
    fn units(&self) -> &[u16] {
        &self.text[..self.len as usize]
    }
    fn matches(&self, s: &[u16]) -> bool {
        equal_units(self.units(), s, true)
    }
}

struct Node {
    parent: u32,
    id: u32,
    name: Name,
}
struct Value {
    key: u32,
    name: Name,
    kind: u32,
    size: usize,
    bytes: [u8; MAX_DATA],
}

pub struct Profile<const N: usize = 64, const V: usize = 96> {
    serial: u32,
    nodes: [Node; N],
    values: [Value; V],
}
impl<const N: usize, const V: usize> Profile<N, V> {
    pub const fn empty() -> Self {
        Self {
            serial: ROOT,
            nodes: [const {
                Node {
                    parent: 0,
                    id: 0,
                    name: Name::EMPTY,
                }
            }; N],
            values: [const {
                Value {
                    key: 0,
                    name: Name::EMPTY,
                    kind: 0,
                    size: 0,
                    bytes: [0; MAX_DATA],
                }
            }; V],
        }
    }
    fn check(&self, id: u32) -> Result<(), u32> {
        if id == ROOT || id != 0 && self.nodes.iter().any(|n| n.id == id) {
            Ok(())
        } else {
            Err(DELETED)
        }
    }
    pub fn checkpoint(&self) -> u32 {
        self.serial
    }
    /// The caller serializes open, handle publication and rollback. New nodes
    /// have no values or exposed handles until publication succeeds.
    pub fn rollback(&mut self, mark: u32) {
        for n in &mut self.nodes {
            if n.id > mark {
                n.id = 0;
            }
        }
    }
    pub fn open(&mut self, mut parent: u32, path: &[u16], create: bool) -> Result<u32, u32> {
        self.check(parent)?;
        if path.is_empty() {
            return Ok(parent);
        }
        let mark = self.serial;
        let result = (|| {
            for part in path.split(|&u| u == 92) {
                if part.is_empty() {
                    return Err(123);
                }
                let name = Name::from_units(part)?;
                if let Some(node) = self
                    .nodes
                    .iter()
                    .find(|n| n.id != 0 && n.parent == parent && n.name.matches(part))
                {
                    parent = node.id;
                    continue;
                }
                if !create {
                    return Err(MISSING);
                }
                let node = self.nodes.iter_mut().find(|n| n.id == 0).ok_or(FULL)?;
                self.serial = self.serial.checked_add(1).ok_or(FULL)?;
                *node = Node {
                    parent,
                    id: self.serial,
                    name,
                };
                parent = self.serial;
            }
            Ok(parent)
        })();
        if result.is_err() {
            self.rollback(mark)
        }
        result
    }
    pub fn subkey(&self, id: u32, index: usize) -> Result<&[u16], u32> {
        self.check(id)?;
        self.nodes
            .iter()
            .filter(|n| n.id != 0 && n.parent == id)
            .nth(index)
            .map(|n| n.name.units())
            .ok_or(259)
    }
    pub fn delete(&mut self, id: u32) -> Result<(), u32> {
        self.check(id)?;
        if id == ROOT || self.nodes.iter().any(|n| n.id != 0 && n.parent == id) {
            return Err(5);
        }
        for v in &mut self.values {
            if v.key == id {
                v.key = 0
            }
        }
        self.nodes
            .iter_mut()
            .find(|n| n.id == id)
            .ok_or(DELETED)?
            .id = 0;
        Ok(())
    }
    fn position(&self, id: u32, name: &[u16]) -> Result<Option<usize>, u32> {
        self.check(id)?;
        Name::from_units(name)?;
        Ok(self
            .values
            .iter()
            .position(|v| v.key == id && v.name.matches(name)))
    }
    pub fn value_at(&self, id: u32, index: usize) -> Result<(&[u16], u32, &[u8]), u32> {
        self.check(id)?;
        let value = self.values.iter().filter(|v| v.key == id).nth(index).ok_or(259u32)?;
        Ok((value.name.units(), value.kind, &value.bytes[..value.size]))
    }
    pub fn query(&self, id: u32, name: &[u16]) -> Result<(u32, &[u8]), u32> {
        let value = &self.values[self.position(id, name)?.ok_or(MISSING)?];
        Ok((value.kind, &value.bytes[..value.size]))
    }
    pub fn remove(&mut self, id: u32, name: &[u16]) -> Result<(), u32> {
        let index = self.position(id, name)?.ok_or(MISSING)?;
        self.values[index].key = 0;
        Ok(())
    }
    pub fn set(&mut self, id: u32, name: &[u16], kind: u32, data: &[u8]) -> Result<(), u32> {
        if data.len() > MAX_DATA {
            return Err(234);
        }
        let i = self
            .position(id, name)?
            .or_else(|| self.values.iter().position(|v| v.key == 0))
            .ok_or(FULL)?;
        let v = &mut self.values[i];
        v.name = Name::from_units(name)?;
        v.key = id;
        v.kind = kind;
        v.bytes[..data.len()].copy_from_slice(data);
        v.size = data.len();
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deleted_key_and_reused_slots_are_distinct() {
        let mut profile = Profile::<2, 1>::empty();
        let a = profile.open(ROOT, &[65], true).unwrap();
        let b = profile.open(a, &[66], true).unwrap();
        assert_eq!(profile.delete(a), Err(5));
        assert_eq!(profile.open(ROOT, &[97, 92, 98], false), Ok(b));
        profile.set(b, &[], 3, &[1, 2]).unwrap();
        assert_eq!(profile.query(b, &[]), Ok((3, &[1, 2][..])));
        assert_eq!(profile.value_at(a, 0), Err(259));
        assert_eq!(profile.value_at(b, 0), Ok((&[][..], 3, &[1, 2][..])));
        assert_eq!(profile.value_at(b, 1), Err(259));
        assert_eq!(profile.set(a, &[], 3, &[]), Err(FULL));
        profile.delete(b).unwrap();
        let c = profile.open(a, &[66], true).unwrap();
        assert_ne!(b, c);
        assert_eq!(profile.value_at(b, 0), Err(DELETED));
        assert_eq!(profile.query(b, &[]), Err(DELETED));
        assert_eq!(profile.query(c, &[]), Err(MISSING));
        profile.set(c, &[88], 4, &[7]).unwrap();
        assert_eq!(profile.set(c, &[120], 4, &[8; MAX_DATA + 1]), Err(234));
        assert_eq!(profile.query(c, &[120]), Ok((4, &[7][..])));
        assert_eq!(profile.value_at(c, 0), Ok((&[88][..], 4, &[7][..])));
        profile.remove(c, &[120]).unwrap();
        assert_eq!(profile.value_at(c, 0), Err(259));
        assert_eq!(profile.remove(c, &[88]), Err(MISSING));
    }
    #[test]
    fn failed_creation_removes_every_new_component() {
        let mut profile = Profile::<2, 1>::empty();
        assert_eq!(profile.open(ROOT, &[65, 92, 66, 92, 67], true), Err(FULL));
        assert_eq!(profile.subkey(ROOT, 0), Err(259));
        let mark = profile.checkpoint();
        let a = profile.open(ROOT, &[65, 92, 66], true).unwrap();
        profile.rollback(mark);
        assert_eq!(profile.open(ROOT, &[65], false), Err(MISSING));
        assert_eq!(profile.open(a, &[], false), Err(DELETED));
    }
}
