//! Native key mutation and extended open. Both caller widths use the same
//! session profile, grants, deleted-key identities and rollback as ADVAPI.
use super::*;
use deados_abi::registry::*;
use deados_kernel::{memory::UserLayout, registry::profile::ROOT};

const DENIED: u32 = 0xc0000022;
const UNSUPPORTED: u32 = 0xc00000bb;
const BAD_NAME: u32 = 0xc0000033;
pub(super) fn status(error: u32) -> u32 {
    match error {
        2 => 0xc0000034,
        5 => DENIED,
        8 => 0xc000009a,
        1018 => 0xc000017c,
        123 => BAD_NAME,
        234 => 0xc0000023,
        _ => INVALID,
    }
}
fn compat(world: &World, slot: usize) -> bool {
    world.task(slot).layout == UserLayout::Compat32
}
fn text(world: &World, slot: usize, address: u64, odd: u32) -> Result<([u16; 512], usize), u32> {
    if !compat(world, slot) {
        return unicode(world, slot, address, odd);
    }
    let [len, buffer]: [u32; 2] = world.read(slot, address).map_err(|_| FAULT)?;
    let len = len as u16;
    if len & 1 != 0 {
        return Err(odd);
    }
    if len > 1024 {
        return Err(0xc0000106);
    }
    if len != 0 && buffer & 1 != 0 {
        return Err(ALIGN);
    }
    let n = usize::from(len / 2);
    Ok((
        world.text(slot, u64::from(buffer), n).map_err(|_| FAULT)?,
        n,
    ))
}
fn attributes(world: &World, slot: usize, address: u64) -> Result<(u64, u64, u32), u32> {
    let (length, root, name, flags, security, qos) = if compat(world, slot) {
        if address & 3 != 0 {
            return Err(ALIGN);
        }
        let a: [u32; 6] = world.read(slot, address).map_err(|_| FAULT)?;
        if a[0] != 24 {
            return Err(INVALID);
        }
        let [l, r, n, f, s, q] = a.map(u64::from);
        (l, r, n, f, s, q)
    } else {
        if address & 7 != 0 {
            return Err(ALIGN);
        }
        let [l, r, n, f, s, q]: [u64; 6] = world.read(slot, address).map_err(|_| FAULT)?;
        (l as u32 as u64, r, n, f as u32 as u64, s, q)
    };
    if length != if compat(world, slot) { 24 } else { 48 } {
        return Err(INVALID);
    }
    if flags & !0x42 != 0 || security != 0 || qos != 0 {
        return Err(UNSUPPORTED);
    }
    Ok((root, name, flags as u32))
}

fn resolve(
    world: &mut World,
    slot: usize,
    root: u64,
    path: &[u16],
    flags: u32,
    create: bool,
) -> Result<Opened<'static>, u32> {
    let insensitive = flags & 0x40 != 0;
    let (id, relative) = if root == 0 {
        if path.len() >= PROFILE_PATH.len()
            && path.iter().zip(PROFILE_PATH).all(|(&c, &b)| {
                c == u16::from(b) || insensitive && c < 128 && (c as u8).eq_ignore_ascii_case(&b)
            })
            && path.get(PROFILE_PATH.len()).is_none_or(|&v| v == 92)
        {
            (ROOT, path.get(PROFILE_PATH.len() + 1..).unwrap_or_default())
        } else {
            return world
                .registry
                .open(None, path, insensitive)
                .map(Opened::Machine)
                .map_err(|e| e.status());
        }
    } else {
        match opened(world, slot, root, 0)? {
            Opened::Machine(k) => {
                return world
                    .registry
                    .open(Some(k), path, insensitive)
                    .map(Opened::Machine)
                    .map_err(|e| e.status());
            }
            Opened::User(id) => (id, path),
        }
    };
    match world.profile.open(id, relative, false) {
        Err(2) if create => {
            if root != 0 {
                opened(world, slot, root, 4)?;
            }
            // NtCreateKey creates only the final component of the path.
            if let Some(i) = relative.iter().rposition(|v| *v == 92) {
                world
                    .profile
                    .open(id, &relative[..i], false)
                    .map_err(|e| if e == 2 { 0xc000003a } else { status(e) })?;
            }
            world
                .profile
                .open(id, relative, true)
                .map(Opened::User)
                .map_err(status)
        }
        other => other.map(Opened::User).map_err(status),
    }
}

fn open_key(world: &mut World, slot: usize, args: [u64; 7], create: bool) -> Result<(), u32> {
    let [out, access, oa, title, class, options, disposition] = args;
    if options > u64::from(create) || title != 0 || class != 0 {
        return Err(UNSUPPORTED);
    }
    if access & 0x300 == 0x300 {
        return Err(INVALID);
    }
    let (root, name, flags) = attributes(world, slot, oa)?;
    let (path, n) = text(world, slot, name, BAD_NAME)?;
    let small = compat(world, slot);
    let bytes = if small { 4 } else { 8 };
    world
        .prepare_user_write(slot, out, bytes)
        .map_err(|_| FAULT)?;
    if disposition != 0 {
        world
            .prepare_user_write(slot, disposition, 4)
            .map_err(|_| FAULT)?;
        if world
            .user_aliases(slot, out, bytes as usize, disposition, 4)
            .map_err(|_| FAULT)?
        {
            return Err(INVALID);
        }
    }
    let mark = world.profile.checkpoint();
    let result = (|| {
        let key = resolve(world, slot, root, &path[..n], flags, create && options == 1)?;
        let disposition_value = if world.profile.checkpoint() != mark {
            1u32
        } else {
            2
        };
        let h = publish(world, slot, key, access as u32 & !0x300, flags & 2 != 0)?;
        let write = if small {
            world.write(slot, out, &h.raw())
        } else {
            world.write(slot, out, &u64::from(h.raw()))
        };
        if write.is_err()
            || disposition != 0 && world.write(slot, disposition, &disposition_value).is_err()
        {
            let _ = world.close(slot, h, true);
            return Err(FAULT);
        }
        Ok(())
    })();
    if result.is_err() {
        world.profile.rollback(mark)
    }
    result
}
pub(super) fn call(world: &mut World, slot: usize, op: u64, address: u64) -> Result<(), u32> {
    let args: [u64; 7] = world.read(slot, address).map_err(|_| FAULT)?;
    match op {
        NATIVE_OPEN | NATIVE_CREATE => open_key(world, slot, args, op == NATIVE_CREATE),
        NATIVE_DELETE => {
            let Opened::User(id) = opened(world, slot, args[0], 0x10000)? else {
                return Err(DENIED);
            };
            world.profile.delete(id).map_err(status)
        }
        NATIVE_SET => {
            let [h, value, _, kind, address, len, _] = args;
            let Opened::User(id) = opened(world, slot, h, 2)? else {
                return Err(DENIED);
            };
            let (name, n) = text(world, slot, value, INVALID)?;
            let mut data = [0u8; MAX_DATA];
            let bytes = data.get_mut(..len as usize).ok_or(0xc000009au32)?;
            if !bytes.is_empty() {
                world
                    .capture_user(slot, address, bytes)
                    .map_err(|_| FAULT)?;
            }
            world
                .profile
                .set(id, &name[..n], kind as u32, bytes)
                .map_err(status)
        }
        _ => Err(INVALID),
    }
}
