//! Captured native File requests over the current process's real handle book.
//! Publication follows complete output admission and precedes no hidden wait.
use crate::{arch::user::Context, drivers::serial::Serial, process::desktop::World};
use core::fmt::Write;
use deados_kernel::{
    io::{Error as LookupError, FileDescription, Node},
    memory::{Access, UserLayout},
    objects::{self, Handle, HandleFlags},
};
pub(crate) mod streams;
const FAULT: u32 = 0xc0000005;
const INVALID: u32 = 0xc000000d;
const ALIGN: u32 = 0x80000002;
const UNSUPPORTED: u32 = 0xc00000bb;
/// Attribute bits NtCreateFile accepts; Windows rejects the others with
/// STATUS_INVALID_PARAMETER.
const VALID_ATTRIBUTES: u32 = 0x5affb7;
/// Attribute bits a created or overwritten file keeps (read-only, hidden,
/// system, archive, temporary and offline); ARCHIVE is always added.
const KEPT_ATTRIBUTES: u32 = 0x1127;
/// Attribute bits FileBasicInformation can change.
const SETTABLE_ATTRIBUTES: u32 = 0x1a3127;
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
        LookupError::CannotDelete => 0xc0000121,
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
fn argument(world: &World, slot: usize, frame: &Context, index: usize) -> Result<u64, u32> {
    world.arg(slot, frame, index).map_err(|_| FAULT)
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
fn word_size(world: &World, slot: usize) -> usize {
    if world.task(slot).layout == UserLayout::Compat32 {
        4
    } else {
        8
    }
}

fn read_word(bytes: &[u8], at: usize, word: usize) -> u64 {
    let mut value = [0; 8];
    value[..word].copy_from_slice(&bytes[at..at + word]);
    u64::from_le_bytes(value)
}

struct IoStatus {
    address: u64,
    word: usize,
    before: [u8; 16],
}
impl IoStatus {
    fn capture(world: &World, slot: usize, address: u64) -> Result<Self, u32> {
        if address & 3 != 0 {
            return Err(ALIGN);
        }
        let word = word_size(world, slot);
        let mut before = [0; 16];
        writable(world, slot, address, word * 2)?;
        world
            .capture_user(slot, address, &mut before[..word * 2])
            .map_err(|_| FAULT)?;
        Ok(Self {
            address,
            word,
            before,
        })
    }

    fn bytes(&self) -> usize {
        self.word * 2
    }
    fn publish(
        mut self,
        world: &mut World,
        slot: usize,
        status: u32,
        bytes: usize,
    ) -> Result<(), u32> {
        self.before[..4].copy_from_slice(&status.to_le_bytes());
        self.before[self.word..self.word * 2]
            .copy_from_slice(&(bytes as u64).to_le_bytes()[..self.word]);
        world
            .copy_to_user(slot, self.address, &self.before[..self.word * 2])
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
    let (root, flags, units, count) = capture_path(world, slot, address)?;
    resolve_name(world, slot, root, flags, &units[..count])
}

fn capture_path(world: &World, slot: usize, address: u64) -> Result<(u64, u32, [u16; 512], usize), u32> {
    // OBJECT_ATTRIBUTES uses one caller-width slot per member, including
    // the padding after Length and Attributes on AMD64.
    let word = word_size(world, slot);
    if address & (word as u64 - 1) != 0 {
        return Err(ALIGN);
    }
    let mut attributes = [0u8; 48];
    world
        .capture_user(slot, address, &mut attributes[..6 * word])
        .map_err(|_| FAULT)?;
    let dword = |at| u32::from_le_bytes(attributes[at..at + 4].try_into().unwrap());
    let pointer = |field| read_word(&attributes, field * word, word);
    if dword(0) as usize != 6 * word {
        return Err(INVALID);
    }
    let flags = dword(3 * word) & !0x200;
    if flags & !0x11ff2 != 0 {
        return Err(INVALID);
    }
    if flags & !0x1842 != 0 || pointer(4) != 0 || pointer(5) != 0 {
        return Err(UNSUPPORTED);
    }
    let (count, buffer) = capture_unicode(world, slot, pointer(2))?;
    if count & 1 != 0 {
        return Err(0xc0000033);
    }
    if count > 1024 {
        return Err(0xc0000106);
    }
    if count != 0 && buffer & 1 != 0 {
        return Err(ALIGN);
    }
    let units = if count == 0 { [0; 512] } else {
        world.text(slot, buffer, count / 2).map_err(|_| FAULT)?
    };
    Ok((pointer(1), flags, units, count / 2))
}

fn capture_unicode(world: &World, slot: usize, address: u64) -> Result<(usize, u64), u32> {
    let word = word_size(world, slot);
    if address & (word as u64 - 1) != 0 {
        return Err(ALIGN);
    }
    let mut descriptor = [0u8; 16];
    world
        .capture_user(slot, address, &mut descriptor[..word * 2])
        .map_err(|_| FAULT)?;
    let bytes = usize::from(u16::from_le_bytes([descriptor[0], descriptor[1]]));
    Ok((bytes, read_word(&descriptor, word, word)))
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
        let length = dos_native(world, &path[4..], &mut translated)?;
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
    let mut expanded = [0; 512];
    if let Some(len) = expand_aliases(
        world,
        &captured.path[..captured.units],
        flags & 0x40 != 0,
        &mut expanded,
    )? {
        captured.path[..len].copy_from_slice(&expanded[..len]);
        captured.units = len;
    }
    Ok(captured)
}

fn expand_aliases(
    world: &World,
    path: &[u16],
    insensitive: bool,
    expanded: &mut [u16; 512],
) -> Result<Option<usize>, u32> {
    let Some(storage) = world.storage.as_ref() else {
        return Ok(None);
    };
    storage
        .store
        .try_borrow()
        .map_err(|_| 0xc0000185u32)?
        .expand_fat_aliases(path, insensitive, expanded)
        .map_err(|error| match error {
            deados_kernel::io::storage::Error::Range => 0xc0000106,
            _ => storage_error(error),
        })
}

/// The same mounted-drive admission is used by file opens and the loader.
pub(crate) fn dos_native(world: &World, path: &[u16], output: &mut [u16]) -> Result<usize, u32> {
    let length = deados_kernel::io::paths::dos_to_native(path, output)
        .map_err(|e| if e == 206 { 0xc0000106u32 } else { 0xc000003a })?;
    let letter = (path[0] as u8).to_ascii_uppercase() as u16;
    if letter != 67 {
        let storage = world.storage.as_ref().ok_or(0xc000003au32)?;
        let store = storage.store.borrow();
        if store.info(letter).is_none() {
            return Err(0xc000003a);
        }
        if !store.mounted(letter) {
            return Err(0xc000014f);
        }
    }
    Ok(length)
}

pub(crate) fn lookup_native(
    world: &mut World,
    path: &[u16],
    insensitive: bool,
    canonical: &mut [u16; 512],
) -> Result<(Node<'static>, usize), u32> {
    // Loader paths do not go through OBJECT_ATTRIBUTES capture.
    let mut expanded = [0; 512];
    let path = match expand_aliases(world, path, insensitive, &mut expanded)? {
        Some(len) => &expanded[..len],
        None => path,
    };
    lookup_expanded(world, path, insensitive, canonical)
}

fn lookup_expanded(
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
            world.files.touch(node);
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
/// On a writable on-demand volume, make the parent of `path` resident and
/// spell `path` with the parent's canonical name. Other paths are copied.
fn spell_new(
    world: &mut World,
    path: &[u16],
    insensitive: bool,
    out: &mut [u16; 1024],
) -> Result<(usize, bool), u32> {
    let lazy = world
        .storage
        .as_ref()
        .and_then(|s| s.store.borrow().lazy_writable(path))
        == Some(true);
    let end = path.iter().rposition(|&u| u == 92);
    let (Some(end), true) = (end, lazy) else {
        out[..path.len()].copy_from_slice(path);
        return Ok((path.len(), false));
    };
    let mut canonical = [0; 512];
    let (parent, _) =
        lookup_expanded(world, &path[..end], insensitive, &mut canonical).map_err(|status| {
            if status == 0xc0000034 {
                0xc000003a
            } else {
                status
            }
        })?;
    if parent.kind() != deados_kernel::io::Kind::Directory {
        return Err(0xc000003a);
    }
    let name = world.files.name(parent).map_err(lookup_error)?;
    let leaf = &path[end..];
    let len = name.len() + leaf.len();
    if len > out.len() {
        return Err(0xc0000106);
    }
    out[..name.len()].copy_from_slice(name);
    out[name.len()..len].copy_from_slice(leaf);
    Ok((len, true))
}
/// `spell_new` in place: on a writable on-demand volume, make the parent
/// resident and use its canonical spelling. Returns whether it applied.
fn respell(world: &mut World, name: &mut CapturedName) -> Result<bool, u32> {
    let mut spelled = [0; 1024];
    let (len, lazy) = spell_new(world, &name.path[..name.units], true, &mut spelled)?;
    name.path[..len].copy_from_slice(&spelled[..len]);
    name.units = len;
    Ok(lazy)
}
/// A directory on an on-demand volume must be empty on disk to be deleted.
fn require_empty(world: &mut World, node: Node<'static>) -> Result<(), u32> {
    if node.kind() != deados_kernel::io::Kind::Directory {
        return Ok(());
    }
    let Some(storage) = world.storage.as_mut() else {
        return Ok(());
    };
    match storage.store.get_mut().directory_empty(node.identifier()) {
        Ok(Some(false)) => Err(0xc0000101),
        Ok(_) => Ok(()),
        Err(error) => Err(storage_error(error)),
    }
}
fn name(
    world: &mut World,
    slot: usize,
    address: u64,
    canonical: &mut [u16; 512],
) -> Result<(Node<'static>, u32, usize), u32> {
    let name = capture_name(world, slot, address)?;
    resolve_captured(world, name, canonical)
}
fn resolve_captured(
    world: &mut World,
    name: CapturedName,
    canonical: &mut [u16; 512],
) -> Result<(Node<'static>, u32, usize), u32> {
    let (node, len) = lookup_expanded(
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
    created: bool,
) -> Result<Handle, u32> {
    let token = world.effective_token(slot)
        .clone();
    if options & 0x1000 != 0 {
        world.files.can_delete(node).map_err(lookup_error)?;
    }
    let mut description =
        FileDescription::for_open(&world.files, node, &token, desired, share, options, created)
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
fn arm_cleanup(world: &mut World, slot: usize, handle: Handle, options: u32) -> Result<(), u32> {
    if options & 0x1000 == 0 {
        return Ok(());
    }
    let result = (|| {
        let process = world.processes.inspect(world.process_refs[slot].as_ref().unwrap()).unwrap();
        let object = process.handles().reference(handle, 0x10000).map_err(object_error)?;
        let description = world.file_objects.inspect_mut(object).map_err(object_error)?;
        world.files.arm_delete_on_close(description.node()).map_err(lookup_error)?;
        description.arm_delete_on_close();
        Ok(())
    })();
    if result.is_err() {
        let _ = world.close(slot, handle, false);
    }
    result
}
fn write_handle(world: &mut World, slot: usize, address: u64, handle: Handle) -> Result<(), u32> {
    let word = word_size(world, slot);
    let bytes = u64::from(handle.raw()).to_le_bytes();
    world
        .copy_to_user(slot, address, &bytes[..word])
        .map_err(|_| FAULT)
}

fn pipe_rights(access: u32) -> Result<u32, u32> {
    match access {
        0x80100000 => Ok(1),
        0x40100000 | 0x40100080 => Ok(2),
        _ => Err(UNSUPPORTED),
    }
}

fn publish_pipe(
    world: &mut World, slot: usize, raw: u32, output: u64, io: IoStatus, information: usize,
) -> Result<u32, u32> {
    let handle = Handle::from_raw(raw);
    if let Err(status) = write_handle(world, slot, output, handle)
        .and_then(|_| io.publish(world, slot, 0, information))
    {
        world.close(slot, handle, true).expect("unpublished pipe");
        return Err(status);
    }
    Ok(0)
}

pub(crate) fn create_unnamed_pipe(world: &mut World, slot: usize, packet: u64) -> Result<u32, u32> {
    let [output, attributes, status, access, share, quotas, timeout]: [u64; 7] =
        world.read(slot, packet).map_err(|_| FAULT)?;
    let word = word_size(world, slot);
    writable(world, slot, output, word)?;
    let io = IoStatus::capture(world, slot, status)?;
    disjoint(world, slot, output, word, status, io.bytes())?;
    let (root, flags, _, count) = capture_path(world, slot, attributes)?;
    let rights = pipe_rights(u32::try_from(access).map_err(|_| INVALID)?)?;
    if count != 0 || root == 0 || flags & !0x42 != 0 || share != u64::from(3 - rights) {
        return Err(UNSUPPORTED);
    }
    let interval: i64 = world.read(slot, timeout).map_err(|_| FAULT)?;
    if interval > 0 {
        return Err(UNSUPPORTED);
    }
    let ms = u32::try_from(interval.unsigned_abs().div_ceil(10_000)).map_err(|_| INVALID)?;
    let h = world.create_unnamed_pipe(slot, root, rights, flags & 2 != 0, quotas, ms)?;
    publish_pipe(world, slot, h, output, io, 2)
}

fn open(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    let word = word_size(world, slot);
    writable(world, slot, frame.arg(0), word)?;
    let io = IoStatus::capture(world, slot, frame.arg(3))?;
    disjoint(world, slot, frame.arg(0), word, frame.arg(3), io.bytes())?;
    let share = argument(world, slot, frame, 4)? as u32;
    let options = argument(world, slot, frame, 5)? as u32;
    let mut canonical = [0; 512];
    let (root, flags, units, count) = capture_path(world, slot, frame.arg(2))?;
    let path = &units[..count];
    let pipe_root = root == 0 && path.iter().copied().eq("\\Device\\NamedPipe\\".encode_utf16());
    if pipe_root || (path.is_empty() && root != 0 && world.is_pipe_endpoint(slot, root)) {
        if flags & !0x42 != 0 {
            return Err(UNSUPPORTED);
        }
        let access = frame.arg(1) as u32;
        let handle = if pipe_root {
            if access != 0x80100000 || share != 3 || options != 0x20 {
                return Err(UNSUPPORTED);
            }
            world.open_pipe_directory(slot, flags & 2 != 0)?
        } else {
            if share != 0 || options != 0x60 {
                return Err(UNSUPPORTED);
            }
            world.connect_unnamed_pipe(slot, root, pipe_rights(access)?, flags & 2 != 0)?
        };
        return publish_pipe(world, slot, handle, frame.arg(0), io, 1);
    }
    let name = resolve_name(world, slot, root, flags, path)?;
    let (node, flags, len) = resolve_captured(world, name, &mut canonical)?;
    let handle = publish(
        world,
        slot,
        node,
        flags,
        frame.arg(1) as u32,
        share,
        options,
        &canonical[..len],
        false,
    )?;
    arm_cleanup(world, slot, handle, options)?;
    write_handle(world, slot, frame.arg(0), handle)?;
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
    let word = word_size(world, slot);
    writable(world, slot, frame.arg(0), word)?;
    let io = IoStatus::capture(world, slot, frame.arg(3))?;
    disjoint(world, slot, frame.arg(0), word, frame.arg(3), io.bytes())?;
    let args: [u64; 7] = world.args(slot, frame, 4).map_err(|_| FAULT)?;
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
    let name = capture_name(world, slot, frame.arg(2))?;
    let mut canonical = [0; 512];
    let mut canonical_len = 0;
    let existing = match lookup_expanded(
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
            s.store.borrow().lazy_writable(&name.path[..name.units]) == Some(false)
        })
    {
        return Err(0xc0000022);
    }

    let capacity = if changing
        && existing.is_none_or(|node| node.kind() == Kind::File)
        && let Some(storage) = world.storage.as_ref()
    {
        storage
            .store
            .borrow()
            .file_limit(&name.path[..name.units])
            .map_err(storage_error)?
    } else {
        deados_kernel::io::fs::STAGING_BYTES
    };
    if changing {
        if args[1] as u32 & !VALID_ATTRIBUTES != 0 {
            return Err(INVALID);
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
    let token = world.effective_token(slot)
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
    // The handle that creates a read-only file may still write it.
    let allowed = if let Some(node) = existing {
        let info = world.files.info(node).map_err(lookup_error)?;
        FileDescription::grantable(kind, info.writable, info.read_only)
    } else {
        FileDescription::grantable(kind, true, false)
    };
    let access = FileDescription::admit(kind, allowed, &token, frame.arg(1) as u32, share, options)
        .map_err(|e| e.status())?;
    if options & 0x1000 != 0 {
        if changing && args[1] & 1 != 0 { return Err(0xc0000121); }
        if let Some(node) = existing {
            world.files.can_delete(node).map_err(lookup_error)?;
            require_empty(world, node)?;
        }
    }
    if changing
        && (world.file_objects.statistics().objects >= crate::process::desktop::FILE_OBJECTS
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
            // Replacing a read-only file, or dropping its hidden or system
            // attribute, is refused as in Windows.
            let current = world
                .files
                .info(node)
                .map_err(lookup_error)?
                .basic
                .attributes;
            if current & 1 != 0 || current & 6 & !(args[1] as u32) != 0 {
                return Err(0xc0000022);
            }
        }
        if disposition == 0 {
            FileDescription::admit(
                Kind::File,
                FileDescription::grantable(Kind::File, true, false),
                &token,
                frame.arg(1) as u32,
                share,
                options,
            )
            .map_err(|e| e.status())?;
            world
                .files
                .can_supersede(node, &name.path[..name.units])
                .map_err(lookup_error)?;
            let opened = FileDescription::new(
                &world.files,
                node,
                &token,
                frame.arg(1) as u32,
                share,
                options,
            )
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
                attributes: (args[1] as u32 & KEPT_ATTRIBUTES) | 32,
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
        let mut spelled = [0; 1024];
        let (len, lazy) = spell_new(
            world,
            &name.path[..name.units],
            name.flags & 0x40 != 0,
            &mut spelled,
        )?;
        let path = &spelled[..len];
        world.files.can_create(path).map_err(lookup_error)?;
        let time = world.clock.file_time().ok_or(0xc0000185u32)?;
        let basic = Basic {
            times: [time; 4],
            attributes: if kind == Kind::Directory {
                (args[1] as u32 & 0x27) | 16
            } else {
                (args[1] as u32 & KEPT_ATTRIBUTES) | 32
            },
        };
        let id = world
            .create_persistent_file(path, kind, basic)
            .map_err(storage_error)?;
        let node = if lazy {
            world.install_created_file(path, kind, basic, id)?
        } else {
            world
                .files
                .install_persistent(path, kind, basic, 0, capacity, id)
                .expect("admitted durable File creation publication")
        };
        (node, 2)
    };
    let handle = publish(
        world,
        slot,
        node,
        name.flags,
        frame.arg(1) as u32,
        share,
        options,
        &canonical[..canonical_len],
        matches!(information, 0 | 2),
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
            basic.attributes = (args[1] as u32 & KEPT_ATTRIBUTES) | 32;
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
    arm_cleanup(world, slot, handle, options)?;
    write_handle(world, slot, frame.arg(0), handle)?;
    io.publish(world, slot, 0, information)?;
    match information {
        2 => world.file_changed(node, 1, 0),
        0 | 3 => world.file_changed(node, 3, 0x1c),
        _ => {}
    }
    Ok(0)
}
fn read(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    let args: [u64; 5] = world.args(slot, frame, 4).map_err(|_| FAULT)?;
    if frame.arg(1) != 0 || frame.arg(2) != 0 || frame.arg(3) != 0 || args[4] != 0 {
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
    let description = file(world, slot, frame.arg(0), 1)?;
    let node = description.node();
    let plan = description
        .prepare_read(&world.files, offset, length)
        .map_err(|e| e.status())?;
    world.streams.check_io(description, plan.offset(), plan.bytes(), false)?;
    let io = IoStatus::capture(world, slot, args[0])?;
    writable(world, slot, args[1], length)?;
    disjoint(world, slot, args[0], io.bytes(), args[1], length)?;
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
        .reference(Handle::from_raw(frame.arg(0) as u32), 1)
        .map_err(object_error)?;
    let completed = world
        .file_objects
        .inspect_mut(reference)
        .map_err(object_error)?
        .complete_read(&world.files, plan)
        .map_err(|e| e.status())?;
    io.publish(world, slot, completed.status, completed.bytes)?;
    // A real UART moves about 11 KiB/s, so log only failed reads.
    if completed.status >> 30 == 3 && completed.status != 0xc000_0011 {
        let _ = writeln!(
            Serial::emergency(),
            "deados: file read pid={} bytes={} status={:#x}",
            world.pids[slot],
            completed.bytes,
            completed.status
        );
    }
    Ok(completed.status)
}
fn write(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    let args: [u64; 5] = world.args(slot, frame, 4).map_err(|_| FAULT)?;
    if frame.arg(1) != 0 || frame.arg(2) != 0 || frame.arg(3) != 0 || args[4] != 0 {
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
    let description = file(world, slot, frame.arg(0), 0)?;
    let node = description.node();
    let info = world.files.info(node).map_err(lookup_error)?;
    let persistent = world.files.persistent(node).map_err(lookup_error)?;
    let plan = description
        .prepare_write(
            &world.files,
            granted(world, slot, frame.arg(0))?,
            offset,
            append,
            length,
        )
        .map_err(|e| e.status())?;
    world.streams.check_io(description, plan.offset(), length, true)?;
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
        let size = (info.length.unwrap() as usize).max(end);
        let time = world.clock.file_time().ok_or(0xc0000185u32)?;
        let basic = file(world, slot, frame.arg(0), 0)?.written_basic(info.basic, time);
        if length > deados_kernel::io::fs::STAGING_BYTES {
            if !persistent {
                return Err(UNSUPPORTED);
            }
            world.write_large_file(slot, node, size, basic, at, length, args[1])?;
        } else {
            let mut input = [0; 512];
            let mut captured = 0;
            while captured < length {
                let take = (length - captured).min(input.len());
                world
                    .capture_user(slot, args[1] + captured as u64, &mut input[..take])
                    .map_err(|_| FAULT)?;
                world.storage.as_mut().ok_or(UNSUPPORTED)?.scratch[captured..captured + take]
                    .copy_from_slice(&input[..take]);
                captured += take;
            }
            if !persistent {
                let input = &world.storage.as_ref().ok_or(UNSUPPORTED)?.scratch[..length];
                world.files.write_at(node, plan.offset(), input, time).map_err(lookup_error)?;
            } else if !world.commit_cached_file_write(node, size, basic, at, length)? {
                world.commit_persistent_file(node, size, basic, at, length)?;
            }
        }
    }
    let reference = world
        .processes
        .inspect(world.process_refs[slot].as_ref().unwrap())
        .unwrap()
        .handles()
        .reference(Handle::from_raw(frame.arg(0) as u32), 0)
        .map_err(object_error)?;
    let completed = world
        .file_objects
        .inspect_mut(reference)
        .map_err(object_error)?
        .complete_write(&world.files, plan)
        .map_err(|e| e.status())?;
    io.publish(world, slot, completed.status, completed.bytes)?;
    if completed.bytes != 0 && info.linked {
        let resized = world.files.info(node).is_ok_and(|after| after.length != info.length);
        world.file_changed(node, 3, if resized { 0x18 } else { 0x10 });
    }
    Ok(0)
}
fn flush(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    let node = file(world, slot, frame.arg(0), 0)?.node();
    if granted(world, slot, frame.arg(0))? & 6 == 0 {
        return Err(0xc0000022);
    }
    let io = IoStatus::capture(world, slot, frame.arg(1))?;
    // RAM files have no device cache. Their writes complete synchronously.
    if world.files.persistent(node).map_err(lookup_error)? {
        world.flush_cached_file(node)?;
        world
            .storage
            .as_mut()
            .ok_or(UNSUPPORTED)?
            .store
            .get_mut()
            .flush_id(node.identifier())
            .map_err(storage_error)?;
    }
    io.publish(world, slot, 0, 0)?;
    Ok(0)
}
fn end_of_file(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    if frame.arg(3) as u32 != 8 {
        return Err(0xc0000004);
    }
    if frame.arg(2) & 7 != 0 {
        return Err(ALIGN);
    }
    let io = IoStatus::capture(world, slot, frame.arg(1))?;
    let length: i64 = world.read(slot, frame.arg(2)).map_err(|_| FAULT)?;
    if length < 0 {
        return Err(INVALID);
    }
    let description = file(world, slot, frame.arg(0), 2)?;
    let node = description.node();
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
    let basic = description.written_basic(info.basic, time);
    if world.files.persistent(node).map_err(lookup_error)? {
        world.commit_persistent_file(node, length, basic, 0, 0)?;
    } else {
        world.files.set_len(node, length as u64, time).map_err(lookup_error)?;
    }
    world.file_changed(node, 3, 0x18);
    io.publish(world, slot, 0, 0)?;
    Ok(0)
}
fn query(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    let class = argument(world, slot, frame, 4)? as u32;
    let length = frame.arg(3) as u32 as usize;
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
    if frame.arg(2) & 7 != 0 {
        return Err(ALIGN);
    }
    let io = IoStatus::capture(world, slot, frame.arg(1))?;
    writable(world, slot, frame.arg(2), length)?;
    disjoint(world, slot, frame.arg(1), io.bytes(), frame.arg(2), length)?;
    let description = file(world, slot, frame.arg(0), if class == 4 { 0x80 } else { 0 })?;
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
        8 => output[..4].copy_from_slice(&granted(world, slot, frame.arg(0))?.to_le_bytes()),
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
        .copy_to_user(slot, frame.arg(2), &output[..required])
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
    if frame.arg(2) & 7 != 0 {
        return Err(ALIGN);
    }
    let io = IoStatus::capture(world, slot, frame.arg(1))?;
    writable(world, slot, frame.arg(2), length)?;
    disjoint(world, slot, frame.arg(1), io.bytes(), frame.arg(2), length)?;
    let description = file(
        world,
        slot,
        frame.arg(0),
        if class == 18 { 0x80 } else { 0 },
    )?;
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
        output[76..80].copy_from_slice(&granted(world, slot, frame.arg(0))?.to_le_bytes());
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
        .copy_to_user(slot, frame.arg(2), &output[..header + copied])
        .map_err(|_| FAULT)?;
    io.publish(world, slot, status, header + copied)?;
    Ok(status)
}
fn rename(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    let length = frame.arg(3) as u32 as usize;
    // FILE_RENAME_INFORMATION contains a pointer-sized RootDirectory.
    // The UTF-16 name begins at byte 12 for I386 and byte 20 for AMD64.
    let word = word_size(world, slot);
    let offset = 2 * word + 4;
    if length < offset + 2 {
        return Err(0xc0000004);
    }
    if frame.arg(2) & (word as u64 - 1) != 0 {
        return Err(ALIGN);
    }
    let io = IoStatus::capture(world, slot, frame.arg(1))?;
    let mut header = [0; 20];
    world
        .capture_user(slot, frame.arg(2), &mut header[..offset])
        .map_err(|_| FAULT)?;
    let root = read_word(&header, word, word);
    let bytes = read_word(&header, 2 * word, 4) as usize;
    if bytes == 0 || bytes & 1 != 0 {
        return Err(INVALID);
    }
    if bytes > 1024 {
        return Err(0xc0000106);
    }
    if offset + bytes > length {
        return Err(0xc0000004);
    }
    let units = world
        .text(
            slot,
            frame.arg(2).checked_add(offset as u64).ok_or(FAULT)?,
            bytes / 2,
        )
        .map_err(|_| FAULT)?;
    let name = resolve_name(world, slot, root, 0x40, &units[..bytes / 2])?;
    if name.trailing {
        return Err(0xc0000103);
    }
    let node = file(world, slot, frame.arg(0), 0x10000)?.node();
    if !crate::io::Stores::same_volume(node.identifier(), &name.path[..name.units])
        .map_err(storage_error)?
    {
        return Err(0xc00000d4);
    }
    // On an on-demand volume the parent and a replaced file need not be
    // resident yet.
    let mut spelled = [0; 1024];
    let (len, lazy) = spell_new(world, &name.path[..name.units], true, &mut spelled)?;
    let destination = &spelled[..len];
    if lazy {
        let mut canonical = [0; 512];
        match lookup_expanded(world, destination, true, &mut canonical) {
            Ok(_) | Err(0xc0000034) => {}
            Err(status) => return Err(status),
        }
    }
    if node.kind() == deados_kernel::io::Kind::Directory
        && world
            .files
            .parent(destination)
            .is_ok_and(|parent| parent.same_file(node))
    {
        return Err(INVALID);
    }
    let target = match world.files.lookup(None, destination, true) {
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
        .can_rename_over(node, destination, target)
        .map_err(lookup_error)?;
    // Renaming a file sets its archive attribute, as on Windows.
    let info = world.files.info(node).map_err(lookup_error)?;
    info.revision.checked_add(2).ok_or(0xc000009au32)?;
    let mut basic = info.basic;
    if node.kind() == deados_kernel::io::Kind::File
        && !crate::io::Stores::external(node.identifier())
    {
        basic.mark_archived();
    }
    world
        .storage
        .as_mut()
        .ok_or(UNSUPPORTED)?
        .store
        .get_mut()
        .rename_over(
            node.identifier(),
            destination,
            target.map(|n| n.identifier()),
            basic,
        )
        .map_err(storage_error)?;
    world.file_changed(node, 4, 0);
    world
        .files
        .rename_over(node, destination, target)
        .expect("admitted durable rename publication");
    world
        .files
        .set_basic(node, basic)
        .expect("admitted rename attributes");
    world.file_changed(node, 5, 0);
    io.publish(world, slot, 0, 0)?;
    Ok(0)
}
/// FileBasicInformation. A zero time or attribute value leaves it as it is,
/// as do the times -1 and -2 that suspend or resume automatic updates.
fn basic_information(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    use deados_kernel::io::Kind;
    if (frame.arg(3) as u32) < 40 {
        return Err(0xc0000004);
    }
    if frame.arg(2) & 7 != 0 {
        return Err(ALIGN);
    }
    let io = IoStatus::capture(world, slot, frame.arg(1))?;
    let input: [u8; 40] = world.read(slot, frame.arg(2)).map_err(|_| FAULT)?;
    let node = file(world, slot, frame.arg(0), 0x100)?.node();
    let info = world.files.info(node).map_err(lookup_error)?;
    let mut basic = info.basic;
    let times =
        core::array::from_fn(|i| i64::from_le_bytes(input[i * 8..i * 8 + 8].try_into().unwrap()));
    for (time, value) in basic.times.iter_mut().zip(times) {
        match value {
            -2..=0 => {}
            value if value > 0 => *time = value,
            _ => return Err(INVALID),
        }
    }
    let requested = u32::from_le_bytes(input[32..36].try_into().unwrap());
    if requested != 0 {
        basic.attributes = if node.kind() == Kind::Directory {
            if requested & 0x100 != 0 {
                return Err(INVALID);
            }
            (requested & SETTABLE_ATTRIBUTES) | 16
        } else if requested & 16 != 0 {
            return Err(INVALID);
        } else {
            match requested & SETTABLE_ATTRIBUTES {
                0 => 0x80,
                kept => kept,
            }
        };
    }
    if basic != info.basic {
        // Linked FAT32 files can publish their directory entry without
        // allocating or rewriting the payload. Keep the existing data path
        // for unlinked files and the other external formats.
        let external_data = crate::io::Stores::external(node.identifier())
            && !world
                .storage
                .as_ref()
                .is_some_and(|s| s.store.borrow().fat32_file(node.identifier()));
        if node.kind() == Kind::File && (!info.linked || external_data) {
            let length = info.length.unwrap_or(0) as usize;
            world.commit_persistent_file(node, length, basic, 0, 0)?;
        } else {
            world
                .files
                .can_set_basic(node, basic)
                .map_err(lookup_error)?;
            world
                .storage
                .as_mut()
                .ok_or(UNSUPPORTED)?
                .store
                .get_mut()
                .set_basic(node.identifier(), basic)
                .map_err(storage_error)?;
            world
                .files
                .set_basic(node, basic)
                .expect("admitted basic information");
        }
    }
    if basic != info.basic {
        let mut mask = u32::from(basic.attributes != info.basic.attributes) * 4;
        for (i, flag) in [64, 32, 16].into_iter().enumerate() {
            if basic.times[i] != info.basic.times[i] {
                mask |= flag;
            }
        }
        world.file_changed(node, 3, mask);
    }
    // Commit per-open settings only after the entire request succeeds.
    if times.iter().any(|time| *time < 0) {
        let reference = world
            .processes
            .inspect(world.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .handles()
            .reference(Handle::from_raw(frame.arg(0) as u32), 0x100)
            .map_err(object_error)?;
        world
            .file_objects
            .inspect_mut(reference)
            .map_err(object_error)?
            .set_time_updates(times);
    }
    io.publish(world, slot, 0, 0)?;
    Ok(0)
}
fn disposition(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    if (frame.arg(3) as u32) < 1 {
        return Err(0xc0000004);
    }
    let io = IoStatus::capture(world, slot, frame.arg(1))?;
    let deleting: u8 = world.read(slot, frame.arg(2)).map_err(|_| FAULT)?;
    let node = file(world, slot, frame.arg(0), 0x10000)?.node();
    if deleting != 0 {
        if !world.files.info(node).map_err(lookup_error)?.deleted {
            require_empty(world, node)?;
            world.files.delete(node).map_err(lookup_error)?;
            world.file_changed(node, 2, 0);
        }
    } else {
        let deleted = world.files.info(node).map_err(lookup_error)?.deleted;
        world.files.restore(node).map_err(lookup_error)?;
        if deleted {
            world.file_changed(node, 1, 0);
        }
    }
    io.publish(world, slot, 0, 0)?;
    Ok(0)
}
fn replace(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    use deados_kernel::io::Kind;
    let request: deados_abi::FileReplace = world.read(slot, frame.arg(0)).map_err(|_| FAULT)?;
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
    let mut dest_name = capture(request.destination)?;
    let mut src_name = capture(request.source)?;
    let mut backup =
        if request.backup.address == 0 && request.backup.units == 0 && request.backup.reserved == 0
        {
            None
        } else {
            Some(capture(request.backup)?)
        };
    // On an on-demand volume the files and the backup's directory need not
    // be resident yet.
    let lazy = respell(world, &mut dest_name)?;
    respell(world, &mut src_name)?;
    if let Some(backup) = &mut backup {
        respell(world, backup)?;
    }
    if lazy {
        let mut canonical = [0; 512];
        for name in [&dest_name, &src_name] {
            lookup_expanded(world, &name.path[..name.units], true, &mut canonical)?;
        }
        if let Some(backup) = &backup {
            match lookup_expanded(world, &backup.path[..backup.units], true, &mut canonical) {
                Ok(_) | Err(0xc0000034) => {}
                Err(status) => return Err(status),
            }
        }
    }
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
    let token = world.effective_token(slot);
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
            &dest_name.path[..dest_name.units],
            backup.as_ref().map(|b| &b.path[..b.units]),
            old_backup.map(|n| n.identifier()),
        )
        .map_err(storage_error)?;
    world.file_changed(source, 4, 0);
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
    world.file_changed(source, 5, 0);
    if backup.is_some() {
        world.file_changed(destination, 1, 0);
    }
    Ok(0)
}
fn set(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    match argument(world, slot, frame, 4)? as u32 {
        4 => return basic_information(world, slot, frame),
        10 => return rename(world, slot, frame),
        13 => return disposition(world, slot, frame),
        _ => {}
    }
    if argument(world, slot, frame, 4)? as u32 == 20 {
        return end_of_file(world, slot, frame);
    }
    if argument(world, slot, frame, 4)? as u32 != 14 {
        return Err(UNSUPPORTED);
    }
    if frame.arg(3) as u32 != 8 {
        return Err(0xc0000004);
    }
    if frame.arg(2) & 7 != 0 {
        return Err(ALIGN);
    }
    let io = IoStatus::capture(world, slot, frame.arg(1))?;
    let position: u64 = world.read(slot, frame.arg(2)).map_err(|_| FAULT)?;
    let process = world
        .processes
        .inspect(world.process_refs[slot].as_ref().unwrap())
        .unwrap();
    if frame.arg(0) > u32::MAX as u64 {
        return Err(0xc0000008);
    }
    let reference = process
        .handles()
        .reference(Handle::from_raw(frame.arg(0) as u32), 0)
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
    if frame.arg(1) != 0 || frame.arg(2) != 0 || frame.arg(3) != 0 {
        return Err(UNSUPPORTED);
    }
    let args: [u64; 6] = world.args(slot, frame, 4).map_err(|_| FAULT)?;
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
    disjoint(world, slot, args[0], io.bytes(), args[1], length)?;
    let mut expression = [0u16; deados_filename::MAX_EXPRESSION];
    let count = if args[5] == 0 {
        None
    } else {
        let (bytes, address) = capture_unicode(world, slot, args[5])?;
        if bytes & 1 != 0 {
            return Err(INVALID);
        }
        if bytes > core::mem::size_of_val(&expression) {
            return Err(0xc0000106);
        }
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
        let desc = file(world, slot, frame.arg(0), 1)?;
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
                desc.prepare_directory_with(class, args[4] as u32, pattern, output, |cursor| {
                    deados_kernel::io::directory::Item::namespace_with_short(
                        &world.files,
                        desc.node(),
                        cursor,
                        |id| store.short_name(id),
                    )
                })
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
        .reference(Handle::from_raw(frame.arg(0) as u32), 1)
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
    if frame.arg(1) & 7 != 0 {
        return Err(ALIGN);
    }
    let full = frame.service() == 0x151;
    writable(world, slot, frame.arg(1), if full { 56 } else { 40 })?;
    let (node, _, _) = name(world, slot, frame.arg(0), &mut [0; 512])?;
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
        world
            .write(slot, frame.arg(1), &output)
            .map_err(|_| FAULT)?;
    } else {
        world
            .write(
                slot,
                frame.arg(1),
                &world.files.info(node).map_err(lookup_error)?.basic.wire(),
            )
            .map_err(|_| FAULT)?;
    }
    Ok(0)
}
pub(crate) fn call(world: &mut World, slot: usize, frame: &Context) -> u32 {
    match frame.service() {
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
