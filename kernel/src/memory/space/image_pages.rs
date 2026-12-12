//! Page-wise PE construction in an unpublished or stopped root. The
//! architecture provides individually owned sparse patch pages.
use super::{
    Builder, Frame, MappingStore, PageInitializer, PhysicalMemory, Protection, SharedFrame,
    SpaceError, map_image_page, map_private_image_pending,
};
use crate::process::PagedImage;

pub trait ImagePatchStorage {
    fn page(&self, rva: u32) -> Option<&[u8; 4096]>;
    fn page_mut(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        rva: u32,
        prefix: &[u8],
    ) -> Result<&mut [u8; 4096], SpaceError>;
    fn release_page(&mut self, memory: &mut PhysicalMemory<'_>, rva: u32);
    fn release_all(&mut self, memory: &mut PhysicalMemory<'_>);
}
impl From<deados_pe::Error> for SpaceError {
    fn from(_: deados_pe::Error) -> Self {
        Self::Initialization
    }
}
struct Overlay<'a, 'm, S> {
    storage: &'a mut S,
    memory: &'a mut PhysicalMemory<'m>,
}
impl<S: ImagePatchStorage> deados_pe::PatchOverlay for Overlay<'_, '_, S> {
    type Error = SpaceError;
    fn page(&self, rva: u32) -> Option<&[u8; 4096]> {
        self.storage.page(rva)
    }
    fn page_mut(&mut self, rva: u32, prefix: &[u8]) -> Result<&mut [u8; 4096], SpaceError> {
        self.storage.page_mut(self.memory, rva, prefix)
    }
}

/// No complete image allocation exists. Only fixup/IAT target pages are
/// staged; unmodified immutable pages are admitted from file metadata,
/// and unpatched writable pages retain a private initialization charge.
pub(super) fn map_paged_image<const N: usize>(
    tables: &mut Builder<'_, Frame>,
    pages: &mut MappingStore<N>,
    memory: &mut PhysicalMemory<'_>,
    image: &PagedImage<'_, '_>,
    patches: &mut impl ImagePatchStorage,
    writer: &mut impl PageInitializer,
    prefer_disk: bool,
    read: &mut impl FnMut(u32, &mut [u8; 4096]) -> Result<(), SpaceError>,
    shared: &mut impl FnMut(
        &mut PhysicalMemory<'_>,
        u64,
        Protection,
        &[u8],
    ) -> Result<Option<SharedFrame>, SpaceError>,
) -> Result<(), SpaceError> {
    if image.address_layout() != tables.layout() {
        return Err(SpaceError::Initialization);
    }
    let result = (|| {
        image.plan().patch_from(
            &mut Overlay {
                storage: patches,
                memory,
            },
            &mut *read,
        )?;
        let mut scratch = [0; 4096];
        let mut original = [0; 4096];
        for segment in image.segments() {
            for offset in (0..segment.bytes).step_by(4096) {
                let address = segment.base + offset;
                let rva = u32::try_from(address - image.base())
                    .map_err(|_| SpaceError::Initialization)?;
                // Validate geometry without fetching the immutable payload.
                let (_, raw_bytes) = image
                    .plan()
                    .file()
                    .image_page_range(rva)
                    .ok_or(SpaceError::Initialization)?;
                let immutable = matches!(
                    segment.protection,
                    Protection::Read | Protection::ExecuteRead
                );
                let (bytes, unchanged): (&[u8], bool) = if let Some(patched) = patches.page(rva) {
                    scratch.copy_from_slice(patched);
                    // Return the temporary PFN before the resident image
                    // loan or private frame is allocated. The initialized
                    // bytes survive in one local page until publication.
                    patches.release_page(memory, rva);
                    let unchanged = if immutable {
                        read(rva, &mut original)?;
                        scratch == original
                    } else {
                        false
                    };
                    (&scratch[..], unchanged)
                } else if immutable {
                    // No I/O or allocation for unpatched immutable pages.
                    (&[], true)
                } else {
                    // Unpatched writable pages are separately guaranteed,
                    // not shared. A raw prefix is resolved only on first
                    // access; an entirely zero tail uses the zero path.
                    map_private_image_pending(
                        tables,
                        pages,
                        memory,
                        address,
                        segment.protection,
                        prefer_disk,
                        raw_bytes != 0,
                    )?;
                    continue;
                };
                map_image_page(
                    tables,
                    pages,
                    memory,
                    address,
                    segment.protection,
                    bytes,
                    writer,
                    shared,
                    unchanged,
                )?;
            }
        }
        Ok(())
    })();
    // Also retire patches in unmapped sections and every partial allocation
    // on failure, before the caller rolls back image leaves or retries.
    patches.release_all(memory);
    result
}
