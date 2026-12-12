//! Static TLS geometry. Directory addresses are VAs at the preferred base.
use crate::{Error, File, u32_at, u64_at};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StaticTls {
    pub template_rva: u32,
    pub initialized: u32,
    pub bytes: u32,
    pub alignment: u32,
    pub index_rva: u32,
    pub callbacks_rva: u32,
    pub callback_count: u32,
}

impl File<'_> {
    pub fn static_tls(&self) -> Result<Option<StaticTls>, Error> {
        let Some(directory) = self.directory(9) else {
            return Ok(None);
        };
        let width = self.machine().pointer_bytes();
        if (directory.bytes as usize) < 4 * width + 8 {
            return Err(Error::Truncated);
        }
        let header = self.at_rva(directory.rva, 4 * width + 8)?;
        let va = |data: &[u8], offset| {
            if width == 4 {
                u32_at(data, offset).map(u64::from)
            } else {
                u64_at(data, offset)
            }
        };
        let rva = |address: u64| {
            address
                .checked_sub(self.preferred_base)
                .and_then(|offset| u32::try_from(offset).ok())
                .ok_or(Error::Address)
        };
        let start = va(header, 0)?;
        let end = va(header, width)?;
        let initialized = end
            .checked_sub(start)
            .and_then(|bytes| u32::try_from(bytes).ok())
            .ok_or(Error::Address)?;
        let template_rva = if start == 0 && end == 0 { 0 } else { rva(start)? };
        if initialized != 0 && !self.mapped_range(template_rva, initialized) {
            return Err(Error::Address);
        }
        let bytes = initialized
            .checked_add(u32_at(header, 4 * width)?)
            .ok_or(Error::Address)?;
        let characteristics = u32_at(header, 4 * width + 4)?;
        let alignment = (characteristics >> 20) & 15;
        if alignment == 15 {
            return Err(Error::Alignment);
        }
        let index_rva = rva(va(header, 2 * width)?)?;
        if !self.sections().any(|section| {
            section.writable()
                && index_rva.checked_sub(section.rva).is_some_and(|offset| {
                    offset.checked_add(4).is_some_and(|end| end <= section.mapped_bytes())
                })
        }) {
            return Err(Error::Address);
        }
        let address = va(header, 3 * width)?;
        let mut callbacks_rva = 0;
        let mut callback_count = 0;
        if address != 0 {
            callbacks_rva = rva(address)?;
            let mut slot = callbacks_rva;
            loop {
                let address = va(self.at_rva(slot, width)?, 0)?;
                if address == 0 {
                    break;
                }
                let entry = rva(address)?;
                if !self.sections().any(|section| {
                    section.executable()
                        && entry.checked_sub(section.rva).is_some_and(|offset| offset < section.file_bytes)
                }) {
                    return Err(Error::Address);
                }
                callback_count += 1;
                slot = slot.checked_add(width as u32).ok_or(Error::Address)?;
            }
        }
        Ok(Some(StaticTls {
            template_rva,
            initialized,
            bytes,
            alignment: 1 << alignment.saturating_sub(1),
            index_rva,
            callbacks_rva,
            callback_count,
        }))
    }
}
