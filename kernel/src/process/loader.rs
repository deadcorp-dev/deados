//! Capture executable/dependency files through I/O and bind their real exports
//! before publishing any runnable process. All image pages belong to its space.
use super::{IMAGE_BYTES, SLOTS};
use crate::arch::physical::Physical;
use core::fmt::Write;
use deados_kernel::{
    io::{FileDescription, Node},
    memory::SpaceBuilder,
    objects::ObjectStore,
    process::{
        ReadyImage, StackLayout, UnboundImage,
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
const SOURCE_BYTES: usize = 2 * 1024 * 1024;
static mut SOURCES: [[u8; SOURCE_BYTES]; SLOTS] = [[0; SOURCE_BYTES]; SLOTS];
// Sole CPU, non-reentrant process construction. These two buffers are staging,
// not process storage; every mapped DLL page is copied into its own owned frame.
const DLL_IMAGE_BYTES: usize = 2 * 1024 * 1024;
static mut DLL_IMAGE: [u8; DLL_IMAGE_BYTES] = [0; DLL_IMAGE_BYTES];
static mut BINDINGS: [Binding; 1024] = [Binding::EMPTY; 1024];

pub(super) struct Loaded {
    pub image: ReadyImage<'static, 'static>,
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
fn capture(
    volume: &crate::init::files::SystemVolume,
    node: Node<'static>,
    arena: &mut &'static mut [u8],
) -> Result<&'static [u8], u32> {
    let data = volume.data(node).map_err(|_| 5u32)?;
    if data.len() > arena.len() {
        return Err(8);
    }
    let (storage, rest) = core::mem::take(arena).split_at_mut(data.len());
    storage.copy_from_slice(data);
    *arena = rest;
    Ok(storage)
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
/// Caller owns an unused process slot, its permanent image storage and the
/// sole native dispatch lane. SOURCES is not reused until final process release.
pub(super) unsafe fn prepare<const G: usize>(
    volume: &crate::init::files::SystemVolume,
    objects: &ObjectStore<FileDescription<'static>, 64>,
    token: &Token<G>,
    node: Node<'static>,
    slot: usize,
    image_storage: &'static mut [u8],
) -> Result<Loaded, u32> {
    admit_image(volume, objects, token, node)?;
    let mut arena: &'static mut [u8] =
        unsafe { &mut *(&raw mut SOURCES).cast::<[u8; SOURCE_BYTES]>().add(slot) };
    let source = capture(volume, node, &mut arena)?;
    let file = File::parse(source).map_err(|_| 193u32)?;
    let stack = StackLayout::from_pe(&file).map_err(|_| 193u32)?;
    // Keep virtual stack reservations inside the user range; commitment is
    // separately bounded by actual address-space/physical-memory capacity.
    if stack.reserve > 64 * 1024 * 1024 {
        return Err(193);
    }
    let path = volume.name(node).map_err(|_| 126u32)?;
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
        let dependency = library(volume, node, name)?;
        admit_image(volume, objects, token, dependency)?;
        let bytes = capture(volume, dependency, &mut arena)?;
        let file = File::parse(bytes).map_err(|_| 193u32)?;
        let (index, base) = add_library(&mut catalog, name, file)?;
        files[index] = Some((base, dependency));
        catalog
            .set_path(index, volume.name(dependency).map_err(|_| 126u32)?)
            .map_err(|_| 193u32)?;
        let _ = writeln!(
            crate::drivers::serial::Serial::emergency(),
            "deados: DLL captured {} base={base:#x} bytes={}",
            name.as_str(),
            bytes.len()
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
        let dependency = library(volume, node, name)?;
        admit_image(volume, objects, token, dependency)?;
        let bytes = capture(volume, dependency, &mut arena)?;
        let file = File::parse(bytes).map_err(|_| 193u32)?;
        let (index, base) = add_library(&mut catalog, name, file)?;
        let _ = writeln!(
            crate::drivers::serial::Serial::emergency(),
            "deados: DLL captured {} base={base:#x} bytes={}",
            name.as_str(),
            bytes.len()
        );
        files[index] = Some((base, dependency));
        catalog
            .set_path(index, volume.name(dependency).map_err(|_| 126u32)?)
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
    let scratch = unsafe { &mut *(&raw mut BINDINGS) };
    let image = UnboundImage::prepare(source, image_storage, file.preferred_base)
        .map_err(|_| 193u32)?
        .bind(scratch, |library, symbol| {
            catalog.resolve(library, symbol).map_err(ModuleError::pe)
        })
        .map_err(|_| 127u32)?;
    Ok(Loaded {
        image,
        catalog,
        stack,
        files,
        bootstrap,
    })
}
/// Copy every bound dependency into owned user mappings before the builder is
/// sealed. Any failure leaves all staged pages with the builder for rollback.
pub(super) unsafe fn map_libraries<const P: usize>(
    catalog: &Catalog<'static, MODULES>,
    builder: &mut SpaceBuilder<'_, '_, '_, P>,
) -> Result<(), ()> {
    for index in 1..catalog.len() {
        let module = catalog.get(index).ok_or(())?;
        let image_storage = unsafe { &mut *(&raw mut DLL_IMAGE) };
        let scratch = unsafe { &mut *(&raw mut BINDINGS) };
        let image = UnboundImage::prepare_library(module.file.bytes(), image_storage, module.base)
            .map_err(|_| ())?
            .bind(scratch, |library, symbol| {
                catalog.resolve(library, symbol).map_err(ModuleError::pe)
            })
            .map_err(|_| ())?;
        builder.image(&image, &mut Physical).map_err(|_| ())?;
    }
    Ok(())
}
