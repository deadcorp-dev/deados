//! Stable static TLS slots for the startup graph and later DLL transactions.
use super::{MODULES, World};
use crate::arch::physical::Physical;
use deados_abi::ModuleTls;
use deados_kernel::{
    memory::{MappingDemand, Protection, UserLayout},
    process::modules::Catalog,
};

#[derive(Debug, Clone)]
pub(in crate::process::desktop) struct StaticTls {
    modules: [ModuleTls; MODULES],
    lengths: [u32; MODULES],
    pending: [bool; MODULES],
    width: u32,
    /// Committed per thread, in whole pages.
    bytes: u64,
    /// Address space per thread. Blocks keep their offset for as long as a
    /// module lives, so later modules can only extend into this reservation.
    reserve: u64,
}

impl StaticTls {
    pub(super) fn new(catalog: &Catalog<'_, MODULES>, layout: UserLayout) -> Result<Self, u32> {
        let (width, growth) = match layout {
            UserLayout::Native64 => (8, 1 << 20),
            UserLayout::Compat32 => (4, 1 << 16),
        };
        let mut plan = Self {
            modules: [ModuleTls::default(); MODULES],
            lengths: [0; MODULES],
            pending: [false; MODULES],
            width,
            bytes: 0,
            reserve: 0,
        };
        let mut end = MODULES as u32 * width;
        // Allocate static TLS in image load order. Executable code can
        // address slot zero directly, even when a DLL has its own template.
        // The separate dependency order still governs attach callbacks.
        for index in 0..catalog.len() {
            let module = catalog.get(index).unwrap();
            let Some(tls) = module.file.static_tls().map_err(|_| 193u32)? else {
                continue;
            };
            let offset = end.checked_next_multiple_of(tls.alignment).ok_or(193u32)?;
            end = offset.checked_add(tls.bytes.max(1)).ok_or(193u32)?;
            plan.insert(module.base, tls, offset, false)?;
        }
        // Every thread has a vector, even in a process with no startup TLS.
        // Commit at least one page minus the vector for later LoadLibrary
        // calls, so small modules need no further memory.
        plan.bytes =
            (u64::from(end) + 4096 - MODULES as u64 * u64::from(width)).next_multiple_of(4096);
        plan.reserve = plan.bytes + growth;
        Ok(plan)
    }

    fn insert(
        &mut self,
        base: u64,
        tls: deados_pe::StaticTls,
        offset: u32,
        late: bool,
    ) -> Result<(), u32> {
        let i = self.lengths.iter().position(|&n| n == 0).ok_or(8u32)?;
        self.modules[i] = ModuleTls {
            module: base,
            template_rva: tls.template_rva,
            initialized: tls.initialized,
            index_rva: tls.index_rva,
            block_offset: offset,
            callbacks_rva: tls.callbacks_rva,
            callback_count: tls.callback_count,
        };
        self.lengths[i] = tls.bytes.max(1);
        self.pending[i] = late;
        Ok(())
    }

    /// Called on a tentative plan. Never slide a block or renumber a slot
    /// held by a running DLL when a different module leaves the catalog.
    /// The plan can grow beyond the pages that live threads have committed.
    pub(super) fn stage(&mut self, base: u64, tls: deados_pe::StaticTls) -> Result<(), u32> {
        let mut at = MODULES as u32 * self.width;
        loop {
            let offset = at.checked_next_multiple_of(tls.alignment).ok_or(8u32)?;
            let end = offset.checked_add(tls.bytes.max(1)).ok_or(8u32)?;
            if u64::from(end) > self.reserve {
                return Err(8);
            }
            let conflict = self.modules.iter().zip(self.lengths).find(|(other, len)| {
                *len != 0 && other.block_offset < end && offset < other.block_offset + *len
            });
            match conflict {
                Some((other, len)) => at = other.block_offset + len,
                None => {
                    self.insert(base, tls, offset, true)?;
                    self.bytes = self.bytes.max(u64::from(end).next_multiple_of(4096));
                    return Ok(());
                }
            }
        }
    }

    /// The committed pages of a thread's area placed after `after`.
    pub(in crate::process::desktop) fn range(&self, after: u64) -> core::ops::Range<u64> {
        let start = after.next_multiple_of(8192); // Maximum PE TLS alignment.
        start..start + self.bytes
    }

    /// The end of the reservation that starts with `range`.
    pub(in crate::process::desktop) fn reserved_end(&self, after: u64) -> u64 {
        self.range(after).start + self.reserve
    }

    pub(super) fn committed(&self) -> u64 {
        self.bytes
    }

    pub(super) fn module(&self, index: usize) -> Option<ModuleTls> {
        // An empty slot before another live slot is a hole, not end-of-list.
        let tail = self.modules.get(index..)?;
        tail.iter().any(|m| m.module != 0).then(|| tail[0])
    }

    pub(super) fn module_at(&self, base: u64) -> Option<ModuleTls> {
        self.modules
            .iter()
            .find(|module| module.module == base)
            .copied()
    }
}

impl World {
    /// Mapping and thread retirement are serialized here. Use the original
    /// kernel-owned vector addresses, never addresses read from user TEBs.
    fn thread_vectors(&self, slot: usize) -> impl Iterator<Item = u64> + '_ {
        self.live_threads
            .iter()
            .flatten()
            .filter(move |t| t.slot == slot)
            .map(|t| {
                self.scheduler
                    .context(t.tid)
                    .expect("live thread")
                    .tls_vector
            })
    }

    /// Commit `bytes` of every live thread's reservation. Later threads map
    /// the same amount when they start. Nothing refers to the new pages until
    /// a module takes a block in them, so they stay for the next load if this
    /// one fails.
    pub(super) fn commit_static_tls(&mut self, slot: usize, bytes: u64) -> Result<(), u32> {
        let committed = self.task(slot).static_tls.bytes;
        if bytes <= committed {
            return Ok(());
        }
        let mut vectors = [0u64; super::super::THREAD_SLOTS];
        let mut demand = MappingDemand::for_layout(self.task(slot).layout);
        for (out, vector) in vectors.iter_mut().zip(self.thread_vectors(slot)) {
            *out = vector;
            demand
                .include(vector + committed, bytes - committed)
                .map_err(|_| 8u32)?;
        }
        let vectors = || vectors.iter().take_while(|&&vector| vector != 0);
        self.loader_mapping("TLS", demand, |world, _| {
            world.edit_space(slot, |editor| {
                let result = vectors().try_for_each(|vector| {
                    (vector + committed..vector + bytes)
                        .step_by(4096)
                        .try_for_each(|page| {
                            editor.map(page, Protection::ReadWrite, &[], &mut Physical)
                        })
                });
                if result.is_err() {
                    for vector in vectors() {
                        editor
                            .unmap_range(vector + committed, bytes - committed)
                            .expect("thread TLS rollback");
                    }
                }
                result
            })
        })
        .map_err(|_| 8u32)?;
        self.task_mut(slot).static_tls.bytes = bytes;
        Ok(())
    }

    /// The graph is mapped, so template reads see relocated values. All
    /// new modules must be ready before the first TLS callback or DllMain.
    pub(super) fn install_late_tls(&mut self, slot: usize) -> Result<(), u32> {
        let plan = &self.task(slot).static_tls;
        if !plan.pending.contains(&true) {
            return Ok(());
        }
        let width = plan.width as usize;
        let mut vectors = [0u64; super::super::THREAD_SLOTS];
        for (out, vector) in vectors.iter_mut().zip(self.thread_vectors(slot)) {
            *out = vector
        }
        let mut buffer = [0u8; 512];
        for i in 0..MODULES {
            let plan = &self.task(slot).static_tls;
            if !plan.pending[i] {
                continue;
            }
            let tls = plan.modules[i];
            let length = plan.lengths[i] as usize;
            self.write(slot, tls.module + u64::from(tls.index_rva), &(i as u32))
                .map_err(|_| 998u32)?;
            for at in (0..length).step_by(buffer.len()) {
                let count = (length - at).min(buffer.len());
                let initialized = (tls.initialized as usize).saturating_sub(at).min(count);
                if initialized != 0 {
                    self.capture_user(
                        slot,
                        tls.module + u64::from(tls.template_rva) + at as u64,
                        &mut buffer[..initialized],
                    )
                    .map_err(|_| 998u32)?;
                }
                // A reused slot may still contain the previous DLL's data.
                buffer[initialized..count].fill(0);
                for &vector in vectors.iter().take_while(|&&v| v != 0) {
                    self.copy_to_user(
                        slot,
                        vector + u64::from(tls.block_offset) + at as u64,
                        &buffer[..count],
                    )
                    .map_err(|_| 998u32)?;
                }
            }
            for &vector in vectors.iter().take_while(|&&v| v != 0) {
                let block = vector + u64::from(tls.block_offset);
                self.copy_to_user(
                    slot,
                    vector + (i * width) as u64,
                    &block.to_le_bytes()[..width],
                )
                .map_err(|_| 998u32)?;
            }
            self.task_mut(slot).static_tls.pending[i] = false;
        }
        Ok(())
    }

    /// Called after detach and unmapping, also for failed attach rollback.
    pub(super) fn retire_static_tls(&mut self, slot: usize, base: u64) {
        let plan = &mut self.task_mut(slot).static_tls;
        let Some(i) = plan.modules.iter().position(|m| m.module == base) else {
            return;
        };
        let width = plan.width as usize;
        plan.modules[i] = ModuleTls::default();
        plan.lengths[i] = 0;
        plan.pending[i] = false;
        for t in 0..self.live_threads.len() {
            let Some(thread) = self.live_threads[t].as_ref().filter(|t| t.slot == slot) else {
                continue;
            };
            let vector = self
                .scheduler
                .context(thread.tid)
                .expect("live thread")
                .tls_vector;
            // A process can revoke access to its own vector. This must not
            // strand an already unmapped DLL. Reuse always rewrites the slot.
            let _ = self.copy_to_user(slot, vector + (i * width) as u64, &[0; 8][..width]);
        }
    }
}
