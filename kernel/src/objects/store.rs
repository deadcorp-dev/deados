use core::sync::atomic::{AtomicU64, Ordering};
static NEXT_DOMAIN: AtomicU64 = AtomicU64::new(1);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Capacity,
    CounterExhausted,
    ForeignOwner,
    Stale,
    AccessDenied,
    Protected,
    InvalidHandle,
    Security(crate::security::Error),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Statistics {
    pub objects: usize,
    pub references: usize,
}
#[derive(Debug, Eq, PartialEq)]
#[must_use = "release the object reference through its owning ObjectStore"]
pub struct Reference {
    domain: u64,
    slot: usize,
    generation: u32,
}
#[derive(Debug)]
struct Slot<T> {
    value: Option<T>,
    generation: u32,
    references: u32,
}
#[derive(Debug)]
pub struct ObjectStore<T, const N: usize> {
    domain: u64,
    first_free: usize,
    live_objects: usize,
    slots: [Slot<T>; N],
}
impl<T, const N: usize> ObjectStore<T, N> {
    fn next_domain() -> Result<u64, Error> {
        let mut value = NEXT_DOMAIN.load(Ordering::Relaxed);
        let domain = loop {
            let next = value.checked_add(1).ok_or(Error::CounterExhausted)?;
            match NEXT_DOMAIN.compare_exchange_weak(
                value,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break value,
                Err(actual) => value = actual,
            }
        };
        Ok(domain)
    }

    /// Statically allocated stores acquire a unique domain on first
    /// creation. Zero never appears in an issued reference.
    pub const fn empty() -> Self {
        Self {
            domain: 0,
            first_free: 0,
            live_objects: 0,
            slots: [const {
                Slot {
                    value: None,
                    generation: 0,
                    references: 0,
                }
            }; N],
        }
    }

    pub fn initialize(&mut self) -> Result<(), Error> {
        if self.domain == 0 {
            self.domain = Self::next_domain()?;
        }
        Ok(())
    }

    pub fn new() -> Result<Self, Error> {
        let mut store = Self::empty();
        store.domain = Self::next_domain()?;
        Ok(store)
    }

    pub fn create(&mut self, value: T) -> Result<Reference, (Error, T)> {
        if self.domain == 0 {
            self.domain = match Self::next_domain() {
                Ok(domain) => domain,
                Err(error) => return Err((error, value)),
            };
        }
        if self.live_objects == N {
            return Err((Error::Capacity, value));
        }
        let start = self.first_free;
        let index = if start < N
            && self.slots[start].value.is_none()
            && self.slots[start].generation != u32::MAX
        {
            start
        } else {
            let Some(off) = self.slots[start..]
                .iter()
                .position(|s| s.value.is_none() && s.generation != u32::MAX)
            else {
                return Err((Error::Capacity, value));
            };
            start + off
        };
        let slot = &mut self.slots[index];
        slot.generation += 1;
        slot.references = 1;
        slot.value = Some(value);
        let generation = slot.generation;
        self.live_objects += 1;
        self.first_free = index + 1;
        Ok(Reference {
            domain: self.domain,
            slot: index,
            generation,
        })
    }
    #[inline]
    fn slot(&self, reference: &Reference) -> Result<&Slot<T>, Error> {
        if reference.domain != self.domain {
            return Err(Error::ForeignOwner);
        }
        let slot = self.slots.get(reference.slot).ok_or(Error::Stale)?;
        if slot.generation != reference.generation || slot.value.is_none() || slot.references == 0 {
            return Err(Error::Stale);
        }
        Ok(slot)
    }
    #[inline]
    fn slot_mut(&mut self, reference: &Reference) -> Result<&mut Slot<T>, Error> {
        if reference.domain != self.domain {
            return Err(Error::ForeignOwner);
        }
        let slot = self.slots.get_mut(reference.slot).ok_or(Error::Stale)?;
        if slot.generation != reference.generation || slot.value.is_none() || slot.references == 0 {
            return Err(Error::Stale);
        }
        Ok(slot)
    }
    pub fn references(&self, reference: &Reference) -> Result<u32, Error> {
        Ok(self.slot(reference)?.references)
    }
    pub fn inspect(&self, reference: &Reference) -> Result<&T, Error> {
        Ok(self.slot(reference)?.value.as_ref().expect("live object"))
    }
    pub fn inspect_mut(&mut self, reference: &Reference) -> Result<&mut T, Error> {
        Ok(self
            .slot_mut(reference)?
            .value
            .as_mut()
            .expect("live object"))
    }
    pub fn retain(&mut self, reference: &Reference) -> Result<Reference, Error> {
        let slot = self.slot_mut(reference)?;
        slot.references = slot
            .references
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        Ok(Reference {
            domain: reference.domain,
            slot: reference.slot,
            generation: reference.generation,
        })
    }
    pub fn release(&mut self, reference: Reference) -> Result<Option<T>, (Error, Reference)> {
        let (taken, retired_generation) = {
            let slot = match self.slot_mut(&reference) {
                Ok(slot) => slot,
                Err(error) => return Err((error, reference)),
            };
            slot.references -= 1;
            if slot.references == 0 {
                (slot.value.take(), slot.generation)
            } else {
                return Ok(None);
            }
        };
        self.live_objects -= 1;
        if retired_generation != u32::MAX && reference.slot < self.first_free {
            self.first_free = reference.slot;
        }
        Ok(taken)
    }
    pub fn statistics(&self) -> Statistics {
        Statistics {
            objects: self.live_objects,
            references: if self.live_objects == 0 {
                0
            } else {
                self.slots.iter().map(|s| s.references as usize).sum()
            },
        }
    }
    pub fn bodies(&self) -> impl Iterator<Item = &T> {
        self.slots.iter().filter_map(|s| s.value.as_ref())
    }
    /// Retain an object that another object of this store refers to, such as
    /// a process named by a handle of a process. Neither object is moved.
    pub fn retain_through<E: From<Error>>(
        &mut self,
        holder: &Reference,
        select: impl FnOnce(&T) -> Result<&Reference, E>,
    ) -> Result<Reference, E> {
        let &Reference {
            domain,
            slot,
            generation,
        } = select(self.inspect(holder)?)?;
        // This copy only names the object. `retain` checks and counts it.
        Ok(self.retain(&Reference {
            domain,
            slot,
            generation,
        })?)
    }
    /// Drop a reference that is not the last. Any other comes back, and
    /// `release` then moves the whole object out through the caller's stack.
    pub fn release_shared(&mut self, reference: Reference) -> Result<(), Reference> {
        match self.slot(&reference) {
            Ok(slot) if slot.references > 1 => {
                self.slots[reference.slot].references -= 1;
                Ok(())
            }
            _ => Err(reference),
        }
    }
    pub fn bodies_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.slots.iter_mut().filter_map(|s| s.value.as_mut())
    }
    /// Find a published object and acquire a counted reference. The search
    /// itself owns no lifetime; the object disappears after the final release.
    pub fn retain_where(
        &mut self,
        predicate: impl Fn(&T) -> bool,
    ) -> Result<Option<Reference>, Error> {
        if self.live_objects == 0 {
            return Ok(None);
        }
        let Some((index, slot)) = self
            .slots
            .iter_mut()
            .enumerate()
            .find(|(_, slot)| slot.value.as_ref().is_some_and(&predicate))
        else {
            return Ok(None);
        };
        slot.references = slot
            .references
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        Ok(Some(Reference {
            domain: self.domain,
            slot: index,
            generation: slot.generation,
        }))
    }
}

#[cfg(test)]
mod lifetime_tests {
    use super::*;
    #[test]
    fn static_stores_never_share_a_reference_domain() {
        const EMPTY: ObjectStore<u32, 1> = ObjectStore::empty();
        let mut first = EMPTY;
        let mut second = EMPTY;
        let a = first.create(1).unwrap();
        assert_eq!(second.inspect(&a), Err(Error::ForeignOwner));
        let b = second.create(2).unwrap();
        assert_eq!(second.inspect(&a), Err(Error::ForeignOwner));
        assert_eq!(first.inspect(&b), Err(Error::ForeignOwner));
        assert_eq!(first.release(a).unwrap(), Some(1));
        assert_eq!(second.release(b).unwrap(), Some(2));
    }

    #[test]
    fn lookup_retains_identity_without_immortal_namespace_reference() {
        let mut store = ObjectStore::<u32, 2>::new().unwrap();
        let owner = store.create(37).unwrap();
        let retained = store.retain_where(|v| *v == 37).unwrap().unwrap();
        assert_eq!(owner, retained);
        assert_eq!(store.release(owner).unwrap(), None);
        assert_eq!(store.inspect(&retained), Ok(&37));
        assert_eq!(store.release(retained).unwrap(), Some(37));
        assert!(store.retain_where(|v| *v == 37).unwrap().is_none());
    }

    #[test]
    fn a_held_object_is_retained_in_place_and_leaves_with_its_last_reference() {
        let mut store = ObjectStore::<Option<Reference>, 2>::new().unwrap();
        let mut other = ObjectStore::<Option<Reference>, 1>::new().unwrap();
        let child = store.create(None).unwrap();
        let held = store.retain(&child).unwrap();
        let holder = store.create(Some(held)).unwrap();
        fn select(value: &Option<Reference>) -> Result<&Reference, Error> {
            value.as_ref().ok_or(Error::InvalidHandle)
        }
        let named = store.retain_through(&holder, select).unwrap();
        assert_eq!(named, child);
        assert_eq!(store.references(&child), Ok(3));
        assert_eq!(
            store.retain_through(&child, select),
            Err(Error::InvalidHandle)
        );
        assert_eq!(store.references(&child), Ok(3));

        let named = other.release_shared(named).unwrap_err();
        assert_eq!(store.release_shared(named), Ok(()));
        assert_eq!(store.release_shared(child), Ok(()));
        let held = store.release(holder).unwrap().unwrap().unwrap();
        assert_eq!(store.references(&held), Ok(1));
        let last = store.release_shared(held).unwrap_err();
        assert_eq!(store.inspect(&last), Ok(&None));
        assert_eq!(store.release(last), Ok(Some(None)));
    }
}
