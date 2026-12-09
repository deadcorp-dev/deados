//! Capture executable/dependency files through I/O and bind their real exports
//! before publishing any runnable process. All image pages belong to its space.
use super::World;
use super::image_pool::ImagePool;
use crate::arch::physical::Physical;
use core::fmt::Write;
use deados_kernel::{
    io::{FileDescription, Node},
    memory::{SpaceBuilder, SpaceError},
    objects::{ObjectStore, Reference},
    process::{
        PagedImage, ProcessImage, StackLayout, UnboundPages,
        modules::{Catalog, Error as ModuleError, ModuleName},
    },
    security::Token,
};
use deados_pe::{Binding, File};
#[path = "data_modules.rs"]
mod data_modules;
#[path = "libraries.rs"]
mod libraries;
pub(super) use data_modules::{DATA_MODULES, DataModule};
#[path = "module_lifecycle.rs"]
mod lifecycle;
pub(crate) use lifecycle::Transaction;

pub(super) const MODULES: usize = 16;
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
const BINDINGS: usize = 1024;
#[path = "image_patches.rs"]
mod image_patches;
use image_patches::PatchPages;

pub(super) struct Loaded {
    pub catalog: Catalog<'static, MODULES>,
    pub stack: StackLayout,
    pub files: ImageFiles,
    pub bootstrap: u64,
}
fn admit_image<const G: usize>(
    volume: &crate::init::files::SystemVolume,
    objects: &ObjectStore<FileDescription<'static>, 64>,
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
    volume: &crate::init::files::SystemVolume,
    executable: Node<'static>,
    name: ModuleName,
) -> Result<Node<'static>, u32> {
    let original = volume.name(executable).map_err(|_| 126u32)?;
    let parent = &original[..original.iter().rposition(|u| *u == 92).ok_or(126u32)?];
    let system = deados_abi::ascii_wide::<35>("\\Device\\BootVolume\\Windows\\System32");
    for directory in [parent, &system[..]] {
        let mut path = [0u16; 1024];
        let length = directory.len() + 1 + name.as_str().len();
        if length > path.len() {
            continue;
        }
        path[..directory.len()].copy_from_slice(directory);
        path[directory.len()] = 92;
        for (out, byte) in path[directory.len() + 1..length]
            .iter_mut()
            .zip(name.as_str().bytes())
        {
            *out = u16::from(byte);
        }
        if let Ok(node) = volume.lookup(None, &path[..length], false) {
            return Ok(node);
        }
    }
    let _ = writeln!(
        crate::drivers::serial::Serial::emergency(),
        "deados: missing DLL {}",
        name.as_str()
    );
    Err(126)
}
fn add_library(
    catalog: &mut Catalog<'static, MODULES>,
    name: ModuleName,
    file: File<'static>,
) -> Result<(usize, u64), u32> {
    let base = match catalog.add(name.as_str(), file, file.preferred_base) {
        Ok(_) => file.preferred_base,
        Err(ModuleError::Overlap) => {
            let mut candidate = 0x180000000;
            loop {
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
) -> Result<Loaded, u32> {
    admit_image(&world.files, &world.file_objects, token, node)?;
    let file = world.stage_loader_image(node)?;
    let stack = StackLayout::from_pe(&file).map_err(|_| 193u32)?;
    // Keep virtual stack reservations inside the user range; commitment is
    // separately bounded by actual address-space/physical-memory capacity.
    if stack.reserve > 64 * 1024 * 1024 {
        return Err(193);
    }
    let path = world.files.name(node).map_err(|_| 126u32)?;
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
    catalog
        .add(name, file, file.preferred_base)
        .map_err(|_| 193u32)?;
    catalog.set_path(0, path).map_err(|_| 193u32)?;
    let mut files = [None; MODULES];
    files[0] = Some((file.preferred_base, node));
    // Every admitted NT/Win32 process starts through the owned user-mode
    // loader. This is a provider contract, independent of application identity.
    for name in ["ntdll.dll", "kernel32.dll"] {
        if catalog.find(name).is_some() {
            continue;
        }
        let name = ModuleName::new(name).map_err(|_| 193u32)?;
        let dependency = library(&world.files, node, name)?;
        admit_image(&world.files, &world.file_objects, token, dependency)?;
        let file = world.stage_loader_image(dependency)?;
        let (index, base) = add_library(&mut catalog, name, file)?;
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
                Ok(_) => catalog.missing_dependency().map_err(|error| {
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
        let dependency = library(&world.files, node, name)?;
        admit_image(&world.files, &world.file_objects, token, dependency)?;
        let file = world.stage_loader_image(dependency)?;
        let (index, base) = add_library(&mut catalog, name, file)?;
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
    for index in 0..catalog.len() {
        catalog.link_imports(index).map_err(|_| 127u32)?;
    }
    Ok(Loaded {
        catalog,
        stack,
        files,
        bootstrap,
    })
}

/// Validate image layout before resolving imports into a bounded local
/// binding list. Neither the plan nor its metadata owns a mapped buffer.
pub(super) fn bound<'s>(
    catalog: &Catalog<'static, MODULES>,
    index: usize,
    bindings: &'s mut [Binding],
) -> Result<PagedImage<'s, 'static>, u32> {
    let module = catalog.get(index).ok_or(193u32)?;
    let image = UnboundPages::prepare(module.file, module.base, index != 0).map_err(|_| 193u32)?;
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
