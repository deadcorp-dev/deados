//! Later DLL loads are staged against ordinary files, reservations and real
//! export dependencies. Only a complete mapped graph becomes process state.
use super::super::World;
use super::lifecycle::Transaction;
use super::{BINDINGS, DLL_IMAGE, ImageFiles, MODULES, SOURCE_BYTES, SOURCES};
use crate::{
    arch::physical::{self, Physical},
    drivers::serial::Serial,
};
use core::fmt::Write;
use deados_kernel::{
    io::Node,
    memory::Regions,
    process::{
        UnboundImage,
        modules::{Catalog, Error, ModuleName},
    },
};
use deados_pe::{File, Symbol};
type Modules = Catalog<'static, MODULES>;
fn module_error(error: Error) -> u32 {
    match error {
        Error::Missing(_) => 126,
        Error::Handle | Error::References => 6,
        Error::Capacity => 8,
        Error::Pe(deados_pe::Error::Unresolved) => 127,
        _ => 193,
    }
}
fn same(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a == b || *a <= 127 && *b <= 127 && (*a as u8).eq_ignore_ascii_case(&(*b as u8))
        })
}
pub(super) fn basename(path: &[u16]) -> Result<ModuleName, u32> {
    let leaf = path.rsplit(|c| matches!(*c, 47 | 92)).next().ok_or(87u32)?;
    let mut bytes = [0; 64];
    if leaf.is_empty() || leaf.len() > bytes.len() || leaf.iter().any(|c| *c > 127) {
        return Err(206);
    }
    for (out, c) in bytes.iter_mut().zip(leaf) {
        *out = *c as u8;
    }
    ModuleName::new(core::str::from_utf8(&bytes[..leaf.len()]).map_err(|_| 87u32)?)
        .map_err(module_error)
}
pub(super) fn qualified(path: &[u16]) -> bool {
    path.iter().any(|c| matches!(*c, 47 | 92 | 58))
}
fn current_directory(world: &World, slot: usize) -> Result<([u16; 512], usize), u32> {
    let parameters: u64 = world
        .read(slot, deados_kernel::process::startup::BASE + 0x20)
        .map_err(|_| 998u32)?;
    let descriptor: [u8; 16] = world.read(slot, parameters + 0x38).map_err(|_| 998u32)?;
    let length = usize::from(u16::from_le_bytes([descriptor[0], descriptor[1]]));
    if length & 1 != 0 {
        return Err(87);
    }
    let pointer = u64::from_le_bytes(descriptor[8..].try_into().unwrap());
    let text = world.text(slot, pointer, length / 2).map_err(|_| 998u32)?;
    Ok((text, length / 2))
}
pub(super) fn native_path(
    world: &World,
    slot: usize,
    path: &[u16],
) -> Result<([u16; 512], usize), u32> {
    let (cwd, length) = current_directory(world, slot)?;
    let name = basename(path)?;
    let parent = path
        .iter()
        .rposition(|c| matches!(*c, 47 | 92))
        .map_or(0, |i| i + 1);
    let count = parent + name.as_str().len();
    if count > 512 {
        return Err(206);
    }
    let mut expanded = [0; 512];
    expanded[..parent].copy_from_slice(&path[..parent]);
    for (out, byte) in expanded[parent..count]
        .iter_mut()
        .zip(name.as_str().bytes())
    {
        *out = u16::from(byte);
    }
    let mut absolute = [0; 512];
    let count = deados_filename::path::absolute(&expanded[..count], &cwd[..length], &mut absolute)?;
    if count < 3 || !matches!(absolute[0], 67 | 99) || absolute[1] != 58 {
        return Err(126);
    }
    let prefix = deados_abi::ascii_wide::<18>("\\Device\\BootVolume");
    let length = prefix.len() + count - 2;
    if length > 512 {
        return Err(206);
    }
    let mut native = [0; 512];
    native[..prefix.len()].copy_from_slice(&prefix);
    native[prefix.len()..length].copy_from_slice(&absolute[2..count]);
    Ok((native, length))
}
fn join_lookup(
    world: &World,
    directory: &[u16],
    name: ModuleName,
    native: bool,
) -> Option<Node<'static>> {
    let mut path = [0; 1024];
    let length = directory.len() + 1 + name.as_str().len();
    if length > path.len() {
        return None;
    }
    path[..directory.len()].copy_from_slice(directory);
    path[directory.len()] = 92;
    for (out, byte) in path[directory.len() + 1..length]
        .iter_mut()
        .zip(name.as_str().bytes())
    {
        *out = u16::from(byte);
    }
    if native {
        world.files.lookup(None, &path[..length], false).ok()
    } else {
        crate::syscall::process::lookup(world, &path[..length]).ok()
    }
}
pub(super) fn search(
    world: &World,
    slot: usize,
    name: ModuleName,
    system_only: bool,
) -> Result<Node<'static>, u32> {
    let application = world.modules[slot].path(0).ok_or(126u32)?;
    let parent = &application[..application.iter().rposition(|c| *c == 92).ok_or(126u32)?];
    let system = deados_abi::ascii_wide::<35>("\\Device\\BootVolume\\Windows\\System32");
    if !system_only {
        if let Some(node) = join_lookup(world, parent, name, true) {
            return Ok(node);
        }
    }
    if let Some(node) = join_lookup(world, &system, name, true) {
        return Ok(node);
    }
    if system_only {
        return Err(126);
    }
    for directory in ["C:\\Windows\\System", "C:\\Windows"] {
        let mut units = [0; 32];
        for (out, byte) in units.iter_mut().zip(directory.bytes()) {
            *out = u16::from(byte);
        }
        if let Some(node) = join_lookup(world, &units[..directory.len()], name, false) {
            return Ok(node);
        }
    }
    let (cwd, count) = current_directory(world, slot)?;
    if let Some(node) = join_lookup(world, &cwd[..count], name, false) {
        return Ok(node);
    }
    let parameters: u64 = world
        .read(slot, deados_kernel::process::startup::BASE + 0x20)
        .map_err(|_| 998u32)?;
    let address: u64 = world.read(slot, parameters + 0x80).map_err(|_| 998u32)?;
    let bytes: usize = world.read(slot, parameters + 0x3f0).map_err(|_| 998u32)?;
    if bytes < 4 || bytes > 8192 || bytes & 1 != 0 {
        return Err(87);
    }
    let mut environment = [0u16; 4096];
    let output =
        unsafe { core::slice::from_raw_parts_mut(environment.as_mut_ptr().cast::<u8>(), bytes) };
    physical::read_user(world.task(slot).space.as_ref().unwrap(), address, output)
        .map_err(|_| 998u32)?;
    let view = deados_parameters::environment::View::parse(&environment[..bytes / 2])
        .map_err(|_| 87u32)?;
    if let Some(path) = view.get(&[80, 65, 84, 72]) {
        for directory in path.split(|c| *c == 59).filter(|s| !s.is_empty()) {
            let directory = if directory.len() > 1
                && directory.first() == Some(&34)
                && directory.last() == Some(&34)
            {
                &directory[1..directory.len() - 1]
            } else {
                directory
            };
            if let Some(node) = join_lookup(world, directory, name, false) {
                return Ok(node);
            }
        }
    }
    Err(126)
}
/// Existing catalogue slices retain their source bytes. Form a mutable loan
/// only for a disjoint free hole, never for the whole still-borrowed arena.
unsafe fn capture(
    world: &World,
    slot: usize,
    node: Node<'static>,
    catalog: &Modules,
) -> Result<&'static [u8], u32> {
    let data = world.files.data(node).map_err(|_| 126u32)?;
    let pointer = unsafe {
        (&raw mut SOURCES)
            .cast::<[u8; SOURCE_BYTES]>()
            .add(slot)
            .cast::<u8>()
    };
    let mut offset = 0usize;
    loop {
        let end = offset
            .checked_add(data.len())
            .filter(|end| *end <= SOURCE_BYTES)
            .ok_or(8u32)?;
        let mut next = None;
        for index in 0..catalog.len() {
            let source = catalog.get(index).unwrap().file.bytes();
            let first = (source.as_ptr() as usize)
                .checked_sub(pointer as usize)
                .ok_or(193u32)?;
            let last = first
                .checked_add(source.len())
                .filter(|end| *end <= SOURCE_BYTES)
                .ok_or(193u32)?;
            if first < end && offset < last {
                next = Some(next.map_or(last, |n: usize| n.max(last)));
            }
        }
        if let Some(next) = next {
            offset = next;
            continue;
        }
        let storage = unsafe { core::slice::from_raw_parts_mut(pointer.add(offset), data.len()) };
        storage.copy_from_slice(data);
        return Ok(storage);
    }
}
fn add_node(
    world: &World,
    slot: usize,
    catalog: &mut Modules,
    regions: &mut Regions<256>,
    files: &mut ImageFiles,
    node: Node<'static>,
) -> Result<u64, u32> {
    let path = world.files.name(node).map_err(|_| 126u32)?;
    let name = basename(path)?;
    if let Some(index) = catalog.find(name.as_str()) {
        if !same(catalog.path(index).ok_or(126u32)?, path) {
            return Err(50);
        }
        return Ok(catalog.get(index).unwrap().base);
    }
    let token = world
        .processes
        .inspect(world.process_refs[slot].as_ref().ok_or(6u32)?)
        .map_err(|_| 6u32)?
        .token();
    super::admit_image(&world.files, &world.file_objects, token, node)?;
    let source = unsafe { capture(world, slot, node, catalog) }?;
    let file = File::parse(source).map_err(|_| 193u32)?;
    if file.characteristics & 0x2000 == 0 {
        return Err(193);
    }
    let reservation = regions
        .choose_image(file.preferred_base, u64::from(file.image_bytes))
        .map_err(|_| 8u32)?;
    if file.characteristics & 1 != 0 && reservation.base != file.preferred_base {
        return Err(487);
    }
    let index = catalog
        .add(name.as_str(), file, reservation.base)
        .map_err(module_error)?;
    catalog.set_path(index, path).map_err(module_error)?;
    regions.insert(reservation).map_err(|_| 8u32)?;
    *files.iter_mut().find(|entry| entry.is_none()).ok_or(8u32)? = Some((reservation.base, node));
    Ok(reservation.base)
}
fn dependencies(
    world: &World,
    slot: usize,
    catalog: &mut Modules,
    regions: &mut Regions<256>,
    files: &mut ImageFiles,
    system: bool,
) -> Result<(), u32> {
    while let Some(name) = catalog.missing_dependency().map_err(module_error)? {
        let node = search(world, slot, name, system)?;
        add_node(world, slot, catalog, regions, files, node)?;
    }
    for index in 0..catalog.len() {
        catalog.link_imports(index).map_err(module_error)?;
    }
    Ok(())
}
fn publish(
    world: &mut World,
    slot: usize,
    catalog: Modules,
    regions: Regions<256>,
    files: ImageFiles,
) -> Result<(), u32> {
    let first = world.modules[slot].len();
    // Validate every image and binding before publishing the first new page.
    for index in first..catalog.len() {
        let module = catalog.get(index).unwrap();
        let storage = unsafe { &mut *(&raw mut DLL_IMAGE) };
        let bindings = unsafe { &mut *(&raw mut BINDINGS) };
        UnboundImage::prepare_library(module.file.bytes(), storage, module.base)
            .map_err(|_| 193u32)?
            .bind(bindings, |library, symbol| {
                catalog.resolve(library, symbol).map_err(Error::pe)
            })
            .map_err(|_| 127u32)?;
    }
    if first < catalog.len() {
        world
            .edit_space(slot, |edit| {
                for index in first..catalog.len() {
                    let module = catalog.get(index).unwrap();
                    let storage = unsafe { &mut *(&raw mut DLL_IMAGE) };
                    let bindings = unsafe { &mut *(&raw mut BINDINGS) };
                    let image =
                        UnboundImage::prepare_library(module.file.bytes(), storage, module.base)
                            .expect("preflighted DLL")
                            .bind(bindings, |library, symbol| {
                                catalog.resolve(library, symbol).map_err(Error::pe)
                            })
                            .expect("preflighted imports");
                    if let Err(error) = edit.image(&image, &mut Physical) {
                        for previous in first..index {
                            let module = catalog.get(previous).unwrap();
                            edit.unmap_range(module.base, u64::from(module.file.image_bytes))
                                .expect("staged DLL rollback");
                        }
                        return Err(error);
                    }
                }
                Ok(())
            })
            .map_err(|_| 8u32)?;
        for index in first..catalog.len() {
            let module = catalog.get(index).unwrap();
            let _ = writeln!(
                Serial::emergency(),
                "deados: DLL loaded pid={} name={} base={:#x} bytes={}",
                world.pids[slot],
                module.name.as_str(),
                module.base,
                module.file.image_bytes
            );
        }
    }
    for (base, node) in files.iter().flatten() {
        if !world.image_files[slot]
            .iter()
            .flatten()
            .any(|(old, _)| old == base)
        {
            world.files.retain_image(*node).expect("admitted DLL image");
        }
    }
    world.image_files[slot] = files;
    world.task_mut(slot).regions = regions;
    world.modules[slot] = catalog;
    Ok(())
}
impl World {
    pub(crate) fn module_handle(&self, slot: usize, requested: Option<&[u16]>) -> Result<u64, u32> {
        let Some(name) = requested else {
            return self.modules[slot].get(0).map(|m| m.base).ok_or(126);
        };
        if name.is_empty() {
            return Err(126);
        }
        if qualified(name) {
            let (path, count) = native_path(self, slot, name)?;
            for index in 0..self.modules[slot].len() {
                if same(self.modules[slot].path(index).unwrap(), &path[..count]) {
                    return Ok(self.modules[slot].get(index).unwrap().base);
                }
            }
            Err(126)
        } else {
            self.modules[slot]
                .find(basename(name)?.as_str())
                .and_then(|i| self.modules[slot].get(i))
                .map(|m| m.base)
                .ok_or(126)
        }
    }
    pub(crate) fn load_library(
        &mut self,
        slot: usize,
        name: &[u16],
        flags: u32,
    ) -> Result<u64, u32> {
        if self.module_transactions[slot].is_some() {
            return Err(50);
        }
        if matches!(flags, 0x40 | 0x60) {
            if self.module_handle(slot, Some(name)).is_ok() {
                return self.load_library(slot, name, 0);
            }
            return self.load_resource_file(slot, name, flags);
        }
        if !matches!(flags, 0 | 0x800) {
            return Err(50);
        }
        if name.is_empty() {
            return Err(126);
        }
        let before = self.modules[slot].clone();
        let mut catalog = before.clone();
        let mut regions = self.task(slot).regions.clone();
        let mut files = self.image_files[slot];
        let base = if !qualified(name) {
            let key = basename(name)?;
            if let Some(index) = catalog.find(key.as_str()) {
                catalog.get(index).unwrap().base
            } else {
                let node = search(self, slot, key, flags == 0x800)?;
                add_node(self, slot, &mut catalog, &mut regions, &mut files, node)?
            }
        } else if let Ok(base) = self.module_handle(slot, Some(name)) {
            base
        } else {
            let (path, count) = native_path(self, slot, name)?;
            let node = self
                .files
                .lookup(None, &path[..count], false)
                .map_err(|_| 126u32)?;
            add_node(self, slot, &mut catalog, &mut regions, &mut files, node)?
        };
        dependencies(
            self,
            slot,
            &mut catalog,
            &mut regions,
            &mut files,
            flags == 0x800,
        )?;
        catalog.retain(base).map_err(module_error)?;
        publish(self, slot, catalog, regions, files)?;
        self.module_transactions[slot] = Some(Transaction::loading(before));
        Ok(base)
    }
    pub(crate) fn procedure_address(
        &mut self,
        slot: usize,
        base: u64,
        symbol: Symbol<'_>,
    ) -> Result<u64, u32> {
        self.modules[slot].index(base).map_err(module_error)?;
        // DllMain may query an existing export, but may not initialize another
        // DLL recursively while the process loader transaction is active.
        if self.module_transactions[slot].is_some() {
            return self.modules[slot]
                .link_symbol(base, symbol)
                .map_err(module_error);
        }
        let before = self.modules[slot].clone();
        let mut catalog = before.clone();
        let mut regions = self.task(slot).regions.clone();
        let mut files = self.image_files[slot];
        loop {
            match catalog.link_symbol(base, symbol) {
                Ok(address) => {
                    publish(self, slot, catalog, regions, files)?;
                    self.module_transactions[slot] = Some(Transaction::loading(before));
                    return Ok(address);
                }
                Err(Error::Missing(name)) => {
                    let node = search(self, slot, name, false)?;
                    add_node(self, slot, &mut catalog, &mut regions, &mut files, node)?;
                    dependencies(self, slot, &mut catalog, &mut regions, &mut files, false)?;
                }
                Err(error) => return Err(module_error(error)),
            }
        }
    }
    pub(crate) fn free_library(&mut self, slot: usize, base: u64, output: u64) -> Result<(), u32> {
        if self.module_transactions[slot].is_some() {
            return Err(50);
        }
        if base & 3 != 0 {
            return self.free_resource_file(slot, base, output);
        }
        let mut catalog = self.modules[slot].clone();
        catalog.release(base).map_err(module_error)?;
        let dead = catalog.unreachable();
        for module in dead.iter().flatten() {
            if output < module.base + u64::from(module.file.image_bytes) && module.base < output + 8
            {
                return Err(87);
            }
        }
        self.modules[slot] = catalog;
        self.module_transactions[slot] = Some(Transaction::unloading());
        Ok(())
    }
    pub(crate) fn collect_libraries(&mut self, slot: usize, output: u64) -> Result<(), u32> {
        let mut catalog = self.modules[slot].clone();
        let mut regions = self.task(slot).regions.clone();
        let dead = catalog.unreachable();
        for module in dead.iter().flatten() {
            if !catalog.can_collect(module.base).map_err(module_error)? {
                return Err(1114);
            }
            if output < module.base + u64::from(module.file.image_bytes) && module.base < output + 8
            {
                return Err(87);
            }
        }
        if dead.iter().any(Option::is_some) {
            self.edit_space(slot, |edit| {
                for module in dead.iter().flatten() {
                    edit.validate_range(module.base, u64::from(module.file.image_bytes))?;
                }
                for module in dead.iter().flatten() {
                    edit.unmap_range(module.base, u64::from(module.file.image_bytes))?;
                }
                Ok(())
            })
            .map_err(|_| 8u32)?;
            for module in dead.iter().flatten() {
                let entry = self.image_files[slot]
                    .iter_mut()
                    .find(|entry| entry.is_some_and(|(base, _)| base == module.base))
                    .expect("mapped DLL file identity");
                let (_, node) = entry.take().unwrap();
                self.files.release_image(node).expect("retired DLL image");
                catalog.remove(module.base).map_err(module_error)?;
                regions
                    .release_image(module.base)
                    .expect("retired DLL reservation");
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: DLL unloaded pid={} name={} base={:#x}",
                    self.pids[slot],
                    module.name.as_str(),
                    module.base
                );
            }
        }
        self.task_mut(slot).regions = regions;
        self.modules[slot] = catalog;
        Ok(())
    }
}
