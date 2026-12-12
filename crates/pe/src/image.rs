use crate::{Error, File, Machine, ResolvedImports, u16_at, u32_at, u64_at};

#[derive(Debug)]
pub struct Mapped<'a, 'f> {
    bytes: &'a mut [u8],
    base: u64,
    entry: Option<u64>,
    machine: Machine,
    pub(crate) source: &'f [u8],
}
impl Mapped<'_, '_> {
    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }
    pub fn base(&self) -> u64 {
        self.base
    }
    pub fn entry(&self) -> Option<u64> {
        self.entry
    }
    pub(crate) fn write_import(&mut self, rva: u32, address: u64) {
        let width = self.machine.pointer_bytes();
        self.bytes[rva as usize..rva as usize + width]
            .copy_from_slice(&address.to_le_bytes()[..width]);
    }
}
impl<'f> File<'f> {
    /// Raw prefix of an aligned mapped image page; the remainder is zero.
    /// Holes are not backing pages. Layout and file bounds were validated
    /// by the PE parser. Relocation and import binding are separate steps.
    pub fn image_page_prefix(&self, rva: u32) -> Option<&'f [u8]> {
        let (offset, length) = self.image_page_range(rva)?;
        self.raw_range(offset, length).ok()
    }
    /// File offset and initialized prefix length, even if its bytes are no
    /// longer resident. A zero-length prefix denotes virtual zero-fill.
    pub fn image_page_range(&self, rva: u32) -> Option<(usize, usize)> {
        if rva & 4095 != 0 || rva >= self.image_bytes {
            return None;
        }
        if rva < self.header_bytes {
            return Some((rva as usize, (self.header_bytes - rva).min(4096) as usize));
        }
        for section in self.sections() {
            let Some(offset) = rva.checked_sub(section.rva) else {
                continue;
            };
            if offset >= section.mapped_bytes() {
                continue;
            }
            if offset >= section.file_bytes {
                return Some((0, 0));
            }
            return Some((
                (section.file_offset + offset) as usize,
                (section.file_bytes - offset).min(4096) as usize,
            ));
        }
        None
    }
    /// Construct a private image in caller-owned storage. Import/TLS initialization
    /// belongs to the process loader; this operation never executes image code.
    /// Every possible rejection is checked before modifying the destination.
    pub fn map<'a>(&self, storage: &'a mut [u8], base: u64) -> Result<Mapped<'a, 'f>, Error> {
        let source_bytes = self.full_bytes().ok_or(Error::Storage)?;
        if storage.len() < self.image_bytes as usize {
            return Err(Error::Storage);
        }
        self.validate_mapping(base)?;
        let rebase = base != self.preferred_base;
        let image = &mut storage[..self.image_bytes as usize];
        image.fill(0);
        image[..self.header_bytes as usize]
            .copy_from_slice(&source_bytes[..self.header_bytes as usize]);
        for section in self.sections() {
            let destination = section.rva as usize..(section.rva + section.file_bytes) as usize;
            let source =
                section.file_offset as usize..(section.file_offset + section.file_bytes) as usize;
            image[destination].copy_from_slice(&source_bytes[source]);
        }
        if rebase {
            let delta = base.wrapping_sub(self.preferred_base);
            self.relocations(|rva| {
                let at = rva as usize;
                let width = self.machine().pointer_bytes();
                let value = if width == 4 {
                    u64::from(u32_at(image, at).expect("preflighted relocation"))
                } else {
                    u64_at(image, at).expect("preflighted relocation")
                }
                .wrapping_add(delta);
                image[at..at + width].copy_from_slice(&value.to_le_bytes()[..width]);
                Ok::<(), Error>(())
            })
            .expect("immutable relocation preflight");
        }
        Ok(Mapped {
            bytes: image,
            base,
            entry: (self.entry_rva != 0).then_some(base + self.entry_rva as u64),
            machine: self.machine(),
            source: source_bytes,
        })
    }
    /// Validate the complete relocation table before any page is changed,
    /// even at the preferred base. The checked immutable layout can then
    /// be used with either the full-buffer or sparse-page constructor.
    pub fn layout(&self, base: u64) -> Result<ImageLayout<'f>, Error> {
        self.full_bytes().ok_or(Error::Storage)?;
        self.stream_layout(base)
    }
    /// The caller supplies initialized raw page bytes during streaming.
    pub fn stream_layout(&self, base: u64) -> Result<ImageLayout<'f>, Error> {
        self.validate_mapping(base)?;
        Ok(ImageLayout { file: *self, base })
    }
    pub(super) fn validate_relocations(&self) -> Result<(), Error> {
        self.relocations(|_| Ok::<(), Error>(()))
    }
    fn validate_mapping(&self, base: u64) -> Result<(), Error> {
        if base & 0xffff != 0 || !self.machine().address_range(base, self.image_bytes) {
            return Err(Error::Address);
        }
        // IMAGE_FILE_RELOCS_STRIPPED requires the preferred base; an absent
        // fixup directory alone does not prevent rebasing.
        if base != self.preferred_base && self.characteristics & 1 != 0 {
            return Err(Error::MissingRelocations);
        }
        self.relocations(|_| Ok::<(), Error>(()))
    }

    fn relocations<E: From<Error>>(
        &self,
        mut visit: impl FnMut(u32) -> Result<(), E>,
    ) -> Result<(), E> {
        let Some(directory) = self.directory(5) else {
            return Ok(());
        };
        let data = self.at_rva(directory.rva, directory.bytes as usize)?;
        let mut offset = 0;
        while offset < data.len() {
            let page = u32_at(data, offset)?;
            let bytes = u32_at(data, offset + 4)? as usize;
            if page & 0xfff != 0
                || bytes < 8
                || bytes & 1 != 0
                || offset.checked_add(bytes).is_none_or(|end| end > data.len())
            {
                return Err(Error::Relocation.into());
            }
            for at in (offset + 8..offset + bytes).step_by(2) {
                let entry = u16_at(data, at)?;
                match entry >> 12 {
                    0 => {}
                    kind if (kind == 3 && self.machine() == Machine::I386)
                        || (kind == 10 && self.machine() != Machine::I386) =>
                    {
                        let rva = page
                            .checked_add(u32::from(entry & 0xfff))
                            .ok_or(Error::Relocation)?;
                        if !self.mapped_range(rva, self.machine().pointer_bytes() as u32) {
                            return Err(Error::Relocation.into());
                        }
                        visit(rva)?;
                    }
                    _ => return Err(Error::Unsupported.into()),
                }
            }
            offset += bytes;
        }
        Ok(())
    }
}

/// Validated image position and relocation metadata, without a mapped buffer.
#[derive(Debug)]
pub struct ImageLayout<'f> {
    file: File<'f>,
    base: u64,
}
impl<'f> ImageLayout<'f> {
    pub fn bind<'s>(self, imports: ResolvedImports<'s, 'f>) -> Result<PagePlan<'s, 'f>, Error> {
        if !imports.source.same(self.file.source) {
            return Err(Error::Import);
        }
        Ok(PagePlan {
            layout: self,
            imports,
        })
    }
}

/// Sparse pages owned by the caller. A new page must be initialized with
/// its raw prefix and zero padding; repeated requests return the same
/// current contents. Storage is initially empty for each plan; the caller
/// retires all tentative pages after failure.
pub trait PatchOverlay {
    type Error: From<Error>;
    fn page(&self, rva: u32) -> Option<&[u8; 4096]>;
    fn page_mut(&mut self, rva: u32, prefix: &[u8]) -> Result<&mut [u8; 4096], Self::Error>;
}

#[derive(Debug)]
pub struct PagePlan<'s, 'f> {
    layout: ImageLayout<'f>,
    imports: ResolvedImports<'s, 'f>,
}
impl<'s, 'f> PagePlan<'s, 'f> {
    pub fn base(&self) -> u64 {
        self.layout.base
    }
    pub fn file(&self) -> &File<'f> {
        &self.layout.file
    }
    pub fn page_prefix(&self, rva: u32) -> Result<&'f [u8], Error> {
        self.file().image_page_prefix(rva).ok_or(Error::Address)
    }
    pub fn copy_page(&self, rva: u32, output: &mut [u8; 4096]) -> Result<(), Error> {
        let prefix = self.page_prefix(rva)?;
        output[..prefix.len()].copy_from_slice(prefix);
        output[prefix.len()..].fill(0);
        Ok(())
    }
    /// Materialize a target page once, then read and write the current bytes
    /// in relocation-table order. Cross-page words can own two patch pages.
    fn target<'o, O: PatchOverlay>(
        overlay: &'o mut O,
        rva: u32,
        read: &mut impl FnMut(u32, &mut [u8; 4096]) -> Result<(), O::Error>,
    ) -> Result<&'o mut [u8; 4096], O::Error> {
        if overlay.page(rva).is_some() {
            return overlay.page_mut(rva, &[]);
        }
        let mut raw = [0; 4096];
        read(rva, &mut raw)?;
        overlay.page_mut(rva, &raw)
    }
    fn current_word<O: PatchOverlay>(
        overlay: &mut O,
        rva: u32,
        width: usize,
        read: &mut impl FnMut(u32, &mut [u8; 4096]) -> Result<(), O::Error>,
    ) -> Result<u64, O::Error> {
        let mut value = [0; 8];
        let mut done = 0;
        while done < width {
            let at = rva + done as u32;
            let offset = (at & 4095) as usize;
            let count = (4096 - offset).min(width - done);
            let bytes = Self::target(overlay, at & !4095, read)?;
            value[done..done + count].copy_from_slice(&bytes[offset..offset + count]);
            done += count;
        }
        Ok(u64::from_le_bytes(value))
    }
    fn write_word<O: PatchOverlay>(
        overlay: &mut O,
        rva: u32,
        value: u64,
        width: usize,
        read: &mut impl FnMut(u32, &mut [u8; 4096]) -> Result<(), O::Error>,
    ) -> Result<(), O::Error> {
        let value = value.to_le_bytes();
        let mut done = 0;
        while done < width {
            let at = rva + done as u32;
            let offset = (at & 4095) as usize;
            let count = (4096 - offset).min(width - done);
            Self::target(overlay, at & !4095, read)?[offset..offset + count]
                .copy_from_slice(&value[done..done + count]);
            done += count;
        }
        Ok(())
    }
    pub fn patch<O: PatchOverlay>(&self, overlay: &mut O) -> Result<(), O::Error> {
        self.patch_from(overlay, |rva, page| Ok(self.copy_page(rva, page)?))
    }
    /// Read only affected pages from the authenticated source. The reader
    /// initializes a full page (including zero-fill) or returns failure.
    pub fn patch_from<O: PatchOverlay>(
        &self,
        overlay: &mut O,
        mut read: impl FnMut(u32, &mut [u8; 4096]) -> Result<(), O::Error>,
    ) -> Result<(), O::Error> {
        let delta = self.base().wrapping_sub(self.file().preferred_base);
        let width = self.file().machine().pointer_bytes();
        if delta != 0 {
            self.file().relocations(|rva| {
                let value = Self::current_word(overlay, rva, width, &mut read)?.wrapping_add(delta);
                Self::write_word(overlay, rva, value, width, &mut read)
            })?;
        }
        for binding in self.imports.entries {
            Self::write_word(overlay, binding.rva, binding.address, width, &mut read)?;
        }
        Ok(())
    }
}
