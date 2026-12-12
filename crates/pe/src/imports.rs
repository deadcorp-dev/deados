//! Resolve into bounded caller scratch before publishing any IAT writes.
use crate::{Error, File, Mapped, u32_at, u64_at};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Symbol<'a> {
    Name(&'a str),
    Ordinal(u16),
}
#[derive(Clone, Copy, Debug)]
pub struct Binding {
    pub(crate) rva: u32,
    pub(crate) address: u64,
}
impl Binding {
    pub const EMPTY: Self = Self { rva: 0, address: 0 };
}
#[derive(Debug)]
pub struct ResolvedImports<'s, 'f> {
    pub(crate) entries: &'s [Binding],
    pub(crate) source: crate::metadata::Backing<'f>,
}
impl ResolvedImports<'_, '_> {
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn apply(&self, image: &mut Mapped<'_, '_>) -> Result<(), Error> {
        if !self
            .source
            .same(crate::metadata::Backing::Full(image.source))
        {
            return Err(Error::Import);
        }
        for binding in self.entries {
            image.write_import(binding.rva, binding.address);
        }
        Ok(())
    }
}
impl<'f> File<'f> {
    pub fn imports(
        &self,
        mut visit: impl FnMut(&'f str, Symbol<'f>, u32) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let Some(directory) = self.directory(1) else {
            return Ok(());
        };
        let descriptors = self.at_rva(directory.rva, directory.bytes as usize)?;
        let width = self.machine().pointer_bytes() as u32;
        let ordinal = self.machine().ordinal_flag();
        for descriptor in descriptors.chunks_exact(20) {
            if descriptor.iter().all(|v| *v == 0) {
                return Ok(());
            }
            let name = u32_at(descriptor, 12)?;
            let iat = u32_at(descriptor, 16)?;
            let original = u32_at(descriptor, 0)?;
            if name == 0 || iat == 0 {
                return Err(Error::Import);
            }
            let library = self.string_at(name)?;
            let lookup = if original == 0 { iat } else { original };
            let mut terminated = false;
            for index in 0..(self.image_bytes / width).min(65536) {
                let offset = index.checked_mul(width).ok_or(Error::Import)?;
                let rva = lookup.checked_add(offset).ok_or(Error::Import)?;
                let word = self.at_rva(rva, width as usize)?;
                let raw = if width == 4 {
                    u64::from(u32_at(word, 0)?)
                } else {
                    u64_at(word, 0)?
                };
                if raw == 0 {
                    terminated = true;
                    break;
                }
                let target = iat.checked_add(offset).ok_or(Error::Import)?;
                if !self.mapped_range(target, width) {
                    return Err(Error::Import);
                }
                let symbol = if raw & ordinal != 0 {
                    if raw & !(ordinal | 0xffff) != 0 {
                        return Err(Error::Import);
                    }
                    Symbol::Ordinal(raw as u16)
                } else {
                    if raw >= 1 << 31 {
                        return Err(Error::Import);
                    }
                    let rva = raw as u32;
                    self.at_rva(rva, 2)?;
                    Symbol::Name(self.string_at(rva.checked_add(2).ok_or(Error::Import)?)?)
                };
                visit(library, symbol, target)?;
            }
            if !terminated {
                return Err(Error::Import);
            }
        }
        Err(Error::Import)
    }
    /// Resolution can have provider-side effects, so call each provider once.
    /// Failure only changes scratch; the mapped image is untouched until apply.
    pub fn resolve_imports<'s>(
        &self,
        scratch: &'s mut [Binding],
        resolve: impl FnMut(&'f str, Symbol<'f>) -> Result<u64, Error>,
    ) -> Result<ResolvedImports<'s, 'f>, Error> {
        self.full_bytes().ok_or(Error::Storage)?;
        self.resolve_stream_imports(scratch, resolve)
    }
    pub fn resolve_stream_imports<'s>(
        &self,
        scratch: &'s mut [Binding],
        mut resolve: impl FnMut(&'f str, Symbol<'f>) -> Result<u64, Error>,
    ) -> Result<ResolvedImports<'s, 'f>, Error> {
        let source = self.source;
        let mut count = 0;
        self.imports(|library, symbol, rva| {
            let slot = scratch.get_mut(count).ok_or(Error::Storage)?;
            let address = resolve(library, symbol)?;
            if address == 0 {
                return Err(Error::Unresolved);
            }
            if self.machine().pointer_bytes() == 4 && address > u64::from(u32::MAX) {
                return Err(Error::Address);
            }
            *slot = Binding { rva, address };
            count += 1;
            Ok(())
        })?;
        Ok(ResolvedImports {
            entries: &scratch[..count],
            source,
        })
    }
}
