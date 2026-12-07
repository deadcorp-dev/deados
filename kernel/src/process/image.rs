use super::Error;
use crate::memory::Protection;
use deados_pe::{Binding, File, Mapped, Symbol};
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
#[derive(Debug)]
pub struct UnboundImage<'s, 'f> {
    file: File<'f>,
    image: Mapped<'s, 'f>,
}
#[derive(Debug)]
pub struct ReadyImage<'s, 'f> {
    file: File<'f>,
    image: Mapped<'s, 'f>,
}
impl<'s, 'f> UnboundImage<'s, 'f> {
    /// Validate executable policy before changing private image storage. Memory
    /// owns page placement; this process owner controls image construction.
    pub fn prepare(source: &'f [u8], storage: &'s mut [u8], base: u64) -> Result<Self, Error> {
        Self::prepare_kind(source, storage, base, false)
    }
    /// A mapped DLL still requires the loader's acknowledged user-mode entry
    /// callback before publication to its caller. TLS/delay imports remain
    /// unsupported; an entry RVA is validated by the PE parser as executable.
    pub fn prepare_library(
        source: &'f [u8],
        storage: &'s mut [u8],
        base: u64,
    ) -> Result<Self, Error> {
        Self::prepare_kind(source, storage, base, true)
    }
    fn prepare_kind(
        source: &'f [u8],
        storage: &'s mut [u8],
        base: u64,
        library: bool,
    ) -> Result<Self, Error> {
        let file = File::parse(source).map_err(Error::Image)?;
        if (file.characteristics & 0x2000 != 0) != library
            || !matches!(file.subsystem, 2 | 3)
            || (!library && file.entry_rva == 0)
            || file.directory(9).is_some()
            || file.directory(13).is_some()
        {
            return Err(Error::UnsupportedImage);
        }
        if base < 0x10000
            || base
                .checked_add(u64::from(file.image_bytes))
                .is_none_or(|end| end > 0x0000_7fff_ffff_0000)
        {
            return Err(Error::Address);
        }
        if file.sections().any(|s| s.writable() && s.executable()) {
            return Err(Error::WritableCode);
        }
        let image = file.map(storage, base).map_err(Error::Image)?;
        Ok(Self { file, image })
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
        })
    }
}
impl<'s, 'f> ReadyImage<'s, 'f> {
    pub fn is_library(&self) -> bool {
        self.file.characteristics & 0x2000 != 0
    }
    pub fn entry(&self) -> u64 {
        self.image.entry().expect("admitted executable entry")
    }
    pub fn base(&self) -> u64 {
        self.image.base()
    }
    pub fn bytes(&self) -> &[u8] {
        self.image.bytes()
    }
    pub fn segments(&self) -> impl Iterator<Item = Segment> + '_ {
        let header = Segment {
            base: self.base(),
            bytes: u64::from(self.file.header_bytes).div_ceil(4096) * 4096,
            protection: Protection::Read,
        };
        core::iter::once(header).chain(
            self.file
                .sections()
                .filter(|s| {
                    s.mapped_bytes() != 0 && (s.readable() || s.writable() || s.executable())
                })
                .map(|s| Segment {
                    base: self.base() + u64::from(s.rva),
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
        assert_eq!(ready.entry(), 0x140001000);
        let mut segments = ready.segments();
        assert_eq!(segments.next().unwrap().protection, Protection::Read);
        assert_eq!(segments.next().unwrap().protection, Protection::ExecuteRead);
        assert!(segments.next().is_none());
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
        assert_eq!(image.entry(), 0x140001000);
        source[0xa8..0xac].copy_from_slice(&0u32.to_le_bytes());
        let image = UnboundImage::prepare_library(&source, &mut storage, 0x140000000)
            .unwrap()
            .bind(&mut [], |_, _| unreachable!())
            .unwrap();
        assert!(image.is_library());
        source[0x150..0x154].copy_from_slice(&0x1000u32.to_le_bytes());
        source[0x154..0x158].copy_from_slice(&8u32.to_le_bytes());
        assert_eq!(
            UnboundImage::prepare_library(&source, &mut storage, 0x140000000).unwrap_err(),
            Error::UnsupportedImage
        );
    }
}
