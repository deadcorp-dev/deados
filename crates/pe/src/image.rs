use crate::{Error, File, u16_at, u32_at, u64_at};

#[derive(Debug)]
pub struct Mapped<'a, 'f> {
    bytes: &'a mut [u8],
    base: u64,
    entry: Option<u64>,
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
        self.bytes[rva as usize..rva as usize + 8].copy_from_slice(&address.to_le_bytes());
    }
}
impl<'f> File<'f> {
    /// Construct a private image in caller-owned storage. Import/TLS initialization
    /// belongs to the process loader; this operation never executes image code.
    /// Every possible rejection is checked before modifying the destination.
    pub fn map<'a>(&self, storage: &'a mut [u8], base: u64) -> Result<Mapped<'a, 'f>, Error> {
        if storage.len() < self.image_bytes as usize {
            return Err(Error::Storage);
        }
        if base & 0xffff != 0 || base.checked_add(self.image_bytes as u64).is_none() {
            return Err(Error::Address);
        }
        let rebase = base != self.preferred_base;
        // An empty fixup table is legal when no absolute addresses need work.
        // IMAGE_FILE_RELOCS_STRIPPED, rather than absence of directory 5,
        // requires the preferred base (public PE contract; native fixture).
        if rebase && self.characteristics & 1 != 0 {
            return Err(Error::MissingRelocations);
        }
        self.relocations(|_| Ok(()))?;
        let image = &mut storage[..self.image_bytes as usize];
        image.fill(0);
        image[..self.header_bytes as usize]
            .copy_from_slice(&self.bytes()[..self.header_bytes as usize]);
        for section in self.sections() {
            let destination = section.rva as usize..(section.rva + section.file_bytes) as usize;
            let source =
                section.file_offset as usize..(section.file_offset + section.file_bytes) as usize;
            image[destination].copy_from_slice(&self.bytes()[source]);
        }
        if rebase {
            let delta = base.wrapping_sub(self.preferred_base);
            self.relocations(|rva| {
                let at = rva as usize;
                let value = u64_at(image, at)
                    .expect("preflighted relocation")
                    .wrapping_add(delta);
                image[at..at + 8].copy_from_slice(&value.to_le_bytes());
                Ok(())
            })
            .expect("immutable relocation preflight");
        }
        Ok(Mapped {
            bytes: image,
            base,
            entry: (self.entry_rva != 0).then_some(base + self.entry_rva as u64),
            source: self.bytes(),
        })
    }
    fn relocations(&self, mut visit: impl FnMut(u32) -> Result<(), Error>) -> Result<(), Error> {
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
                return Err(Error::Relocation);
            }
            for at in (offset + 8..offset + bytes).step_by(2) {
                let entry = u16_at(data, at)?;
                match entry >> 12 {
                    0 => {}
                    10 => {
                        let rva = page
                            .checked_add(u32::from(entry & 0xfff))
                            .ok_or(Error::Relocation)?;
                        if !self.mapped_range(rva, 8) {
                            return Err(Error::Relocation);
                        }
                        visit(rva)?;
                    }
                    _ => return Err(Error::Unsupported),
                }
            }
            offset += bytes;
        }
        Ok(())
    }
}
