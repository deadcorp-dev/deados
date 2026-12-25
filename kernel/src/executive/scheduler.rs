use crate::{
    objects::{ObjectStore, Reference},
    process::{Process, ProcessId, State as ProcessState},
};
use core::sync::atomic::{AtomicU32, Ordering};
static NEXT_TID: AtomicU32 = AtomicU32::new(8);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ThreadId(u32);
impl ThreadId {
    pub fn raw(self) -> u32 {
        self.0
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThreadState {
    Ready,
    Running,
    Waiting(u64),
    Terminated(i32),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Capacity,
    Identity,
    Priority,
    Processor,
    NotFound,
    Running,
    State,
    SuspendLimit,
    Order,
    Objects(crate::objects::Error),
    Process(crate::process::Error),
}
#[derive(Debug)]
struct Thread<C> {
    id: ThreadId,
    process: ProcessId,
    reference: Reference,
    context: C,
    state: ThreadState,
    priority: u8,
    suspend_count: u8,
    order: u64,
}
#[derive(Debug)]
pub struct Dispatch<'a, C> {
    pub thread: ThreadId,
    pub process: ProcessId,
    pub context: &'a mut C,
}
#[derive(Debug)]
pub struct Reaped<C, P> {
    pub context: C,
    pub exit_status: i32,
    pub final_process: Option<P>,
}
#[derive(Debug)]
pub struct Scheduler<C, const N: usize, const CPUS: usize = 1> {
    threads: [Option<Thread<C>>; N],
    // A hint only. Check the full identity even after a collision or reap.
    // Avoid walking every large saved context on each wait poll.
    hints: [usize; N],
    // Mirrors a Ready state with no suspension, so dispatch reads only the
    // contexts of runnable threads.
    ready: [bool; N],
    // Dispatch ownership is independent of the saved register context.
    // Callers serialize access to this state and must stop a running CPU
    // before retiring its context. Entry points without a CPU argument
    // target the active CPU, which is CPU 0 unless the caller selects another.
    current: [Option<ThreadId>; CPUS],
    active: usize,
    order: u64,
}
impl<C, const N: usize, const CPUS: usize> Default for Scheduler<C, N, CPUS> {
    fn default() -> Self {
        Self::new()
    }
}
impl<C, const N: usize, const CPUS: usize> Scheduler<C, N, CPUS> {
    pub const fn new() -> Self {
        assert!(CPUS != 0);
        Self {
            threads: [const { None }; N],
            hints: [0; N],
            ready: [false; N],
            current: [None; CPUS],
            active: 0,
            order: 0,
        }
    }
    fn refresh(&mut self, index: usize) {
        self.ready[index] = self.threads[index]
            .as_ref()
            .is_some_and(|t| t.state == ThreadState::Ready && t.suspend_count == 0);
    }
    fn ready_consistent(&self) -> bool {
        self.threads.iter().zip(&self.ready).all(|(t, &ready)| {
            ready
                == t.as_ref()
                    .is_some_and(|t| t.state == ThreadState::Ready && t.suspend_count == 0)
        })
    }
    fn runnable(&self) -> impl Iterator<Item = (usize, &Thread<C>)> {
        debug_assert!(self.ready_consistent());
        self.ready
            .iter()
            .enumerate()
            .filter(|&(_, &ready)| ready)
            .map(|(i, _)| (i, self.threads[i].as_ref().expect("ready thread")))
    }
    fn index(&self, id: ThreadId) -> Result<usize, Error> {
        if N != 0 {
            let index = self.hints[(id.raw() / 4) as usize % N];
            if self.threads[index].as_ref().is_some_and(|t| t.id == id) {
                return Ok(index);
            }
        }
        self.threads
            .iter()
            .position(|v| v.as_ref().is_some_and(|t| t.id == id))
            .ok_or(Error::NotFound)
    }
    pub fn suspended(&self, id: ThreadId) -> Result<bool, Error> {
        Ok(self.threads[self.index(id)?].as_ref().unwrap().suspend_count != 0)
    }
    pub fn state(&self, id: ThreadId) -> Result<ThreadState, Error> {
        Ok(self.threads[self.index(id)?]
            .as_ref()
            .expect("live thread")
            .state)
    }
    pub fn priority(&self, id: ThreadId) -> Result<u8, Error> {
        Ok(self.threads[self.index(id)?].as_ref().unwrap().priority)
    }
    pub fn set_priority(&mut self, id: ThreadId, priority: u8) -> Result<(), Error> {
        if priority > 31 {
            return Err(Error::Priority);
        }
        let index = self.index(id)?;
        let thread = self.threads[index].as_mut().unwrap();
        if matches!(thread.state, ThreadState::Terminated(_)) {
            return Err(Error::State);
        }
        thread.priority = priority;
        Ok(())
    }
    /// Select the CPU that holds this state. Its thread becomes `current`.
    pub fn act_on(&mut self, cpu: usize) -> Result<(), Error> {
        self.current_on(cpu)?;
        self.active = cpu;
        Ok(())
    }
    pub fn current(&self) -> Option<ThreadId> {
        self.current[self.active]
    }
    pub fn current_on(&self, cpu: usize) -> Result<Option<ThreadId>, Error> {
        self.current.get(cpu).copied().ok_or(Error::Processor)
    }
    pub fn running_on(&self, id: ThreadId) -> Option<usize> {
        self.current.iter().position(|current| *current == Some(id))
    }
    pub fn current_context_mut(&mut self) -> Result<&mut C, Error> {
        self.current_context_mut_on(self.active)
    }
    pub fn current_context_mut_on(&mut self, cpu: usize) -> Result<&mut C, Error> {
        let index = self.index(self.current_on(cpu)?.ok_or(Error::State)?)?;
        Ok(&mut self.threads[index]
            .as_mut()
            .expect("running thread")
            .context)
    }
    pub fn context(&self, id: ThreadId) -> Result<&C, Error> {
        Ok(&self.threads[self.index(id)?]
            .as_ref()
            .expect("live thread")
            .context)
    }
    pub fn context_mut(&mut self, id: ThreadId) -> Result<&mut C, Error> {
        if self.running_on(id).is_some_and(|cpu| cpu != self.active) {
            return Err(Error::Running);
        }
        let index = self.index(id)?;
        Ok(&mut self.threads[index].as_mut().expect("live thread").context)
    }
    pub fn spawn<const P: usize, const H: usize>(
        &mut self,
        processes: &mut ObjectStore<Process<'_, H>, P>,
        process: &Reference,
        context: C,
        priority: u8,
    ) -> Result<ThreadId, (Error, C)> {
        if priority > 31 {
            return Err((Error::Priority, context));
        }
        let Some(index) = self.threads.iter().position(|v| v.is_none()) else {
            return Err((Error::Capacity, context));
        };
        let Some(next_order) = self.order.checked_add(1) else {
            return Err((Error::Order, context));
        };
        let body = match processes.inspect(process) {
            Ok(body) => body,
            Err(error) => return Err((Error::Objects(error), context)),
        };
        if !matches!(body.state(), ProcessState::Created | ProcessState::Active) {
            return Err((Error::State, context));
        }
        let pid = body.id();
        let mut current = NEXT_TID.load(Ordering::Relaxed);
        let id = loop {
            let Some(next) = current.checked_add(4) else {
                return Err((Error::Identity, context));
            };
            match NEXT_TID.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break ThreadId(current),
                Err(actual) => current = actual,
            }
        };
        let reference = match processes.retain(process) {
            Ok(value) => value,
            Err(error) => return Err((Error::Objects(error), context)),
        };
        // The exclusive store loan and preflight retain the same live body.
        processes
            .inspect_mut(process)
            .expect("preflighted process")
            .activate()
            .expect("preflighted process state");
        self.hints[(id.raw() / 4) as usize % N] = index;
        self.threads[index] = Some(Thread {
            id,
            process: pid,
            reference,
            context,
            state: ThreadState::Ready,
            priority,
            suspend_count: 0,
            order: self.order,
        });
        self.ready[index] = true;
        self.order = next_order;
        Ok(id)
    }
    pub fn ready_count(&self) -> usize {
        self.ready.iter().filter(|&&ready| ready).count()
    }
    pub fn has_ready_where(&self, eligible: impl Fn(&C) -> bool) -> bool {
        self.runnable().any(|(_, t)| eligible(&t.context))
    }
    pub fn dispatch(&mut self) -> Result<Option<Dispatch<'_, C>>, Error> {
        self.dispatch_on(self.active)
    }
    pub fn dispatch_on(&mut self, cpu: usize) -> Result<Option<Dispatch<'_, C>>, Error> {
        self.dispatch_where(cpu, |_| true)
    }
    /// Select the highest effective priority, then oldest ready context admitted by the CPU's
    /// current execution policy. The predicate does not change thread state.
    pub fn dispatch_where(
        &mut self,
        cpu: usize,
        eligible: impl Fn(&C) -> bool,
    ) -> Result<Option<Dispatch<'_, C>>, Error> {
        self.dispatch_preferred(cpu, eligible, |_| false)
    }
    /// A CPU-local placement preference only breaks equal-priority ties.
    pub fn dispatch_preferred(
        &mut self,
        cpu: usize,
        eligible: impl Fn(&C) -> bool,
        prefer: impl Fn(&C) -> bool,
    ) -> Result<Option<Dispatch<'_, C>>, Error> {
        if self.current_on(cpu)?.is_some() {
            return Err(Error::Running);
        }
        // A low-priority owner can otherwise stall every waiter while
        // normal-priority threads repeatedly yield. Give a long-waiting
        // variable-priority thread one turn at level 15. Scale the bound
        // with ready work, so neither unused slots nor blocked workers
        // extend the delay. The reported base priority stays unchanged.
        let age_limit = 4 * self.ready_count() as u64;
        let rank = |t: &Thread<C>| {
            let aged = t.priority < 16 && self.order - t.order > age_limit;
            let priority = if aged { 15 } else { t.priority };
            (priority, aged, !aged && prefer(&t.context))
        };
        let index = self
            .runnable()
            .filter(|(_, t)| eligible(&t.context))
            .max_by(|(_, a), (_, b)| rank(a).cmp(&rank(b)).then_with(|| b.order.cmp(&a.order)))
            .map(|(i, _)| i);
        let Some(index) = index else {
            return Ok(None);
        };
        self.ready[index] = false;
        let thread = self.threads[index].as_mut().expect("selected ready thread");
        thread.state = ThreadState::Running;
        self.current[cpu] = Some(thread.id);
        Ok(Some(Dispatch {
            thread: thread.id,
            process: thread.process,
            context: &mut thread.context,
        }))
    }
    pub fn yield_current(&mut self) -> Result<(), Error> {
        self.yield_on(self.active)
    }
    pub fn yield_on(&mut self, cpu: usize) -> Result<(), Error> {
        let id = self.current_on(cpu)?.ok_or(Error::State)?;
        let index = self.index(id)?;
        let next = self.order.checked_add(1).ok_or(Error::Order)?;
        let thread = self.threads[index].as_mut().expect("current thread");
        thread.state = ThreadState::Ready;
        thread.order = self.order;
        self.order = next;
        self.current[cpu] = None;
        self.refresh(index);
        Ok(())
    }
    /// Suspension is orthogonal to a dispatcher wait. A satisfied suspended
    /// waiter may become Ready but cannot execute until its count reaches zero.
    /// The caller must have joined a remote running CPU first.
    pub fn suspend(&mut self, id: ThreadId) -> Result<u8, Error> {
        let index = self.index(id)?;
        let thread = self.threads[index].as_ref().unwrap();
        if matches!(thread.state, ThreadState::Terminated(_)) {
            return Err(Error::State);
        }
        let old = thread.suspend_count;
        if old == 127 {
            return Err(Error::SuspendLimit);
        }
        if let Some(cpu) = self.running_on(id) {
            if cpu != self.active {
                return Err(Error::Running);
            }
            self.yield_on(cpu)?;
        }
        self.threads[index].as_mut().unwrap().suspend_count = old + 1;
        self.ready[index] = false;
        Ok(old)
    }
    pub fn resume(&mut self, id: ThreadId) -> Result<u8, Error> {
        let index = self.index(id)?;
        let thread = self.threads[index].as_mut().unwrap();
        if matches!(thread.state, ThreadState::Terminated(_)) {
            return Err(Error::State);
        }
        let old = thread.suspend_count;
        thread.suspend_count = old.saturating_sub(1);
        self.refresh(index);
        Ok(old)
    }

    pub fn wait_current(&mut self, key: u64) -> Result<(), Error> {
        self.wait_on(self.active, key)
    }
    pub fn wait_on(&mut self, cpu: usize, key: u64) -> Result<(), Error> {
        let id = self.current_on(cpu)?.ok_or(Error::State)?;
        let index = self.index(id)?;
        self.threads[index].as_mut().expect("current thread").state = ThreadState::Waiting(key);
        self.ready[index] = false;
        self.current[cpu] = None;
        Ok(())
    }
    pub fn wake(&mut self, key: u64) -> Result<usize, Error> {
        let count = self
            .threads
            .iter()
            .flatten()
            .filter(|t| t.state == ThreadState::Waiting(key))
            .count();
        self.order.checked_add(count as u64).ok_or(Error::Order)?;
        for (index, slot) in self.threads.iter_mut().enumerate() {
            let Some(thread) = slot
                .as_mut()
                .filter(|t| t.state == ThreadState::Waiting(key))
            else {
                continue;
            };
            thread.state = ThreadState::Ready;
            thread.order = self.order;
            self.order += 1;
            self.ready[index] = thread.suspend_count == 0;
        }
        Ok(count)
    }
    /// Wake one thread, whatever key it waits under. False if it does not
    /// wait. Unlike `wake`, this reads no other thread's large context.
    pub fn wake_thread(&mut self, id: ThreadId) -> Result<bool, Error> {
        let index = self.index(id)?;
        let thread = self.threads[index].as_mut().expect("indexed thread");
        if !matches!(thread.state, ThreadState::Waiting(_)) {
            return Ok(false);
        }
        let next = self.order.checked_add(1).ok_or(Error::Order)?;
        thread.state = ThreadState::Ready;
        thread.order = self.order;
        self.ready[index] = thread.suspend_count == 0;
        self.order = next;
        Ok(true)
    }
    pub fn terminate<const P: usize, const H: usize>(
        &mut self,
        processes: &mut ObjectStore<Process<'_, H>, P>,
        id: ThreadId,
        status: i32,
    ) -> Result<(), Error> {
        self.terminate_on(processes, self.active, id, status)
    }
    /// `cpu` has stopped executing its recorded context before calling this
    /// transition. Remote-running contexts require an explicit rendezvous;
    /// they cannot be retired merely by editing the ready queue.
    pub fn terminate_on<const P: usize, const H: usize>(
        &mut self,
        processes: &mut ObjectStore<Process<'_, H>, P>,
        cpu: usize,
        id: ThreadId,
        status: i32,
    ) -> Result<(), Error> {
        self.current_on(cpu)?;
        if self.running_on(id).is_some_and(|owner| owner != cpu) {
            return Err(Error::Running);
        }
        let index = self.index(id)?;
        let thread = self.threads[index].as_ref().expect("live thread");
        if matches!(thread.state, ThreadState::Terminated(_)) {
            return Err(Error::State);
        }
        let body = processes
            .inspect(&thread.reference)
            .map_err(Error::Objects)?;
        if body.id() != thread.process || matches!(body.state(), ProcessState::Exited(_)) {
            return Err(Error::State);
        }
        let last = self
            .threads
            .iter()
            .flatten()
            .filter(|t| {
                t.process == thread.process && !matches!(t.state, ThreadState::Terminated(_))
            })
            .count()
            == 1;
        if last {
            let body = processes
                .inspect_mut(&thread.reference)
                .map_err(Error::Objects)?;
            if !matches!(body.state(), ProcessState::Exiting(_)) {
                body.begin_exit(status).map_err(Error::Process)?;
            }
            if body.handles().is_empty() {
                body.finish_exit().map_err(Error::Process)?;
            }
        }
        self.threads[index].as_mut().expect("live thread").state = ThreadState::Terminated(status);
        self.ready[index] = false;
        if self.current[cpu] == Some(id) {
            self.current[cpu] = None;
        }
        Ok(())
    }
    pub fn finish_process<const P: usize, const H: usize>(
        &mut self,
        processes: &mut ObjectStore<Process<'_, H>, P>,
        process: &Reference,
    ) -> Result<(), Error> {
        let body = processes.inspect(process).map_err(Error::Objects)?;
        if self
            .threads
            .iter()
            .flatten()
            .any(|t| t.process == body.id() && !matches!(t.state, ThreadState::Terminated(_)))
        {
            return Err(Error::Running);
        }
        processes
            .inspect_mut(process)
            .map_err(Error::Objects)?
            .finish_exit()
            .map_err(Error::Process)
    }
    /// Return the actual context and, if this was the last reference, the whole
    /// process owner. No image, handle book or memory resource is silently freed.
    pub fn reap<'f, const P: usize, const H: usize>(
        &mut self,
        processes: &mut ObjectStore<Process<'f, H>, P>,
        id: ThreadId,
    ) -> Result<Reaped<C, Process<'f, H>>, Error> {
        let index = self.index(id)?;
        let thread = self.threads[index].as_ref().expect("live thread");
        let ThreadState::Terminated(status) = thread.state else {
            return Err(Error::State);
        };
        processes
            .inspect(&thread.reference)
            .map_err(Error::Objects)?;
        let thread = self.threads[index]
            .take()
            .expect("validated terminated thread");
        let final_process = processes
            .release(thread.reference)
            .expect("validated retained process reference");
        Ok(Reaped {
            context: thread.context,
            exit_status: status,
            final_process,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        process::{UnboundImage, fixtures},
        security::{Sid, Token},
    };
    #[test]
    fn suspended_thread_remains_ineligible_even_after_wait_satisfaction() {
        let source = fixtures::executable();
        let mut storage = [0; 0x2000];
        let image = UnboundImage::prepare(&source, &mut storage, 0x140000000)
            .unwrap()
            .bind(&mut [], |_, _| panic!())
            .unwrap();
        let process = Process::<4>::new(image, Token::new(Sid::LOCAL_SYSTEM, 0, 1), None).unwrap();
        let mut processes = ObjectStore::<_, 2>::new().unwrap();
        let owner = processes.create(process).unwrap();
        let mut s = Scheduler::<u64, 4, 2>::new();
        let id = s.spawn(&mut processes, &owner, 10, 8).unwrap();
        assert_eq!(s.suspend(id), Ok(0));
        assert!(s.dispatch().unwrap().is_none());
        assert_eq!(s.suspend(id), Ok(1));
        assert_eq!(s.resume(id), Ok(2));
        assert!(s.dispatch_on(1).unwrap().is_none());
        assert_eq!(s.resume(id), Ok(1));
        assert_eq!(s.dispatch().unwrap().unwrap().thread, id);
        s.wait_current(55).unwrap();
        assert_eq!(s.suspend(id), Ok(0));
        assert_eq!(s.wake(55), Ok(1));
        assert!(s.dispatch().unwrap().is_none());
        assert_eq!(s.resume(id), Ok(1));
        assert_eq!(s.dispatch().unwrap().unwrap().thread, id);
        assert_eq!(s.suspend(id), Ok(0)); // stopped self, not still running
        assert!(s.current().is_none());
        for old in 1..127 {
            assert_eq!(s.suspend(id), Ok(old));
        }
        assert_eq!(s.suspend(id), Err(Error::SuspendLimit));
    }
    #[test]
    fn per_cpu_dispatch_migration_and_remote_retirement() {
        let source = fixtures::executable();
        let mut storage = [0; 0x2000];
        let image = UnboundImage::prepare(&source, &mut storage, 0x140000000)
            .unwrap()
            .bind(&mut [], |_, _| panic!())
            .unwrap();
        let process = Process::<4>::new(image, Token::new(Sid::LOCAL_SYSTEM, 0, 1), None).unwrap();
        let mut processes = ObjectStore::<_, 2>::new().unwrap();
        let owner = processes.create(process).unwrap();
        let mut s = Scheduler::<u64, 4, 4>::new();
        let a = s.spawn(&mut processes, &owner, 10, 9).unwrap();
        let b = s.spawn(&mut processes, &owner, 20, 8).unwrap();
        let c = s.spawn(&mut processes, &owner, 30, 7).unwrap();
        // The AP's policy can exclude a primary/BSP-only context without
        // marking it running or stealing it from the BSP's ready queue.
        assert!(s.dispatch_where(1, |_| false).unwrap().is_none());
        assert_eq!(
            s.dispatch_where(1, |c| *c != 10).unwrap().unwrap().thread,
            b
        );
        assert_eq!(s.state(a), Ok(ThreadState::Ready));
        assert_eq!(
            s.dispatch_preferred(0, |_| true, |c| *c == 30)
                .unwrap()
                .unwrap()
                .thread,
            a
        );
        assert_eq!(s.dispatch_on(2).unwrap().unwrap().thread, c);
        assert!(s.dispatch_on(3).unwrap().is_none());
        assert!(matches!(s.dispatch_on(1), Err(Error::Running)));
        assert!(matches!(s.dispatch_on(4), Err(Error::Processor)));
        assert_eq!(s.terminate(&mut processes, b, 9), Err(Error::Running));
        assert!(matches!(s.context_mut(b), Err(Error::Running)));
        assert_eq!(s.running_on(b), Some(1));
        s.wait_on(1, 17).unwrap();
        s.yield_on(0).unwrap();
        assert_eq!(s.dispatch_on(3).unwrap().unwrap().thread, a);
        assert_eq!(s.wake(17), Ok(1));
        assert_eq!(s.dispatch_on(1).unwrap().unwrap().thread, b);
        assert_eq!(*s.current_context_mut_on(1).unwrap(), 20);
        processes.release(owner).unwrap();
        for (cpu, id) in [(1, b), (2, c), (3, a)] {
            s.terminate_on(&mut processes, cpu, id, 0).unwrap();
            assert!(s.current_on(cpu).unwrap().is_none());
            let retired = s.reap(&mut processes, id).unwrap();
            assert_eq!(retired.final_process.is_some(), cpu == 3);
        }
        assert_eq!(processes.statistics().objects, 0);
    }
    #[test]
    fn the_active_cpu_owns_the_current_thread_and_no_other_running_context() {
        let source = fixtures::executable();
        let mut storage = [0; 0x2000];
        let image = UnboundImage::prepare(&source, &mut storage, 0x140000000)
            .unwrap()
            .bind(&mut [], |_, _| panic!())
            .unwrap();
        let process = Process::<4>::new(image, Token::new(Sid::LOCAL_SYSTEM, 0, 1), None).unwrap();
        let mut processes = ObjectStore::<_, 2>::new().unwrap();
        let owner = processes.create(process).unwrap();
        let mut s = Scheduler::<u64, 4, 2>::new();
        let a = s.spawn(&mut processes, &owner, 10, 9).unwrap();
        let b = s.spawn(&mut processes, &owner, 20, 8).unwrap();
        assert_eq!(s.dispatch_on(0).unwrap().unwrap().thread, a);
        assert_eq!(s.dispatch_on(1).unwrap().unwrap().thread, b);
        assert_eq!(s.current(), Some(a));
        s.act_on(1).unwrap();
        assert_eq!(s.current(), Some(b));
        assert_eq!(s.context_mut(b), Ok(&mut 20));
        // CPU 0 still executes its thread while CPU 1 holds the state.
        assert_eq!(s.context_mut(a), Err(Error::Running));
        assert_eq!(s.suspend(a), Err(Error::Running));
        assert_eq!(s.terminate(&mut processes, a, 1), Err(Error::Running));
        s.wait_current(5).unwrap();
        assert_eq!(s.current(), None);
        assert_eq!(s.current_on(0), Ok(Some(a)));
        assert_eq!(s.ready_count(), 0);
        assert_eq!(s.wake_thread(a), Ok(false));
        assert_eq!(s.wake_thread(b), Ok(true));
        assert_eq!(s.wake_thread(b), Ok(false));
        assert_eq!(s.ready_count(), 1);
        assert_eq!(s.dispatch().unwrap().unwrap().thread, b);
        // A suspended thread finishes its wait but stays unready.
        s.wait_current(5).unwrap();
        s.suspend(b).unwrap();
        assert_eq!(s.wake_thread(b), Ok(true));
        assert_eq!(s.ready_count(), 0);
        s.resume(b).unwrap();
        assert_eq!(s.ready_count(), 1);
        assert!(s.ready_consistent());
        assert_eq!(s.dispatch().unwrap().unwrap().thread, b);
        s.yield_current().unwrap();
        assert_eq!(s.act_on(2), Err(Error::Processor));
        s.act_on(0).unwrap();
        assert_eq!(s.current(), Some(a));
        processes.release(owner).unwrap();
        for id in [a, b] {
            s.terminate(&mut processes, id, 0).unwrap();
            s.reap(&mut processes, id).unwrap();
        }
        assert_eq!(processes.statistics().objects, 0);
    }
    #[test]
    fn background_thread_eventually_runs_amid_normal_priority_yields() {
        let source = fixtures::executable();
        let mut storage = [0; 0x2000];
        let image = UnboundImage::prepare(&source, &mut storage, 0x140000000)
            .unwrap()
            .bind(&mut [], |_, _| panic!())
            .unwrap();
        let process = Process::<4>::new(image, Token::new(Sid::LOCAL_SYSTEM, 0, 1), None).unwrap();
        let mut processes = ObjectStore::<_, 2>::new().unwrap();
        let owner = processes.create(process).unwrap();
        // The desktop reserves 512 slots. Only two threads compete here.
        let mut s = Scheduler::<u64, 512>::new();
        let suspended = s.spawn(&mut processes, &owner, 3, 8).unwrap();
        s.suspend(suspended).unwrap();
        let low = s.spawn(&mut processes, &owner, 1, 4).unwrap();
        let high = s.spawn(&mut processes, &owner, 2, 16).unwrap();
        for _ in 0..32 {
            assert_eq!(s.dispatch().unwrap().unwrap().thread, high);
            s.yield_current().unwrap();
        }
        s.set_priority(high, 8).unwrap();
        // The aged owner gets one turn, even against a placement preference.
        let next = s
            .dispatch_preferred(0, |_| true, |c| *c == 2)
            .unwrap()
            .unwrap();
        assert_eq!(next.thread, low);
        s.yield_current().unwrap();
        assert_eq!(s.priority(low).unwrap(), 4);
        for _ in 0..8 {
            assert_eq!(s.dispatch().unwrap().unwrap().thread, high);
            s.yield_current().unwrap();
        }
        assert_eq!(s.dispatch().unwrap().unwrap().thread, low);
        processes.release(owner).unwrap();
        for tid in [high, low, suspended] {
            s.terminate(&mut processes, tid, 0).unwrap();
            s.reap(&mut processes, tid).unwrap();
        }
        assert_eq!(processes.statistics().objects, 0);
    }

    #[test]
    fn changing_levels_while_suspended_and_waiting_affects_next_dispatch() {
        use crate::process::PriorityClass::{High, Idle, Normal};

        let source = fixtures::executable();
        let mut storage = [0; 0x2000];
        let image = UnboundImage::prepare(&source, &mut storage, 0x140000000)
            .unwrap()
            .bind(&mut [], |_, _| panic!())
            .unwrap();
        let process = Process::<4>::new(image, Token::new(Sid::LOCAL_SYSTEM, 0, 1), None).unwrap();
        let mut processes = ObjectStore::<_, 2>::new().unwrap();
        let owner = processes.create(process).unwrap();
        let mut s = Scheduler::<u64, 4>::new();
        let a = s.spawn(&mut processes, &owner, 1, Normal.base()).unwrap();
        let b = s.spawn(&mut processes, &owner, 2, Idle.base()).unwrap();
        assert_eq!(s.suspend(b), Ok(0));
        s.set_priority(b, High.thread_level(-2).unwrap()).unwrap();
        assert_eq!(s.dispatch().unwrap().unwrap().thread, a);
        s.yield_current().unwrap();
        assert_eq!(s.resume(b), Ok(1));
        assert_eq!(s.dispatch().unwrap().unwrap().thread, b);
        s.wait_current(7).unwrap();
        s.set_priority(b, Idle.thread_level(-2).unwrap()).unwrap();
        assert_eq!(s.wake(7), Ok(1));
        assert_eq!(s.dispatch().unwrap().unwrap().thread, a);
        processes.release(owner).unwrap();
        for tid in [a, b] {
            s.terminate(&mut processes, tid, 0).unwrap();
            s.reap(&mut processes, tid).unwrap();
        }
        assert_eq!(processes.statistics().objects, 0);
    }
    #[test]
    fn priority_wait_and_exit_keep_exact_process_references_until_reaping() {
        let source = fixtures::executable();
        let mut storage = [0; 0x2000];
        let image = UnboundImage::prepare(&source, &mut storage, 0x140000000)
            .unwrap()
            .bind(&mut [], |_, _| panic!())
            .unwrap();
        let process = Process::<4>::new(image, Token::new(Sid::LOCAL_SYSTEM, 0, 1), None).unwrap();
        let mut processes = ObjectStore::<_, 2>::new().unwrap();
        let owner = processes.create(process).unwrap();
        let mut scheduler = Scheduler::<u64, 4>::new();
        let low = scheduler.spawn(&mut processes, &owner, 0x1000, 3).unwrap();
        let high = scheduler.spawn(&mut processes, &owner, 0x2000, 9).unwrap();
        assert_eq!(processes.statistics().references, 3);
        // Model a newer thread hashing to the older thread's hint. The
        // live identities must still select distinct saved contexts.
        scheduler.hints[(low.raw() / 4) as usize % 4] = scheduler.index(high).unwrap();
        assert_eq!(scheduler.context(low), Ok(&0x1000));
        assert_eq!(scheduler.context(high), Ok(&0x2000));
        assert_eq!(scheduler.dispatch().unwrap().unwrap().thread, high);
        scheduler.wait_current(7).unwrap();
        assert_eq!(scheduler.wake(8), Ok(0));
        assert_eq!(scheduler.dispatch().unwrap().unwrap().thread, low);
        scheduler.yield_current().unwrap();
        assert_eq!(scheduler.wake(7), Ok(1));
        assert_eq!(scheduler.dispatch().unwrap().unwrap().thread, high);
        processes.release(owner).unwrap();
        scheduler.terminate(&mut processes, high, 1).unwrap();
        assert!(
            scheduler
                .reap(&mut processes, high)
                .unwrap()
                .final_process
                .is_none()
        );
        assert_eq!(scheduler.dispatch().unwrap().unwrap().thread, low);
        scheduler.terminate(&mut processes, low, 42).unwrap();
        let retired = scheduler.reap(&mut processes, low).unwrap();
        assert_eq!(retired.context, 0x1000);
        assert_eq!(
            retired.final_process.unwrap().state(),
            ProcessState::Exited(42)
        );
        assert_eq!(processes.statistics().objects, 0);
        assert_eq!(scheduler.state(high), Err(Error::NotFound));
    }
}
