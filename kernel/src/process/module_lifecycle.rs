//! Serialize mapping transactions and acknowledged user-mode entry callbacks.
//! The thread that opens a transaction owns the process loader until it ends.
//! Another thread receives LOADER_BUSY, waits with thread service 13 and
//! retries; recursion by the owner keeps the existing 50 refusal.
use super::super::{Pending, World};
use super::MODULES;
use deados_abi::{LOADER_BUSY, ModuleInitialization};
use deados_kernel::executive::ThreadId;
use deados_kernel::process::modules::{Catalog, Module, ThreadPass};
type Modules = Catalog<'static, MODULES>;
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Mode {
    Startup = 1,
    Loading = 2,
    Unloading = 3,
    Shutdown = 4,
    ThreadAttach = 5,
    ThreadDetach = 6,
}
pub(crate) struct Transaction {
    before: Option<Modules>,
    mode: Mode,
    owner: ThreadId,
    /// Thread notifications only: cursor and the module being called.
    pass: ThreadPass,
    current: Option<u64>,
}
impl Transaction {
    const fn new(mode: Mode, owner: ThreadId, before: Option<Modules>) -> Self {
        Self {
            before,
            mode,
            owner,
            pass: ThreadPass::attach(),
            current: None,
        }
    }
    pub(crate) const fn startup(owner: ThreadId) -> Self {
        Self::new(Mode::Startup, owner, None)
    }
    pub(super) fn loading(before: Modules, owner: ThreadId) -> Self {
        Self::new(Mode::Loading, owner, Some(before))
    }
    pub(super) const fn unloading(owner: ThreadId) -> Self {
        Self::new(Mode::Unloading, owner, None)
    }
    const fn threads(&self) -> bool {
        matches!(self.mode, Mode::ThreadAttach | Mode::ThreadDetach)
    }
}
/// Callback and finish operations belong to the owner alone.
fn owned(transaction: &mut Option<Transaction>, caller: ThreadId) -> Result<&mut Transaction, u32> {
    transaction.as_mut().filter(|t| t.owner == caller).ok_or(87)
}
fn entry(module: Module<'_>) -> u64 {
    if module.file.characteristics & 0x2000 != 0 && module.file.entry_rva != 0 {
        module.base + u64::from(module.file.entry_rva)
    } else {
        0
    }
}
impl World {
    pub(super) fn loader_caller(&self) -> ThreadId {
        self.scheduler.current().expect("loader caller")
    }
    /// Admit a new transaction: 50 for owner recursion, LOADER_BUSY while
    /// another thread owns the loader.
    pub(super) fn loader_gate(&self, slot: usize) -> Result<(), u32> {
        match &self.module_transactions[slot] {
            None => Ok(()),
            Some(t) if t.owner == self.loader_caller() => Err(50),
            Some(_) => Err(LOADER_BUSY),
        }
    }
    pub(crate) fn loader_waits(&self, slot: usize, tid: ThreadId) -> bool {
        self.module_transactions[slot]
            .as_ref()
            .is_some_and(|t| t.owner != tid)
    }
    /// End the transaction and release waiters; one of them wins the retry.
    fn end_module_transaction(&mut self, slot: usize) {
        self.module_transactions[slot] = None;
        for index in 0..self.live_threads.len() {
            let Some(thread) = self.live_threads[index].as_ref() else {
                continue;
            };
            if thread.slot != slot {
                continue;
            }
            let tid = thread.tid;
            let Ok(context) = self.scheduler.context_mut(tid) else {
                continue;
            };
            if matches!(context.pending, Some(Pending::Loader)) {
                context.pending = None;
                self.complete_wait(tid, 0);
            }
        }
    }
    /// A thread that dies inside its own notification pass releases it.
    /// A dead owner of a load or unload keeps the loader, as on Windows.
    pub(crate) fn release_loader_thread(&mut self, slot: usize, tid: ThreadId) {
        if self.module_transactions[slot]
            .as_ref()
            .is_some_and(|t| t.owner == tid && t.threads())
        {
            self.end_module_transaction(slot);
        }
    }
    pub(crate) fn startup_tls(
        &self,
        slot: usize,
        index: usize,
        module: u64,
    ) -> Option<deados_abi::ModuleTls> {
        let plan = &self.task(slot).static_tls;
        if module == 0 {
            plan.module(index)
        } else {
            plan.module_at(module)
        }
    }
    /// The caller's own transaction mode; zero when it owns none.
    pub(crate) fn loader_phase(&self, slot: usize) -> u64 {
        let caller = self.loader_caller();
        self.module_transactions[slot]
            .as_ref()
            .filter(|t| t.owner == caller)
            .map_or(0, |t| t.mode as u64)
    }
    /// Open a thread attach or detach pass. Ok(false) opens nothing because
    /// no module is due a notification.
    pub(crate) fn begin_thread_notification(
        &mut self,
        slot: usize,
        detach: bool,
    ) -> Result<bool, u32> {
        self.loader_gate(slot)?;
        let pass = if detach {
            ThreadPass::detach()
        } else {
            ThreadPass::attach()
        };
        if self.modules[slot]
            .next_thread_callback(&mut { pass })
            .is_none()
        {
            return Ok(false);
        }
        let mode = if detach {
            Mode::ThreadDetach
        } else {
            Mode::ThreadAttach
        };
        let mut transaction = Transaction::new(mode, self.loader_caller(), None);
        transaction.pass = pass;
        self.module_transactions[slot] = Some(transaction);
        Ok(true)
    }
    pub(crate) fn disable_thread_calls(&mut self, slot: usize, module: u64) -> Result<(), u32> {
        self.modules[slot]
            .disable_thread_calls(module)
            .map_err(|_| 126)
    }
    pub(crate) fn next_module_callback(
        &mut self,
        slot: usize,
        detach: bool,
    ) -> Result<Option<ModuleInitialization>, u32> {
        let caller = self.loader_caller();
        let transaction = owned(&mut self.module_transactions[slot], caller)?;
        let mode = transaction.mode;
        if transaction.threads() {
            if detach != (mode == Mode::ThreadDetach) || transaction.current.is_some() {
                return Err(87);
            }
            let module = self.modules[slot].next_thread_callback(&mut transaction.pass);
            transaction.current = module.map(|m| m.base);
            return Ok(module.map(|m| ModuleInitialization {
                module: m.base,
                entry: entry(m),
                reason: if detach { 3 } else { 2 },
                static_load: 0,
            }));
        }
        if detach != matches!(mode, Mode::Unloading | Mode::Shutdown) {
            return Err(87);
        }
        if mode == Mode::Loading {
            self.install_late_tls(slot)?;
        }
        let module = if detach {
            self.modules[slot].next_detach(mode == Mode::Shutdown)
        } else {
            self.modules[slot].next_attach()
        }
        .map_err(|_| 1114u32)?;
        Ok(module.map(|m| ModuleInitialization {
            module: m.base,
            entry: entry(m),
            reason: u32::from(!detach),
            static_load: u32::from(matches!(mode, Mode::Startup | Mode::Shutdown)),
        }))
    }
    /// A thread notification result is ignored, as for DLL_THREAD_ATTACH.
    pub(crate) fn acknowledge_module_callback(
        &mut self,
        slot: usize,
        module: u64,
        success: bool,
    ) -> Result<(), u32> {
        let caller = self.loader_caller();
        let transaction = owned(&mut self.module_transactions[slot], caller)?;
        if transaction.threads() {
            if transaction.current != Some(module) {
                return Err(87);
            }
            transaction.current = None;
            return Ok(());
        }
        if !success && matches!(transaction.mode, Mode::Startup | Mode::Loading) {
            use core::fmt::Write;
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: DLL attach rejected pid={} base={module:#x}",
                self.pids[slot]
            );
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
        let caller = self.loader_caller();
        let transaction = owned(&mut self.module_transactions[slot], caller)?;
        let mode = transaction.mode;
        if transaction.threads() {
            if abort {
                return Err(87);
            }
            if transaction.current.is_some() {
                return Err(50);
            }
            self.end_module_transaction(slot);
            return Ok(());
        }
        if self.modules[slot].callback_active() {
            return Err(50);
        }
        if abort {
            match mode {
                Mode::Loading => {
                    let transaction = self.module_transactions[slot].as_mut().unwrap();
                    let before = transaction.before.take().ok_or(87u32)?;
                    self.modules[slot]
                        .rollback_links(&before)
                        .map_err(|_| 1114u32)?;
                    transaction.mode = Mode::Unloading;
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
                self.end_module_transaction(slot);
            }
            Mode::Unloading => {
                self.collect_libraries(slot, output)?;
                self.end_module_transaction(slot);
            }
            Mode::Shutdown => {
                // Keep the terminating phase: DLL callbacks may not start new
                // loads after shutdown. Mappings retire with process exit.
                if !self.modules[slot].detachment_complete(true) {
                    return Err(1114);
                }
            }
            Mode::ThreadAttach | Mode::ThreadDetach => unreachable!(),
        }
        Ok(())
    }
    pub(crate) fn begin_module_shutdown(&mut self, slot: usize) -> Result<(), u32> {
        let caller = self.loader_caller();
        if self.module_transactions[slot]
            .as_ref()
            .is_some_and(|t| t.mode == Mode::Shutdown && t.owner == caller)
        {
            return Ok(());
        }
        self.loader_gate(slot)?;
        self.module_transactions[slot] = Some(Transaction::new(Mode::Shutdown, caller, None));
        Ok(())
    }
}
