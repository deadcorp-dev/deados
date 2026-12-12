//! Dependency ordering and acknowledged user-mode DLL callbacks.
//! Mapping ownership remains outside this module; it never invokes user code.
use super::{Catalog, Error, Module};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State {
    Pending,
    Attaching,
    Ready,
    Failed,
    Detaching,
    Detached,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Lifecycle {
    state: State,
    order: u64,
    /// Cleared by DisableThreadLibraryCalls; never cleared for static TLS.
    thread_calls: bool,
}
impl Lifecycle {
    pub(super) const PENDING: Self = Self {
        state: State::Pending,
        order: 0,
        thread_calls: true,
    };
    pub(super) const EXECUTABLE: Self = Self {
        state: State::Ready,
        order: 0,
        thread_calls: true,
    };
}
/// Cursor of one thread attach or detach pass. Attach walks load order and
/// detach walks reverse initialization order; the executable's TLS callbacks
/// come last in both.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ThreadPass {
    detach: bool,
    next: u64,
    executable: bool,
}
impl ThreadPass {
    pub const fn attach() -> Self {
        Self {
            detach: false,
            next: 0,
            executable: false,
        }
    }
    pub const fn detach() -> Self {
        Self {
            detach: true,
            next: u64::MAX,
            executable: false,
        }
    }
    pub const fn detaching(&self) -> bool {
        self.detach
    }
}
impl<'f, const N: usize> Catalog<'f, N> {
    pub fn callback_active(&self) -> bool {
        self.lifecycle[..self.length]
            .iter()
            .any(|s| matches!(s.state, State::Attaching | State::Detaching))
    }
    pub fn attachment_complete(&self) -> bool {
        self.lifecycle[..self.length]
            .iter()
            .all(|s| s.state == State::Ready)
    }
    /// Stable DFS postorder across actual import/forwarder dependencies. A
    /// dependency cycle is visited once, without recursion through that cycle.
    pub fn initialization_order(&self) -> [Option<usize>; N] {
        fn visit<const N: usize>(
            catalog: &Catalog<'_, N>,
            index: usize,
            seen: &mut [bool; N],
            order: &mut [Option<usize>; N],
            count: &mut usize,
        ) {
            if seen[index] {
                return;
            }
            seen[index] = true;
            for other in 0..catalog.length {
                if catalog.dependencies[index][other] {
                    visit(catalog, other, seen, order, count);
                }
            }
            order[*count] = Some(index);
            *count += 1;
        }
        let mut order = [None; N];
        let mut seen = [false; N];
        let mut count = 0;
        for index in 0..self.length {
            visit(self, index, &mut seen, &mut order, &mut count);
        }
        order
    }
    pub fn next_attach(&mut self) -> Result<Option<Module<'f>>, Error> {
        if self.callback_active() {
            return Err(Error::State);
        }
        for index in self.initialization_order().into_iter().flatten() {
            if self.lifecycle[index].state != State::Pending {
                continue;
            }
            self.initialization_serial = self
                .initialization_serial
                .checked_add(1)
                .ok_or(Error::Capacity)?;
            let module = self.get(index).unwrap();
            let callback = module.file.entry_rva != 0 || module.file.directory(9).is_some();
            self.lifecycle[index] = Lifecycle {
                state: if !callback {
                    State::Ready
                } else {
                    State::Attaching
                },
                order: self.initialization_serial,
                ..self.lifecycle[index]
            };
            if callback {
                return Ok(Some(module));
            }
        }
        Ok(None)
    }
    pub fn finish_callback(&mut self, base: u64, success: bool) -> Result<(), Error> {
        let index = self.index(base)?;
        self.lifecycle[index].state = match self.lifecycle[index].state {
            State::Attaching => {
                if success {
                    State::Ready
                } else {
                    State::Failed
                }
            }
            State::Detaching => State::Detached,
            _ => return Err(Error::State),
        };
        Ok(())
    }
    /// A failed attach also receives detach. Detach results are ignored.
    pub fn next_detach(&mut self, process_exit: bool) -> Result<Option<Module<'f>>, Error> {
        if self.callback_active() {
            return Err(Error::State);
        }
        let dead = self.unreachable();
        loop {
            let candidate = (0..self.length)
                .filter(|i| {
                    needs_detach(self.get(*i).unwrap(), process_exit)
                        && (process_exit || dead[*i].is_some())
                        && matches!(self.lifecycle[*i].state, State::Ready | State::Failed)
                })
                .max_by_key(|i| self.lifecycle[*i].order);
            let Some(index) = candidate else {
                return Ok(None);
            };
            let module = self.get(index).unwrap();
            let callback = module.file.entry_rva != 0 || module.file.directory(9).is_some();
            self.lifecycle[index].state = if !callback {
                State::Detached
            } else {
                State::Detaching
            };
            if callback {
                return Ok(Some(module));
            }
        }
    }
    /// DisableThreadLibraryCalls: a module with static TLS keeps its thread
    /// notifications, and the call still succeeds.
    pub fn disable_thread_calls(&mut self, base: u64) -> Result<(), Error> {
        let index = self.index(base)?;
        if self.get(index).unwrap().file.directory(9).is_none() {
            self.lifecycle[index].thread_calls = false;
        }
        Ok(())
    }
    /// A thread notification reaches initialized modules only: TLS callbacks
    /// and then a DLL entry point. A failed or detaching module is skipped.
    fn thread_callback(&self, index: usize, library: bool) -> bool {
        let module = self.get(index).unwrap();
        let lifecycle = self.lifecycle[index];
        (module.file.characteristics & 0x2000 != 0) == library
            && lifecycle.state == State::Ready
            && lifecycle.thread_calls
            && (module.file.directory(9).is_some() || library && module.file.entry_rva != 0)
    }
    pub fn next_thread_callback(&self, pass: &mut ThreadPass) -> Option<Module<'f>> {
        if pass.executable {
            return None;
        }
        let library = if pass.detach {
            (0..self.length)
                .filter(|i| self.thread_callback(*i, true) && self.lifecycle[*i].order < pass.next)
                .max_by_key(|i| self.lifecycle[*i].order)
        } else {
            (pass.next as usize..self.length).find(|i| self.thread_callback(*i, true))
        };
        if let Some(index) = library {
            pass.next = if pass.detach {
                self.lifecycle[index].order
            } else {
                index as u64 + 1
            };
            return self.get(index);
        }
        pass.executable = true;
        (0..self.length)
            .find(|i| self.thread_callback(*i, false))
            .and_then(|i| self.get(i))
    }
    pub fn can_collect(&self, base: u64) -> Result<bool, Error> {
        Ok(matches!(
            self.lifecycle[self.index(base)?].state,
            State::Pending | State::Detached
        ))
    }
    pub fn detachment_complete(&self, process_exit: bool) -> bool {
        let dead = self.unreachable();
        (0..self.length).all(|i| {
            !needs_detach(self.get(i).unwrap(), process_exit)
                || (!process_exit && dead[i].is_none())
                || matches!(self.lifecycle[i].state, State::Pending | State::Detached)
        })
    }
    /// Restore pre-transaction roots and edges, retaining new images until
    /// their detach callbacks complete. User allocations are not rolled back.
    pub fn rollback_links(&mut self, before: &Self) -> Result<(), Error> {
        if self.callback_active() || before.length > self.length {
            return Err(Error::State);
        }
        for i in 0..before.length {
            if self.get(i).map(|m| m.base) != before.get(i).map(|m| m.base) {
                return Err(Error::State);
            }
        }
        for i in 0..self.length {
            if i < before.length {
                self.pinned[i] = before.pinned[i];
                self.references[i] = before.references[i];
                self.dependencies[i] = before.dependencies[i];
            } else {
                self.pinned[i] = false;
                self.references[i] = 0;
            }
        }
        Ok(())
    }
}
fn needs_detach(module: Module<'_>, process_exit: bool) -> bool {
    module.file.characteristics & 0x2000 != 0 || process_exit && module.file.directory(9).is_some()
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::fixtures;
    use deados_pe::File;
    #[test]
    fn dependency_attach_order_failure_detach_and_rollback_preserve_old_roots() {
        let exe = fixtures::executable();
        let mut dll = exe;
        dll[0x96..0x98].copy_from_slice(&0x2022u16.to_le_bytes());
        let mut catalog = Catalog::<4>::new();
        catalog
            .add("root.exe", File::parse(&exe).unwrap(), 0x140000000)
            .unwrap();
        catalog.pin_loaded();
        let before = catalog.clone();
        catalog
            .add("front.dll", File::parse(&dll).unwrap(), 0x180000000)
            .unwrap();
        catalog
            .add("back.dll", File::parse(&dll).unwrap(), 0x190000000)
            .unwrap();
        catalog.dependencies[1][2] = true;
        catalog.retain(0x180000000).unwrap();
        assert_eq!(catalog.next_attach().unwrap().unwrap().base, 0x190000000);
        assert_eq!(catalog.next_attach().unwrap_err(), Error::State);
        catalog.finish_callback(0x190000000, true).unwrap();
        assert_eq!(catalog.next_attach().unwrap().unwrap().base, 0x180000000);
        catalog.finish_callback(0x180000000, false).unwrap();
        catalog.rollback_links(&before).unwrap();
        assert_eq!(
            catalog.next_detach(false).unwrap().unwrap().base,
            0x180000000
        );
        catalog.finish_callback(0x180000000, false).unwrap();
        assert!(catalog.can_collect(0x180000000).unwrap());
        assert_eq!(
            catalog.next_detach(false).unwrap().unwrap().base,
            0x190000000
        );
        catalog.finish_callback(0x190000000, true).unwrap();
        assert!(catalog.next_detach(false).unwrap().is_none());
        catalog.remove(0x180000000).unwrap();
        catalog.remove(0x190000000).unwrap();
        assert_eq!(catalog.len(), 1);
    }
    fn bases(catalog: &Catalog<'_, 5>, mut pass: ThreadPass) -> [u64; 5] {
        let mut out = [0; 5];
        for slot in &mut out {
            match catalog.next_thread_callback(&mut pass) {
                Some(module) => *slot = module.base >> 28,
                None => break,
            }
        }
        assert!(catalog.next_thread_callback(&mut pass).is_none());
        out
    }
    #[test]
    fn thread_passes_follow_load_order_then_reverse_initialization_order() {
        let mut exe = fixtures::executable();
        exe[0x150..0x154].copy_from_slice(&0x1000u32.to_le_bytes());
        exe[0x154..0x158].copy_from_slice(&0x28u32.to_le_bytes());
        let mut dll = fixtures::executable();
        dll[0x96..0x98].copy_from_slice(&0x2022u16.to_le_bytes());
        let mut tls_dll = dll;
        tls_dll[0x150..0x158].copy_from_slice(&exe[0x150..0x158]);
        let mut bare = dll;
        bare[0xa8..0xac].copy_from_slice(&0u32.to_le_bytes());
        let mut catalog = Catalog::<5>::new();
        for (name, image, base) in [
            ("root.exe", &exe, 0x140000000),
            ("a.dll", &tls_dll, 0x180000000),
            ("b.dll", &dll, 0x190000000),
            ("c.dll", &dll, 0x1a0000000),
            ("d.dll", &bare, 0x1b0000000),
        ] {
            catalog
                .add(name, File::parse(image).unwrap(), base)
                .unwrap();
        }
        // Initialization order a, c, b, d, root; load order a, b, c, d.
        for dependency in 1..5 {
            catalog.dependencies[0][dependency] = true;
        }
        catalog.dependencies[2][3] = true;
        assert_eq!(bases(&catalog, ThreadPass::attach()), [0; 5]);
        while let Some(module) = catalog.next_attach().unwrap() {
            catalog.finish_callback(module.base, true).unwrap();
        }
        assert_eq!(
            bases(&catalog, ThreadPass::attach()),
            [0x18, 0x19, 0x1a, 0x14, 0]
        );
        assert_eq!(
            bases(&catalog, ThreadPass::detach()),
            [0x19, 0x1a, 0x18, 0x14, 0]
        );
        // Static TLS keeps notifications; an unknown module is refused.
        catalog.disable_thread_calls(0x180000000).unwrap();
        catalog.disable_thread_calls(0x190000000).unwrap();
        catalog.disable_thread_calls(0x140000000).unwrap();
        assert_eq!(
            catalog.disable_thread_calls(0x170000000),
            Err(Error::Handle)
        );
        assert_eq!(
            bases(&catalog, ThreadPass::attach()),
            [0x18, 0x1a, 0x14, 0, 0]
        );
        assert_eq!(
            bases(&catalog, ThreadPass::detach()),
            [0x1a, 0x18, 0x14, 0, 0]
        );
        // A module in its detach callback no longer receives thread calls.
        catalog.lifecycle[3].state = State::Detaching;
        assert_eq!(bases(&catalog, ThreadPass::attach()), [0x18, 0x14, 0, 0, 0]);
    }
    #[test]
    fn no_entry_modules_initialize_without_a_call_and_cycles_are_bounded() {
        let mut dll = fixtures::executable();
        dll[0x96..0x98].copy_from_slice(&0x2022u16.to_le_bytes());
        dll[0xa8..0xac].copy_from_slice(&0u32.to_le_bytes());
        let mut catalog = Catalog::<3>::new();
        let file = File::parse(&dll).unwrap();
        catalog.add("a.dll", file, 0x180000000).unwrap();
        catalog.add("b.dll", file, 0x190000000).unwrap();
        catalog.dependencies[0][1] = true;
        catalog.dependencies[1][0] = true;
        assert!(catalog.next_attach().unwrap().is_none() && catalog.attachment_complete());
        assert!(catalog.next_detach(true).unwrap().is_none());
        assert!(catalog.can_collect(0x180000000).unwrap());
    }
}
