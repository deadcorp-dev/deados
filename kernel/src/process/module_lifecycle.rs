//! Serialize mapping transactions and acknowledged user-mode entry callbacks.
use super::super::World;
use super::MODULES;
use deados_abi::ModuleInitialization;
use deados_kernel::process::modules::Catalog;
type Modules = Catalog<'static, MODULES>;
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Mode {
    Startup = 1,
    Loading = 2,
    Unloading = 3,
    Shutdown = 4,
}
pub(crate) struct Transaction {
    pub(super) before: Option<Modules>,
    pub(super) mode: Mode,
}
impl Transaction {
    pub(crate) const fn startup() -> Self {
        Self {
            before: None,
            mode: Mode::Startup,
        }
    }
    pub(super) fn loading(before: Modules) -> Self {
        Self {
            before: Some(before),
            mode: Mode::Loading,
        }
    }
    pub(super) const fn unloading() -> Self {
        Self {
            before: None,
            mode: Mode::Unloading,
        }
    }
}
impl World {
    pub(crate) fn loader_phase(&self, slot: usize) -> u64 {
        self.module_transactions[slot]
            .as_ref()
            .map_or(0, |t| t.mode as u64)
    }
    pub(crate) fn next_module_callback(
        &mut self,
        slot: usize,
        detach: bool,
    ) -> Result<Option<ModuleInitialization>, u32> {
        let mode = self.module_transactions[slot].as_ref().ok_or(87u32)?.mode;
        if detach != matches!(mode, Mode::Unloading | Mode::Shutdown) {
            return Err(87);
        }
        let module = if detach {
            self.modules[slot].next_detach(mode == Mode::Shutdown)
        } else {
            self.modules[slot].next_attach()
        }
        .map_err(|_| 1114u32)?;
        Ok(module.map(|m| ModuleInitialization {
            module: m.base,
            entry: m.base + u64::from(m.file.entry_rva),
            reason: u32::from(!detach),
            static_load: u32::from(matches!(mode, Mode::Startup | Mode::Shutdown)),
        }))
    }
    pub(crate) fn acknowledge_module_callback(
        &mut self,
        slot: usize,
        module: u64,
        success: bool,
    ) -> Result<(), u32> {
        if self.module_transactions[slot].is_none() {
            return Err(87);
        }
        self.modules[slot]
            .finish_callback(module, success)
            .map_err(|_| 1114)
    }
    pub(crate) fn finish_module_transaction(
        &mut self,
        slot: usize,
        abort: bool,
        output: u64,
    ) -> Result<(), u32> {
        if self.modules[slot].callback_active() {
            return Err(50);
        }
        let mode = self.module_transactions[slot].as_ref().ok_or(87u32)?.mode;
        if abort {
            match mode {
                Mode::Loading => {
                    let before = self.module_transactions[slot]
                        .as_mut()
                        .unwrap()
                        .before
                        .take()
                        .ok_or(87u32)?;
                    self.modules[slot]
                        .rollback_links(&before)
                        .map_err(|_| 1114u32)?;
                    self.module_transactions[slot] = Some(Transaction::unloading());
                }
                Mode::Startup => return Err(1114),
                _ => return Err(87),
            }
            return Ok(());
        }
        match mode {
            Mode::Loading | Mode::Startup => {
                if !self.modules[slot].attachment_complete() {
                    return Err(1114);
                }
                self.module_transactions[slot] = None;
            }
            Mode::Unloading => {
                self.collect_libraries(slot, output)?;
                self.module_transactions[slot] = None;
            }
            Mode::Shutdown => {
                // Keep the terminating phase: DLL callbacks may not start new
                // loads after shutdown. Mappings retire with process exit.
                if !self.modules[slot].detachment_complete(true) {
                    return Err(1114);
                }
            }
        }
        Ok(())
    }
    pub(crate) fn begin_module_shutdown(&mut self, slot: usize) -> Result<(), u32> {
        if self.module_transactions[slot]
            .as_ref()
            .is_some_and(|t| t.mode == Mode::Shutdown)
        {
            return Ok(());
        }
        if self.module_transactions[slot].is_some() {
            return Err(50);
        }
        self.module_transactions[slot] = Some(Transaction {
            before: None,
            mode: Mode::Shutdown,
        });
        Ok(())
    }
}
