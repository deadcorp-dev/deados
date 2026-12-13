//! Captured Win32 key operations for both WOW64 and native callers.
use super::{Handle, Opened, World, opened, publish};
use deados_abi::{ascii_wide, registry::*};
use deados_kernel::registry::{Error, profile::ROOT};

const CLASSES: u32 = 0x80000000;
const USER: u32 = 0x80000001;
const MACHINE: u32 = 0x80000002;

fn status(e: u32) -> u32 {
    match e {
        0xc0000022 => 5,
        0xc000009a => 8,
        _ => 6,
    }
}
fn lookup(e: Error) -> u32 {
    match e {
        Error::Name => 123,
        Error::NotFound | Error::PathNotFound => 2,
        Error::Unsupported => 50,
        Error::Capacity => 8,
        Error::Hive(_) => 1015,
    }
}
fn resolve(world: &World, slot: usize, root: u32, access: u32) -> Result<Opened<'static>, u32> {
    match root {
        USER => Ok(Opened::User(ROOT)),
        CLASSES => world
            .registry
            .open(
                None,
                &ascii_wide::<34>("\\Registry\\Machine\\Software\\Classes"),
                true,
            )
            .map(Opened::Machine)
            .map_err(lookup),
        MACHINE => Err(50),
        _ => opened(world, slot, u64::from(root), access).map_err(status),
    }
}
fn open_path(
    world: &mut World,
    slot: usize,
    root: u32,
    name: &[u16],
    create: bool,
    volatile: bool,
) -> Result<Opened<'static>, u32> {
    let found = if root == MACHINE {
        let prefix = ascii_wide::<18>("\\Registry\\Machine\\");
        let mut full = [0; 512];
        let len = prefix.len() + name.len();
        if len > full.len() {
            return Err(206);
        }
        full[..prefix.len()].copy_from_slice(&prefix);
        full[prefix.len()..len].copy_from_slice(name);
        world
            .registry
            .open(None, &full[..len], true)
            .map(Opened::Machine)
            .map_err(lookup)
    } else {
        match resolve(world, slot, root, 0)? {
            Opened::Machine(k) => world
                .registry
                .open(Some(k), name, true)
                .map(Opened::Machine)
                .map_err(lookup),
            Opened::User(parent) => {
                let existing = world.profile.open(parent, name, false);
                if existing == Err(2) && create && volatile {
                    resolve(world, slot, root, 4)?;
                    return world.profile.open(parent, name, true).map(Opened::User);
                }
                existing.map(Opened::User)
            }
        }
    };
    match found {
        Err(2) if create => Err(5),
        other => other,
    }
}

pub(in crate::syscall) fn win32(
    world: &mut World,
    slot: usize,
    op: u64,
    address: u64,
) -> Result<(), u32> {
    if (NATIVE_OPEN..=NATIVE_DELETE).contains(&op) {
        return super::native::call(world, slot, op, address);
    }
    let mut request: Request = world.read(slot, address).map_err(|_| 998u32)?;
    let r = &mut request;
    let name = r.name.get(..r.units as usize).ok_or(87u32)?;
    if matches!(op, OPEN | CREATE | QUERY | ENUM | ENUM_VALUE) {
        world
            .prepare_user_write(slot, address, core::mem::size_of::<Request>() as u64)
            .map_err(|_| 998u32)?;
    }
    match op {
        OPEN | CREATE => {
            if r.options > u32::from(op == CREATE) || r.access & 0x300 == 0x300 {
                return Err(87);
            }
            let mark = world.profile.checkpoint();
            let key = open_path(world, slot, r.root, name, op == CREATE, r.options == 1)?;
            r.kind = if world.profile.checkpoint() != mark {
                1
            } else {
                2
            };
            let handle = match publish(world, slot, key, r.access & !0x300, false) {
                Ok(h) => h,
                Err(e) => {
                    world.profile.rollback(mark);
                    return Err(status(e));
                }
            };
            r.root = handle.raw();
            if world.write(slot, address, r).is_err() {
                let _ = world.close(slot, handle, true);
                world.profile.rollback(mark);
                return Err(998);
            }
            Ok(())
        }
        CLOSE => {
            if matches!(r.root, USER | CLASSES | MACHINE) {
                return Ok(());
            }
            opened(world, slot, u64::from(r.root), 0).map_err(status)?;
            world
                .close(slot, Handle::from_raw(r.root), false)
                .map_err(status)
        }
        SET | REMOVE_VALUE => {
            let Opened::User(id) = resolve(world, slot, r.root, 2)? else {
                return Err(5);
            };
            if op == SET {
                let data = r.data.get(..r.size as usize).ok_or(234u32)?;
                world.profile.set(id, name, r.kind, data)
            } else {
                world.profile.remove(id, name)
            }
        }
        REMOVE_KEY => {
            if name.is_empty() {
                return Err(87);
            }
            let Opened::User(parent) = resolve(world, slot, r.root, 4)? else {
                return Err(5);
            };
            let id = world.profile.open(parent, name, false)?;
            world.profile.delete(id)
        }
        QUERY | ENUM_VALUE => {
            let capacity = r.size as usize;
            let index = r.kind as usize;
            let (kind, data) = match resolve(world, slot, r.root, 1)? {
                Opened::User(id) if op == ENUM_VALUE => {
                    let (part, kind, data) = world.profile.value_at(id, index)?;
                    r.name.get_mut(..part.len()).ok_or(234u32)?.copy_from_slice(part);
                    r.units = part.len() as u32;
                    (kind, data)
                }
                Opened::User(id) => world.profile.query(id, name)?,
                Opened::Machine(k) => {
                    let v = if op == ENUM_VALUE {
                        let value = k.view().file_values().map_err(|_| 1015u32)?
                            .nth(index).ok_or(259u32)?.map_err(|_| 1015u32)?;
                        r.units = value.name().copy_to(&mut r.name).map_err(|_| 234u32)? as u32;
                        value
                    } else {
                        k.value(name, true).map_err(lookup)?
                    };
                    (v.kind(), v.data().as_slice().ok_or(50u32)?)
                }
            };
            r.kind = kind;
            r.size = data.len() as u32;
            let copy = r.options == 0;
            let short = copy && capacity.min(MAX_DATA) < data.len();
            if copy && !short {
                r.data[..data.len()].copy_from_slice(data)
            }
            world.write(slot, address, r).map_err(|_| 998u32)?;
            if short { Err(234) } else { Ok(()) }
        }
        ENUM => {
            let index = r.kind as usize;
            r.units = match resolve(world, slot, r.root, 8)? {
                Opened::Machine(k) => {
                    let child = k
                        .view()
                        .subkeys()
                        .map_err(|_| 1015u32)?
                        .nth(index)
                        .ok_or(259u32)?
                        .map_err(|_| 1015u32)?;
                    child.name().copy_to(&mut r.name).map_err(|_| 234u32)?
                }
                Opened::User(id) => {
                    let part = world.profile.subkey(id, index)?;
                    r.name[..part.len()].copy_from_slice(part);
                    part.len()
                }
            } as u32;
            world.write(slot, address, r).map_err(|_| 998u32)
        }
        _ => Err(87),
    }
}
