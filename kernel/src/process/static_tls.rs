//! Per-process startup plan for the vector and blocks owned by each thread.
use super::MODULES;
use deados_abi::ModuleTls;
use deados_kernel::{memory::UserLayout, process::modules::Catalog};

#[derive(Debug)]
pub(in crate::process::desktop) struct StaticTls {
    modules: [ModuleTls; MODULES],
    count: usize,
    bytes: u64,
}

impl StaticTls {
    pub(super) fn new(catalog: &Catalog<'_, MODULES>, layout: UserLayout) -> Result<Self, u32> {
        let mut plan = Self { modules: [ModuleTls::default(); MODULES], count: 0, bytes: 0 };
        // A vector with the catalogue's capacity leaves space to align the
        // first block independently of how many startup modules use TLS.
        let pointer_bytes = match layout {
            UserLayout::Native64 => 8,
            UserLayout::Compat32 => 4,
        };
        let mut offset = (MODULES * pointer_bytes) as u32;
        for index in catalog.initialization_order().into_iter().flatten() {
            let module = catalog.get(index).unwrap();
            let Some(tls) = module.file.static_tls().map_err(|_| 193u32)? else {
                continue;
            };
            offset = offset.checked_next_multiple_of(tls.alignment).ok_or(193u32)?;
            plan.modules[plan.count] = ModuleTls {
                module: module.base,
                template_rva: tls.template_rva,
                initialized: tls.initialized,
                index_rva: tls.index_rva,
                block_offset: offset,
                callbacks_rva: tls.callbacks_rva,
                callback_count: tls.callback_count,
            };
            plan.count += 1;
            offset = offset.checked_add(tls.bytes.max(1)).ok_or(193u32)?;
        }
        if plan.count != 0 {
            plan.bytes = u64::from(offset).next_multiple_of(4096);
        }
        Ok(plan)
    }

    pub(in crate::process::desktop) fn range(&self, after: u64) -> core::ops::Range<u64> {
        if self.bytes == 0 {
            return after..after;
        }
        let start = after.next_multiple_of(8192); // Maximum PE TLS alignment.
        start..start + self.bytes
    }

    pub(in crate::process::desktop) fn module(&self, index: usize) -> Option<ModuleTls> {
        self.modules[..self.count].get(index).copied()
    }

    pub(in crate::process::desktop) fn module_at(&self, base: u64) -> Option<ModuleTls> {
        self.modules[..self.count].iter().find(|module| module.module == base).copied()
    }
}
