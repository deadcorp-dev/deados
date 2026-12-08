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
    slots: [Slot<T>; N],
}
impl<T, const N: usize> ObjectStore<T, N> {
    pub fn new() -> Result<Self, Error> {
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
        Ok(Self {
            domain,
            slots: core::array::from_fn(|_| Slot {
                value: None,
                generation: 0,
                references: 0,
            }),
        })
    }
    pub fn create(&mut self, value: T) -> Result<Reference, (Error, T)> {
        let Some((index, slot)) = self
            .slots
            .iter_mut()
            .enumerate()
            .find(|(_, s)| s.value.is_none() && s.generation != u32::MAX)
        else {
            return Err((Error::Capacity, value));
        };
        slot.generation += 1;
        slot.references = 1;
        slot.value = Some(value);
        Ok(Reference {
            domain: self.domain,
            slot: index,
            generation: slot.generation,
        })
    }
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
    pub fn inspect(&self, reference: &Reference) -> Result<&T, Error> {
        Ok(self.slot(reference)?.value.as_ref().expect("live object"))
    }
    pub fn inspect_mut(&mut self, reference: &Reference) -> Result<&mut T, Error> {
        self.slot(reference)?;
        Ok(self.slots[reference.slot]
            .value
            .as_mut()
            .expect("live object"))
    }
    pub fn retain(&mut self, reference: &Reference) -> Result<Reference, Error> {
        let count = self
            .slot(reference)?
            .references
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        self.slots[reference.slot].references = count;
        Ok(Reference {
            domain: reference.domain,
            slot: reference.slot,
            generation: reference.generation,
        })
    }
    pub fn release(&mut self, reference: Reference) -> Result<Option<T>, (Error, Reference)> {
        if let Err(error) = self.slot(&reference) {
            return Err((error, reference));
        }
        let slot = &mut self.slots[reference.slot];
        slot.references -= 1;
        Ok(if slot.references == 0 {
            slot.value.take()
        } else {
            None
        })
    }
    pub fn statistics(&self) -> Statistics {
        Statistics {
            objects: self.slots.iter().filter(|s| s.value.is_some()).count(),
            references: self.slots.iter().map(|s| s.references as usize).sum(),
        }
    }
    pub fn bodies(&self) -> impl Iterator<Item = &T> {
        self.slots.iter().filter_map(|s| s.value.as_ref())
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
}
