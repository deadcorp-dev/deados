//! Non-executable resource views. No import graph, entry callbacks or code
//! relocation is involved. File identity and read-only NX frames have one owner.
use super::super::World;
use super::libraries;
const RESOURCE_IMAGE_BYTES: usize = 1048576;
use crate::{arch::physical::Physical, drivers::serial::Serial};
use core::fmt::Write;
use deados_kernel::{
    io::{FileDescription, Node},
    memory::{Access, MappingDemand},
};
use deados_pe::ResourceFile;
pub(crate) const DATA_MODULES: usize = 16;
#[derive(Clone, Copy)]
pub(crate) struct DataModule {
    pub(crate) node: Node<'static>,
    base: u64,
    span: u64,
    image_layout: bool,
}
impl DataModule {
    fn handle(self) -> u64 {
        self.base | if self.image_layout { 2 } else { 1 }
    }
}
// Exclusive sole-CPU syscall staging, never retained by a published view.
static mut DATA_IMAGE: [u8; RESOURCE_IMAGE_BYTES] = [0; RESOURCE_IMAGE_BYTES];
impl World {
    fn with_resource_source<T>(
        &mut self,
        node: Node<'static>,
        f: impl FnOnce(&[u8]) -> Result<T, u32>,
    ) -> Result<T, u32> {
        if let Ok(bytes) = self.files.data(node) {
            return f(bytes);
        }
        let storage = self.storage.as_mut().ok_or(126u32)?;
        let len = storage
            .stage_source(&self.files, node)
            .map_err(|_| 126u32)?;
        f(&storage.scratch[..len])
    }

    fn data_module(&self, slot: usize, handle: u64) -> Result<DataModule, u32> {
        self.data_modules[slot]
            .iter()
            .flatten()
            .find(|m| m.handle() == handle)
            .copied()
            .ok_or(6)
    }
    pub(crate) fn load_resource_file(
        &mut self,
        slot: usize,
        name: &[u16],
        flags: u32,
    ) -> Result<u64, u32> {
        let vacant = self.data_modules[slot]
            .iter()
            .position(Option::is_none)
            .ok_or(8u32)?;
        let node = if libraries::qualified(name) {
            let (path, length) = libraries::native_path(self, slot, name)?;
            crate::syscall::file::lookup_native(self, &path[..length], true, &mut [0; 512])
                .map_err(|_| 126u32)?
                .0
        } else {
            libraries::search(self, slot, libraries::basename(name)?, false, false)?
        };
        let token = self
            .processes
            .inspect(self.process_refs[slot].as_ref().ok_or(6u32)?)
            .map_err(|_| 6u32)?
            .token();
        // Exclusive resource views deny writes/deletion while mapped, but do
        // not require FILE_EXECUTE rights or retain a DLL initialization record.
        self.files.can_retain_image(node).map_err(|_| 5u32)?;
        let description =
            FileDescription::new(&self.files, node, token, 1, 1, 0x40).map_err(|e| match e {
                deados_kernel::io::FileError::Sharing => 32u32,
                deados_kernel::io::FileError::Capacity => 8,
                _ => 5,
            })?;
        if self
            .file_objects
            .bodies()
            .any(|other| !description.compatible(other))
        {
            return Err(32);
        }
        self.ensure_lazy_file(node)
            .map_err(crate::syscall::process::lookup_status)?;
        let image_layout = flags & 0x20 != 0;
        let span = self.with_resource_source(node, |source| {
            let file = ResourceFile::parse(source).map_err(|_| 193u32)?;
            let span = if image_layout {
                u64::from(file.image_bytes())
            } else {
                (source.len() as u64 + 4095) & !4095
            };
            if span == 0 || span > RESOURCE_IMAGE_BYTES as u64 {
                return Err(8);
            }
            let storage = unsafe { &mut *(&raw mut DATA_IMAGE) };
            crate::arch::smp::fill(&mut storage[..span as usize], 0);
            if image_layout {
                let headers = file.header_bytes() as usize;
                storage[..headers].copy_from_slice(&source[..headers]);
                for section in file.sections() {
                    let at = section.rva as usize;
                    let raw = section.file_offset as usize;
                    let length = section.file_bytes as usize;
                    storage[at..at + length].copy_from_slice(&source[raw..raw + length]);
                }
            } else {
                storage[..source.len()].copy_from_slice(source);
            }
            Ok(span)
        })?;
        let mut regions = self.task(slot).regions.clone();
        let mut reservation = regions.choose_image(0x1c0000000, span).map_err(|_| 8u32)?;
        reservation.kind = if image_layout {
            deados_kernel::memory::RegionKind::Image
        } else {
            deados_kernel::memory::RegionKind::Mapped
        };
        reservation.allocation_protection = deados_kernel::memory::Protection::Read;
        regions.insert(reservation).map_err(|_| 8u32)?;
        let storage = unsafe { &*(&raw const DATA_IMAGE) };
        // Mapping the whole data image keeps its holes zeroed and every page
        // non-executable. Resource RVA requests still require initialized bytes.
        let mut demand = MappingDemand::default();
        demand.include(reservation.base, span).map_err(|_| 8u32)?;
        self.loader_mapping("resource", demand, |world, _| {
            world.edit_space(slot, |edit| {
                edit.read_only_data(reservation.base, &storage[..span as usize], &mut Physical)
            })
        })
        .map_err(|_| 8u32)?;
        self.files
            .retain_image(node)
            .expect("admitted resource file");
        let view = DataModule {
            node,
            base: reservation.base,
            span,
            image_layout,
        };
        self.data_modules[slot][vacant] = Some(view);
        self.task_mut(slot).regions = regions;
        let _ = writeln!(
            Serial::emergency(),
            "deados: resource mapped pid={} base={:#x} bytes={} image_layout={}",
            self.pids[slot],
            view.handle(),
            span,
            image_layout
        );
        Ok(view.handle())
    }
    pub(crate) fn free_resource_file(
        &mut self,
        slot: usize,
        handle: u64,
        output: u64,
    ) -> Result<(), u32> {
        let view = self.data_module(slot, handle)?;
        if output < view.base + view.span && view.base < output + 8 {
            return Err(87);
        }
        self.edit_space(slot, |edit| edit.unmap_range(view.base, view.span))
            .map_err(|_| 8u32)?;
        self.task_mut(slot)
            .regions
            .release_image(view.base)
            .expect("owned resource reservation");
        self.data_modules[slot]
            .iter_mut()
            .find(|m| m.is_some_and(|m| m.handle() == handle))
            .unwrap()
            .take();
        self.files
            .release_image(view.node)
            .expect("owned resource file");
        let _ = writeln!(
            Serial::emergency(),
            "deados: resource unmapped pid={} base={:#x}",
            self.pids[slot],
            handle
        );
        Ok(())
    }
    pub(crate) fn resource_directory(
        &mut self,
        slot: usize,
        handle: u64,
        index: u32,
    ) -> Result<u64, u32> {
        let view = self.data_module(slot, handle)?;
        self.with_resource_source(view.node, |source| {
            let file = ResourceFile::parse(source).map_err(|_| 193u32)?;
            Ok(match index {
                16 => u64::from(file.image_bytes()),
                17 => 0,
                0..16 => file
                    .directory(index as usize)
                    .map_or(0, |d| u64::from(d.rva) | (u64::from(d.bytes) << 32)),
                _ => return Err(87),
            })
        })
    }
    pub(crate) fn resource_pointer(
        &mut self,
        slot: usize,
        handle: u64,
        rva: u64,
        bytes: u32,
    ) -> Result<u64, u32> {
        let view = self.data_module(slot, handle)?;
        let rva = u32::try_from(rva).map_err(|_| 998u32)?;
        let offset = self.with_resource_source(view.node, |source| {
            let file = ResourceFile::parse(source).map_err(|_| 193u32)?;
            file.file_offset(rva, bytes as usize).map_err(|_| 998u32)
        })?;
        let pointer = view.base
            + if view.image_layout {
                u64::from(rva)
            } else {
                offset as u64
            };
        if bytes != 0
            && !self.task(slot).space.as_ref().unwrap().permits(
                pointer,
                u64::from(bytes),
                Access::Read,
            )
        {
            return Err(998);
        }
        Ok(pointer)
    }
}
