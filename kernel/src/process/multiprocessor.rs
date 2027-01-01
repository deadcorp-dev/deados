//! Ownership of the World between processors, and the services that an AP
//! performs itself.
//!
//! The BSP holds the World from each kernel entry until it returns to user
//! mode or halts. An AP takes it only for dispatcher objects, address waits
//! and yields. Those services edit no address space, touch no device and
//! read only resident user memory, so the AP stays on its user root. Every
//! other call, and any call that finds the World busy, ends the slice and
//! goes to the BSP as before.
use super::{Pending, WORLD, World};
use crate::{
    arch::{self, smp, user::Context},
    drivers::clock::ticks,
};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use deados_abi as abi;
use deados_kernel::{
    executive::{OwnerLock, ThreadId},
    memory::Access,
};

static LOCK: OwnerLock = OwnerLock::new();
// Changed only by the BSP while it holds the World.
static OWNER_IDLE: AtomicBool = AtomicBool::new(false);
// An AP made a thread ready that no AP can run now. Both sides hold the World.
static RESCHEDULE: AtomicBool = AtomicBool::new(false);
/// How long an AP waits for the World. Giving up costs the BSP a device pass
/// and a new slice, so outlast an ordinary BSP entry. A BSP that needs the
/// slice itself ends the wait at once through `stop_requested`.
const PATIENCE_US: u64 = 2_000;

/// Exclusive use of the World by the executing processor. Interrupts are
/// masked for its whole lifetime, except inside `idle`.
pub(crate) struct Held(());
impl Held {
    /// A BSP kernel entry, with no other World loan on this processor.
    pub(super) fn owner() -> Self {
        assert_eq!(smp::current_slot(), 0);
        LOCK.acquire_as_owner();
        Self(())
    }
    /// An AP entry. None when the World stays busy or the BSP wants the slice.
    fn application(slot: usize) -> Option<Self> {
        let start = ticks();
        let patience = smp::interval(PATIENCE_US);
        LOCK.acquire_unless(|| smp::stop_requested(slot) || ticks().wrapping_sub(start) >= patience)
            .then(|| {
                let mut held = Self(());
                held.world()
                    .scheduler
                    .act_on(slot)
                    .expect("online processor");
                held
            })
    }
    pub(crate) fn world(&mut self) -> &mut World {
        // SAFETY: `run` wrote the World before the first lock acquisition.
        // This guard proves the lock, and its loan ends every reference
        // before the guard can release it.
        unsafe { &mut *(&raw mut WORLD).cast::<World>() }
    }
    /// Whether the BSP's thread must compete with one that an AP made ready.
    pub(super) fn take_reschedule(&mut self) -> bool {
        RESCHEDULE.swap(false, Relaxed)
    }
    /// Halt the BSP until an interrupt. APs may use the World meanwhile, so
    /// the caller holds no reference into it.
    pub(super) fn idle(&mut self) {
        // An AP that makes a thread ready reads this under the lock and sends
        // a wake. The interrupt stays pending until the halt.
        OWNER_IDLE.store(true, Relaxed);
        LOCK.release();
        arch::idle();
        LOCK.acquire_as_owner();
        OWNER_IDLE.store(false, Relaxed);
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        self.world().scheduler.act_on(0).expect("boot processor");
        LOCK.release();
    }
}

/// Perform an AP's system call in place. On true, `context` holds the thread
/// that the AP resumes, with its root and TEB selected. On false nothing has
/// changed and the slice must go to the BSP. Does not return if the caller
/// blocked and no other thread can use this processor.
///
/// # Safety
/// `context` is this AP's complete entry frame for `frame`. IF is clear.
pub(crate) unsafe fn serve_on_ap(slot: usize, context: *mut Context, frame: &Context) -> bool {
    if !is_dispatcher_service(frame) || !smp::counter_in_step() {
        return false;
    }
    let Some(mut held) = Held::application(slot) else {
        return false;
    };
    let world = held.world();
    let Some(frame) = world.admit_in_place(frame) else {
        return false;
    };
    let entered = ticks();
    let caller = world.scheduler.current().expect("AP caller");
    let process = world.scheduler.current_context_mut().unwrap().slot;
    world.charge_ap(process, caller, smp::pause_user(slot), false);
    let (woke, mut owner_work) = world.serve_in_place(caller, &frame);
    let resumed = world.scheduler.current() == Some(caller);
    world.charge_ap(process, caller, ticks().wrapping_sub(entered), true);
    smp::add_kernel_time(slot, ticks().wrapping_sub(entered));
    let selected = if resumed {
        smp::resume_user(slot);
        Some(world.scheduler.current_context_mut().unwrap().registers)
    } else {
        world.dispatch_on_ap(slot).map(|(root, teb, registers)| {
            smp::switch_user(slot, root, teb);
            registers
        })
    };
    if selected.is_none() {
        // Leave the user root while the World is held, before another
        // processor can retire that root or publish the next slice.
        smp::retire_user(slot);
    }
    if world
        .scheduler
        .has_ready_where(|task| task.deferred.is_none())
    {
        world.launch_users();
        // The BSP takes what is left: at once for a woken thread or if it is
        // idle, otherwise at its next tick.
        if (woke || OWNER_IDLE.load(Relaxed))
            && world
                .scheduler
                .has_ready_where(|task| task.deferred.is_none() && task.affinity & 1 != 0)
        {
            RESCHEDULE.store(true, Relaxed);
            owner_work = true;
        }
    }
    drop(held);
    if owner_work {
        smp::wake_owner();
    }
    let Some(registers) = selected else {
        smp::idle_after_service(slot)
    };
    unsafe { context.write(registers) };
    true
}

/// Calls whose handlers are `session::dispatcher_service`, except those that
/// create objects or need every processor.
fn is_dispatcher_service(frame: &Context) -> bool {
    matches!(
        frame.service(),
        abi::SYNC_SERVICE
            | abi::WAIT_MANY_SERVICE
            | abi::ADDRESS_WAIT_SERVICE
            | abi::ADDRESS_WAKE_SERVICE
            | 0x04
            | 0x46
    )
}

impl World {
    /// The BSP's counterpart of `serve_on_ap`, at the start of a system call.
    /// None leaves the whole call to the common path. Some(true) means that
    /// the caller resumes at once, on the root it never left. Some(false)
    /// means that the service is done, but the common path must continue: the
    /// caller blocked or yielded, or another thread's wait needs the BSP.
    ///
    /// The common path services the devices on each call, which takes much
    /// longer than these calls and keeps every AP out of the World. While
    /// such calls follow each other, do that once per millisecond.
    pub(crate) fn serve_on_bsp(&mut self, frame: &Context) -> Option<bool> {
        if !is_dispatcher_service(frame)
            || self.clock.performance_count().wrapping_sub(self.last_pump)
                >= self.clock.frequency() / 1000
            || !self.can_resume_bsp()
        {
            return None;
        }
        let frame = self.admit_in_place(frame)?;
        self.account_cpu(1);
        let caller = self.scheduler.current().expect("BSP caller");
        let (_, owner_work) = self.serve_in_place(caller, &frame);
        let resumed = !owner_work && self.scheduler.current() == Some(caller);
        if resumed {
            self.launch_users();
            self.account_cpu(2);
        }
        Some(resumed)
    }

    /// Perform an admitted call. Return whether it made a thread ready, and
    /// whether only the BSP can complete a wait that it may have satisfied.
    fn serve_in_place(&mut self, caller: ThreadId, frame: &Context) -> (bool, bool) {
        let task = self.scheduler.current_context_mut().unwrap();
        let slot = task.slot;
        task.registers = *frame;
        let yields = frame.service() == 0x46
            || frame.service() == abi::SYNC_SERVICE && frame.arg(0) == abi::SYNC_YIELD;
        let ready = self.scheduler.ready_count();
        crate::syscall::session::dispatcher_service(self, slot, frame);
        let owner_work =
            frame.service() == abi::SYNC_SERVICE && !yields && self.finish_object_waits();
        let woke = !yields && self.scheduler.ready_count() > ready;
        if frame.is_compat() && self.scheduler.current() == Some(caller) {
            let task = self.scheduler.current_context_mut().unwrap();
            task.registers.split_result();
        }
        (woke, owner_work)
    }

    /// Check everything that the common entry path checks, and that the
    /// handler finds its user memory resident. Return the sanitized frame
    /// with a 32-bit caller's arguments in their registers.
    fn admit_in_place(&mut self, frame: &Context) -> Option<Context> {
        let slot = self.scheduler.current_context_mut().unwrap().slot;
        let task = self.task(slot);
        let space = task.space.as_ref().unwrap();
        if self.job_exit.iter().any(Option::is_some)
            || !space.permits(frame.pc(), 1, Access::Execute)
            || !task.layout.contains(frame.sp(), 1)
        {
            return None;
        }
        let mut frame = *frame;
        if frame.is_compat() {
            if !space.permits(frame.sp(), 40, Access::Write)
                || !self.resident(slot, frame.sp() + 8, 32)
            {
                return None;
            }
            frame.set_args(self.read(slot, frame.sp() + 8).ok()?);
        }
        frame.restrict_flags();
        let resident = match frame.service() {
            abi::SYNC_SERVICE => match frame.arg(0) {
                abi::SYNC_SET_EVENT
                | abi::SYNC_RESET_EVENT
                | abi::SYNC_RELEASE_MUTEX
                | abi::SYNC_CANCEL_TIMER
                | abi::SYNC_YIELD => true,
                // The previous count is a write, which can break copy-on-write.
                abi::SYNC_SIGNAL | abi::SYNC_RELEASE_SEMAPHORE => frame.arg(3) == 0,
                abi::SYNC_SET_TIMER => self.resident(slot, frame.arg(2), 8),
                _ => false,
            },
            abi::WAIT_MANY_SERVICE => {
                (1..=abi::MAX_WAIT_OBJECTS as u64).contains(&frame.arg(0))
                    && self.resident(slot, frame.arg(1), frame.arg(0) * 8)
            }
            abi::ADDRESS_WAIT_SERVICE => {
                matches!(frame.arg(2), 1 | 2 | 4 | 8)
                    && self.resident(slot, frame.arg(0), frame.arg(2))
                    && self.resident(slot, frame.arg(1), frame.arg(2))
            }
            // NtWaitForSingleObject's optional timeout.
            0x04 => frame.arg(2) == 0 || self.resident(slot, frame.arg(2), 8),
            _ => true,
        };
        // The common path raises the exception of a strict handle check.
        let strict = self.task(slot).strict_handles;
        (resident && !(strict && self.names_stray_handle(slot, frame.service(), &frame)))
            .then_some(frame)
    }

    /// The range is readable without paging, section or image I/O.
    fn resident(&self, slot: usize, address: u64, bytes: u64) -> bool {
        let space = self.task(slot).space.as_ref().unwrap();
        space.permits(address, bytes, Access::Read)
            && (address >> 12..=(address + bytes - 1) >> 12).all(|page| {
                space
                    .translate((page << 12).max(address), Access::Read)
                    .is_some()
            })
    }

    /// Complete the waits that a changed dispatcher object satisfies. A wait
    /// that also names a process, thread or port can own its last reference,
    /// whose teardown belongs to the BSP; report that one exists.
    fn finish_object_waits(&mut self) -> bool {
        let mut owner_work = false;
        for index in 0..self.live_threads.len() {
            let Some(tid) = self.live_threads[index].as_ref().map(|thread| thread.tid) else {
                continue;
            };
            let Some(Pending::Wait(request)) =
                self.scheduler.context(tid).unwrap().pending.as_ref()
            else {
                continue;
            };
            match request.objects() {
                (false, _) => {}
                (true, true) => owner_work = true,
                (true, false) => {
                    if let Some(status) = self.poll_wait(tid) {
                        self.end_wait(tid, status);
                    }
                }
            }
        }
        owner_work
    }

    fn charge_ap(&mut self, slot: usize, tid: ThreadId, elapsed: u64, kernel: bool) {
        self.charge_thread(tid, usize::from(!kernel), elapsed);
        let accounting = &mut self
            .processes
            .inspect_mut(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .accounting;
        let total = if kernel {
            &mut accounting.kernel_ticks
        } else {
            &mut accounting.user_ticks
        };
        *total = total.saturating_add(elapsed);
    }

    /// Select the next thread for an AP without a slice.
    pub(super) fn dispatch_on_ap(&mut self, cpu: usize) -> Option<(u64, u64, Context)> {
        let bit = 1u64 << (smp::online_mask() & ((1 << cpu) - 1)).count_ones();
        let task = self
            .scheduler
            .dispatch_preferred(
                cpu,
                |task| task.deferred.is_none() && task.affinity & bit != 0,
                |task| !task.primary,
            )
            .expect("AP dispatch")?
            .context;
        let (slot, teb, registers) = (task.slot, task.teb, task.registers);
        let root = self.task(slot).space.as_ref().unwrap().root();
        Some((root, teb, registers))
    }
}
