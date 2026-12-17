//! Capture executable/dependency files through I/O and bind their real exports
//! before publishing any runnable process. All image pages belong to its space.
use super::World;
use super::image_pool::ImagePool;
use crate::arch::physical::Physical;
use core::fmt::Write;
use deados_kernel::{
    io::{FileDescription, Node},
    memory::{SpaceBuilder, SpaceError, UserLayout},
    objects::{ObjectStore, Reference},
    process::{
        PagedImage, ProcessImage, StackLayout, UnboundPages,
        modules::{Catalog, Error as ModuleError, ModuleName},
    },
    security::Token,
};
use deados_pe::{Binding, File, Machine};
#[path = "data_modules.rs"]
mod data_modules;
#[path = "libraries.rs"]
mod libraries;
pub(super) use data_modules::{DATA_MODULES, DataModule};
#[path = "module_lifecycle.rs"]
mod lifecycle;
pub(crate) use lifecycle::Transaction;
#[path = "static_tls.rs"]
mod static_tls;
pub(super) use static_tls::StaticTls;

// Includes the executable, startup providers, API sets and dynamic DLLs.
pub(super) const MODULES: usize = deados_abi::PROCESS_MODULE_CAPACITY;
pub(super) type ImageFiles = [Option<(u64, Node<'static>)>; MODULES];
/// Tentative ownership is separate from the copyable mapping plan.
pub(super) struct StagedImage {
    pub node: Node<'static>,
    pub reference: Reference,
}
pub(super) struct OwnedImage {
    pub base: u64,
    pub reference: Reference,
}
// Per-image scratch is reused for every member of the dependency graph.
// Large GUI libraries import over 3,000 entries, including ordinal imports.
const BINDINGS: usize = 4096;
const _: () = assert!(size_of::<[Binding; BINDINGS]>() <= 64 * 1024);
#[path = "image_patches.rs"]
mod image_patches;
use image_patches::PatchPages;

pub(super) struct Loaded {
    pub catalog: Catalog<'static, MODULES>,
    pub stack: StackLayout,
    pub files: ImageFiles,
    pub bootstrap: u64,
    /// ntdll's KiUserExceptionDispatcher, or zero if it exports none.
    pub dispatcher: u64,
    pub layout: UserLayout,
    pub static_tls: StaticTls,
}
/// The executable's machine selects the process address layout; every
/// module in one catalogue shares that machine.
pub(super) fn layout_for(machine: Machine) -> Result<UserLayout, u32> {
    match machine {
        Machine::Amd64 => Ok(UserLayout::Native64),
        Machine::I386 => Ok(UserLayout::Compat32),
        _ => Err(193),
    }
}
/// The COFF machine every module of a process with this layout must have.
pub(super) fn machine_for(layout: UserLayout) -> u16 {
    match layout {
        UserLayout::Native64 => 0x8664,
        UserLayout::Compat32 => 0x14c,
    }
}
/// Library directory for the process machine. 32-bit processes use
/// SysWOW64, the directory a WoW64 process sees as System32. General
/// file-system redirection is not implemented.
pub(super) fn system_directory(layout: UserLayout) -> [u16; 35] {
    match layout {
        UserLayout::Native64 => deados_abi::ascii_wide("\\Device\\BootVolume\\Windows\\System32"),
        UserLayout::Compat32 => deados_abi::ascii_wide("\\Device\\BootVolume\\Windows\\SysWOW64"),
    }
}
fn admit_image<const G: usize>(
    volume: &crate::init::files::SystemVolume,
    objects: &ObjectStore<FileDescription<'static>, { super::FILE_OBJECTS }>,
    token: &Token<G>,
    node: Node<'static>,
) -> Result<(), u32> {
    volume.can_retain_image(node).map_err(|_| 5u32)?;
    // This is the ordinary file-open admission used to create an image view,
    // not a permanently open reader: mapped images allow exclusive readers.
    let description =
        FileDescription::new(volume, node, token, 0x21, 5, 0x40).map_err(|error| match error {
            deados_kernel::io::FileError::Sharing => 32u32,
            deados_kernel::io::FileError::Capacity => 8,
            _ => 5,
        })?;
    if objects.bodies().any(|other| !description.compatible(other)) {
        return Err(32);
    }
    Ok(())
}
fn library(
    world: &mut World,
    executable: &[u16],
    private: Option<&deados_pe::assembly::Dependencies<'_>>,
    name: ModuleName,
    layout: UserLayout,
) -> Result<Node<'static>, u32> {
    let parent = &executable[..executable.iter().rposition(|u| *u == 92).ok_or(126u32)?];
    if let Some(deps) = private {
        if let Some(found) = libraries::private_file(world, layout, parent, deps, name) {
            return found;
        }
    }
    let system = system_directory(layout);
    let mut other = false;
    for directory in [parent, &system[..]] {
        let found = libraries::join_lookup(world, layout, directory, name);
        if let Some(node) = libraries::accept(world, found, Some(machine_for(layout)), &mut other) {
            return Ok(node);
        }
    }
    let _ = writeln!(
        crate::drivers::serial::Serial::emergency(),
        "deados: missing DLL {}",
        name.as_str()
    );
    Err(if other { 193 } else { 126 })
}
fn add_library(
    catalog: &mut Catalog<'static, MODULES>,
    name: ModuleName,
    file: File<'static>,
    layout: UserLayout,
) -> Result<(usize, u64), u32> {
    let bytes = u64::from(file.image_bytes);
    let preferred = if layout.admits(file.preferred_base, bytes) {
        catalog.add(name.as_str(), file, file.preferred_base)
    } else {
        Err(ModuleError::Overlap)
    };
    let base = match preferred {
        Ok(_) => file.preferred_base,
        // A DLL whose relocations were stripped can only use its own base.
        Err(ModuleError::Overlap) if file.characteristics & 1 != 0 => return Err(487),
        Err(ModuleError::Overlap) => {
            let mut candidate = match layout {
                UserLayout::Native64 => 0x180000000,
                UserLayout::Compat32 => 0x50000000,
            };
            loop {
                if !layout.admits(candidate, bytes) {
                    return Err(8);
                }
                match catalog.add(name.as_str(), file, candidate) {
                    Ok(_) => break candidate,
                    Err(ModuleError::Overlap) => {
                        candidate = candidate.checked_add(0x10000).ok_or(193u32)?
                    }
                    Err(_) => return Err(193),
                }
            }
        }
        Err(_) => return Err(193),
    };
    Ok((catalog.index(base).map_err(|_| 193u32)?, base))
}
/// Capture admitted image files on the stopped loader lane. Permanent
/// boot bytes are borrowed directly; persistent captures are pooled.
pub(super) fn prepare<const G: usize>(
    world: &mut World,
    token: &Token<G>,
    node: Node<'static>,
    path: &[u16],
) -> Result<Loaded, u32> {
    admit_image(&world.files, &world.file_objects, token, node)?;
    let file = world.stage_loader_image(node)?;
    let layout = layout_for(file.machine())?;
    let private = deados_pe::assembly::dependencies(file);
    let mut stack = StackLayout::from_pe(&file).map_err(|_| 193u32)?;
    // Observed on build 26100 WOW64 for the primary thread only. Keep the
    // original PE sizes for thread creation and SectionImageInformation.
    if layout == deados_kernel::memory::UserLayout::Compat32 {
        stack.reserve = stack.reserve.max(256 * 1024);
    }
    // Keep virtual stack reservations inside the user range; commitment is
    // separately bounded by actual address-space/physical-memory capacity.
    if stack.reserve > 64 * 1024 * 1024 {
        return Err(193);
    }
    let name = &path[path.iter().rposition(|u| *u == 92).map_or(0, |p| p + 1)..];
    let mut ascii = [0u8; 64];
    if name.len() > ascii.len() || name.iter().any(|u| *u > 127) {
        return Err(193);
    }
    for (out, unit) in ascii.iter_mut().zip(name) {
        *out = *unit as u8;
    }
    let name = core::str::from_utf8(&ascii[..name.len()]).map_err(|_| 193u32)?;
    let mut catalog = Catalog::<MODULES>::new();
    let base = executable_base(&file, layout)?;
    catalog.add(name, file, base).map_err(|_| 193u32)?;
    catalog.set_path(0, path).map_err(|_| 193u32)?;
    let mut files = [None; MODULES];
    files[0] = Some((base, node));
    // Every admitted NT/Win32 process starts through the owned user-mode
    // loader. This is a provider contract, independent of application identity.
    for name in ["ntdll.dll", "kernel32.dll"] {
        if catalog.find(name).is_some() {
            continue;
        }
        let name = ModuleName::new(name).map_err(|_| 193u32)?;
        let dependency = match library(world, path, private.as_ref(), name, layout) {
            // Without installed 32-bit system DLLs the image type has no
            // subsystem; keep the ordinary bad-format result.
            Err(126) if layout == UserLayout::Compat32 => return Err(193),
            result => result?,
        };
        admit_image(&world.files, &world.file_objects, token, dependency)?;
        let file = world.stage_loader_image(dependency)?;
        let (index, base) = add_library(&mut catalog, name, file, layout)?;
        files[index] = Some((base, dependency));
        catalog
            .set_path(index, world.files.name(dependency).map_err(|_| 126u32)?)
            .map_err(|_| 193u32)?;
        let _ = writeln!(
            crate::drivers::serial::Serial::emergency(),
            "deados: DLL captured {} base={base:#x} bytes={}",
            name.as_str(),
            file.raw_length()
        );
    }
    loop {
        let needed =
            match catalog.resolve("ntdll.dll", deados_pe::Symbol::Name("DeadosProcessStart")) {
                Err(ModuleError::Missing(name)) => Some(name),
                Ok(_) => catalog.check_dependencies(|image, library, symbol| {
                    let _ = writeln!(
                        crate::drivers::serial::Serial::emergency(),
                        "deados: unresolved import image={image:?} library={library:?} symbol={symbol:?}"
                    );
                }).map_err(|error| {
                    let _ = writeln!(
                        crate::drivers::serial::Serial::emergency(),
                        "deados: DLL resolution error {error:?}"
                    );
                    127u32
                })?,
                Err(_) => return Err(127),
            };
        let Some(name) = needed else {
            break;
        };
        let dependency = library(world, path, private.as_ref(), name, layout)?;
        admit_image(&world.files, &world.file_objects, token, dependency)?;
        let file = world.stage_loader_image(dependency)?;
        let (index, base) = add_library(&mut catalog, name, file, layout)?;
        let _ = writeln!(
            crate::drivers::serial::Serial::emergency(),
            "deados: DLL captured {} base={base:#x} bytes={}",
            name.as_str(),
            file.raw_length()
        );
        files[index] = Some((base, dependency));
        catalog
            .set_path(index, world.files.name(dependency).map_err(|_| 126u32)?)
            .map_err(|_| 193u32)?;
    }
    catalog.pin_loaded();
    let ntdll = catalog
        .get(catalog.find("ntdll.dll").ok_or(127u32)?)
        .unwrap()
        .base;
    let bootstrap = catalog
        .link_symbol(ntdll, deados_pe::Symbol::Name("DeadosProcessStart"))
        .map_err(|_| 127u32)?;
    // The system resolves the user exception dispatcher from ntdll, as NT
    // does when it maps the system DLL. An ntdll without one cannot receive
    // exceptions, and its faults keep terminating the process.
    let dispatcher = catalog
        .link_symbol(ntdll, deados_pe::Symbol::Name("KiUserExceptionDispatcher"))
        .unwrap_or(0);
    for index in 0..catalog.len() {
        catalog.link_imports(index).map_err(|_| 127u32)?;
    }
    let static_tls = StaticTls::new(&catalog, layout)?;
    Ok(Loaded {
        catalog,
        stack,
        files,
        bootstrap,
        dispatcher,
        layout,
        static_tls,
    })
}
/// An executable keeps its preferred base when the process layout contains
/// it. Otherwise only an image without IMAGE_FILE_RELOCS_STRIPPED can move.
fn executable_base(file: &File<'static>, layout: UserLayout) -> Result<u64, u32> {
    let bytes = u64::from(file.image_bytes);
    if layout == UserLayout::Native64 || layout.admits(file.preferred_base, bytes) {
        return Ok(file.preferred_base);
    }
    if file.characteristics & 1 != 0 {
        let _ = writeln!(
            crate::drivers::serial::Serial::emergency(),
            "deados: fixed image base {:#x} is unavailable in the {layout:?} user range",
            file.preferred_base
        );
        return Err(487);
    }
    let base = layout.start();
    if !layout.admits(base, bytes) {
        return Err(8);
    }
    Ok(base)
}

/// Validate image layout before resolving imports into a bounded local
/// binding list. Neither the plan nor its metadata owns a mapped buffer.
pub(super) fn bound<'s>(
    catalog: &Catalog<'static, MODULES>,
    index: usize,
    bindings: &'s mut [Binding],
) -> Result<PagedImage<'s, 'static>, u32> {
    let module = catalog.get(index).ok_or(193u32)?;
    let layout = layout_for(catalog.get(0).ok_or(193u32)?.file.machine())?;
    // Both startup and late-load callers have staged a static TLS plan.
    let image = UnboundPages::prepare_with_tls(module.file, module.base, layout, index != 0)
        .map_err(|_| 193u32)?;
    image
        .bind(bindings, |library, symbol| {
            catalog.resolve(library, symbol).map_err(ModuleError::pe)
        })
        .map_err(|_| 127)
}
pub(super) fn validate_process(catalog: &Catalog<'static, MODULES>) -> Result<ProcessImage, u32> {
    let mut bindings = [Binding::EMPTY; BINDINGS];
    let identity = bound(catalog, 0, &mut bindings)?
        .process_identity()
        .map_err(|_| 193u32)?;
    for index in 1..catalog.len() {
        bound(catalog, index, &mut bindings)?;
    }
    Ok(identity)
}
/// Admit reconstructible pages directly; only relocation and IAT pages
/// need an individually owned patch PFN. Rollback belongs to the builder.
pub(super) fn map_images<const P: usize>(
    catalog: &Catalog<'static, MODULES>,
    files: &ImageFiles,
    volume: &crate::init::files::SystemVolume,
    storage: Option<&crate::io::DataVolume>,
    pool: &mut ImagePool,
    builder: &mut SpaceBuilder<'_, '_, '_, P>,
    prefer_disk: bool,
) -> Result<(), SpaceError> {
    let mut bindings = [Binding::EMPTY; BINDINGS];
    let mut patches = PatchPages::new();
    for index in 0..catalog.len() {
        let image = bound(catalog, index, &mut bindings).map_err(|_| SpaceError::Initialization)?;
        let node = files[index].ok_or(SpaceError::Initialization)?.1;
        builder.demand_paged_image_from_with(
            &image,
            &mut patches,
            &mut Physical,
            prefer_disk,
            |rva, page| {
                read_source_bytes(
                    volume,
                    storage,
                    node,
                    *image.plan().file(),
                    rva,
                    0,
                    page,
                    false,
                )
            },
            |memory, address, protection, bytes| {
                pool.loan(memory, node, address - image.base(), protection, bytes)
            },
        )?;
    }
    Ok(())
}

/// Read a checked raw image prefix without mapping anything. Staging uses
/// the already admitted stopped loader identity; live faults additionally
/// require a published image lease. Disk pages cannot be substituted with
/// stale cached bytes, and virtual zero-fill does not read storage.
pub(super) fn read_source_bytes(
    volume: &crate::init::files::SystemVolume,
    storage: Option<&crate::io::DataVolume>,
    node: Node<'static>,
    file: File<'static>,
    rva: u32,
    within: usize,
    output: &mut [u8],
    published: bool,
) -> Result<(), SpaceError> {
    if within
        .checked_add(output.len())
        .is_none_or(|end| end > 4096)
    {
        return Err(SpaceError::Initialization);
    }
    let (offset, length) = file
        .image_page_range(rva)
        .ok_or(SpaceError::Initialization)?;
    let count = length.saturating_sub(within).min(output.len());
    if count != 0 {
        let start = offset + within;
        if let Ok(prefix) = file.raw_range(start, count) {
            output[..count].copy_from_slice(prefix);
        } else {
            let info = volume.info(node).map_err(|_| SpaceError::PagingIo)?;
            if !info.linked
                || (published && info.images == 0)
                || info.length != Some(file.raw_length() as u64)
            {
                return Err(SpaceError::PagingIo);
            }
            let store = storage.ok_or(SpaceError::PagingIo)?;
            let mut done = 0;
            while done < count {
                let at = start + done;
                let chunk = (4096 - at % 4096).min(count - done);
                store
                    .read_direct(node, at, &mut output[done..done + chunk])
                    .map_err(|_| SpaceError::PagingIo)?;
                done += chunk;
            }
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: image source disk read file={:#x} rva={rva:#x} offset={start} bytes={count} published={published}",
                node.identifier()
            );
        }
    }
    output[count..].fill(0);
    Ok(())
}
pub(super) fn mapping_error(error: SpaceError) -> u32 {
    if error == SpaceError::PagingIo {
        126
    } else {
        8
    }
}
