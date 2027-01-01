//! Later DLL loads are staged against ordinary files, reservations and real
//! export dependencies. Only a complete mapped graph becomes process state.
use super::super::{ProcessRegions, World};
use super::lifecycle::{Mode, Transaction};
use super::{BINDINGS, ImageFiles, MODULES, PatchPages, bound};
use crate::{arch::physical::Physical, drivers::serial::Serial};
use core::fmt::Write;
use deados_kernel::{
    io::Node,
    memory::{MappingDemand, UserLayout},
    process::{
        modules::{Catalog, Error, ModuleName},
        startup,
    },
};
use deados_parameters::PointerWidth;
use deados_pe::{Binding, Symbol};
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
fn read_pointer(world: &World, slot: usize, address: u64, width: PointerWidth) -> Result<u64, u32> {
    match width {
        PointerWidth::Bits32 => world.read::<u32>(slot, address).map(u64::from),
        PointerWidth::Bits64 => world.read::<u64>(slot, address),
    }
    .map_err(|_| 998)
}
/// The caller's own process parameters: a 32-bit process searches through
/// its PEB32 and 32-bit RTL_USER_PROCESS_PARAMETERS, as WoW64 ntdll does.
fn process_parameters(world: &World, slot: usize) -> Result<(u64, PointerWidth), u32> {
    let task = world.task(slot);
    let (width, field) = match task.layout {
        UserLayout::Native64 => (PointerWidth::Bits64, startup::PEB64_PARAMETERS),
        UserLayout::Compat32 => (PointerWidth::Bits32, startup::PEB32_PARAMETERS),
    };
    let address = task.peb.checked_add(field).ok_or(998u32)?;
    Ok((read_pointer(world, slot, address, width)?, width))
}
fn current_directory(world: &World, slot: usize) -> Result<([u16; 512], usize), u32> {
    let (parameters, width) = process_parameters(world, slot)?;
    let descriptor = parameters
        .checked_add(width.current_directory_offset() as u64)
        .ok_or(998u32)?;
    let length = usize::from(world.read::<u16>(slot, descriptor).map_err(|_| 998u32)?);
    if length & 1 != 0 {
        return Err(87);
    }
    let pointer = read_pointer(
        world,
        slot,
        descriptor + width.buffer_offset() as u64,
        width,
    )?;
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
    let mut native = [0; 512];
    let length = crate::syscall::file::dos_native(world, &absolute[..count], &mut native)
        .map_err(|status| if status == 0xc0000106 { 206u32 } else { 126 })?;
    redirect(world.task(slot).layout, &mut native[..length]);
    Ok((native, length))
}

/// `directory\name`, or None when it exceeds the path capacity.
fn joined(directory: &[u16], name: ModuleName, path: &mut [u16; 1024]) -> Option<usize> {
    let directory = directory.strip_suffix(&[92]).unwrap_or(directory);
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
    Some(length)
}
/// Replace a leading `from` directory with `to`, which has the same length.
fn swap_directory(path: &mut [u16], from: &[u16], to: &[u16]) {
    if path.len() > from.len() && path[from.len()] == 92 && same(&path[..from.len()], from) {
        path[..from.len()].copy_from_slice(to);
    }
}
/// WoW64 file redirection for module files: a 32-bit process names its
/// system directory System32 and the files come from SysWOW64.
pub(super) fn redirect(layout: UserLayout, path: &mut [u16]) {
    if layout == UserLayout::Compat32 {
        let native = super::system_directory(UserLayout::Native64);
        swap_directory(path, &native, &super::system_directory(layout));
    }
}
/// The module path a process sees: the inverse of `redirect`.
fn present(layout: UserLayout, path: &mut [u16]) {
    if layout == UserLayout::Compat32 {
        let native = super::system_directory(UserLayout::Native64);
        swap_directory(path, &super::system_directory(layout), &native);
    }
}
fn lookup_file(world: &mut World, layout: UserLayout, path: &mut [u16]) -> Option<Node<'static>> {
    redirect(layout, path);
    crate::syscall::file::lookup_native(world, path, true, &mut [0; 512])
        .ok()
        .map(|(node, _)| node)
}
/// Look up `name` in a native directory.
pub(super) fn join_lookup(
    world: &mut World,
    layout: UserLayout,
    directory: &[u16],
    name: ModuleName,
) -> Option<Node<'static>> {
    let mut path = [0; 1024];
    let length = joined(directory, name, &mut path)?;
    lookup_file(world, layout, &mut path[..length])
}
/// Look up `name` in a DOS directory, which may be relative to `cwd`.
fn join_lookup_dos(
    world: &mut World,
    layout: UserLayout,
    directory: &[u16],
    cwd: &[u16],
    name: ModuleName,
) -> Option<Node<'static>> {
    let mut path = [0; 1024];
    let length = joined(directory, name, &mut path)?;
    let mut absolute = [0; 512];
    let count = deados_filename::path::absolute(&path[..length], cwd, &mut absolute).ok()?;
    let mut native = [0; 512];
    let length = crate::syscall::file::dos_native(world, &absolute[..count], &mut native).ok()?;
    lookup_file(world, layout, &mut native[..length])
}
/// A search passes over a DLL built for another machine, as Windows does,
/// and reports ERROR_BAD_EXE_FORMAT only when no other candidate matches.
/// A data-file search (`machine` None) takes any image.
pub(super) fn accept(
    world: &mut World,
    found: Option<Node<'static>>,
    machine: Option<u16>,
    other: &mut bool,
) -> Option<Node<'static>> {
    let node = found?;
    match (machine, world.image_machine(node)) {
        (Some(machine), Some(candidate)) if candidate != machine => {
            *other = true;
            None
        }
        _ => Some(node),
    }
}
/// Probe language-neutral loose manifests only for the application's
/// declared private dependencies. A file entry redirects that basename
/// alone. The assembly directory is never a general DLL search path.
pub(super) fn private_file(
    world: &mut World,
    layout: UserLayout,
    parent: &[u16],
    dependencies: &deados_pe::assembly::Dependencies<'_>,
    name: ModuleName,
) -> Option<Result<Node<'static>, u32>> {
    let architecture = match layout {
        UserLayout::Native64 => "amd64",
        UserLayout::Compat32 => "x86",
    };
    for dependency in dependencies.iter().flatten() {
        let mut path = [0u16; 512];
        if parent.len() + 2 * dependency.name.len() + 11 > path.len() {
            continue;
        }
        path[..parent.len()].copy_from_slice(parent);
        let mut len = parent.len();
        for _ in 0..2 {
            path[len] = 92;
            len += 1;
            for b in dependency.name.bytes() {
                path[len] = u16::from(b);
                len += 1;
            }
            let suffix = deados_abi::ascii_wide::<9>(".manifest");
            path[len..len + 9].copy_from_slice(&suffix);
            let Ok(manifest) = world.files.lookup(None, &path[..len + 9], true) else {
                continue;
            };
            let Ok(xml) = world.files.data(manifest) else { break };
            if dependency.provides(xml, architecture, name.as_str()) {
                let folder = &path[..len - dependency.name.len() - 1];
                let candidate = join_lookup(world, layout, folder, name);
                let mut other = false;
                let found = accept(world, candidate, Some(super::machine_for(layout)), &mut other);
                return Some(found.ok_or(if other { 193 } else { 126 }));
            }
            break;
        }
    }
    None
}

/// The standard search order: the application directory, the DLL directory
/// if set, the system directory, the 16-bit system directory, the Windows
/// directory, the current directory unless a DLL directory is set, then PATH.
pub(super) fn search(
    world: &mut World,
    slot: usize,
    name: ModuleName,
    system_only: bool,
    image: bool,
) -> Result<Node<'static>, u32> {
    search_from(world, slot, name, if system_only { 0x800 } else { 0 }, image, None)
}

fn search_from(
    world: &mut World,
    slot: usize,
    name: ModuleName,
    flags: u32,
    image: bool,
    alternate: Option<&[u16]>,
) -> Result<Node<'static>, u32> {
    let layout = world.task(slot).layout;
    let machine = image.then(|| super::machine_for(layout));
    let mut other = false;
    let missing = |other: bool| if other { 193 } else { 126 };
    let system = super::system_directory(layout);
    if flags == 0x800 {
        let found = join_lookup(world, layout, &system, name);
        return accept(world, found, machine, &mut other).ok_or(missing(other));
    }
    // Explicit DEFAULT_DIRS applies to this load only. Never fall through
    // to the current directory or PATH for this dependency graph.
    let search = if matches!(flags, 0x1000 | 0x1100) {
        0xe00
    } else {
        world.task(slot).dll_search
    };
    let application = world.modules[slot].path(0).ok_or(126u32)?;
    let parent_len = application.iter().rposition(|c| *c == 92).ok_or(126u32)?;
    let mut parent = [0; 512];
    if parent_len > parent.len() {
        return Err(206);
    }
    parent[..parent_len].copy_from_slice(&application[..parent_len]);
    let parent = &parent[..parent_len];
    if image {
        if let Some(deps) = world.modules[slot].get(0)
            .and_then(|module| deados_pe::assembly::dependencies(module.file))
        {
            if let Some(found) = private_file(world, layout, parent, &deps, name) {
                return found;
            }
        }
    }
    if flags == 0x1100 {
        let found = join_lookup(world, layout, alternate.ok_or(87u32)?, name);
        if let Some(node) = accept(world, found, machine, &mut other) {
            return Ok(node);
        }
    }
    if search == 0 || search & 0x200 != 0 {
        // LOAD_WITH_ALTERED_SEARCH_PATH changes just this search step.
        // Private assembly lookup above remains tied to the executable.
        let dir = if flags == 8 { alternate.unwrap_or(parent) } else { parent };
        let found = join_lookup(world, layout, dir, name);
        if let Some(node) = accept(world, found, machine, &mut other) {
            return Ok(node);
        }
    }
    let (cwd, count) = current_directory(world, slot)?;
    let cwd = &cwd[..count];
    let directory = world.task(slot).dll_directory;
    if let Some((address, units)) = directory.filter(|(_, units)| {
        *units != 0 && (search == 0 || search & 0x400 != 0)
    }) {
        // A directory beyond the path capacity cannot name a loadable file.
        if let Ok(text) = world.text(slot, address, units as usize) {
            let found = join_lookup_dos(world, layout, &text[..units as usize], cwd, name);
            if let Some(node) = accept(world, found, machine, &mut other) {
                return Ok(node);
            }
        }
    }
    if search == 0 || search & 0x800 != 0 {
        let found = join_lookup(world, layout, &system, name);
        if let Some(node) = accept(world, found, machine, &mut other) {
            return Ok(node);
        }
    }
    if search != 0 {
        return Err(missing(other));
    }
    for directory in ["C:\\Windows\\System", "C:\\Windows"] {
        let mut units = [0; 32];
        for (out, byte) in units.iter_mut().zip(directory.bytes()) {
            *out = u16::from(byte);
        }
        let found = join_lookup_dos(world, layout, &units[..directory.len()], cwd, name);
        if let Some(node) = accept(world, found, machine, &mut other) {
            return Ok(node);
        }
    }
    if directory.is_none() {
        let found = join_lookup_dos(world, layout, cwd, cwd, name);
        if let Some(node) = accept(world, found, machine, &mut other) {
            return Ok(node);
        }
    }
    let (parameters, width) = process_parameters(world, slot)?;
    let (pointer_field, size_field) = width.environment_fields();
    let address = read_pointer(world, slot, parameters + pointer_field as u64, width)?;
    let bytes = read_pointer(world, slot, parameters + size_field as u64, width)? as usize;
    if bytes < 4 || bytes > 8192 || bytes & 1 != 0 {
        return Err(87);
    }
    let mut environment = [0u16; 4096];
    let output =
        unsafe { core::slice::from_raw_parts_mut(environment.as_mut_ptr().cast::<u8>(), bytes) };
    world
        .capture_user(slot, address, output)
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
            let found = join_lookup_dos(world, layout, directory, cwd, name);
            if let Some(node) = accept(world, found, machine, &mut other) {
                return Ok(node);
            }
        }
    }
    Err(missing(other))
}
/// Whether a process may map an image as executable. The binary signature
/// policy admits only the providers of DeadOS, the files of the boot volume's
/// system directories. DeadOS does not evaluate Authenticode signatures.
pub(in crate::process) fn permits_signer(world: &World, slot: usize, node: Node<'static>) -> bool {
    !world.task(slot).system_images_only || system_file(world, node)
}
/// Whether a file is a read-only one of the boot volume's system directories.
fn system_file(world: &World, node: Node<'static>) -> bool {
    let Ok(path) = world.files.name(node) else {
        return false;
    };
    [UserLayout::Native64, UserLayout::Compat32]
        .iter()
        .any(|&layout| {
            let directory = super::system_directory(layout);
            path.len() > directory.len()
                && path[directory.len()] == 92
                && same(&path[..directory.len()], &directory)
        })
        && world.files.info(node).is_ok_and(|info| !info.writable)
}
fn add_node(
    world: &mut World,
    slot: usize,
    catalog: &mut Modules,
    regions: &mut ProcessRegions,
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
    // Windows resolves an API set contract without opening a file. A contract
    // that has its own DLL here therefore needs no access to that file.
    let contract = ["api-ms-win-", "ext-ms-win-"]
        .iter()
        .any(|set| name.as_str().starts_with(set));
    if !(contract && system_file(world, node)) {
        let token = world.effective_token(slot);
        super::admit_image(&world.files, &world.file_objects, token, node)?;
    }
    if !permits_signer(world, slot, node) {
        return Err(577); // ERROR_INVALID_IMAGE_HASH
    }
    let file = world.stage_loader_image(node)?;
    if file.characteristics & 0x2000 == 0
        || catalog.get(0).is_some_and(|module| module.file.machine() != file.machine())
    {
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
    catalog.set_path(index, world.files.name(node).map_err(|_| 126u32)?).map_err(module_error)?;
    regions.insert(reservation).map_err(|_| 8u32)?;
    *files.iter_mut().find(|entry| entry.is_none()).ok_or(8u32)? = Some((reservation.base, node));
    Ok(reservation.base)
}
fn dependencies(
    world: &mut World,
    slot: usize,
    catalog: &mut Modules,
    regions: &mut ProcessRegions,
    files: &mut ImageFiles,
    flags: u32,
    top: Option<u64>,
) -> Result<(), u32> {
    while let Some(name) = catalog
        .check_dependencies(|image, library, symbol| {
            let _ = writeln!(
                Serial::emergency(),
                "deados: unresolved import image={image:?} library={library:?} symbol={symbol:?}"
            );
        })
        .map_err(module_error)?
    {
        let alternate = if let Some(base) = top {
            let path = catalog.path(catalog.index(base).map_err(module_error)?).ok_or(126u32)?;
            let end = path.iter().rposition(|c| *c == 92).ok_or(126u32)?;
            Some(&path[..end])
        } else {
            None
        };
        search_from(world, slot, name, flags, true, alternate)
            .and_then(|node| add_node(world, slot, catalog, regions, files, node))
            .inspect_err(|error| {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: DLL dependency {} error={error} modules={}/{MODULES}",
                    name.as_str(),
                    catalog.len()
                );
            })?;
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
    regions: ProcessRegions,
    files: ImageFiles,
) -> Result<(), u32> {
    let first = world.modules[slot].len();
    if first < catalog.len() {
        let mut bindings = [Binding::EMPTY; BINDINGS];
        let mut demand = MappingDemand::default();
        // Stage slot assignments with the graph. A bad directory or lack
        // of per-thread space must leave all live slots untouched.
        let mut tls = world.task(slot).static_tls.clone();
        for index in first..catalog.len() {
            let module = catalog.get(index).unwrap();
            if let Some(directory) = module.file.static_tls().map_err(|_| 193u32)? {
                tls.stage(module.base, directory)?;
            }
            bound(&catalog, index, &mut bindings)?;
            deados_kernel::process::include_image_demand(&module.file, module.base, &mut demand).map_err(|_| 8u32)?;
        }
        world.commit_static_tls(slot, tls.committed())?;
        world.loader_mapping("library", demand, |world, prefer_disk| world.edit_image_space(slot, |edit, pool, volume, storage| {
            let mut patches = PatchPages::new();
            for index in first..catalog.len() {
                let module = catalog.get(index).unwrap();
                let image = bound(&catalog, index, &mut bindings).expect("preflighted DLL");
                let node = files.iter().flatten().find(|(base, _)| *base == module.base)
                    .expect("staged DLL file identity").1;
                if let Err(error) = edit.demand_paged_image_from_with(
                    &image, &mut patches, &mut Physical, prefer_disk,
                    |rva, page| super::read_source_bytes(volume, storage, node, module.file, rva, 0, page, false),
                    |memory, address, protection, bytes| {
                        pool.loan(memory, node, address - image.base(), protection, bytes)
                    },
                ) {
                    for previous in first..index {
                        let module = catalog.get(previous).unwrap();
                        edit.unmap_range(module.base, u64::from(module.file.image_bytes))
                            .expect("staged DLL rollback");
                    }
                    return Err(error);
                }
            }
            Ok(())
        })).map_err(super::mapping_error)?;
        world.task_mut(slot).static_tls = tls;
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
    world.publish_loader_images(slot, files);
    world.task_mut(slot).regions = regions;
    world.modules[slot] = catalog;
    Ok(())
}
impl World {
    /// The DOS path a process sees for one of its modules. A 32-bit process
    /// sees its SysWOW64 modules under System32, as WoW64 presents them.
    pub(crate) fn module_file_name(
        &self,
        slot: usize,
        base: u64,
        output: &mut [u16; 512],
    ) -> Result<usize, u32> {
        let index = self.modules[slot].index(base).map_err(|_| 126u32)?;
        let path = self.modules[slot].path(index).ok_or(126u32)?;
        let mut native = [0; 512];
        let native = native.get_mut(..path.len()).ok_or(206u32)?;
        native.copy_from_slice(path);
        present(self.task(slot).layout, native);
        deados_kernel::io::paths::native_to_dos(native, output)
    }
    /// SetDllDirectoryW. The provider owns the text and keeps it until it
    /// registers a replacement; each search reads it from the process.
    /// Address zero restores the default search; zero units only removes the
    /// current directory from it.
    pub(crate) fn set_dll_directory(
        &mut self,
        slot: usize,
        address: u64,
        units: u32,
    ) -> Result<(), u32> {
        if address & 1 != 0 || units > 32766 || address == 0 && units != 0 {
            return Err(87);
        }
        self.task_mut(slot).dll_directory = (address != 0).then_some((address, units));
        Ok(())
    }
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
                .find(basename(name)?.host().as_str())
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
        assert!(self.staged_images.iter().all(Option::is_none));
        let result = self.load_library_inner(slot, name, flags);
        self.finish_loader_images();
        result
    }
    fn load_library_inner(
        &mut self,
        slot: usize,
        name: &[u16],
        flags: u32,
    ) -> Result<u64, u32> {
        let phase = self.loader_phase(slot);
        let nested = (phase == Mode::Startup as u64 || phase == Mode::Loading as u64)
            && matches!(flags, 0 | 0x800 | 0x1000);
        if nested {
            if let Ok(base) = self.module_handle(slot, Some(name)) {
                self.modules[slot].retain(base).map_err(module_error)?;
                return Ok(base);
            }
        } else {
            self.loader_gate(slot)?;
        }
        if matches!(flags, 0x40 | 0x60) {
            if self.module_handle(slot, Some(name)).is_ok() {
                return self.load_library_inner(slot, name, 0);
            }
            return self.load_resource_file(slot, name, flags);
        }
        if !matches!(flags, 0 | 8 | 0x800 | 0x1000 | 0x1100) {
            return Err(50);
        }
        if matches!(flags, 8 | 0x1100) && !matches!(name, [_, 58, 47 | 92, ..] | [92, 92, ..]) {
            return Err(87);
        }
        if name.is_empty() {
            return Err(126);
        }
        let before = self.modules[slot].clone();
        let mut catalog = before.clone();
        let mut regions = self.task(slot).regions.clone();
        let mut files = self.loader_file_plan(slot);
        let base = if !qualified(name) {
            let key = basename(name)?.host();
            if let Some(index) = catalog.find(key.as_str()) {
                catalog.get(index).unwrap().base
            } else {
                let node = search_from(self, slot, key, flags, true, None)?;
                add_node(self, slot, &mut catalog, &mut regions, &mut files, node)?
            }
        } else if let Ok(base) = self.module_handle(slot, Some(name)) {
            base
        } else {
            let (path, count) = native_path(self, slot, name)?;
            let (node, _) =
                crate::syscall::file::lookup_native(self, &path[..count], true, &mut [0; 512])
                    .map_err(|_| 126u32)?;
            add_node(self, slot, &mut catalog, &mut regions, &mut files, node)?
        };
        dependencies(
            self,
            slot,
            &mut catalog,
            &mut regions,
            &mut files,
            flags,
            matches!(flags, 8 | 0x1100).then_some(base),
        )?;
        // The attach owner may extend its graph with callback-free DLLs.
        // Check the entire new closure before mapping. The outer attach pass
        // will mark these modules ready after its current callback returns.
        if nested {
            for index in before.len()..catalog.len() {
                let file = catalog.get(index).unwrap().file;
                if file.entry_rva != 0 || file.directory(9).is_some() {
                    return Err(50);
                }
            }
        }
        catalog.retain(base).map_err(module_error)?;
        publish(self, slot, catalog, regions, files)?;
        if !nested {
            self.module_transactions[slot] =
                Some(Transaction::loading(before, self.loader_caller()));
        }
        Ok(base)
    }
    pub(crate) fn procedure_address(
        &mut self,
        slot: usize,
        base: u64,
        symbol: Symbol<'_>,
    ) -> Result<u64, u32> {
        assert!(self.staged_images.iter().all(Option::is_none));
        let result = self.procedure_address_inner(slot, base, symbol);
        self.finish_loader_images();
        result
    }
    fn procedure_address_inner(
        &mut self,
        slot: usize,
        base: u64,
        symbol: Symbol<'_>,
    ) -> Result<u64, u32> {
        self.modules[slot].index(base).map_err(module_error)?;
        // DllMain may query an existing export, but may not initialize another
        // DLL recursively while the process loader transaction is active.
        // Another thread waits for the owner instead of linking mid-load.
        if self.module_transactions[slot].is_some() {
            if self.loader_phase(slot) == 0 {
                return Err(deados_abi::LOADER_BUSY);
            }
            return self.modules[slot]
                .link_symbol(base, symbol)
                .map_err(module_error);
        }
        let before = self.modules[slot].clone();
        let mut catalog = before.clone();
        let mut regions = self.task(slot).regions.clone();
        let mut files = self.loader_file_plan(slot);
        loop {
            match catalog.link_symbol(base, symbol) {
                Ok(address) => {
                    publish(self, slot, catalog, regions, files)?;
                    self.module_transactions[slot] =
                        Some(Transaction::loading(before, self.loader_caller()));
                    return Ok(address);
                }
                Err(Error::Missing(name)) => {
                    let node = search(self, slot, name, false, true)?;
                    add_node(self, slot, &mut catalog, &mut regions, &mut files, node)?;
                    dependencies(self, slot, &mut catalog, &mut regions, &mut files, 0, None)?;
                }
                Err(error) => return Err(module_error(error)),
            }
        }
    }
    pub(crate) fn free_library(&mut self, slot: usize, base: u64, output: u64) -> Result<(), u32> {
        self.loader_gate(slot)?;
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
        self.module_transactions[slot] = Some(Transaction::unloading(self.loader_caller()));
        Ok(())
    }
    pub(crate) fn collect_libraries(&mut self, slot: usize, output: u64) -> Result<(), u32> {
        let result = self.collect_libraries_inner(slot, output);
        self.prune_image_sources();
        result
    }
    fn collect_libraries_inner(&mut self, slot: usize, output: u64) -> Result<(), u32> {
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
            self.prune_image_pool();
            for module in dead.iter().flatten() {
                let entry = self.image_files[slot]
                    .iter_mut()
                    .find(|entry| entry.as_ref().is_some_and(|image| image.base == module.base))
                    .expect("mapped DLL file identity");
                let image = entry.take().unwrap();
                self.retire_static_tls(slot, module.base);
                self.release_image_backing(image.reference);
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
