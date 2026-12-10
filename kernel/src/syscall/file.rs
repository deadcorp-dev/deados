//! Captured native File requests over the current process's real handle book.
//! Publication follows complete output admission and precedes no hidden wait.
use crate::{arch::user::Context, drivers::serial::Serial, process::desktop::World};
use core::fmt::Write;
use deados_kernel::{
    io::{Error as LookupError, FileDescription, Node},
    memory::Access,
    objects::{self, Handle, HandleFlags},
};
const FAULT: u32 = 0xc0000005;
const INVALID: u32 = 0xc000000d;
const ALIGN: u32 = 0x80000002;
const UNSUPPORTED: u32 = 0xc00000bb;
fn object_error(error: objects::Error) -> u32 {
    match error {
        objects::Error::Capacity | objects::Error::CounterExhausted => 0xc000009a,
        objects::Error::AccessDenied | objects::Error::Security(_) => 0xc0000022,
        objects::Error::ForeignOwner => 0xc0000024,
        _ => 0xc0000008,
    }
}
pub(crate) fn lookup_error(error: LookupError) -> u32 {
    match error {
        LookupError::Name => 0xc0000033,
        LookupError::MissingName => 0xc0000034,
        LookupError::MissingPath | LookupError::OutsideVolume => 0xc000003a,
        LookupError::Directory => 0xc0000103,
        LookupError::Foreign => 0xc0000008,
        LookupError::Capacity => 0xc000009a,
        LookupError::Duplicate => 0xc0000035,
        LookupError::ReadOnly => 0xc0000022,
        LookupError::Busy => 0xc0000043,
        LookupError::Image => 0xc0000121,
        LookupError::Deleted => 0xc0000056,
        LookupError::DirectoryNotEmpty => 0xc0000101,
    }
}
pub(crate) fn storage_error(error: deados_kernel::io::storage::Error) -> u32 {
    use deados_kernel::io::storage::Error;
    match error {
        Error::Full => 0xc000007f,
        Error::Range => INVALID,
        Error::Missing => 0xc0000034,
        Error::Duplicate => 0xc0000035,
        Error::Unsupported => UNSUPPORTED,
        _ => 0xc0000185,
    }
}
fn file(
    world: &World,
    slot: usize,
    raw: u64,
    access: u32,
) -> Result<&FileDescription<'static>, u32> {
    if raw > u32::MAX as u64 {
        return Err(0xc0000008);
    }
    let process = world
        .processes
        .inspect(world.process_refs[slot].as_ref().unwrap())
        .unwrap();
    let reference = process
        .handles()
        .reference(Handle::from_raw(raw as u32), access)
        .map_err(object_error)?;
    world.file_objects.inspect(reference).map_err(object_error)
}
fn stack(world: &World, slot: usize, frame: &Context, index: u64) -> Result<u64, u32> {
    world
        .read(slot, frame.rsp.checked_add(40 + index * 8).ok_or(FAULT)?)
        .map_err(|_| FAULT)
}
fn granted(world: &World, slot: usize, raw: u64) -> Result<u32, u32> {
    if raw > u32::MAX as u64 {
        return Err(0xc0000008);
    }
    world
        .processes
        .inspect(world.process_refs[slot].as_ref().unwrap())
        .unwrap()
        .handles()
        .granted_access(Handle::from_raw(raw as u32))
        .map_err(object_error)
}
fn writable(world: &World, slot: usize, address: u64, bytes: usize) -> Result<(), u32> {
    if !world
        .task(slot)
        .space
        .as_ref()
        .unwrap()
        .permits(address, bytes as u64, Access::Write)
    {
        return Err(FAULT);
    }
    Ok(())
}
fn disjoint(world: &World, slot: usize, a: u64, an: usize, b: u64, bn: usize) -> Result<(), u32> {
    if world.user_aliases(slot, a, an, b, bn).map_err(|_| FAULT)? {
        return Err(UNSUPPORTED);
    }
    Ok(())
}
struct IoStatus {
    address: u64,
    before: [u8; 16],
}
impl IoStatus {
    fn capture(world: &World, slot: usize, address: u64) -> Result<Self, u32> {
        if address & 3 != 0 {
            return Err(ALIGN);
        }
        writable(world, slot, address, 16)?;
        Ok(Self {
            address,
            before: world.read(slot, address).map_err(|_| FAULT)?,
        })
    }
    fn publish(
        mut self,
        world: &mut World,
        slot: usize,
        status: u32,
        bytes: usize,
    ) -> Result<(), u32> {
        self.before[..4].copy_from_slice(&status.to_le_bytes());
        self.before[8..].copy_from_slice(&(bytes as u64).to_le_bytes());
        world
            .write(slot, self.address, &self.before)
            .map_err(|_| FAULT)
    }
}
struct CapturedName {
    path: [u16; 1024],
    units: usize,
    flags: u32,
    trailing: bool,
}
fn capture_name(world: &World, slot: usize, address: u64) -> Result<CapturedName, u32> {
    if address & 7 != 0 {
        return Err(ALIGN);
    }
    let attributes: [u8; 48] = world.read(slot, address).map_err(|_| FAULT)?;
    let dword = |at| u32::from_le_bytes(attributes[at..at + 4].try_into().unwrap());
    let qword = |at| u64::from_le_bytes(attributes[at..at + 8].try_into().unwrap());
    if dword(0) != 48 {
        return Err(INVALID);
    }
    let flags = dword(24) & !0x200;
    if flags & !0x11ff2 != 0 {
        return Err(INVALID);
    }
    if flags & !0x1842 != 0 || qword(32) != 0 || qword(40) != 0 {
        return Err(UNSUPPORTED);
    }
    let descriptor: [u8; 16] = world.read(slot, qword(16)).map_err(|_| FAULT)?;
    let count = u16::from_le_bytes([descriptor[0], descriptor[1]]) as usize;
    if count & 1 != 0 {
        return Err(0xc0000033);
    }
    if count > 1024 {
        return Err(0xc0000106);
    }
    let pointer = u64::from_le_bytes(descriptor[8..].try_into().unwrap());
    if count != 0 && pointer & 1 != 0 {
        return Err(ALIGN);
    }
    let units = world.text(slot, pointer, count / 2).map_err(|_| FAULT)?;
    resolve_name(world, slot, qword(8), flags, &units[..count / 2])
}
fn resolve_name(
    world: &World,
    slot: usize,
    root_raw: u64,
    flags: u32,
    units: &[u16],
) -> Result<CapturedName, u32> {
    let mut path = units;
    let mut translated = [0; 512];
    let root = if root_raw == 0 {
        None
    } else {
        Some(file(world, slot, root_raw, 0)?.node())
    };
    if root.is_none() && path.starts_with(&[92, 63, 63, 92]) {
        if path.len() < 7
            || !(65..=90).contains(&path[4])
                && !(flags & 0x40 != 0 && (97..=122).contains(&path[4]))
            || path[5] != 58
            || path[6] != 92
        {
            return Err(0xc000003a);
        }
        const PREFIX: [u16; 18] = deados_abi::ascii_wide("\\Device\\BootVolume");
        let letter = (path[4] as u8).to_ascii_uppercase() as u16;
        let prefix_len = if letter == b'C' as u16 {
            translated[..PREFIX.len()].copy_from_slice(&PREFIX);
            PREFIX.len()
        } else {
            let Some(storage) = world.storage.as_ref() else {
                return Err(0xc000003a);
            };
            if storage.store.borrow().info(letter).is_none() {
                return Err(0xc000003a);
            }
            if !storage.store.borrow().mounted(letter) {
                return Err(0xc000014f);
            }
            let prefix = deados_kernel::io::foreign::MOUNT_PREFIX;
            translated[..prefix.len()].copy_from_slice(&prefix);
            translated[prefix.len()..prefix.len() + 2].copy_from_slice(&[92, letter]);
            prefix.len() + 2
        };
        let length = prefix_len + path.len() - 6;
        if length > translated.len() {
            return Err(0xc0000106);
        }
        translated[prefix_len..length].copy_from_slice(&path[6..]);
        path = &translated[..length];
    }
    let trailing = path.last() == Some(&92) && path.len() > 1;
    let path = if trailing {
        &path[..path.len() - 1]
    } else {
        path
    };
    let mut captured = CapturedName {
        path: [0; 1024],
        units: 0,
        flags,
        trailing,
    };
    if let Some(root) = root {
        if root.kind() != deados_kernel::io::Kind::Directory {
            return Err(0xc0000103);
        }
        if path.first() == Some(&92) {
            return Err(0xc0000033);
        }
        if world.files.info(root).map_err(lookup_error)?.deleted {
            return Err(0xc0000056);
        }
        let prefix = world.files.name(root).map_err(lookup_error)?;
        let units = prefix.len() + usize::from(!path.is_empty()) + path.len();
        if units > captured.path.len() {
            return Err(0xc0000106);
        }
        captured.path[..prefix.len()].copy_from_slice(prefix);
        if !path.is_empty() {
            captured.path[prefix.len()] = 92;
            captured.path[prefix.len() + 1..units].copy_from_slice(path);
        }
        captured.units = units;
    } else {
        captured.path[..path.len()].copy_from_slice(path);
        captured.units = path.len();
    }
    Ok(captured)
}
fn lookup_native(
    world: &mut World,
    path: &[u16],
    insensitive: bool,
    canonical: &mut [u16; 512],
) -> Result<(Node<'static>, usize), u32> {
    // Non-ASCII foreign paths use their filesystem's own collation.
    if path.iter().any(|&u| u > 127) {
        if let Some(resolved) = world.lookup_lazy_file(path, insensitive, canonical)? {
            return Ok(resolved);
        }
    }
    match world.files.lookup(None, path, insensitive) {
        Ok(node) => {
            // The resident node owns a single canonical spelling. For
            // hard links preserve which link was used by this open.
            if world.files.info(node).map_err(lookup_error)?.links > 1 {
                let name = world.files.name(node).map_err(lookup_error)?;
                if name.len() > canonical.len() {
                    return Err(0xc0000106);
                }
                canonical[..name.len()].copy_from_slice(name);
                Ok((node, name.len()))
            } else {
                Ok((node, 0))
            }
        }
        Err(error @ (LookupError::MissingName | LookupError::MissingPath)) => {
            if let Some(resolved) = world.lookup_lazy_file(path, insensitive, canonical)? {
                return Ok(resolved);
            }
            Err(lookup_error(error))
        }
        Err(error) => Err(lookup_error(error)),
    }
}
fn name(
    world: &mut World,
    slot: usize,
    address: u64,
    canonical: &mut [u16; 512],
) -> Result<(Node<'static>, u32, usize), u32> {
    let name = capture_name(world, slot, address)?;
    let (node, len) = lookup_native(
        world,
        &name.path[..name.units],
        name.flags & 0x40 != 0,
        canonical,
    )?;
    if name.trailing && node.kind() != deados_kernel::io::Kind::Directory {
        return Err(0xc0000103);
    }
    Ok((node, name.flags, len))
}
fn publish(
    world: &mut World,
    slot: usize,
    node: Node<'static>,
    flags: u32,
    desired: u32,
    share: u32,
    options: u32,
    canonical: &[u16],
) -> Result<Handle, u32> {
    let process_ref = world.process_refs[slot].as_ref().unwrap();
    let token = world
        .processes
        .inspect(process_ref)
        .unwrap()
        .token()
        .clone();
    let mut description = FileDescription::new(&world.files, node, &token, desired, share, options)
        .map_err(|e| e.status())?;
    if world.files.info(node).map_err(lookup_error)?.links > 1 {
        let prefix = deados_kernel::io::foreign::MOUNT_PREFIX;
        // NT FileNameInformation is volume-relative, not relative to
        // DeadOS's private namespace mount point.
        if !canonical.starts_with(&prefix) || canonical.len() <= prefix.len() + 2 {
            return Err(0xc0000185);
        }
        description = description
            .with_link_name(&canonical[prefix.len() + 2..])
            .map_err(|e| e.status())?;
    }
    if world
        .file_objects
        .bodies()
        .any(|other| !description.compatible(other))
    {
        return Err(0xc0000043);
    }
    world.ensure_lazy_file(node)?;
    let process_ref = world.process_refs[slot].as_ref().unwrap();
    world.files.retain(node).map_err(lookup_error)?;
    let reference = match world.file_objects.create(description) {
        Ok(reference) => reference,
        Err((error, _)) => {
            world.files.release(node).expect("failed File publication");
            return Err(object_error(error));
        }
    };
    let mut book = core::mem::take(
        world
            .processes
            .inspect_mut(process_ref)
            .unwrap()
            .handles_mut(),
    );
    let result = book.open(
        &mut world.file_objects,
        &reference,
        &token,
        desired,
        HandleFlags {
            inherit: flags & 2 != 0,
            protect_close: false,
        },
    );
    *world
        .processes
        .inspect_mut(process_ref)
        .unwrap()
        .handles_mut() = book;
    let retired = world
        .file_objects
        .release(reference)
        .expect("initial File reference");
    if let Some(description) = retired {
        world
            .files
            .release(description.node())
            .expect("failed File handle publication");
    }
    result.map_err(object_error)
}
fn open(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    writable(world, slot, frame.r10, 8)?;
    let io = IoStatus::capture(world, slot, frame.r9)?;
    disjoint(world, slot, frame.r10, 8, frame.r9, 16)?;
    let share = stack(world, slot, frame, 0)? as u32;
    let options = stack(world, slot, frame, 1)? as u32;
    let mut canonical = [0; 512];
    let (node, flags, len) = name(world, slot, frame.r8, &mut canonical)?;
    let handle = publish(
        world,
        slot,
        node,
        flags,
        frame.rdx as u32,
        share,
        options,
        &canonical[..len],
    )?;
    world
        .write(slot, frame.r10, &u64::from(handle.raw()))
        .map_err(|_| FAULT)?;
    io.publish(world, slot, 0, 1)?;
    let _ = writeln!(
        Serial::emergency(),
        "deados: file opened pid={} handle={} bytes={:?}",
        world.pids[slot],
        handle.raw(),
        world.files.info(node).map_err(lookup_error)?.length
    );
    Ok(0)
}
fn create(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    use deados_kernel::io::{Basic, Kind};
    writable(world, slot, frame.r10, 8)?;
    let io = IoStatus::capture(world, slot, frame.r9)?;
    disjoint(world, slot, frame.r10, 8, frame.r9, 16)?;
    let args: [u64; 7] = world
        .read(slot, frame.rsp.checked_add(40).ok_or(FAULT)?)
        .map_err(|_| FAULT)?;
    let disposition = args[3] as u32;
    let options = args[4] as u32;
    let share = args[2] as u32;
    if disposition > 5 {
        return Err(INVALID);
    }
    if args[6] as u32 != 0 {
        return Err(UNSUPPORTED);
    }
    if options & 1 != 0 && !matches!(disposition, 1 | 2 | 3) {
        return Err(INVALID);
    }
    let name = capture_name(world, slot, frame.r8)?;
    let mut canonical = [0; 512];
    let mut canonical_len = 0;
    let existing = match lookup_native(
        world,
        &name.path[..name.units],
        name.flags & 0x40 != 0,
        &mut canonical,
    ) {
        Ok((node, len)) => {
            canonical_len = len;
            Some(node)
        }
        Err(0xc0000034) if matches!(disposition, 0 | 2 | 3 | 5) => None,
        Err(status) => return Err(status),
    };
    if disposition == 2 && existing.is_some() {
        return Err(0xc0000035);
    }
    let changing = existing.is_none() || matches!(disposition, 0 | 4 | 5);
    if changing
        && world.storage.as_ref().is_some_and(|s| {
            s.store
                .borrow()
                .lazy_path(&name.path[..name.units])
                .is_some()
        })
    {
        return Err(0xc0000022);
    }

    let capacity = if changing && existing.is_none_or(|node| node.kind() == Kind::File) {
        crate::io::Stores::file_limit(&name.path[..name.units]).map_err(storage_error)?
    } else {
        deados_kernel::io::fs::CAPACITY
    };
    if changing {
        if args[1] as u32 & !0xb7 != 0 {
            return Err(UNSUPPORTED);
        }
        if args[0] != 0 {
            if args[0] & 7 != 0 {
                return Err(ALIGN);
            }
            let allocation: i64 = world.read(slot, args[0]).map_err(|_| FAULT)?;
            if allocation < 0 {
                return Err(INVALID);
            }
            if allocation as u64 > capacity as u64 {
                return Err(0xc000007f);
            }
        }
    }
    let token = world
        .processes
        .inspect(world.process_refs[slot].as_ref().unwrap())
        .unwrap()
        .token()
        .clone();
    let kind = existing.map_or(
        if options & 1 != 0 {
            Kind::Directory
        } else {
            Kind::File
        },
        |n| n.kind(),
    );
    if name.trailing && kind != Kind::Directory {
        return Err(0xc0000103);
    }
    let can_write = if let Some(node) = existing {
        world.files.info(node).map_err(lookup_error)?.writable
    } else {
        kind == Kind::Directory || args[1] & 1 == 0
    };
    let access = FileDescription::admit(kind, can_write, &token, frame.rdx as u32, share, options)
        .map_err(|e| e.status())?;
    if changing
        && (world.file_objects.statistics().objects >= 64
            || world
                .processes
                .inspect(world.process_refs[slot].as_ref().unwrap())
                .unwrap()
                .handles()
                .available()
                == 0)
    {
        return Err(0xc000009a);
    }
    let (node, information) = if let Some(node) = existing {
        if matches!(disposition, 0 | 4 | 5) {
            if kind != Kind::File {
                return Err(0xc00000ba);
            }
            if access & if disposition == 0 { 0x10000 } else { 2 } == 0 {
                return Err(0xc0000022);
            }
        }
        if disposition == 0 {
            FileDescription::admit(
                Kind::File,
                args[1] & 1 == 0,
                &token,
                frame.rdx as u32,
                share,
                options,
            )
            .map_err(|e| e.status())?;
            world
                .files
                .can_supersede(node, &name.path[..name.units])
                .map_err(lookup_error)?;
            let opened =
                FileDescription::new(&world.files, node, &token, frame.rdx as u32, share, options)
                    .map_err(|e| e.status())?;
            if world
                .file_objects
                .bodies()
                .any(|other| !opened.compatible(other))
            {
                return Err(0xc0000043);
            }
            let time = world.clock.file_time().ok_or(0xc0000185u32)?;
            let basic = Basic {
                times: [time; 4],
                attributes: (args[1] as u32 & 0x27) | 32,
            };
            world.preserve_unlinked_file(node)?;
            let id = world
                .storage
                .as_mut()
                .ok_or(UNSUPPORTED)?
                .store
                .get_mut()
                .supersede(node.identifier(), basic)
                .map_err(storage_error)?;
            world
                .files
                .unlink(node)
                .expect("admitted superseded node retirement");
            let next = world
                .files
                .install_persistent(&name.path[..name.units], Kind::File, basic, 0, capacity, id)
                .expect("admitted superseded node publication");
            (next, 0)
        } else {
            (node, if matches!(disposition, 4 | 5) { 3 } else { 1 })
        }
    } else {
        world
            .files
            .can_create(&name.path[..name.units])
            .map_err(lookup_error)?;
        let time = world.clock.file_time().ok_or(0xc0000185u32)?;
        let basic = Basic {
            times: [time; 4],
            attributes: (args[1] as u32 & 0x27) | if kind == Kind::Directory { 16 } else { 32 },
        };
        let id = world
            .storage
            .as_mut()
            .ok_or(UNSUPPORTED)?
            .store
            .get_mut()
            .create(&name.path[..name.units], kind, basic)
            .map_err(storage_error)?;
        (
            world
                .files
                .install_persistent(&name.path[..name.units], kind, basic, 0, capacity, id)
                .expect("admitted durable File creation publication"),
            2,
        )
    };
    let handle = publish(
        world,
        slot,
        node,
        name.flags,
        frame.rdx as u32,
        share,
        options,
        &canonical[..canonical_len],
    )?;
    if information == 3 {
        let changed = (|| {
            let info = world.files.info(node).map_err(lookup_error)?;
            if info.images != 0 || info.sections != 0 {
                return Err(0xc0000243);
            }
            info.revision.checked_add(2).ok_or(0xc000009au32)?;
            let time = world.clock.file_time().ok_or(0xc0000185u32)?;
            let mut basic = info.basic;
            basic.attributes |= (args[1] as u32 & 0x27) | 32;
            basic.times[2] = time;
            basic.times[3] = time;
            world
                .files
                .can_publish_persistent(node, 0)
                .map_err(lookup_error)?;
            world.commit_persistent_file(node, 0, basic, 0, 0)?;
            Ok::<(), u32>(())
        })();
        if let Err(status) = changed {
            let _ = world.close(slot, handle, false);
            return Err(status);
        }
    }
    world
        .write(slot, frame.r10, &u64::from(handle.raw()))
        .map_err(|_| FAULT)?;
    io.publish(world, slot, 0, information)?;
    Ok(0)
}
fn read(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    let args: [u64; 5] = world
        .read(slot, frame.rsp.checked_add(40).ok_or(FAULT)?)
        .map_err(|_| FAULT)?;
    if frame.rdx != 0 || frame.r8 != 0 || frame.r9 != 0 || args[4] != 0 {
        return Err(UNSUPPORTED);
    }
    let offset = if args[3] == 0 {
        None
    } else {
        if args[3] & 3 != 0 {
            return Err(ALIGN);
        }
        let value: i64 = world.read(slot, args[3]).map_err(|_| FAULT)?;
        match value {
            -2 => None,
            value if value >= 0 => Some(value as u64),
            _ => return Err(INVALID),
        }
    };
    let length = args[2] as u32 as usize;
    let description = file(world, slot, frame.r10, 1)?;
    let node = description.node();
    let plan = description
        .prepare_read(&world.files, offset, length)
        .map_err(|e| e.status())?;
    let io = IoStatus::capture(world, slot, args[0])?;
    writable(world, slot, args[1], length)?;
    disjoint(world, slot, args[0], 16, args[1], length)?;
    if !world.read_file_cache(slot, node, plan.offset(), plan.bytes(), args[1])? {
        let mut output = [0; 512];
        let mut at = 0;
        while at < plan.bytes() {
            let count = plan
                .copy_window(&world.files, at, &mut output)
                .map_err(|e| e.status())?;
            world
                .copy_to_user(slot, args[1] + at as u64, &output[..count])
                .map_err(|_| FAULT)?;
            at += count;
        }
    }
    let process = world
        .processes
        .inspect(world.process_refs[slot].as_ref().unwrap())
        .unwrap();
    let reference = process
        .handles()
        .reference(Handle::from_raw(frame.r10 as u32), 1)
        .map_err(object_error)?;
    let completed = world
        .file_objects
        .inspect_mut(reference)
        .map_err(object_error)?
        .complete_read(&world.files, plan)
        .map_err(|e| e.status())?;
    io.publish(world, slot, completed.status, completed.bytes)?;
    let _ = writeln!(
        Serial::emergency(),
        "deados: file read pid={} bytes={} status={:#x}",
        world.pids[slot],
        completed.bytes,
        completed.status
    );
    Ok(completed.status)
}
fn write(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    let args: [u64; 5] = world
        .read(slot, frame.rsp.checked_add(40).ok_or(FAULT)?)
        .map_err(|_| FAULT)?;
    if frame.rdx != 0 || frame.r8 != 0 || frame.r9 != 0 || args[4] != 0 {
        return Err(UNSUPPORTED);
    }
    let (offset, append) = if args[3] == 0 {
        (None, false)
    } else {
        if args[3] & 3 != 0 {
            return Err(ALIGN);
        }
        let at: i64 = world.read(slot, args[3]).map_err(|_| FAULT)?;
        match at {
            -1 => (None, true),
            -2 => (None, false),
            at if at >= 0 => (Some(at as u64), false),
            _ => return Err(INVALID),
        }
    };
    let length = args[2] as u32 as usize;
    let description = file(world, slot, frame.r10, 0)?;
    let node = description.node();
    let durable = world.files.info(node).map_err(lookup_error)?.linked;
    let plan = description
        .prepare_write(
            &world.files,
            granted(world, slot, frame.r10)?,
            offset,
            append,
            length,
        )
        .map_err(|e| e.status())?;
    let io = IoStatus::capture(world, slot, args[0])?;
    if length != 0
        && !world
            .task(slot)
            .space
            .as_ref()
            .unwrap()
            .permits(args[1], length as u64, Access::Read)
    {
        return Err(FAULT);
    }
    if length != 0 {
        let at = plan.offset() as usize;
        let end = at + length;
        let size = (world
            .files
            .info(node)
            .map_err(lookup_error)?
            .length
            .unwrap() as usize)
            .max(end);
        let time = world.clock.file_time().ok_or(0xc0000185u32)?;
        let mut basic = world.files.info(node).map_err(lookup_error)?.basic;
        basic.times[2] = time;
        basic.times[3] = time;
        basic.attributes |= 32;
        if length > deados_kernel::io::fs::CAPACITY {
            world.write_large_file(slot, node, size, basic, at, length, args[1])?;
        } else {
            let mut input = [0; 512];
            let mut captured = 0;
            while captured < length {
                let take = (length - captured).min(input.len());
                world
                    .capture_user(slot, args[1] + captured as u64, &mut input[..take])
                    .map_err(|_| FAULT)?;
                world.storage.as_mut().unwrap().scratch[captured..captured + take]
                    .copy_from_slice(&input[..take]);
                captured += take;
            }
            if !world.commit_cached_file_write(node, size, basic, at, length)? {
                world.commit_persistent_file(node, size, basic, at, length)?;
            }
        }
    }
    let reference = world
        .processes
        .inspect(world.process_refs[slot].as_ref().unwrap())
        .unwrap()
        .handles()
        .reference(Handle::from_raw(frame.r10 as u32), 0)
        .map_err(object_error)?;
    let completed = world
        .file_objects
        .inspect_mut(reference)
        .map_err(object_error)?
        .complete_write(&world.files, plan)
        .map_err(|e| e.status())?;
    io.publish(world, slot, completed.status, completed.bytes)?;
    let _ = writeln!(
        Serial::emergency(),
        "deados: file written pid={} bytes={} durable={durable}",
        world.pids[slot],
        completed.bytes
    );
    Ok(0)
}
fn flush(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    let node = file(world, slot, frame.r10, 0)?.node();
    if granted(world, slot, frame.r10)? & 6 == 0 {
        return Err(0xc0000022);
    }
    let io = IoStatus::capture(world, slot, frame.rdx)?;
    world.flush_cached_file(node)?;
    world
        .storage
        .as_mut()
        .ok_or(UNSUPPORTED)?
        .store
        .get_mut()
        .flush_id(node.identifier())
        .map_err(storage_error)?;
    io.publish(world, slot, 0, 0)?;
    Ok(0)
}
fn end_of_file(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    if frame.r9 as u32 != 8 {
        return Err(0xc0000004);
    }
    if frame.r8 & 7 != 0 {
        return Err(ALIGN);
    }
    let io = IoStatus::capture(world, slot, frame.rdx)?;
    let length: i64 = world.read(slot, frame.r8).map_err(|_| FAULT)?;
    if length < 0 {
        return Err(INVALID);
    }
    let node = file(world, slot, frame.r10, 2)?.node();
    let info = world.files.info(node).map_err(lookup_error)?;
    if !info.writable {
        return Err(0xc0000022);
    }
    if info.images != 0 || info.sections != 0 {
        return Err(0xc0000243);
    }
    let capacity = world.files.capacity(node).map_err(lookup_error)?;
    let length = usize::try_from(length)
        .ok()
        .filter(|len| *len <= capacity)
        .ok_or(0xc000007fu32)?;
    info.revision.checked_add(1).ok_or(0xc000009au32)?;
    let time = world.clock.file_time().ok_or(0xc0000185u32)?;
    let mut basic = info.basic;
    basic.times[2] = time;
    basic.times[3] = time;
    basic.attributes |= 32;
    world.commit_persistent_file(node, length, basic, 0, 0)?;
    io.publish(world, slot, 0, 0)?;
    Ok(0)
}
fn query(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    let class = stack(world, slot, frame, 0)? as u32;
    let length = frame.r9 as u32 as usize;
    let mut output = [0; 40];
    if matches!(class, 9 | 18) {
        return query_name(world, slot, frame, class, length);
    }
    let required = match class {
        4 => 40,
        5 | 59 => 24,
        6 | 14 => 8,
        8 | 16 => 4,
        0 => return Err(0xc0000003),
        _ => return Err(UNSUPPORTED),
    };
    if length < required {
        return Err(0xc0000004);
    }
    if frame.r8 & 7 != 0 {
        return Err(ALIGN);
    }
    let io = IoStatus::capture(world, slot, frame.rdx)?;
    writable(world, slot, frame.r8, length)?;
    disjoint(world, slot, frame.rdx, 16, frame.r8, length)?;
    let description = file(world, slot, frame.r10, if class == 4 { 0x80 } else { 0 })?;
    match class {
        4 => {
            output = world
                .files
                .info(description.node())
                .map_err(lookup_error)?
                .basic
                .wire()
        }
        5 => output[..24].copy_from_slice(
            &description
                .standard_information(&world.files)
                .map_err(|e| e.status())?,
        ),
        6 => output[..8].copy_from_slice(&description.node().identifier().to_le_bytes()),
        8 => output[..4].copy_from_slice(&granted(world, slot, frame.r10)?.to_le_bytes()),
        14 => output[..8].copy_from_slice(
            &description
                .position()
                .map_err(|e| e.status())?
                .to_le_bytes(),
        ),
        16 => output[..4].copy_from_slice(&(description.options() & 0x3e).to_le_bytes()),
        59 => {
            output[..8].copy_from_slice(&description.node().volume_identifier().to_le_bytes());
            output[8..16].copy_from_slice(&description.node().identifier().to_le_bytes());
        }
        _ => unreachable!(),
    }
    world
        .copy_to_user(slot, frame.r8, &output[..required])
        .map_err(|_| FAULT)?;
    io.publish(world, slot, 0, required)?;
    Ok(0)
}
fn query_name(
    world: &mut World,
    slot: usize,
    frame: &Context,
    class: u32,
    length: usize,
) -> Result<u32, u32> {
    let header = if class == 18 { 100 } else { 4 };
    let minimum = if class == 18 { 104 } else { 4 };
    if length < minimum {
        return Err(0xc0000004);
    }
    if frame.r8 & 7 != 0 {
        return Err(ALIGN);
    }
    let io = IoStatus::capture(world, slot, frame.rdx)?;
    writable(world, slot, frame.r8, length)?;
    disjoint(world, slot, frame.rdx, 16, frame.r8, length)?;
    let description = file(world, slot, frame.r10, if class == 18 { 0x80 } else { 0 })?;
    let name = match description.link_name() {
        Some(name) => name,
        None => world
            .files
            .relative_name(description.node())
            .map_err(lookup_error)?,
    };
    let mut output = [0u8; 2148];
    let name_bytes = name.len() * 2;
    let copied = ((length - header) & !1).min(name_bytes);
    if class == 18 {
        output[..40].copy_from_slice(
            &world
                .files
                .info(description.node())
                .map_err(lookup_error)?
                .basic
                .wire(),
        );
        output[40..64].copy_from_slice(
            &description
                .standard_information(&world.files)
                .map_err(|e| e.status())?,
        );
        output[64..72].copy_from_slice(&description.node().identifier().to_le_bytes());
        output[76..80].copy_from_slice(&granted(world, slot, frame.r10)?.to_le_bytes());
        output[80..88].copy_from_slice(
            &description
                .position()
                .map_err(|e| e.status())?
                .to_le_bytes(),
        );
        output[88..92].copy_from_slice(&(description.options() & 0x3e).to_le_bytes());
    }
    output[header - 4..header].copy_from_slice(&(name_bytes as u32).to_le_bytes());
    for (out, unit) in output[header..header + copied]
        .chunks_exact_mut(2)
        .zip(name)
    {
        out.copy_from_slice(&unit.to_le_bytes());
    }
    let status = if copied < name_bytes { 0x80000005 } else { 0 };
    world
        .copy_to_user(slot, frame.r8, &output[..header + copied])
        .map_err(|_| FAULT)?;
    io.publish(world, slot, status, header + copied)?;
    Ok(status)
}
fn rename(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    let length = frame.r9 as u32 as usize;
    if length < 24 {
        return Err(0xc0000004);
    }
    if frame.r8 & 7 != 0 {
        return Err(ALIGN);
    }
    let io = IoStatus::capture(world, slot, frame.rdx)?;
    let header: [u8; 20] = world.read(slot, frame.r8).map_err(|_| FAULT)?;
    let root = u64::from_le_bytes(header[8..16].try_into().unwrap());
    let bytes = u32::from_le_bytes(header[16..20].try_into().unwrap()) as usize;
    if bytes == 0 || bytes & 1 != 0 {
        return Err(INVALID);
    }
    if bytes > 1024 {
        return Err(0xc0000106);
    }
    if 20 + bytes > length {
        return Err(0xc0000004);
    }
    let units = world
        .text(slot, frame.r8.checked_add(20).ok_or(FAULT)?, bytes / 2)
        .map_err(|_| FAULT)?;
    let name = resolve_name(world, slot, root, 0x40, &units[..bytes / 2])?;
    if name.trailing {
        return Err(0xc0000103);
    }
    let node = file(world, slot, frame.r10, 0x10000)?.node();
    let target = match world.files.lookup(None, &name.path[..name.units], true) {
        Ok(other) if other.same_file(node) => None,
        Ok(_) if header[0] == 0 => return Err(0xc0000035),
        Ok(other) => {
            let info = world.files.info(other).map_err(lookup_error)?;
            if other.kind() != deados_kernel::io::Kind::File || info.descriptions != 0 {
                return Err(0xc0000022);
            }
            Some(other)
        }
        Err(LookupError::MissingName) => None,
        Err(error) => return Err(lookup_error(error)),
    };
    world
        .files
        .can_rename_over(node, &name.path[..name.units], target)
        .map_err(lookup_error)?;
    world
        .storage
        .as_mut()
        .ok_or(UNSUPPORTED)?
        .store
        .get_mut()
        .rename_over(
            node.identifier(),
            &name.path[..name.units],
            target.map(|n| n.identifier()),
        )
        .map_err(storage_error)?;
    world
        .files
        .rename_over(node, &name.path[..name.units], target)
        .expect("admitted durable rename publication");
    io.publish(world, slot, 0, 0)?;
    Ok(0)
}
fn disposition(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    if (frame.r9 as u32) < 1 {
        return Err(0xc0000004);
    }
    let io = IoStatus::capture(world, slot, frame.rdx)?;
    let deleting: u8 = world.read(slot, frame.r8).map_err(|_| FAULT)?;
    let node = file(world, slot, frame.r10, 0x10000)?.node();
    if deleting != 0 {
        if !world.files.info(node).map_err(lookup_error)?.deleted {
            world.files.delete(node).map_err(lookup_error)?;
        }
    } else {
        world.files.restore(node).map_err(lookup_error)?;
    }
    io.publish(world, slot, 0, 0)?;
    Ok(0)
}
fn replace(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    use deados_kernel::io::Kind;
    let request: deados_abi::FileReplace = world.read(slot, frame.r10).map_err(|_| FAULT)?;
    if request.version != 1 || request.flags != 0 || request.reserved != 0 {
        return Err(INVALID);
    }
    let capture = |path: deados_abi::FilePath| -> Result<CapturedName, u32> {
        if path.reserved != 0 || path.units == 0 || path.units > 512 {
            return Err(INVALID);
        }
        if path.address & 1 != 0 {
            return Err(ALIGN);
        }
        let text = world
            .text(slot, path.address, path.units as usize)
            .map_err(|_| FAULT)?;
        resolve_name(world, slot, 0, 0x40, &text[..path.units as usize])
    };
    let dest_name = capture(request.destination)?;
    let src_name = capture(request.source)?;
    let backup =
        if request.backup.address == 0 && request.backup.units == 0 && request.backup.reserved == 0
        {
            None
        } else {
            Some(capture(request.backup)?)
        };
    let destination = world
        .files
        .lookup(None, &dest_name.path[..dest_name.units], true)
        .map_err(lookup_error)?;
    let source = world
        .files
        .lookup(None, &src_name.path[..src_name.units], true)
        .map_err(lookup_error)?;
    if dest_name.trailing || src_name.trailing || backup.as_ref().is_some_and(|b| b.trailing) {
        return Err(0xc0000103);
    }
    if source.same_file(destination)
        || source.kind() != Kind::File
        || destination.kind() != Kind::File
    {
        return Err(INVALID);
    }
    let token = world
        .processes
        .inspect(world.process_refs[slot].as_ref().unwrap())
        .unwrap()
        .token();
    for (node, access, share) in [(source, 0xc0150000, 0), (destination, 0x80110000, 7)] {
        let opened = FileDescription::new(&world.files, node, token, access, share, 0x60)
            .map_err(|e| e.status())?;
        if world
            .file_objects
            .bodies()
            .any(|other| !opened.compatible(other))
        {
            return Err(0xc0000043);
        }
    }
    world.files.can_delete(destination).map_err(lookup_error)?;
    let mut old_backup = None;
    if let Some(backup) = &backup {
        match world.files.lookup(None, &backup.path[..backup.units], true) {
            Ok(node) => {
                if node.same_file(source) || node.same_file(destination) {
                    return Err(INVALID);
                }
                if world.files.info(node).map_err(lookup_error)?.descriptions != 0 {
                    return Err(0xc0000022);
                }
                old_backup = Some(node);
            }
            Err(LookupError::MissingName) => {}
            Err(error) => return Err(lookup_error(error)),
        }
        world
            .files
            .can_rename_over(destination, &backup.path[..backup.units], old_backup)
            .map_err(lookup_error)?;
    }
    world
        .files
        .can_rename_over(
            source,
            &dest_name.path[..dest_name.units],
            Some(destination),
        )
        .map_err(lookup_error)?;
    world
        .files
        .info(source)
        .map_err(lookup_error)?
        .revision
        .checked_add(2)
        .ok_or(0xc000009au32)?;
    if backup.is_none() {
        world.preserve_unlinked_file(destination)?;
    }
    let basic = world
        .storage
        .as_mut()
        .ok_or(UNSUPPORTED)?
        .store
        .get_mut()
        .replace_file(
            source.identifier(),
            destination.identifier(),
            backup.as_ref().map(|b| &b.path[..b.units]),
            old_backup.map(|n| n.identifier()),
        )
        .map_err(storage_error)?;
    if let Some(backup) = &backup {
        world
            .files
            .rename_over(destination, &backup.path[..backup.units], old_backup)
            .expect("admitted replacement backup publication");
        world
            .files
            .rename(source, &dest_name.path[..dest_name.units])
            .expect("admitted replacement publication");
    } else {
        world
            .files
            .rename_over(
                source,
                &dest_name.path[..dest_name.units],
                Some(destination),
            )
            .expect("admitted replacement publication");
    }
    world
        .files
        .set_basic(source, basic)
        .expect("admitted creation-time merge");
    Ok(0)
}
fn set(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    match stack(world, slot, frame, 0)? as u32 {
        10 => return rename(world, slot, frame),
        13 => return disposition(world, slot, frame),
        _ => {}
    }
    if stack(world, slot, frame, 0)? as u32 == 20 {
        return end_of_file(world, slot, frame);
    }
    if stack(world, slot, frame, 0)? as u32 != 14 {
        return Err(UNSUPPORTED);
    }
    if frame.r9 as u32 != 8 {
        return Err(0xc0000004);
    }
    if frame.r8 & 7 != 0 {
        return Err(ALIGN);
    }
    let io = IoStatus::capture(world, slot, frame.rdx)?;
    let position: u64 = world.read(slot, frame.r8).map_err(|_| FAULT)?;
    let process = world
        .processes
        .inspect(world.process_refs[slot].as_ref().unwrap())
        .unwrap();
    if frame.r10 > u32::MAX as u64 {
        return Err(0xc0000008);
    }
    let reference = process
        .handles()
        .reference(Handle::from_raw(frame.r10 as u32), 0)
        .map_err(object_error)?;
    world
        .file_objects
        .inspect_mut(reference)
        .map_err(object_error)?
        .set_position(position)
        .map_err(|e| e.status())?;
    io.publish(world, slot, 0, 0)?;
    Ok(0)
}
fn enumerate(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    if frame.rdx != 0 || frame.r8 != 0 || frame.r9 != 0 {
        return Err(UNSUPPORTED);
    }
    let args: [u64; 6] = world
        .read(slot, frame.rsp.checked_add(40).ok_or(FAULT)?)
        .map_err(|_| FAULT)?;
    let length = args[2] as u32 as usize;
    let class =
        deados_kernel::io::directory::Class::from_native(args[3] as u32).map_err(|e| e.status())?;
    if args[1]
        & (if class == deados_kernel::io::directory::Class::Names {
            3
        } else {
            7
        })
        != 0
    {
        return Err(ALIGN);
    }
    let io = IoStatus::capture(world, slot, args[0])?;
    writable(world, slot, args[1], length)?;
    disjoint(world, slot, args[0], 16, args[1], length)?;
    let mut expression = [0u16; 128];
    let count = if args[5] == 0 {
        None
    } else {
        if args[5] & 7 != 0 {
            return Err(ALIGN);
        }
        let descriptor: [u8; 16] = world.read(slot, args[5]).map_err(|_| FAULT)?;
        let bytes = u16::from_le_bytes([descriptor[0], descriptor[1]]) as usize;
        if bytes & 1 != 0 {
            return Err(INVALID);
        }
        if bytes > 256 {
            return Err(0xc0000106);
        }
        let address = u64::from_le_bytes(descriptor[8..].try_into().unwrap());
        if bytes != 0 && address & 1 != 0 {
            return Err(ALIGN);
        }
        let output =
            unsafe { core::slice::from_raw_parts_mut(expression.as_mut_ptr().cast::<u8>(), bytes) };
        world
            .capture_user(slot, address, output)
            .map_err(|_| FAULT)?;
        Some(bytes / 2)
    };
    let mut staging = [0u8; 4096];
    let plan = {
        let desc = file(world, slot, frame.r10, 1)?;
        let path = world.files.name(desc.node()).map_err(lookup_error)?;
        let pattern = count.map(|count| &expression[..count]);
        let output = &mut staging[..length.min(4096)];
        if let Some(storage) = world.storage.as_ref() {
            let mut store = storage.store.try_borrow_mut().map_err(|_| 0xc0000185u32)?;
            if store.lazy_path(path).is_some() {
                desc.prepare_directory_with(class, args[4] as u32, pattern, output, |cursor| {
                    store.lazy_directory_item(path, desc.node().identifier(), cursor)
                })
            } else {
                desc.prepare_directory(&world.files, class, args[4] as u32, pattern, output)
            }
        } else {
            desc.prepare_directory(&world.files, class, args[4] as u32, pattern, output)
        }
        .map_err(|e| e.status())?
    };
    let completed = plan.completion();
    if completed.bytes != 0 {
        world
            .copy_to_user(slot, args[1], &staging[..completed.bytes])
            .map_err(|_| FAULT)?;
    }
    let process = world
        .processes
        .inspect(world.process_refs[slot].as_ref().unwrap())
        .unwrap();
    let reference = process
        .handles()
        .reference(Handle::from_raw(frame.r10 as u32), 1)
        .map_err(object_error)?;
    world
        .file_objects
        .inspect_mut(reference)
        .map_err(object_error)?
        .complete_directory(plan)
        .map_err(|e| e.status())?;
    io.publish(world, slot, completed.status, completed.bytes)?;
    let _ = writeln!(
        Serial::emergency(),
        "deados: directory query pid={} bytes={} status={:#x}",
        world.pids[slot],
        completed.bytes,
        completed.status
    );
    Ok(completed.status)
}
fn attributes(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    if frame.rdx & 7 != 0 {
        return Err(ALIGN);
    }
    let full = frame.rax == 0x151;
    writable(world, slot, frame.rdx, if full { 56 } else { 40 })?;
    let (node, _, _) = name(world, slot, frame.r10, &mut [0; 512])?;
    if full {
        let mut output = [0u8; 56];
        let basic = world.files.info(node).map_err(lookup_error)?.basic.wire();
        output[..32].copy_from_slice(&basic[..32]);
        let length = world
            .files
            .info(node)
            .map_err(lookup_error)?
            .length
            .unwrap_or(0);
        let allocation = world
            .files
            .capacity(node)
            .map(|bytes| bytes as u64)
            .unwrap_or(length);
        output[32..40].copy_from_slice(&allocation.to_le_bytes());
        output[40..48].copy_from_slice(&length.to_le_bytes());
        output[48..52].copy_from_slice(&basic[32..36]);
        world.write(slot, frame.rdx, &output).map_err(|_| FAULT)?;
    } else {
        world
            .write(
                slot,
                frame.rdx,
                &world.files.info(node).map_err(lookup_error)?.basic.wire(),
            )
            .map_err(|_| FAULT)?;
    }
    Ok(0)
}
pub(crate) fn call(world: &mut World, slot: usize, frame: &Context) -> u32 {
    match frame.rax {
        deados_abi::FILE_REPLACE_SERVICE => replace(world, slot, frame),
        0x33 => open(world, slot, frame),
        0x55 => create(world, slot, frame),
        0x6 => read(world, slot, frame),
        0x8 => write(world, slot, frame),
        0x4b => flush(world, slot, frame),
        0x11 => query(world, slot, frame),
        0x27 => set(world, slot, frame),
        0x3d | 0x151 => attributes(world, slot, frame),
        0x14d => enumerate(world, slot, frame),
        _ => Err(INVALID),
    }
    .unwrap_or_else(|status| status)
}
