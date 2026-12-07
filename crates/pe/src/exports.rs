//! Export identity remains file metadata; dependency/forwarder traversal is
//! process-loader policy, never a hidden recursive action in the PE decoder.
use crate::{Error, File, Symbol, u16_at, u32_at};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Export<'a> {
    Address(u32),
    Forwarder(&'a str),
}
impl<'a> File<'a> {
    pub fn export(&self, symbol: Symbol<'_>) -> Result<Export<'a>, Error> {
        let directory = self.directory(0).ok_or(Error::Unresolved)?;
        let metadata = self.at_rva(directory.rva, 40)?;
        let ordinal_base = u32_at(metadata, 16)?;
        let function_count = u32_at(metadata, 20)?;
        let name_count = u32_at(metadata, 24)?;
        if function_count > 65536 || name_count > 65536 {
            return Err(Error::Unsupported);
        }
        let functions = self.at_rva(u32_at(metadata, 28)?, function_count as usize * 4)?;
        let index = match symbol {
            Symbol::Ordinal(ordinal) => u32::from(ordinal)
                .checked_sub(ordinal_base)
                .ok_or(Error::Unresolved)?,
            Symbol::Name(name) => {
                let names = self.at_rva(u32_at(metadata, 32)?, name_count as usize * 4)?;
                let ordinals = self.at_rva(u32_at(metadata, 36)?, name_count as usize * 2)?;
                let mut found = None;
                for index in 0..name_count as usize {
                    if self.string_at(u32_at(names, index * 4)?)? == name {
                        found = Some(u32::from(u16_at(ordinals, index * 2)?));
                        break;
                    }
                }
                found.ok_or(Error::Unresolved)?
            }
        };
        if index >= function_count {
            return Err(Error::Unresolved);
        }
        let rva = u32_at(functions, index as usize * 4)?;
        if rva == 0 {
            return Err(Error::Unresolved);
        }
        let end = directory
            .rva
            .checked_add(directory.bytes)
            .ok_or(Error::Address)?;
        if (directory.rva..end).contains(&rva) {
            let forwarder = self.string_at(rva)?;
            if rva
                .checked_add(forwarder.len() as u32 + 1)
                .is_none_or(|value| value > end)
            {
                return Err(Error::Address);
            }
            return Ok(Export::Forwarder(forwarder));
        }
        if !self.mapped_range(rva, 1) {
            return Err(Error::Address);
        }
        Ok(Export::Address(rva))
    }
}
