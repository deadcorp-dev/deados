//! Global string atoms belong to the desktop session, including after the
//! adding process exits. The stopped BSP serializes lookup and reference edits.
use super::World;

const FIRST_STRING_ATOM: u16 = 0xc000;
const MAX_NAME: usize = 255;
const CAPACITY: usize = 256;
const INVALID: u32 = 0xc000000d;
const NO_MEMORY: u32 = 0xc000009a;

#[derive(Clone, Copy)]
struct Entry {
    namespace:u64,
    name: [u16; MAX_NAME],
    length: u8,
    references: u32,
}

impl Entry {
    const EMPTY: Self = Self {
        namespace:0,
        name: [0; MAX_NAME],
        length: 0,
        references: 0,
    };
}

pub(super) struct GlobalAtoms([Entry; CAPACITY]);

static mut USER_NAMES: GlobalAtoms = GlobalAtoms([Entry::EMPTY; CAPACITY]);
static mut TABLE: GlobalAtoms = GlobalAtoms([Entry::EMPTY; CAPACITY]);

/// Called once by the BSP while constructing the session owner. The backing
/// table stays in BSS so creating the owner does not copy it on the boot stack.
pub(super) unsafe fn boot_table() -> &'static mut GlobalAtoms {
    unsafe { &mut *(&raw mut TABLE) }
}

/// Session registrations have no delete operation and are independent of
/// GlobalAddAtom references. Acquired once along with the global table.
pub(super) unsafe fn boot_user_names() -> &'static mut GlobalAtoms {
    unsafe { &mut *(&raw mut USER_NAMES) }
}

impl GlobalAtoms {
    pub(super) fn retire(&mut self,namespace:u64){
        for entry in &mut self.0{
            if entry.namespace==namespace{*entry=Entry::EMPTY;}
        }
    }
    fn lookup(&mut self,namespace:u64, name: &[u16], add: bool) -> Result<u16, u32> {
        let mut folded = [0; MAX_NAME];
        for (out, unit) in folded.iter_mut().zip(name.iter().copied()) {
            *out = upper(unit);
        }
        let found = self.0.iter().position(|entry| {
            entry.references != 0 && entry.namespace==namespace
                && entry.length as usize == name.len()
                && entry.name[..name.len()].iter().copied().map(upper).eq(folded[..name.len()].iter().copied())
        });
        let index = match found {
            Some(index) => {
                if add {
                    let refs = &mut self.0[index].references;
                    *refs = refs.checked_add(1).ok_or(NO_MEMORY)?;
                }
                index
            }
            None if add => {
                let index = self
                    .0
                    .iter()
                    .position(|entry| entry.references == 0)
                    .ok_or(NO_MEMORY)?;
                self.0[index] = Entry {
                    namespace,
                    name: {
                        let mut original = [0; MAX_NAME];
                        original[..name.len()].copy_from_slice(name);
                        original
                    },
                    length: name.len() as u8,
                    references: 1,
                };
                index
            }
            None => return Err(0xc0000034), // STATUS_OBJECT_NAME_NOT_FOUND
        };
        Ok(FIRST_STRING_ATOM + index as u16)
    }

    fn release(&mut self,namespace:u64, atom: u16) -> Result<u16, u32> {
        let entry = atom
            .checked_sub(FIRST_STRING_ATOM)
            .and_then(|index| self.0.get_mut(index as usize))
            .filter(|entry| entry.references != 0 && entry.namespace==namespace)
            .ok_or(0xc0000008u32)?;
        entry.references -= 1;
        Ok(0)
    }
}

fn upper(unit: u16) -> u16 {
    let Some(value) = char::from_u32(u32::from(unit)) else {
        return unit;
    };
    let mut upper = value.to_uppercase();
    let first = upper.next().unwrap();
    if upper.next().is_some() {
        unit
    } else {
        u16::try_from(u32::from(first)).unwrap_or(unit)
    }
}

impl World {
    pub(crate) fn atom_service(
        &mut self,
        slot: usize,
        operation: u64,
        value: u64,
        length: u64,
    ) -> Result<u16, u32> {
        let namespace=self.atom_namespace(slot);
        match operation {
            0 | 1 | 3 if (1..=MAX_NAME as u64).contains(&length) => {
                let text = self
                    .text(slot, value, length as usize)
                    .map_err(|_| 0xc0000005u32)?;
                let text = &text[..length as usize];
                if text.contains(&0) {
                    return Err(INVALID);
                }
                if operation == 3 {
                    if let Ok(id) = self.user_names.lookup(0,text, false) {
                        return Ok(id);
                    }
                    return self.user_names.lookup(0,text, true);
                }
                self.global_atoms.lookup(namespace,text, operation == 0)
            }
            deados_abi::READ_USER_NAME | deados_abi::READ_GLOBAL_ATOM => {
                let (table, owner) = if operation == deados_abi::READ_USER_NAME {
                    (&self.user_names.0, 0)
                } else {
                    (&self.global_atoms.0, namespace)
                };
                let index = u16::try_from(value).ok()
                    .and_then(|id| id.checked_sub(FIRST_STRING_ATOM)).ok_or(INVALID)?;
                let item = *table.get(usize::from(index))
                    .filter(|e| e.references != 0 && e.namespace == owner).ok_or(INVALID)?;
                // The caller supplies a fixed MAX_NAME-unit capture buffer.
                self.write(slot, length, &item.name).map_err(|_| 0xc0000005u32)?;
                Ok(u16::from(item.length))
            }
            2 if length == 0 => self
                .global_atoms
                .release(namespace,u16::try_from(value).map_err(|_| INVALID)?),
            _ => Err(INVALID),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Property {
    namespace:u64,
    window: u32,
    atom: u16,
    value: u64,
}
pub(super) type Properties = [Option<Property>; CAPACITY];
static mut PROPERTIES: Properties = [None; CAPACITY];

/// Acquired once during desktop setup, alongside the session atom tables.
pub(super) unsafe fn boot_properties() -> &'static mut Properties {
    unsafe { &mut *(&raw mut PROPERTIES) }
}

impl World {
    /// Each named property retains one atom reference, never its caller's
    /// data handle. Reap descendants too after recursive USER destruction.
    pub(crate) fn retire_properties(&mut self) {
        for slot in self.properties.iter_mut() {
            if let Some(p) = *slot
                && self.gui.window_geometry(p.window).is_err()
            {
                if p.atom >= FIRST_STRING_ATOM {
                    let _ = self.global_atoms.release(p.namespace,p.atom);
                }
                *slot = None;
            }
        }
    }

    pub(crate) fn window_property(
        &mut self,
        slot: usize,
        window: u32,
        address: u64,
        operation: u64,
    ) -> Result<u64, ()> {
        use deados_abi::{PROP_GET, PROP_REMOVE, PROP_SET, PropertyRequest};
        let info = self.gui.window_information(window).map_err(|_| ())?;
        if info.pid != self.pids[slot] {
            return Ok(5);
        }
        let mut request: PropertyRequest = self.read(slot, address)?;
        if operation == deados_abi::PROP_NEXT {
            let namespace = self.atom_namespace(slot);
            let start = usize::try_from(request.length).map_err(|_| ())?;
            let next = self.properties.iter().enumerate().skip(start).find_map(|(i, entry)| {
                entry.filter(|p| p.namespace == namespace && p.window == window).map(|p| (i, p))
            });
            let Some((index, p)) = next else { return Ok(259) };
            request.length = index as u64 + 1;
            request.name = u64::from(p.atom);
            request.value = p.value;
            self.write(slot, address, &request)?;
            return Ok(0);
        }
        if operation > PROP_REMOVE || request.name == 0 {
            return Ok(87);
        }
        let namespace=self.atom_namespace(slot);
        let atom = if request.length == 0 {
            let atom = u16::try_from(request.name).map_err(|_| ())?;
            if operation == PROP_SET && atom >= FIRST_STRING_ATOM {
                let Some(entry) = self
                    .global_atoms
                    .0
                    .get_mut(usize::from(atom - FIRST_STRING_ATOM))
                    .filter(|e| e.references > 0 && e.namespace==namespace)
                else {
                    return Ok(87);
                };
                entry.references = entry.references.checked_add(1).ok_or(())?;
            }
            atom
        } else {
            let lookup = u64::from(operation != PROP_SET);
            match self.atom_service(slot, lookup, request.name, request.length) {
                Ok(atom) => atom,
                Err(0xc0000034) => return Ok(2),
                Err(NO_MEMORY) => return Ok(8),
                Err(_) => return Ok(87),
            }
        };
        let found = self
            .properties
            .iter()
            .position(|p| p.is_some_and(|p| p.namespace==namespace && p.atom == atom && p.window == window));
        if operation == PROP_SET {
            let index = found.or_else(|| self.properties.iter().position(Option::is_none));
            // Replacement keeps the old reference. Roll back the temporary
            // reference on capacity failure as well.
            if (found.is_some() || index.is_none()) && atom >= FIRST_STRING_ATOM {
                let _ = self.global_atoms.release(namespace,atom);
            }
            let Some(i) = index else { return Ok(8) };
            self.properties[i] = Some(Property {
                namespace,
                window,
                atom,
                value: request.value,
            });
        } else {
            let Some(i) = found else { return Ok(2) };
            request.value = self.properties[i].unwrap().value;
            self.write(slot, address, &request)?;
            if operation == PROP_REMOVE {
                self.properties[i] = None;
                if atom >= FIRST_STRING_ATOM {
                    let _ = self.global_atoms.release(namespace,atom);
                }
            } else {
                debug_assert_eq!(operation, PROP_GET);
            }
        }
        Ok(0)
    }
}
