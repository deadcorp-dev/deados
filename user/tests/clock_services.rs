//! Unchanged native/DeadOS PE. Clock queries must agree between processors,
//! never run backwards, and leave every other thread its scheduling turn.
//! The rate lines are measurements; only the lines ending in "ok" are checks.
#![no_std]
#![no_main]
extern crate deados_startup;
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering::*},
};
use win32::*;

const MAX_THREADS: usize = 32;
const SHARED_DATA: usize = 0x7ffe0000;
const MILLISECOND: u64 = 10_000;

static PHASE: AtomicU32 = AtomicU32::new(0);
static READY: AtomicU32 = AtomicU32::new(0);
static FREQUENCY: AtomicI64 = AtomicI64::new(0);
static LATEST_COUNTER: AtomicI64 = AtomicI64::new(0);
static LATEST_TICK: AtomicU64 = AtomicU64::new(0);
static BACKWARDS: AtomicU32 = AtomicU32::new(0);
static CALLS: [AtomicU64; MAX_THREADS] = [const { AtomicU64::new(0) }; MAX_THREADS];

/// One line to the debugger and, where there is one, standard output.
struct Line {
    text: [u8; 128],
    used: usize,
}
impl Line {
    fn new(name: &[u8]) -> Self {
        let mut line = Self {
            text: [0; 128],
            used: 0,
        };
        line.push(name);
        line
    }
    fn push(&mut self, text: &[u8]) {
        for &byte in text {
            if self.used < self.text.len() - 2 {
                self.text[self.used] = byte;
                self.used += 1;
            }
        }
    }
    fn number(mut self, mut value: u64) -> Self {
        let mut digits = [0u8; 20];
        let mut at = digits.len();
        loop {
            at -= 1;
            digits[at] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        self.push(&digits[at..]);
        self
    }
    fn word(mut self, text: &[u8]) -> Self {
        self.push(text);
        self
    }
    fn print(mut self) {
        self.text[self.used] = b'\n';
        self.used += 1;
        unsafe {
            OutputDebugStringA(self.text.as_ptr());
            let mut written = 0;
            WriteFile(
                GetStdHandle(-11i32 as u32),
                self.text.as_ptr().cast(),
                self.used as u32,
                &mut written,
                null_mut(),
            );
        }
    }
}

fn require(good: bool, code: u32) {
    if !good {
        Line::new(b"clock.failed=").number(code.into()).print();
        unsafe { ExitProcess(code) }
    }
}

fn counter() -> i64 {
    let mut value = 0;
    require(unsafe { QueryPerformanceCounter(&mut value) } != 0, 10);
    value
}

fn wall() -> u64 {
    let mut value = FileTime { low: 0, high: 0 };
    unsafe { GetSystemTimeAsFileTime(&mut value) };
    u64::from(value.low) | (u64::from(value.high) << 32)
}

const INTERRUPT_TIME: usize = 0x08;
const SYSTEM_TIME: usize = 0x14;

/// A KSYSTEM_TIME in the shared page, 100 ns units: low, high, second high.
fn shared_time(offset: usize) -> u64 {
    let part = |at: usize| unsafe { ((SHARED_DATA + offset + at) as *const u32).read_volatile() };
    loop {
        let high = part(4);
        let low = part(0);
        if part(8) == high {
            return (u64::from(high) << 32) | u64::from(low);
        }
        core::hint::spin_loop();
    }
}

/// The three coarse clocks in 100 ns units, between two counter readings.
/// The scheduler can pause this thread between any two of the reads.
struct Reading {
    before: i64,
    coarse: [u64; 3],
    after: i64,
}
fn reading() -> Reading {
    Reading {
        before: counter(),
        coarse: [
            unsafe { GetTickCount64() } * MILLISECOND,
            wall(),
            shared_time(INTERRUPT_TIME),
        ],
        after: counter(),
    }
}

fn units(elapsed: i64) -> u64 {
    (elapsed.max(0) as u128 * 10_000_000 / FREQUENCY.load(Relaxed) as u128) as u64
}

/// The query and the shared page must also name the same moment. A processor
/// that kept an old epoch, such as one from before a sleep, still advances.
fn same_epoch(cpu: u32) {
    require(
        unsafe { SetThreadAffinityMask(GetCurrentThread(), 1usize << cpu) } != 0,
        13,
    );
    unsafe { Sleep(1) };
    let mut largest = 0;
    for _ in 0..40 {
        let before = counter();
        let page = shared_time(INTERRUPT_TIME);
        let tick = unsafe { GetTickCount64() } * MILLISECOND;
        let time = wall();
        let page_time = shared_time(SYSTEM_TIME);
        // The scheduler can pause this thread between any two of the reads.
        let pause = units(counter() - before);
        let error = tick.abs_diff(page).max(time.abs_diff(page_time));
        largest = largest.max(error.saturating_sub(pause));
        unsafe { Sleep(1) };
    }
    Line::new(b"clock.cpu")
        .number(cpu.into())
        .word(b".epoch_us=")
        .number(largest / 10)
        .print();
    require(largest <= 625 * MILLISECOND / 10, 14);
}

/// Calls each second while one thread owns `cpu` and nothing else runs.
fn rate(cpu: u32, call: impl Fn()) -> u64 {
    require(
        unsafe { SetThreadAffinityMask(GetCurrentThread(), 1usize << cpu) } != 0,
        11,
    );
    unsafe { Sleep(1) };
    require(unsafe { GetCurrentProcessorNumber() } == cpu, 12);
    let start = counter();
    let mut calls = 0u64;
    loop {
        for _ in 0..64 {
            call();
        }
        calls += 64;
        let elapsed = units(counter() - start);
        if elapsed >= 300 * MILLISECOND {
            return calls * 10_000_000 / elapsed;
        }
    }
}

/// Compare with the newest value any thread has published. The load is
/// complete before the query starts, so a smaller result ran backwards.
/// Microsoft documents one tick of ambiguity between threads.
unsafe extern "system" fn worker(parameter: *mut c_void) -> u32 {
    let index = parameter as usize;
    READY.fetch_add(1, AcqRel);
    while PHASE.load(Acquire) == 0 {
        unsafe { SwitchToThread() };
    }
    let mut calls = 0;
    while PHASE.load(Acquire) == 1 {
        let seen = LATEST_COUNTER.load(SeqCst);
        let now = counter();
        if now < seen - 1 {
            BACKWARDS.fetch_add(1, Relaxed);
        }
        LATEST_COUNTER.fetch_max(now, SeqCst);
        let seen = LATEST_TICK.load(SeqCst);
        let now = unsafe { GetTickCount64() };
        if now < seen {
            BACKWARDS.fetch_add(1, Relaxed);
        }
        LATEST_TICK.fetch_max(now, SeqCst);
        calls += 2;
        CALLS[index].store(calls, Relaxed);
    }
    0
}

fn contend(threads: usize, name: &[u8], failure: u32) {
    PHASE.store(0, SeqCst);
    READY.store(0, SeqCst);
    let mut handles = [null_mut(); MAX_THREADS];
    for index in 0..threads {
        CALLS[index].store(0, Relaxed);
        handles[index] =
            unsafe { CreateThread(null(), 0, Some(worker), index as *mut c_void, 0, null_mut()) };
        require(!handles[index].is_null(), failure);
    }
    while READY.load(Acquire) != threads as u32 {
        unsafe { Sleep(1) };
    }
    let first = reading();
    PHASE.store(1, Release);
    unsafe { Sleep(1000) };
    let last = reading();
    PHASE.store(2, Release);
    let elapsed = units(last.after - first.before);
    let mut total = 0;
    let mut least = u64::MAX;
    for index in 0..threads {
        require(
            unsafe { WaitForSingleObject(handles[index], 20_000) } == 0,
            failure + 1,
        );
        unsafe { CloseHandle(handles[index]) };
        let calls = CALLS[index].load(Relaxed);
        total += calls;
        least = least.min(calls);
    }
    Line::new(b"clock.")
        .word(name)
        .word(b".rate=")
        .number(total * 10_000_000 / elapsed)
        .print();
    Line::new(b"clock.")
        .word(name)
        .word(b".least=")
        .number(least)
        .print();
    require(least > 0, failure + 2);
    require(BACKWARDS.load(Relaxed) == 0, failure + 3);
    // The true interval lies between the inner and outer counter readings. A
    // coarse clock may lag by one 15.625 ms NT clock interval at either end.
    // Busy virtual processors can delay the interrupt itself, so allow four.
    let shortest = units(last.before - first.after);
    for (index, kind) in [b"tick", b"wall", b"page"].into_iter().enumerate() {
        let value = last.coarse[index] - first.coarse[index];
        let error = shortest
            .saturating_sub(value)
            .max(value.saturating_sub(elapsed));
        Line::new(b"clock.")
            .word(name)
            .word(b".")
            .word(kind)
            .word(b".error_us=")
            .number(error / 10)
            .print();
        require(error <= 625 * MILLISECOND / 10, failure + 4);
    }
    Line::new(b"clock.").word(name).word(b"=ok").print();
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let mut frequency = 0;
        require(
            QueryPerformanceFrequency(&mut frequency) != 0 && frequency > 0,
            20,
        );
        FREQUENCY.store(frequency, Relaxed);
        let cores = GetActiveProcessorCount(0xffff).min(MAX_THREADS as u32 / 2);
        Line::new(b"clock.cores=").number(cores.into()).print();
        for cpu in 0..cores.min(4) {
            same_epoch(cpu);
            let counters = rate(cpu, || {
                counter();
            });
            let ticks = rate(cpu, || {
                GetTickCount64();
            });
            Line::new(b"clock.cpu")
                .number(cpu.into())
                .word(b".counter=")
                .number(counters)
                .print();
            Line::new(b"clock.cpu")
                .number(cpu.into())
                .word(b".tick=")
                .number(ticks)
                .print();
        }
        require(
            SetThreadAffinityMask(GetCurrentThread(), (1usize << cores) - 1) != 0,
            21,
        );
        // One thread for each processor, then twice as many as can run.
        contend(cores as usize, b"even", 30);
        contend(cores as usize * 2, b"crowded", 40);
        Line::new(b"clock.done=ok").print();
        ExitProcess(0);
    }
}
