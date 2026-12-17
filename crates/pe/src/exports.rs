//! Export identity remains file metadata; dependency/forwarder traversal is
//! process-loader policy, never a hidden recursive action in the PE decoder.
use crate::{Error, File, Symbol, u16_at, u32_at};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Export<'a> {
    Address(u32),
    Forwarder(&'a str),
}
impl<'a> File<'a> {
    // Strict selection is also used by the original full-source metadata
    // copier; discovery handles malformed *unused* export metadata without
    // changing later lookup outcomes or requiring a complete raw file.
    pub(super) fn trace_exports(&self) -> Result<(), Error> {
        self.trace_export_reads(true)
    }
    pub(super) fn discover_exports(&self) -> Result<(), Error> {
        self.trace_export_reads(false)
    }
    fn trace_export_reads(&self, strict: bool) -> Result<(), Error> {
        // Bounds/format failures do not need additional bytes. Missing
        // in-bounds pages (Storage) must always reach the discovery caller.
        fn optional<T>(result: Result<T, Error>, strict: bool) -> Result<Option<T>, Error> {
            match result {
                Ok(value) => Ok(Some(value)),
                Err(error) if strict || error == Error::Storage => Err(error),
                Err(_) => Ok(None),
            }
        }
        let Some(directory) = self.directory(0) else {
            return Ok(());
        };
        let Some(metadata) = optional(self.at_rva(directory.rva, 40), strict)? else {
            return Ok(());
        };
        let function_count = u32_at(metadata, 20)?;
        let name_count = u32_at(metadata, 24)?;
        if function_count > 65536 || name_count > 65536 {
            return if strict {
                Err(Error::Unsupported)
            } else {
                Ok(())
            };
        }
        let Some(functions) = optional(
            self.at_rva(u32_at(metadata, 28)?, function_count as usize * 4),
            strict,
        )?
        else {
            return Ok(());
        };
        if let Some(names) = optional(
            self.at_rva(u32_at(metadata, 32)?, name_count as usize * 4),
            strict,
        )? {
            if optional(
                self.at_rva(u32_at(metadata, 36)?, name_count as usize * 2),
                strict,
            )?
            .is_some()
            {
                for index in 0..name_count as usize {
                    optional(self.string_at(u32_at(names, index * 4)?), strict)?;
                }
            }
        }
        // Even if named lookup was malformed, ordinal lookup can still
        // succeed. Visit every forwarder, including ordinal-only exports.
        let Some(end) = optional(
            directory
                .rva
                .checked_add(directory.bytes)
                .ok_or(Error::Address),
            strict,
        )?
        else {
            return Ok(());
        };
        for index in 0..function_count as usize {
            let rva = u32_at(functions, index * 4)?;
            if (directory.rva..end).contains(&rva) {
                optional(self.string_at(rva), strict)?;
            }
        }
        Ok(())
    }
    /// Check the PE name pointer ordering once for repeated import resolution.
    /// Keep linear lookup for malformed or nonstandard tables so an unused
    /// bad entry cannot prevent a successful earlier lookup or ordinal lookup.
    pub fn prepare_exports(mut self) -> Self {
        self.sorted_exports = self.names_are_sorted().unwrap_or(false);
        self
    }

    fn names_are_sorted(&self) -> Result<bool, Error> {
        let directory = self.directory(0).ok_or(Error::Unresolved)?;
        let metadata = self.at_rva(directory.rva, 40)?;
        let count = u32_at(metadata, 24)? as usize;
        if count > 65536 || self.trace.is_some() {
            return Ok(false);
        }
        let names = self.at_rva(u32_at(metadata, 32)?, count * 4)?;
        let mut previous = None;
        for i in 0..count {
            let name = self.string_at(u32_at(names, i * 4)?)?;
            if previous.is_some_and(|p| p >= name) {
                return Ok(false);
            }
            previous = Some(name);
        }
        Ok(true)
    }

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
                let mut low = 0;
                let mut high = name_count as usize;
                loop {
                    if low == high {
                        return Err(Error::Unresolved);
                    }
                    let i = if self.sorted_exports { (low + high) / 2 } else { low };
                    let candidate = self.string_at(u32_at(names, i * 4)?)?;
                    if candidate == name {
                        break u32::from(u16_at(ordinals, i * 2)?);
                    }
                    if self.sorted_exports && candidate > name {
                        high = i;
                    } else {
                        low = i + 1;
                    }
                }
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
