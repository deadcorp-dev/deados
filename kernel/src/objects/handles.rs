use super::{Error, ObjectStore, Reference};
use crate::security::{Descriptor, GenericMapping, Token, check_access};
pub trait Secured {
    fn descriptor(&self) -> Descriptor<'_>;
    fn mapping(&self) -> GenericMapping;
    fn valid_access(&self) -> u32;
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
        }
    }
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
    fn vacant(&self) -> Result<usize, Error> {
        self.entries
            .iter()
            .position(|v| v.is_none())
            .ok_or(Error::Capacity)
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
        let grant = check_access(
            subject,
            object.descriptor(),
            desired,
            object.mapping(),
            object.valid_access(),
        )
        .map_err(Error::Security)?;
        let reference = objects.retain(reference)?;
        self.entries[index] = Some(Entry {
            reference,
            access: grant.mask(),
            flags,
        });
        Ok(Handle((index as u32 + 1) * 4))
    }
    pub fn reference(&self, handle: Handle, required: u32) -> Result<&Reference, Error> {
        let entry = self.entries[self.slot(handle)?]
            .as_ref()
            .expect("live handle");
        if required & !entry.access != 0 {
            return Err(Error::AccessDenied);
        }
        Ok(&entry.reference)
    }
    pub fn granted_access(&self, handle: Handle) -> Result<u32, Error> {
        Ok(self.entries[self.slot(handle)?]
            .as_ref()
            .expect("live handle")
            .access)
    }
    pub fn set_flags(&mut self, handle: Handle, flags: HandleFlags) -> Result<(), Error> {
        let index = self.slot(handle)?;
        self.entries[index].as_mut().expect("live handle").flags = flags;
        Ok(())
    }
    pub fn duplicate_into<T, const O: usize, const D: usize>(
        &self,
        target: &mut HandleTable<D>,
        objects: &mut ObjectStore<T, O>,
        handle: Handle,
        desired: u32,
        flags: HandleFlags,
    ) -> Result<Handle, Error> {
        let source = self.entries[self.slot(handle)?]
            .as_ref()
            .expect("live handle");
        if desired & !source.access != 0 {
            return Err(Error::AccessDenied);
        }
        let index = target.vacant()?;
        let reference = objects.retain(&source.reference)?;
        target.entries[index] = Some(Entry {
            reference,
            access: desired,
            flags,
        });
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
            Ok(value) => Ok(value),
            Err((error, reference)) => {
                self.entries[index] = Some(Entry { reference, ..entry });
                Err(error)
            }
        }
    }
    pub fn len(&self) -> usize {
        self.entries.iter().filter(|v| v.is_some()).count()
    }
    pub fn available(&self) -> usize {
        N - self.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn first(&self) -> Option<Handle> {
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
}
