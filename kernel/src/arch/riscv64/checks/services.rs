//! Threads of several processes use the shared executive on every hart at the
//! same time. The services have no numbers or names from NT. NT's own need the
//! system call layer, which RISC-V does not have yet.
use super::{File, Volume};
use crate::arch::{
    physical::{Physical, mapping_metadata, read_user, table_io, write_user},
    riscv64::{
        MEMORY, float, free_pages,
        hart::{self, MAX_HARTS},
        lock::Lock,
        log,
        paging::{self, Kernel, Resolved},
        timer,
        trap::{self, Frame, ILLEGAL, SOFTWARE, SYSTEM_CALL, TIMER},
    },
};
use core::{
    arch::global_asm,
    sync::atomic::{AtomicU32, AtomicU64, Ordering::*},
};
use deados_kernel::{
    executive::{
        Scheduler, ThreadId, ThreadState,
        dispatcher::{Kind, State},
    },
    memory::{Access, AddressSpace, PAGE_BYTES, Protection, SharedFrame, SpaceBuilder, SpaceError},
    objects::{ObjectStore, Reference},
    process::{NATIVE_MACHINE, Process, UnboundImage},
    security::{Sid, Token},
};

/// The scheduler's processes need an executable, but this one never runs.
#[path = "../../../process/fixtures.rs"]
mod executable;

const PROCESSES: usize = 3;
/// More than the most harts that can run.
const THREADS: usize = PROCESSES * ROLES;
const ROLES: usize = 18;

// Services, in a7. Arguments and results are in a0 to a2.
const EXIT: usize = 0;
const WAIT: usize = 1;
const SIGNAL: usize = 2;
const READ: usize = 3;
const PROTECT: usize = 4;
const YIELD: usize = 5;
const SAMPLE: usize = 6;

// Objects of each process
const OBJECTS: usize = 4;
const MUTEX: usize = 0;
const PING: usize = 1;
const PONG: usize = 2;
const NEVER: usize = 3;

// Addresses, the same in every process
const CODE: u64 = 0x1_4000_0000;
const DATA: u64 = 0x1_4001_0000;
const PROTECTED: u64 = 0x1_4002_0000;
const SHARED: u64 = 0x1_5000_0000;
const DEMAND: u64 = 0x1_6000_0000;
const DEMAND_PAGES: usize = 100;
const BUFFER: u64 = 0x1_7000_0000;

// Words in the data page
const COUNT: usize = 0;
const TURN: usize = 1;
const FINISHED: usize = 2;
const DIGEST: usize = 3;
const STOP: usize = 4;
const SEED: usize = 5;

const COUNTERS: usize = 4;
const COUNTS: usize = 500;
const TURNS: usize = 300;
/// Counts of the timer that a sleeper waits.
const PAUSE: usize = 5000;

global_asm!(
    include_str!("services.S"),
    code = const CODE,
    data = const DATA,
    protected = const PROTECTED,
    shared = const SHARED,
    demand = const DEMAND,
    buffer = const BUFFER,
    exit = const EXIT,
    wait = const WAIT,
    signal = const SIGNAL,
    read = const READ,
    protect = const PROTECT,
    yield = const YIELD,
    sample = const SAMPLE,
    mutex = const MUTEX,
    ping_event = const PING,
    pong_event = const PONG,
    never = const NEVER,
    count = const COUNT * 8,
    turn = const TURN * 8,
    finished = const FINISHED * 8,
    digest = const DIGEST * 8,
    stop = const STOP * 8,
    seed = const SEED * 8,
    pause = const PAUSE,
);

unsafe extern "C" {
    static services_start: u8;
    static services_end: u8;
    static counter: u8;
    static ping: u8;
    static pong: u8;
    static spinner: u8;
    static reader: u8;
    static changer: u8;
    static writer: u8;
    static toucher: u8;
    static sleeper: u8;
    static sampler: u8;
    static floats: u8;
    static vectors: u8;
}

/// A name, the label where the thread starts, and its arguments
type Role = (&'static str, *const u8, [usize; 2]);

fn roles(process: usize, length: usize) -> [Role; ROLES] {
    let count = ("counter", &raw const counter, [COUNTS, 0]);
    // Registers of threads that share a hart must all be different.
    let seed = 3 * process + 1;
    let last = match float::vector_bytes() {
        0 => ("floats", &raw const floats, [seed + 2, 0]),
        _ => ("vectors", &raw const vectors, [seed + 2, 0]),
    };
    [
        count,
        count,
        count,
        count,
        ("ping", &raw const ping, [TURNS, 0]),
        ("pong", &raw const pong, [TURNS, 0]),
        ("spinner", &raw const spinner, [(process + 1) << 32, 0]),
        ("reader", &raw const reader, [length, 0]),
        ("changer", &raw const changer, [100, 0]),
        ("writer", &raw const writer, [0, 0]),
        ("writer", &raw const writer, [64, 0]),
        ("toucher", &raw const toucher, [DEMAND_PAGES, 1]),
        ("toucher", &raw const toucher, [DEMAND_PAGES, 2]),
        ("sleeper", &raw const sleeper, [20, 0]),
        ("sampler", &raw const sampler, [200, 0]),
        ("floats", &raw const floats, [seed, 0]),
        ("floats", &raw const floats, [seed + 1, 50]),
        last,
    ]
}

struct Task {
    frame: Frame,
    registers: float::State,
    process: usize,
    role: &'static str,
    /// When the current wait ends in any case.
    deadline: Option<u64>,
}

/// What becomes of the thread that trapped.
enum Next {
    Continue,
    Yield,
    /// Until the object with this key changes. The service then starts again.
    Wait(u64),
    Exit(i32),
}

#[derive(Debug, Default)]
struct Events {
    dispatches: u32,
    preemptions: u32,
    waits: u32,
    timeouts: u32,
    demand: u32,
    /// Accessed bits that the processor left to the kernel
    accessed: u32,
    /// Faults on a page that was read-only at the time
    read_only: u32,
    /// Faults that needed nothing any more
    spurious: u32,
    /// Times that a thread began to use floating-point or vector registers
    enabled: u32,
}

/// Everything that one hart at a time may use.
struct Executive {
    threads: Scheduler<Task, THREADS, MAX_HARTS>,
    ids: [Option<ThreadId>; THREADS],
    processes: ObjectStore<Process<'static, 4>, PROCESSES>,
    spaces: [Option<AddressSpace<0>>; PROCESSES],
    objects: [State; PROCESSES * OBJECTS],
    live: usize,
    /// Harts that sleep because no thread was ready.
    idle: u32,
    quantum: u64,
    /// The check fails if it is not done by then.
    limit: u64,
    events: Events,
}

static EXECUTIVE: Lock<Option<Executive>> = Lock::new(None);
/// Separate, so that a slow disk does not hold up other services.
static FILE: Lock<Option<File>> = Lock::new(None);

/// Traps from user code, for each hart
static TRAPS: [AtomicU32; MAX_HARTS] = [const { AtomicU32::new(0) }; MAX_HARTS];
static CALLS: AtomicU64 = AtomicU64::new(0);
/// Harts that are handling a trap now, and the most that ever were.
static INSIDE: AtomicU32 = AtomicU32::new(0);
static PEAK: AtomicU32 = AtomicU32::new(0);
/// Services that other harts began while one hart read the disk.
static DURING_READS: AtomicU64 = AtomicU64::new(0);

/// Run the check on every hart. The volume is free again afterwards.
pub(in crate::arch::riscv64) fn run(
    kernel: &Kernel,
    frequency: u64,
    file: Option<File>,
) -> Option<Volume> {
    let (length, expected) = file
        .as_ref()
        .map_or((0, 0), |file| (file.length, file.digest));
    let before = free_pages();
    let mut owners = [const { None }; PROCESSES];
    let mut shared = [Some(frame())];
    let executive = prepare(kernel, frequency, length, &shared, &mut owners);
    *EXECUTIVE.lock() = Some(executive);
    *FILE.lock() = file;
    let began = timer::now();
    hart::everywhere(serve);
    let elapsed = timer::now() - began;

    let mut executive = EXECUTIVE.lock().take().expect("finished executive");
    assert!(timer::now() < executive.limit, "a hart was not woken up");
    let total = word(executive.space(0), SHARED);
    assert_eq!(total, THREADS as u64, "threads that finished");
    for (process, owner) in owners.into_iter().enumerate() {
        let space = executive.space(process);
        let data = |index| word(space, DATA + index as u64 * 8);
        assert_eq!(data(COUNT), (COUNTERS * COUNTS) as u64, "mutex");
        assert_eq!(data(TURN), 2 * TURNS as u64, "events");
        assert_eq!(data(DIGEST), expected, "file");
        for page in 0..DEMAND_PAGES as u64 {
            assert_eq!(word(space, DEMAND + page * PAGE_BYTES + 8), 3, "new page");
        }
        let mut memory = MEMORY.lock();
        let memory = memory.as_mut().expect("admitted memory");
        let space = executive.spaces[process].take().expect("process memory");
        space
            .retire(memory, &mut Physical)
            .map_err(|(error, _)| error)
            .expect("retire an address space");
        let owner = owner.expect("process reference");
        let last = executive.processes.release(owner).expect("release");
        assert!(last.is_some(), "a thread still refers to its process");
    }
    let shared = shared[0].take().expect("shared page");
    let mut memory = MEMORY.lock();
    memory
        .as_mut()
        .expect("admitted memory")
        .release_shared(shared)
        .map_err(|(error, _)| error)
        .expect("release the shared page");
    drop(memory);
    assert_eq!(free_pages(), before, "memory was lost");

    let harts = hart::online();
    let peak = PEAK.load(Relaxed);
    assert!(harts == 1 || peak > 1, "the harts took turns");
    log!(
        "services harts={} at_once={peak} processes={PROCESSES} threads={THREADS} calls={} during_reads={} elapsed_us={}",
        harts.count_ones(),
        CALLS.load(Relaxed),
        DURING_READS.load(Relaxed),
        u128::from(elapsed) * 1_000_000 / u128::from(frequency)
    );
    log!("services {:?}", executive.events);
    let traps = TRAPS.each_ref().map(|count| count.load(Relaxed));
    log!("services traps={:?}", &traps[..harts.count_ones() as usize]);
    FILE.lock().take().map(|file| file.volume)
}

fn frame() -> SharedFrame {
    use deados_kernel::memory::PageInitializer;
    let mut memory = MEMORY.lock();
    let memory = memory.as_mut().expect("admitted memory");
    let frame = memory.allocate().expect("shared page");
    Physical
        .initialize(frame.address(), &[])
        .expect("clear the shared page");
    memory
        .share(frame)
        .map_err(|(error, _)| error)
        .expect("share a page")
}

/// Read a word of a process that has stopped.
fn word(space: &AddressSpace<0>, address: u64) -> u64 {
    let mut bytes = [0; 8];
    read_user(space, address, &mut bytes).expect("process memory");
    u64::from_le_bytes(bytes)
}

fn build(
    kernel: &Kernel,
    program: &[u8],
    buffer: u64,
    shared: &[Option<SharedFrame>],
) -> Result<AddressSpace<0>, SpaceError> {
    let mut memory = MEMORY.lock();
    let memory = memory.as_mut().expect("admitted memory");
    let mut builder =
        SpaceBuilder::<0>::new_dynamic(kernel.links, memory, mapping_metadata, table_io())?;
    for (address, page) in (CODE..DATA)
        .step_by(PAGE_BYTES as usize)
        .zip(program.chunks(PAGE_BYTES as usize))
    {
        builder.map(address, Protection::Execute, page, &mut Physical)?;
    }
    paging::code_changed();
    builder.map(DATA, Protection::ReadWrite, &[], &mut Physical)?;
    builder.map(PROTECTED, Protection::ReadWrite, &[], &mut Physical)?;
    let mut space = builder.seal();
    space.edit_dynamic(memory, &mut Physical, |edit| {
        let demand = DEMAND_PAGES as u64 * PAGE_BYTES;
        edit.commit_zeroed(DEMAND, demand, Protection::ReadWrite)?;
        if buffer != 0 {
            edit.commit_zeroed(BUFFER, buffer, Protection::ReadWrite)?;
        }
        edit.map_shared_range(SHARED, shared, Protection::ReadWrite)
    })?;
    Ok(space)
}

#[inline(never)]
fn prepare(
    kernel: &Kernel,
    frequency: u64,
    length: usize,
    shared: &[Option<SharedFrame>],
    owners: &mut [Option<Reference>; PROCESSES],
) -> Executive {
    let start = &raw const services_start;
    let bytes = &raw const services_end as usize - start as usize;
    // SAFETY: the program lies between the two labels.
    let program = unsafe { core::slice::from_raw_parts(start, bytes) };
    let mut objects = [State::event(false, false); PROCESSES * OBJECTS];
    for objects in objects.chunks_exact_mut(OBJECTS) {
        objects[MUTEX] = State::mutex(None);
    }
    let mut executive = Executive {
        threads: Scheduler::new(),
        ids: [None; THREADS],
        processes: ObjectStore::new().expect("process store"),
        spaces: [const { None }; PROCESSES],
        objects,
        live: THREADS,
        idle: 0,
        quantum: frequency / 500,
        limit: timer::now() + 60 * frequency,
        events: Events::default(),
    };
    let mut file = executable::executable();
    file[0x84..0x86].copy_from_slice(&(NATIVE_MACHINE as u16).to_le_bytes());
    let mut ids = executive.ids.iter_mut();
    for (process, owner) in owners.iter_mut().enumerate() {
        let mut storage = [0; 0x2000];
        let image = UnboundImage::prepare(&file, &mut storage, CODE)
            .expect("executable")
            .bind(&mut [], |_, _| unreachable!("it has no imports"))
            .map_err(|(error, _)| error)
            .expect("bind the executable");
        let token = Token::new(Sid::LOCAL_SYSTEM, 0, 1);
        let body = Process::new(image, token, None).expect("process");
        let reference = executive
            .processes
            .create(body)
            .map_err(|(error, _)| error)
            .expect("process object");
        let buffer = length.next_multiple_of(4096) as u64;
        let space = build(kernel, program, buffer, shared).expect("process memory");
        executive.spaces[process] = Some(space);
        for (role, entry, arguments) in roles(process, length) {
            let entry = CODE as usize + (entry as usize - start as usize);
            let mut frame = Frame::user(entry);
            *frame.register(10) = arguments[0];
            *frame.register(11) = arguments[1];
            let registers = {
                let mut memory = MEMORY.lock();
                let memory = memory.as_mut().expect("admitted memory");
                float::State::new(memory).expect("page for registers")
            };
            let task = Task {
                frame,
                registers,
                process,
                role,
                deadline: None,
            };
            let id = executive
                .threads
                .spawn(&mut executive.processes, &reference, task, 8)
                .map_err(|(error, _)| error)
                .expect("thread");
            *ids.next().expect("room for every thread") = Some(id);
        }
        *owner = Some(reference);
    }
    executive
}

/// Run threads on this hart until none is left.
fn serve() {
    let hart = hart::current().slot;
    loop {
        let mut guard = EXECUTIVE.lock();
        let executive = guard.as_mut().expect("running executive");
        executive.idle &= !(1 << hart);
        if executive.live == 0 {
            break;
        }
        executive.expire();
        let mut frame = Frame::user(0);
        if executive.dispatch(hart, &mut frame) {
            executive.enter(hart);
            let wake = executive.wake();
            drop(guard);
            hart::interrupt(wake);
            // SAFETY: `enter` has activated the thread's address space.
            unsafe { trap::run(&frame, trap) };
            continue;
        }
        executive.idle |= 1 << hart;
        let deadline = executive.deadlines().min();
        assert!(
            deadline.is_some() || executive.idle != hart::online(),
            "every thread waits for another"
        );
        timer::once(deadline.unwrap_or(executive.limit));
        drop(guard);
        // Changes to the last address space then need not wake this hart.
        paging::leave();
        hart::sleep();
    }
    timer::stop();
    paging::leave();
}

/// Handle a trap from user code, and continue there. The frame then belongs to
/// whichever thread is next.
fn trap(frame: &mut Frame, cause: usize, value: usize) {
    let hart = hart::current().slot;
    TRAPS[hart].fetch_add(1, Relaxed);
    PEAK.fetch_max(INSIDE.fetch_add(1, Relaxed) + 1, Relaxed);
    let mut part = None;
    if cause == SYSTEM_CALL {
        CALLS.fetch_add(1, Relaxed);
        if *frame.register(17) == READ {
            // Do not let changes to the address space wait for the disk.
            paging::leave();
            part = Some(load(*frame.register(10), *frame.register(12)));
        }
    }
    let part = part.as_ref().map(|(bytes, count)| &bytes[..*count]);
    let mut guard = EXECUTIVE.lock();
    let executive = guard.as_mut().expect("running executive");
    let next = executive.handle(hart, frame, cause, value, part);
    let running = executive.settle(hart, frame, next) || executive.dispatch(hart, frame);
    if running {
        executive.enter(hart);
    }
    let wake = executive.wake();
    drop(guard);
    hart::interrupt(wake);
    INSIDE.fetch_sub(1, Relaxed);
    if !running {
        // Back to `serve`
        trap::leave();
    }
}

fn load(offset: usize, bytes: usize) -> ([u8; 4096], usize) {
    let mut buffer = [0; 4096];
    let bytes = bytes.min(buffer.len());
    let mut file = FILE.lock();
    let before = CALLS.load(Relaxed);
    let count = file.as_mut().map_or(0, |file| {
        file.volume
            .read_at(file.id, offset, &mut buffer[..bytes])
            .expect("file read")
    });
    DURING_READS.fetch_add(CALLS.load(Relaxed) - before, Relaxed);
    (buffer, count)
}

impl Executive {
    fn space(&mut self, process: usize) -> &mut AddressSpace<0> {
        self.spaces[process].as_mut().expect("process memory")
    }

    fn task(&mut self, hart: usize) -> &mut Task {
        self.threads
            .current_context_mut_on(hart)
            .expect("the thread of this hart")
    }

    /// When the waits with a limit end
    fn deadlines(&self) -> impl Iterator<Item = u64> {
        self.waiting().filter_map(|id| self.deadline(id))
    }

    fn waiting(&self) -> impl Iterator<Item = ThreadId> {
        let waits = |id: &ThreadId| matches!(self.threads.state(*id), Ok(ThreadState::Waiting(_)));
        self.ids.iter().flatten().copied().filter(waits)
    }

    fn deadline(&self, id: ThreadId) -> Option<u64> {
        self.threads.context(id).ok()?.deadline
    }

    /// Let the threads continue whose waits have ended.
    fn expire(&mut self) {
        let now = timer::now();
        assert!(now < self.limit, "the threads did not finish in time");
        for index in 0..THREADS {
            let over = |id: &ThreadId| {
                matches!(self.threads.state(*id), Ok(ThreadState::Waiting(_)))
                    && self.deadline(*id).is_some_and(|deadline| deadline <= now)
            };
            if let Some(id) = self.ids[index].filter(over) {
                self.threads.wake_thread(id).expect("waiting thread");
            }
        }
    }

    /// Choose sleeping harts for the ready threads, or all at the end.
    fn wake(&mut self) -> u32 {
        let wanted = match self.live {
            0 => MAX_HARTS,
            _ => self.threads.ready_count(),
        };
        let mut chosen = 0;
        for _ in 0..wanted {
            let next = self.idle & self.idle.wrapping_neg();
            self.idle ^= next;
            chosen |= next;
        }
        chosen
    }

    /// Activate the address space of this hart's thread.
    fn enter(&mut self, hart: usize) {
        let process = self.task(hart).process;
        // SAFETY: the builder linked the kernel's half. Changes happen under
        // the executive's lock, after `hart::evict`.
        unsafe { paging::enter(self.space(process).root()) };
    }

    /// Store the frame of a thread that does not continue at once.
    fn settle(&mut self, hart: usize, frame: &mut Frame, next: Next) -> bool {
        if matches!(next, Next::Continue) {
            return true;
        }
        let task = self.task(hart);
        task.registers.save(frame);
        task.frame = *frame;
        match next {
            Next::Continue => unreachable!(),
            Next::Yield => self.threads.yield_on(hart),
            Next::Wait(key) => {
                self.events.waits += 1;
                self.threads.wait_on(hart, key)
            }
            Next::Exit(status) => {
                let role = self.task(hart).role;
                assert!(status == 0, "a {role} thread failed on hart {hart}");
                self.live -= 1;
                let id = self
                    .threads
                    .current_on(hart)
                    .expect("hart")
                    .expect("thread");
                self.threads
                    .terminate_on(&mut self.processes, hart, id, status)
                    .and_then(|()| self.threads.reap(&mut self.processes, id))
                    .map(|thread| {
                        let mut memory = MEMORY.lock();
                        let memory = memory.as_mut().expect("admitted memory");
                        thread.context.registers.release(memory);
                    })
            }
        }
        .expect("thread state");
        false
    }

    /// Put the next ready thread on this hart, if there is one.
    fn dispatch(&mut self, hart: usize, frame: &mut Frame) -> bool {
        let Some(next) = self.threads.dispatch_on(hart).expect("free hart") else {
            return false;
        };
        *frame = next.context.frame;
        next.context.registers.restore(frame);
        self.events.dispatches += 1;
        let end = timer::now() + self.quantum;
        timer::once(self.deadlines().fold(end, u64::min));
        true
    }

    fn handle(
        &mut self,
        hart: usize,
        frame: &mut Frame,
        cause: usize,
        value: usize,
        part: Option<&[u8]>,
    ) -> Next {
        match cause {
            // Another hart changed this address space. That is over now.
            SOFTWARE => Next::Continue,
            TIMER => {
                self.expire();
                self.events.preemptions += 1;
                Next::Yield
            }
            SYSTEM_CALL => {
                float::system_call(frame);
                self.service(hart, frame, part)
            }
            ILLEGAL if self.task(hart).registers.enable(frame) => {
                self.events.enabled += 1;
                Next::Continue
            }
            _ => self.fault(hart, frame.pc, cause, value as u64),
        }
    }

    fn service(&mut self, hart: usize, frame: &mut Frame, part: Option<&[u8]>) -> Next {
        let [first, second] = [10, 11].map(|number| *frame.register(number));
        let id = self
            .threads
            .current_on(hart)
            .expect("hart")
            .expect("thread");
        let process = self.task(hart).process;
        // An index above the process's own objects is a fault in the check.
        let object = process * OBJECTS + first % OBJECTS;
        let mut next = Next::Continue;
        let result = match *frame.register(17) {
            EXIT => return Next::Exit(first as i32),
            WAIT => {
                let now = timer::now();
                let limit = now.checked_add(second as u64);
                let state = &mut self.objects[object];
                if state.ready(id.raw()).expect("object").is_some() {
                    state.acquire(id.raw()).expect("ready object");
                    self.task(hart).deadline = None;
                    0
                } else {
                    let task = self.task(hart);
                    task.deadline = task.deadline.or(limit);
                    if task.deadline.is_none_or(|deadline| now < deadline) {
                        return Next::Wait(object as u64);
                    }
                    task.deadline = None;
                    self.events.timeouts += 1;
                    1
                }
            }
            SIGNAL => {
                let state = &mut self.objects[object];
                let done = match state.kind() {
                    Kind::Mutex => state.release_mutex(id.raw()),
                    _ => state.set_event(true),
                };
                self.threads.wake(object as u64).expect("waiting threads");
                usize::from(done.is_err())
            }
            READ => self.store(process, second as u64, part.expect("file data")),
            PROTECT => {
                let protection = match second {
                    0 => Protection::Read,
                    _ => Protection::ReadWrite,
                };
                let done = self.edit(process, |edit| {
                    edit.protect_range(first as u64, PAGE_BYTES, protection)
                });
                usize::from(done.is_err())
            }
            YIELD => {
                next = Next::Yield;
                0
            }
            SAMPLE => {
                let mut count = 0;
                self.edit(process, |edit| {
                    edit.sample_shared_range(SHARED, PAGE_BYTES, |_| count += 1)
                })
                .expect("shared page");
                count
            }
            number => panic!("service {number}"),
        };
        *frame.register(10) = result;
        // Past the ECALL instruction
        frame.pc += 4;
        next
    }

    /// Change an address space that other harts may be using.
    fn edit<R>(
        &mut self,
        process: usize,
        action: impl FnOnce(
            &mut deados_kernel::memory::SpaceEditor<'_, '_, '_, '_, 0>,
        ) -> Result<R, SpaceError>,
    ) -> Result<R, SpaceError> {
        let mut memory = MEMORY.lock();
        let memory = memory.as_mut().expect("admitted memory");
        self.space(process)
            .edit_dynamic(memory, &mut Physical, action)
    }

    /// Copy part of a file to a process.
    fn store(&mut self, process: usize, address: u64, part: &[u8]) -> usize {
        let mut memory = MEMORY.lock();
        let memory = memory.as_mut().expect("admitted memory");
        let space = self.space(process);
        let mut demand = 0;
        for page in (address & !4095..address + part.len() as u64).step_by(4096) {
            let new = space.materialize_demand_live(memory, page, Access::Write, &mut Physical);
            demand += u32::from(new.expect("buffer page"));
        }
        write_user(space, address, part).expect("buffer");
        self.events.demand += demand;
        part.len()
    }

    fn fault(&mut self, hart: usize, pc: usize, cause: usize, address: u64) -> Next {
        let Task { process, role, .. } = *self.task(hart);
        let name = trap::name(cause);
        let Some(access) = paging::access(cause) else {
            panic!("{role} thread: {name}, value={address:#x} pc={pc:#x}");
        };
        let event = match paging::resolve(self.space(process), address, access) {
            Ok(Resolved::Demand) => &mut self.events.demand,
            Ok(Resolved::Accessed) => &mut self.events.accessed,
            Ok(Resolved::Spurious) => &mut self.events.spurious,
            Err(()) => {
                assert!(
                    address & !4095 == PROTECTED && access == Access::Write,
                    "{role} thread: {name} at {address:#x}, pc={pc:#x}"
                );
                self.events.read_only += 1;
                return Next::Yield;
            }
        };
        *event += 1;
        Next::Continue
    }
}
