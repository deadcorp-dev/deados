use super::Error;
use crate::memory::{MappingDemand, Protection, SpaceError, UserLayout};
use deados_pe::{Binding, File, ImageLayout, Mapped, Machine, PagePlan, Symbol};

/// The machine type of native programs. Only this processor's can run.
pub const NATIVE_MACHINE: Machine = if cfg!(target_arch = "riscv64") {
    Machine::Riscv64
} else {
    Machine::Amd64
};
/// A PE reserves virtual stack space separately from its initially committed
/// pages. The loader maps only `commit` bytes at the top of the reservation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StackLayout {
    pub reserve: u64,
    pub commit: u64,
}
impl StackLayout {
    pub fn from_pe(file: &File<'_>) -> Result<Self, Error> {
        if file.stack_reserve == 0 || file.stack_commit > file.stack_reserve {
            return Err(Error::UnsupportedImage);
        }
        let reserve = file
            .stack_reserve
            .checked_add(65535)
            .ok_or(Error::Address)?
            & !65535;
        let commit = file
            .stack_commit
            .max(4096)
            .checked_add(4095)
            .ok_or(Error::Address)?
            & !4095;
        if commit > reserve {
            return Err(Error::UnsupportedImage);
        }
        Ok(Self { reserve, commit })
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Segment {
    pub base: u64,
    pub bytes: u64,
    pub protection: Protection,
}
#[derive(Clone, Copy, Debug)]
pub struct ProcessImage {
    base: u64,
    entry: u64,
    machine: Machine,
}
impl ProcessImage {
    pub fn base(&self) -> u64 { self.base }
    pub fn entry(&self) -> u64 { self.entry }
    pub fn machine(&self) -> Machine { self.machine }
}
#[derive(Debug)]
pub struct UnboundImage<'s, 'f> {
    file: File<'f>,
    image: Mapped<'s, 'f>,
    address_layout: UserLayout,
}
#[derive(Debug)]
pub struct ReadyImage<'s, 'f> {
    file: File<'f>,
    image: Mapped<'s, 'f>,
    address_layout: UserLayout,
}
impl<'s, 'f> UnboundImage<'s, 'f> {
    /// Validate executable policy before changing private image storage. Memory
    /// owns page placement; this process owner controls image construction.
    pub fn prepare(source: &'f [u8], storage: &'s mut [u8], base: u64) -> Result<Self, Error> {
        Self::prepare_for_layout(source, storage, base, UserLayout::Native64, false)
    }
    /// A mapped DLL still requires the loader's acknowledged user-mode entry
    /// callback before publication to its caller. Static TLS remains
    /// unsupported; an entry RVA is validated by the PE parser as executable.
    pub fn prepare_library(
        source: &'f [u8],
        storage: &'s mut [u8],
        base: u64,
    ) -> Result<Self, Error> {
        Self::prepare_for_layout(source, storage, base, UserLayout::Native64, true)
    }
    /// Explicit machine-matched construction for an admitted address layout.
    /// This does not authorize scheduling or native process publication.
    pub fn prepare_for_layout(
        source: &'f [u8],
        storage: &'s mut [u8],
        base: u64,
        address_layout: UserLayout,
        library: bool,
    ) -> Result<Self, Error> {
        let file = File::parse(source).map_err(Error::Image)?;
        if file.directory(9).is_some() {
            return Err(Error::UnsupportedImage);
        }
        validate_policy(&file, base, address_layout, library)?;
        let image = file.map(storage, base).map_err(Error::Image)?;
        Ok(Self { file, image, address_layout })
    }
    /// Keep the exact unbound owner on resolution failure, permitting a real
    /// dependency retry without publishing a runnable process.
    pub fn bind(
        self,
        scratch: &mut [Binding],
        resolve: impl FnMut(&'f str, Symbol<'f>) -> Result<u64, deados_pe::Error>,
    ) -> Result<ReadyImage<'s, 'f>, (Error, Self)> {
        let mut this = self;
        let imports = match this.file.resolve_imports(scratch, resolve) {
            Ok(value) => value,
            Err(error) => return Err((Error::Image(error), this)),
        };
        if let Err(error) = imports.apply(&mut this.image) {
            return Err((Error::Image(error), this));
        }
        Ok(ReadyImage {
            file: this.file,
            image: this.image,
            address_layout: this.address_layout,
        })
    }
}
impl<'s, 'f> ReadyImage<'s, 'f> {
    pub fn is_library(&self) -> bool {
        self.file.characteristics & 0x2000 != 0
    }
    pub fn process_identity(&self) -> Result<ProcessImage, Error> {
        if self.is_library() {
            return Err(Error::UnsupportedImage);
        }
        let entry = self.entry().ok_or(Error::UnsupportedImage)?;
        Ok(ProcessImage { base: self.base(), entry, machine: self.file.machine() })
    }
    pub fn address_layout(&self) -> UserLayout { self.address_layout }
    /// Mapped entry point. A bound DLL may have none (AddressOfEntryPoint
    /// zero); executable admission requires one.
    pub fn entry(&self) -> Option<u64> {
        self.image.entry()
    }
    pub fn base(&self) -> u64 {
        self.image.base()
    }
    pub fn bytes(&self) -> &[u8] {
        self.image.bytes()
    }
    /// Only pages byte-for-byte reconstructible from the retained PE file
    /// may defer their physical mapping. Bound IATs and changed fixups must
    /// keep their fully initialized bytes instead.
    pub fn unchanged_page(&self, address: u64, bytes: &[u8]) -> bool {
        let Some(rva) = address.checked_sub(self.base()).and_then(|r| u32::try_from(r).ok()) else {
            return false;
        };
        let Some(prefix) = self.file.image_page_prefix(rva) else { return false };
        bytes.len() == 4096
            && bytes.starts_with(prefix)
            && bytes[prefix.len()..].iter().all(|&byte| byte == 0)
    }
    pub fn segments(&self) -> impl Iterator<Item = Segment> + '_ {
        image_segments(&self.file, self.base())
    }
}
fn validate_policy(file: &File<'_>, base: u64, layout: UserLayout, library: bool) -> Result<(), Error> {
    // Match the validated machine with the explicitly selected address layout.
    let machine = match layout {
        UserLayout::Native64 => NATIVE_MACHINE,
        UserLayout::Compat32 => Machine::I386,
    };
    if file.machine() != machine
        || (file.characteristics & 0x2000 != 0) != library
        || !matches!(file.subsystem, 2 | 3)
        || (!library && file.entry_rva == 0)
    {
        return Err(Error::UnsupportedImage);
    }
    // The image's delay-load helper owns directory 13 and the delay IAT.
    // Only ordinary imports participate in the loader's dependency graph.
    if !layout.admits(base, u64::from(file.image_bytes)) {
        return Err(Error::Address);
    }
    if file.sections().any(|s| s.writable() && s.executable()) {
        return Err(Error::WritableCode);
    }
    Ok(())
}

/// Only validated PE layout metadata is retained until imports are bound.
#[derive(Debug)]
pub struct UnboundPages<'f> {
    file: File<'f>,
    layout: ImageLayout<'f>,
    address_layout: UserLayout,
}
#[derive(Debug)]
pub struct PagedImage<'s, 'f> {
    plan: PagePlan<'s, 'f>,
    address_layout: UserLayout,
}
impl<'f> UnboundPages<'f> {
    pub fn prepare(file: File<'f>, base: u64, library: bool) -> Result<Self, Error> {
        Self::prepare_for_layout(file, base, UserLayout::Native64, library)
    }
    pub fn prepare_for_layout(
        file: File<'f>, base: u64, address_layout: UserLayout, library: bool,
    ) -> Result<Self, Error> {
        if file.directory(9).is_some() {
            return Err(Error::UnsupportedImage);
        }
        Self::prepare_with_tls(file, base, address_layout, library)
    }
    /// The caller owns TLS directory validation and per-thread installation.
    pub fn prepare_with_tls(
        file: File<'f>, base: u64, address_layout: UserLayout, library: bool,
    ) -> Result<Self, Error> {
        validate_policy(&file, base, address_layout, library)?;
        let layout = file.stream_layout(base).map_err(Error::Image)?;
        Ok(Self { file, layout, address_layout })
    }
    pub fn bind<'s>(
        self,
        scratch: &'s mut [Binding],
        resolve: impl FnMut(&'f str, Symbol<'f>) -> Result<u64, deados_pe::Error>,
    ) -> Result<PagedImage<'s, 'f>, Error> {
        let imports = self.file.resolve_stream_imports(scratch, resolve).map_err(Error::Image)?;
        let plan = self.layout.bind(imports).map_err(Error::Image)?;
        Ok(PagedImage { plan, address_layout: self.address_layout })
    }
}
impl<'s, 'f> PagedImage<'s, 'f> {
    pub fn base(&self) -> u64 { self.plan.base() }
    pub fn address_layout(&self) -> UserLayout { self.address_layout }
    pub fn byte_len(&self) -> u64 { u64::from(self.plan.file().image_bytes) }
    pub fn plan(&self) -> &PagePlan<'s, 'f> { &self.plan }
    pub fn segments(&self) -> impl Iterator<Item = Segment> + '_ {
        image_segments(self.plan.file(), self.base())
    }
    pub fn process_identity(&self) -> Result<ProcessImage, Error> {
        let file = self.plan.file();
        if file.characteristics & 0x2000 != 0 || file.entry_rva == 0 {
            return Err(Error::UnsupportedImage);
        }
        Ok(ProcessImage { base: self.base(), entry: self.base() + u64::from(file.entry_rva), machine: file.machine() })
    }
}
/// The exact page ranges populated by both the executable and DLL mapper.
/// Unmapped image holes do not consume physical data frames.
pub fn image_segments<'a>(file: &'a File<'_>, base: u64) -> impl Iterator<Item = Segment> + 'a {
        let header = Segment {
            base,
            bytes: u64::from(file.header_bytes).div_ceil(4096) * 4096,
            protection: Protection::Read,
        };
        core::iter::once(header).chain(
            file
                .sections()
                .filter(|s| {
                    s.mapped_bytes() != 0 && (s.readable() || s.writable() || s.executable())
                })
                .map(move |s| Segment {
                    base: base + u64::from(s.rva),
                    bytes: u64::from(s.mapped_bytes()).div_ceil(4096) * 4096,
                    protection: if s.executable() {
                        Protection::ExecuteRead
                    } else if s.writable() {
                        Protection::ReadWrite
                    } else {
                        Protection::Read
                    },
                }),
        )
}
/// Clip the PE geometry to a view's image-relative interval. The
/// returned addresses are in the view, not relative to the PE file offset.
pub fn image_view_segments<'a>(
    file: &'a File<'_>, base: u64, offset: u64, bytes: u64,
) -> impl Iterator<Item = Segment> + 'a {
    image_segments(file, 0).filter_map(move |segment| {
        let start = segment.base.max(offset);
        let end = (segment.base + segment.bytes).min(offset + bytes);
        (start < end).then(|| Segment {
            base: base + start - offset,
            bytes: end - start,
            protection: segment.protection,
        })
    })
}
pub fn include_image_view_demand(
    file: &File<'_>, base: u64, offset: u64, bytes: u64, demand: &mut MappingDemand,
) -> Result<(), SpaceError> {
    for segment in image_view_segments(file, base, offset, bytes) {
        if segment.protection == Protection::ReadWrite {
            demand.include_deferred_private(segment.base, segment.bytes)?;
        } else {
            demand.include_reusable(segment.base, segment.bytes)?;
        }
    }
    Ok(())
}

/// Common executable/DLL admission geometry. Unpatched writable pages
/// require private commitment; actual patch targets stay eager and are
/// admitted by the mapping owner after all fixups have been resolved.
pub fn include_image_demand(file: &File<'_>, base: u64, demand: &mut MappingDemand) -> Result<(), SpaceError> {
    for segment in image_segments(file, base) {
        if matches!(segment.protection, Protection::Read | Protection::ExecuteRead) {
            demand.include_reusable(segment.base, segment.bytes)?;
        } else {
            demand.include_deferred_private(segment.base, segment.bytes)?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::fixtures;
    #[test]
    fn runnable_image_requires_completed_binding_and_separates_code_from_data() {
        let source = fixtures::executable();
        let mut storage = [0; 0x2000];
        let image = UnboundImage::prepare(&source, &mut storage, 0x140000000).unwrap();
        let ready = image
            .bind(&mut [], |_, _| panic!("fixture has no imports"))
            .unwrap();
        assert_eq!(ready.entry(), Some(0x140001000));
        let mut segments = ready.segments();
        assert_eq!(segments.next().unwrap().protection, Protection::Read);
        assert_eq!(segments.next().unwrap().protection, Protection::ExecuteRead);
        assert!(segments.next().is_none());
    }
    #[test]
    fn reconstructible_image_page_checks_file_prefix_and_complete_zero_tail() {
        let source = fixtures::executable();
        let mut storage = [0; 8192];
        let ready = UnboundImage::prepare(&source, &mut storage, 0x140000000).unwrap()
            .bind(&mut [], |_, _| unreachable!()).unwrap();
        for segment in ready.segments() {
            let offset = (segment.base - ready.base()) as usize;
            let mut page: [u8; 4096] = ready.bytes()[offset..offset + 4096].try_into().unwrap();
            assert!(ready.unchanged_page(segment.base, &page));
            page[0] ^= 1;
            assert!(!ready.unchanged_page(segment.base, &page));
            page[0] ^= 1;
            page[4095] ^= 1;
            assert!(!ready.unchanged_page(segment.base, &page));
            assert!(!ready.unchanged_page(segment.base + 1, &page));
        }
        assert!(!ready.unchanged_page(ready.base() + 8192, &[0; 4096]));
    }
    #[test]
    fn recognized_foreign_machines_cannot_publish_executable_pages() {
        let mut arm = fixtures::executable();
        arm[0x84..0x86].copy_from_slice(&0xaa64u16.to_le_bytes());
        let file = File::parse(&arm).unwrap();
        assert_eq!(file.machine(), deados_pe::Machine::Arm64);
        let mut storage = [0xa5; 0x2000];
        assert_eq!(
            UnboundImage::prepare(&arm, &mut storage, 0x140000000).unwrap_err(),
            Error::UnsupportedImage
        );
        assert_eq!(
            UnboundPages::prepare(file, 0x140000000, false).unwrap_err(),
            Error::UnsupportedImage
        );
        assert!(storage.iter().all(|b| *b == 0xa5));
        let mut x86 = fixtures::executable();
        x86[0x84..0x86].copy_from_slice(&0x14cu16.to_le_bytes());
        x86[0x98..0x9a].copy_from_slice(&0x10bu16.to_le_bytes());
        x86[0xb4..0xb8].copy_from_slice(&0x400000u32.to_le_bytes());
        x86[0xf4..0xf8].copy_from_slice(&0u32.to_le_bytes());
        let file = File::parse(&x86).unwrap();
        assert_eq!(file.machine(), deados_pe::Machine::I386);
        assert_eq!(
            UnboundPages::prepare(file, 0x400000, false).unwrap_err(),
            Error::UnsupportedImage
        );
    }

    #[test]
    fn compat_layout_admits_a_fixed_pe32_image_at_its_low_preferred_base() {
        let mut x86 = fixtures::executable();
        x86[0x84..0x86].copy_from_slice(&0x14cu16.to_le_bytes());
        x86[0x98..0x9a].copy_from_slice(&0x10bu16.to_le_bytes());
        x86[0x96] |= 1; // IMAGE_FILE_RELOCS_STRIPPED
        x86[0xb4..0xb8].copy_from_slice(&0x400000u32.to_le_bytes());
        x86[0xf4..0xf8].copy_from_slice(&0u32.to_le_bytes());
        let file = File::parse(&x86).unwrap();
        let mut storage = [0xa5; 0x2000];
        let layout = UserLayout::Compat32;
        let base = 0x400000;
        assert_eq!(UnboundImage::prepare(&x86, &mut storage, base).unwrap_err(),
            Error::UnsupportedImage);
        assert_eq!(UnboundImage::prepare_for_layout(&x86, &mut storage, 0xf000, layout, false)
            .unwrap_err(), Error::Address);
        assert!(storage.iter().all(|b| *b == 0xa5));
        let ready = UnboundImage::prepare_for_layout(&x86, &mut storage, base, layout, false)
            .unwrap().bind(&mut [], |_,_| Err(deados_pe::Error::Unresolved)).unwrap();
        assert_eq!(ready.address_layout(), layout);
        let identity = ready.process_identity().unwrap();
        assert_eq!(identity.machine(), Machine::I386);
        assert_eq!((identity.base(), identity.entry()), (base, base+4096));
        assert_eq!(ready.bytes()[4096], 0xc3);
        let paged = UnboundPages::prepare_for_layout(file, base, layout, false)
            .unwrap().bind(&mut [], |_,_| Err(deados_pe::Error::Unresolved)).unwrap();
        assert_eq!(paged.address_layout(), layout);
        assert_eq!(paged.process_identity().unwrap().machine(), Machine::I386);
        assert_eq!(UnboundPages::prepare(file, base, false).unwrap_err(), Error::UnsupportedImage);
        let native = fixtures::executable();
        assert_eq!(UnboundPages::prepare_for_layout(File::parse(&native).unwrap(), base, layout, false)
            .unwrap_err(), Error::UnsupportedImage);
    }

    #[test]
    fn writable_code_refuses_before_mutating_owned_storage() {
        let mut source = fixtures::executable();
        source[0x1ac..0x1b0].copy_from_slice(&0xe0000020u32.to_le_bytes());
        let mut storage = [0xa5; 0x2000];
        assert_eq!(
            UnboundImage::prepare(&source, &mut storage, 0x140000000).unwrap_err(),
            Error::WritableCode
        );
        assert!(storage.iter().all(|v| *v == 0xa5));
    }
    #[test]
    fn original_pe_stack_reservation_is_distinct_from_committed_pages() {
        let mut source = fixtures::executable();
        source[0xe0..0xe8].copy_from_slice(&524288u64.to_le_bytes());
        source[0xe8..0xf0].copy_from_slice(&65536u64.to_le_bytes());
        let file = File::parse(&source).unwrap();
        assert_eq!(
            StackLayout::from_pe(&file),
            Ok(StackLayout {
                reserve: 524288,
                commit: 65536
            })
        );
        source[0xe8..0xf0].copy_from_slice(&1048576u64.to_le_bytes());
        assert_eq!(
            StackLayout::from_pe(&File::parse(&source).unwrap()),
            Err(Error::UnsupportedImage)
        );
    }
    #[test]
    fn dll_entry_metadata_is_retained_and_tls_is_still_refused() {
        let mut source = fixtures::executable();
        source[0x96..0x98].copy_from_slice(&0x2022u16.to_le_bytes());
        let mut storage = [0xa5; 0x2000];
        let image = UnboundImage::prepare_library(&source, &mut storage, 0x140000000)
            .unwrap()
            .bind(&mut [], |_, _| unreachable!())
            .unwrap();
        assert!(image.is_library());
        assert_eq!(image.entry(), Some(0x140001000));
        source[0xa8..0xac].copy_from_slice(&0u32.to_le_bytes());
        let image = UnboundImage::prepare_library(&source, &mut storage, 0x140000000)
            .unwrap()
            .bind(&mut [], |_, _| unreachable!())
            .unwrap();
        assert!(image.is_library());
        assert_eq!(image.entry(), None);
        source[0x150..0x154].copy_from_slice(&0x1000u32.to_le_bytes());
        source[0x154..0x158].copy_from_slice(&8u32.to_le_bytes());
        assert_eq!(
            UnboundImage::prepare_library(&source, &mut storage, 0x140000000).unwrap_err(),
            Error::UnsupportedImage
        );
    }
}
