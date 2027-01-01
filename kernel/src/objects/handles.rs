use super::{Error, ObjectStore, Reference};
use crate::security::{Descriptor, GenericMapping, Label, Token, check_labeled_access};
pub trait Secured {
    fn descriptor(&self) -> Descriptor<'_>;
    fn mapping(&self) -> GenericMapping;
    fn valid_access(&self) -> u32;
    fn write_level(&self)->u32{0x2000}
    fn no_read_up(&self) -> bool {
        false
    }
}
/// Bits of an access mask that no object type defines.
const RESERVED_ACCESS: u32 = 0x0ce0_0000;

/// Rights that a duplicate asks for. As in Windows, rights that the object's
/// type does not define are left out and reserved bits are refused.
pub fn duplicate_access<T: Secured>(object: &T, desired: u32) -> Result<u32, Error> {
    let mapping = object.mapping();
    let desired = mapping.map(desired);
    if desired & RESERVED_ACCESS != 0 {
        return Err(Error::AccessDenied);
    }
    Ok(desired & (mapping.all | object.valid_access() | 0x0100_0000))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Handle(u32);
impl Handle {
    pub fn from_raw(value: u32) -> Self {
        Self(value)
    }
    pub fn raw(self) -> u32 {
        self.0
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HandleFlags {
    pub inherit: bool,
    pub protect_close: bool,
}
#[derive(Debug)]
struct Entry {
    reference: Reference,
    access: u32,
    flags: HandleFlags,
}
#[derive(Debug)]
pub struct HandleTable<const N: usize> {
    len: usize,
    first_free: usize,
    entries: [Option<Entry>; N],
}
impl<const N: usize> Default for HandleTable<N> {
    fn default() -> Self {
        Self::new()
    }
}
impl<const N: usize> HandleTable<N> {
    pub fn new() -> Self {
        assert!(N < (u32::MAX as usize) / 4);
        Self {
            entries: core::array::from_fn(|_| None),
            len: 0,
            first_free: 0,
        }
    }
    #[inline]
    fn slot(&self, handle: Handle) -> Result<usize, Error> {
        if handle.0 == 0 || handle.0 & 3 != 0 {
            return Err(Error::InvalidHandle);
        }
        let index = (handle.0 / 4 - 1) as usize;
        if self.entries.get(index).is_none_or(|v| v.is_none()) {
            return Err(Error::InvalidHandle);
        }
        Ok(index)
    }
    #[inline]
    fn entry(&self, handle: Handle) -> Result<&Entry, Error> {
        if handle.0 == 0 || handle.0 & 3 != 0 {
            return Err(Error::InvalidHandle);
        }
        let index = (handle.0 / 4 - 1) as usize;
        self.entries
            .get(index)
            .and_then(|v| v.as_ref())
            .ok_or(Error::InvalidHandle)
    }
    #[inline]
    fn entry_mut(&mut self, handle: Handle) -> Result<&mut Entry, Error> {
        if handle.0 == 0 || handle.0 & 3 != 0 {
            return Err(Error::InvalidHandle);
        }
        let index = (handle.0 / 4 - 1) as usize;
        self.entries
            .get_mut(index)
            .and_then(|v| v.as_mut())
            .ok_or(Error::InvalidHandle)
    }
    #[inline]
    fn vacant(&self) -> Result<usize, Error> {
        if self.len == N {
            return Err(Error::Capacity);
        }
        let start = self.first_free;
        if start < N && self.entries[start].is_none() {
            return Ok(start);
        }
        self.entries[start..]
            .iter()
            .position(|v| v.is_none())
            .map(|off| start + off)
            .ok_or(Error::Capacity)
    }
    #[inline]
    fn insert_vacant(&mut self, index: usize, entry: Entry) {
        self.entries[index] = Some(entry);
        self.len += 1;
        self.first_free = index + 1;
    }
    pub fn open<T: Secured, const O: usize, const G: usize>(
        &mut self,
        objects: &mut ObjectStore<T, O>,
        reference: &Reference,
        subject: &Token<G>,
        desired: u32,
        flags: HandleFlags,
    ) -> Result<Handle, Error> {
        let index = self.vacant()?;
        let object = objects.inspect(reference)?;
        let grant = check_labeled_access(
            subject,
            object.descriptor(),
            desired,
            object.mapping(),
            object.valid_access(),
            Label {
                level: object.write_level(),
                no_read_up: object.no_read_up(),
            },
        )
        .map_err(Error::Security)?;
        let reference = objects.retain(reference)?;
        self.insert_vacant(
            index,
            Entry {
                reference,
                access: grant.mask(),
                flags,
            },
        );
        Ok(Handle((index as u32 + 1) * 4))
    }
    /// Install the creator's initial handle to a newly constructed object.
    /// Only for creation paths that grant full access by contract. Subsequent
    /// opens must independently evaluate the published security descriptor.
    pub fn publish_created<T: Secured, const O: usize>(
        &mut self,
        objects: &mut ObjectStore<T, O>,
        reference: &Reference,
    ) -> Result<Handle, Error> {
        let access = objects.inspect(reference)?.valid_access();
        self.publish(objects, reference, access, HandleFlags::default())
    }
    /// Install a handle whose access the caller already holds, as when a
    /// process duplicates the pseudo handle to itself.
    pub fn publish<T, const O: usize>(
        &mut self,
        objects: &mut ObjectStore<T, O>,
        reference: &Reference,
        access: u32,
        flags: HandleFlags,
    ) -> Result<Handle, Error> {
        let index = self.vacant()?;
        let reference = objects.retain(reference)?;
        self.insert_vacant(
            index,
            Entry {
                reference,
                access,
                flags,
            },
        );
        Ok(Handle((index as u32 + 1) * 4))
    }
    pub fn reference(&self, handle: Handle, required: u32) -> Result<&Reference, Error> {
        let entry = self.entry(handle)?;
        if required & !entry.access != 0 {
            return Err(Error::AccessDenied);
        }
        Ok(&entry.reference)
    }
    pub fn count_references(&self, reference: &Reference) -> u32 {
        if self.len == 0 {
            return 0;
        }
        self.entries.iter().flatten().filter(|e| &e.reference == reference).count() as u32
    }
    pub fn granted_access(&self, handle: Handle) -> Result<u32, Error> {
        Ok(self.entry(handle)?.access)
    }
    pub fn set_flags(&mut self, handle: Handle, flags: HandleFlags) -> Result<(), Error> {
        self.entry_mut(handle)?.flags = flags;
        Ok(())
    }
    pub fn flags(&self, handle: Handle) -> Result<HandleFlags, Error> {
        Ok(self.entry(handle)?.flags)
    }

    pub fn inheritable(&self) -> impl Iterator<Item = Handle> + '_ {
        self.entries.iter().enumerate().filter_map(|(slot, entry)| {
            entry.as_ref()?.flags.inherit.then_some(Handle((slot as u32 + 1) * 4))
        })
    }

    fn duplicate_entry<T, const O: usize>(
        source: &Entry,
        objects: &mut ObjectStore<T, O>,
        desired: u32,
        flags: HandleFlags,
    ) -> Result<Entry, Error> {
        Ok(Entry {
            reference: objects.retain(&source.reference)?,
            access: desired,
            flags,
        })
    }

    /// Retain the same object at the parent's numeric handle, with its exact grant.
    pub fn inherit_into<T, const O: usize>(
        &self,
        target: &mut Self,
        objects: &mut ObjectStore<T, O>,
        handle: Handle,
    ) -> Result<Handle, Error> {
        let index = self.slot(handle)?;
        let source = self.entries[index].as_ref().expect("live handle");
        if !source.flags.inherit {
            return Err(Error::AccessDenied);
        }
        if target.entries[index].is_some() {
            return Err(Error::InvalidHandle);
        }
        target.entries[index] = Some(Self::duplicate_entry(
            source,
            objects,
            source.access,
            source.flags,
        )?);
        target.len += 1;
        if index == target.first_free {
            target.first_free = index + 1;
        }
        Ok(handle)
    }

    pub fn duplicate_into<T, const O: usize, const D: usize>(
        &self,
        target: &mut HandleTable<D>,
        objects: &mut ObjectStore<T, O>,
        handle: Handle,
        desired: u32,
        flags: HandleFlags,
    ) -> Result<Handle, Error> {
        let source = self.entry(handle)?;
        if desired & !source.access != 0 {
            return Err(Error::AccessDenied);
        }
        let index = target.vacant()?;
        let entry = Self::duplicate_entry(source, objects, desired, flags)?;
        target.insert_vacant(index, entry);
        Ok(Handle((index as u32 + 1) * 4))
    }

    pub fn duplicate_within<T, const O: usize>(
        &mut self,
        objects: &mut ObjectStore<T, O>,
        handle: Handle,
        desired: u32,
        flags: HandleFlags,
        replace: bool,
    ) -> Result<Handle, Error> {
        let slot = self.slot(handle)?;
        let source = self.entries[slot].as_mut().expect("live handle");
        if desired & !source.access != 0 {
            return Err(Error::AccessDenied);
        }
        if replace && !source.flags.protect_close {
            objects.inspect(&source.reference)?;
            source.access = desired;
            source.flags = flags;
            return Ok(handle);
        }
        let index = self.vacant()?;
        let source = self.entries[slot].as_ref().expect("live handle");
        let entry = Self::duplicate_entry(source, objects, desired, flags)?;
        self.insert_vacant(index, entry);
        Ok(Handle((index as u32 + 1) * 4))
    }
    pub fn close<T, const O: usize>(
        &mut self,
        objects: &mut ObjectStore<T, O>,
        handle: Handle,
    ) -> Result<Option<T>, Error> {
        let index = self.slot(handle)?;
        let entry = self.entries[index].as_ref().expect("live handle");
        if entry.flags.protect_close {
            return Err(Error::Protected);
        }
        objects.inspect(&entry.reference)?;
        let entry = self.entries[index].take().expect("validated handle");
        match objects.release(entry.reference) {
            Ok(value) => {
                self.len -= 1;
                if index < self.first_free {
                    self.first_free = index;
                }
                Ok(value)
            }
            Err((error, reference)) => {
                self.entries[index] = Some(Entry { reference, ..entry });
                Err(error)
            }
        }
    }
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }
    #[inline]
    pub fn available(&self) -> usize {
        N - self.len
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// The open handles in ascending order, from a given one on.
    pub fn handles_from(&self, first: Handle) -> impl Iterator<Item = Handle> + '_ {
        let start = (first.raw() / 4).saturating_sub(1) as usize;
        self.entries
            .iter()
            .enumerate()
            .skip(start)
            .filter(|(_, entry)| entry.is_some())
            .map(|(slot, _)| Handle((slot as u32 + 1) * 4))
    }
    pub fn first(&self) -> Option<Handle> {
        if self.len == 0 {
            return None;
        }
        self.entries
            .iter()
            .position(|v| v.is_some())
            .map(|i| Handle((i as u32 + 1) * 4))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::security::Sid;
    #[derive(Debug, Eq, PartialEq)]
    struct Event(u32);
    impl Secured for Event {
        fn descriptor(&self) -> Descriptor<'_> {
            Descriptor {
                owner: Sid::LOCAL_SYSTEM,
                dacl: None,
            }
        }
        fn mapping(&self) -> GenericMapping {
            GenericMapping {
                read: 1,
                write: 2,
                execute: 0,
                all: 3,
            }
        }
        fn valid_access(&self) -> u32 {
            3
        }
    }
    #[test]
    fn explicit_inheritance_preserves_slots_grants_and_lifetime() {
        let mut objects = ObjectStore::<Event, 1>::new().unwrap();
        let token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let reference = objects.create(Event(42)).unwrap();
        let mut parent = HandleTable::<2>::new();
        let mut child = HandleTable::<2>::new();
        let flags = HandleFlags { inherit: true, protect_close: false };
        let excluded = parent.open(&mut objects, &reference, &token, 3, HandleFlags::default()).unwrap();
        let h = parent.open(&mut objects, &reference, &token, 1, flags).unwrap();
        assert_eq!(parent.inherit_into(&mut child, &mut objects, excluded), Err(Error::AccessDenied));
        assert_eq!(parent.inherit_into(&mut child, &mut objects, h), Ok(h));
        assert_eq!(parent.inherit_into(&mut child, &mut objects, h), Err(Error::InvalidHandle));
        assert_eq!(child.flags(h), Ok(flags));
        assert_eq!(child.reference(h, 2), Err(Error::AccessDenied));
        assert_eq!(child.reference(excluded, 0), Err(Error::InvalidHandle));
        assert_eq!(objects.release(reference).unwrap(), None);
        assert_eq!(parent.close(&mut objects, excluded).unwrap(), None);
        assert_eq!(parent.close(&mut objects, h).unwrap(), None);
        assert_eq!(child.close(&mut objects, h).unwrap(), Some(Event(42)));
        assert_eq!(objects.statistics().references, 0);
    }

    #[test]
    fn duplicate_access_drops_undefined_rights_and_refuses_reserved_bits() {
        let object = Event(0);
        assert_eq!(duplicate_access(&object, 0x10_0003), Ok(3));
        assert_eq!(duplicate_access(&object, 0x8000), Ok(0));
        for bit in [0x40_0000, 0x80_0000, 0x400_0000, 0x800_0000] {
            assert_eq!(duplicate_access(&object, bit | 1), Err(Error::AccessDenied));
        }
    }
    #[test]
    fn independent_handles_retain_one_body_and_cannot_escalate_grants() {
        let mut objects = ObjectStore::<Event, 2>::new().unwrap();
        let token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let reference = objects.create(Event(42)).unwrap();
        let mut first = HandleTable::<2>::new();
        let mut second = HandleTable::<2>::new();
        let handle = first
            .open(&mut objects, &reference, &token, 1, HandleFlags::default())
            .unwrap();
        assert_eq!(
            first.duplicate_into(&mut second, &mut objects, handle, 3, HandleFlags::default()),
            Err(Error::AccessDenied)
        );
        let other = first
            .duplicate_into(&mut second, &mut objects, handle, 1, HandleFlags::default())
            .unwrap();
        assert!(objects.release(reference).unwrap().is_none());
        assert!(first.close(&mut objects, handle).unwrap().is_none());
        assert_eq!(
            objects
                .inspect(second.reference(other, 1).unwrap())
                .unwrap(),
            &Event(42)
        );
        assert_eq!(second.close(&mut objects, other).unwrap(), Some(Event(42)));
        assert_eq!(objects.statistics().references, 0);
    }
    #[test]
    fn protected_or_foreign_close_preserves_the_original_handle() {
        let mut objects = ObjectStore::<Event, 1>::new().unwrap();
        let mut foreign = ObjectStore::<Event, 1>::new().unwrap();
        let reference = objects.create(Event(7)).unwrap();
        let token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let mut table = HandleTable::<1>::new();
        let handle = table
            .open(
                &mut objects,
                &reference,
                &token,
                1,
                HandleFlags {
                    inherit: false,
                    protect_close: true,
                },
            )
            .unwrap();
        assert_eq!(table.close(&mut objects, handle), Err(Error::Protected));
        table.set_flags(handle, HandleFlags::default()).unwrap();
        assert_eq!(table.close(&mut foreign, handle), Err(Error::ForeignOwner));
        assert_eq!(table.len(), 1);
        table.close(&mut objects, handle).unwrap();
        assert_eq!(objects.release(reference).unwrap(), Some(Event(7)));
    }

    #[test]
    fn replacing_an_unprotected_handle_works_in_a_full_table() {
        let mut objects = ObjectStore::<Event, 1>::new().unwrap();
        let reference = objects.create(Event(9)).unwrap();
        let token = Token::<0>::new(Sid::LOCAL_SYSTEM, 0, 1);
        let mut table = HandleTable::<1>::new();
        let handle = table
            .open(&mut objects, &reference, &token, 3, HandleFlags::default())
            .unwrap();
        let flags = HandleFlags {
            inherit: true,
            protect_close: false,
        };
        assert_eq!(
            table.duplicate_within(&mut objects, handle, 1, flags, false),
            Err(Error::Capacity)
        );
        assert_eq!(
            table.duplicate_within(&mut objects, handle, 1, flags, true),
            Ok(handle)
        );
        assert_eq!(table.flags(handle), Ok(flags));
        assert_eq!(table.reference(handle, 2), Err(Error::AccessDenied));
        assert_eq!(objects.statistics().references, 2);
        assert_eq!(table.close(&mut objects, handle).unwrap(), None);
        assert_eq!(objects.release(reference).unwrap(), Some(Event(9)));
    }
}
