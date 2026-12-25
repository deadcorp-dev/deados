//! Unchanged native/DeadOS PE. Dispatcher objects and address waits under
//! contention from every processor: no lost wake, no double acquisition and
//! no early timeout. The rate lines are measurements; "ok" lines are checks.
#![no_std]
#![no_main]
extern crate deados_startup;
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*},
};
use win32::*;

const MAX: usize = 32;
const INFINITE: u32 = u32::MAX;
const TIMEOUT: u32 = 258;

static GO: AtomicU32 = AtomicU32::new(0);
static READY: AtomicU32 = AtomicU32::new(0);
static STOP: AtomicU32 = AtomicU32::new(0);
static CALLS: [AtomicU64; MAX] = [const { AtomicU64::new(0) }; MAX];
static EVENTS: [AtomicUsize; MAX] = [const { AtomicUsize::new(0) }; MAX];
static SHARED: AtomicUsize = AtomicUsize::new(0);
static INSIDE: AtomicU32 = AtomicU32::new(0);
static PLAIN: AtomicU32 = AtomicU32::new(0);
static TURN: AtomicU32 = AtomicU32::new(0);
static FREQUENCY: AtomicU64 = AtomicU64::new(1);

fn print(name: &[u8], value: Option<u64>) {
    let mut text = [0u8; 96];
    let mut used = 0;
    let mut push = |bytes: &[u8]| {
        for &byte in bytes {
            text[used] = byte;
            used += 1;
        }
    };
    push(b"waits.");
    push(name);
    push(b"=");
    if let Some(mut value) = value {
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
        push(&digits[at..]);
    } else {
        push(b"ok");
    }
    push(b"\n");
    unsafe {
        OutputDebugStringA(text.as_ptr());
        let mut written = 0;
        WriteFile(
            GetStdHandle(-11i32 as u32),
            text.as_ptr().cast(),
            used as u32,
            &mut written,
            null_mut(),
        );
    }
}
fn require(good: bool, code: u32) {
    if !good {
        print(b"failed", Some(code.into()));
        unsafe { ExitProcess(code) }
    }
}
fn microseconds() -> u64 {
    let mut now = 0;
    require(unsafe { QueryPerformanceCounter(&mut now) } != 0, 1);
    (now as u128 * 1_000_000 / u128::from(FREQUENCY.load(Relaxed))) as u64
}
fn event(index: usize) -> Handle {
    EVENTS[index].load(Relaxed) as Handle
}
fn shared() -> Handle {
    SHARED.load(Relaxed) as Handle
}

type Entry = unsafe extern "system" fn(*mut c_void) -> u32;
/// Release `threads` workers together, stop them after `milliseconds`, or let
/// them finish a fixed amount of work for None. Returns the elapsed time.
fn run(entry: Entry, threads: usize, milliseconds: Option<u32>, failure: u32) -> u64 {
    GO.store(0, SeqCst);
    READY.store(0, SeqCst);
    STOP.store(0, SeqCst);
    let mut handles = [null_mut(); MAX];
    for index in 0..threads {
        CALLS[index].store(0, Relaxed);
        handles[index] =
            unsafe { CreateThread(null(), 0, Some(entry), index as *mut c_void, 0, null_mut()) };
        require(!handles[index].is_null(), failure);
    }
    while READY.load(Acquire) != threads as u32 {
        unsafe { Sleep(1) };
    }
    let start = microseconds();
    GO.store(1, Release);
    if let Some(milliseconds) = milliseconds {
        unsafe { Sleep(milliseconds) };
        STOP.store(1, Release);
    }
    // A lost wake leaves a worker blocked and ends here.
    let done = unsafe { WaitForMultipleObjects(threads as u32, handles.as_ptr(), 1, 20_000) };
    require(done == 0, failure + 1);
    let elapsed = microseconds() - start;
    for handle in &handles[..threads] {
        unsafe { CloseHandle(*handle) };
    }
    elapsed
}
fn begin() {
    READY.fetch_add(1, AcqRel);
    while GO.load(Acquire) == 0 {
        unsafe { SwitchToThread() };
    }
}
fn total(threads: usize) -> u64 {
    CALLS[..threads].iter().map(|v| v.load(Relaxed)).sum()
}
fn pin(cpu: usize) {
    let cores = unsafe { GetActiveProcessorCount(0xffff) } as usize;
    unsafe { SetThreadAffinityMask(GetCurrentThread(), 1 << (cpu % cores.min(64))) };
}

/// Set and consume a private event. Nothing is shared between the threads.
unsafe extern "system" fn private_event(parameter: *mut c_void) -> u32 {
    let index = parameter as usize;
    pin(index);
    begin();
    let mut calls = 0;
    while STOP.load(Relaxed) == 0 {
        unsafe {
            require(SetEvent(event(index)) != 0, 100);
            require(WaitForSingleObject(event(index), 0) == 0, 101);
            require(
                calls % 64 != 0 || WaitForSingleObject(event(index), 0) == TIMEOUT,
                102,
            );
        }
        calls += 2;
    }
    CALLS[index].store(calls, Relaxed);
    0
}
/// Two threads hand a turn back and forth through two auto-reset events.
unsafe extern "system" fn ping(parameter: *mut c_void) -> u32 {
    let index = parameter as usize;
    pin(index + 1);
    begin();
    let mut calls = 0;
    loop {
        if index == 0 {
            // Finish the round in progress, then release the partner.
            let stop = STOP.load(Relaxed) != 0;
            TURN.store(if stop { 2 } else { 1 }, Release);
            unsafe { require(SetEvent(event(1)) != 0, 110) };
            if stop {
                break;
            }
            unsafe { require(WaitForSingleObject(event(0), 10_000) == 0, 111) };
            require(TURN.load(Acquire) == 0, 112);
        } else {
            unsafe { require(WaitForSingleObject(event(1), 10_000) == 0, 113) };
            if TURN.load(Acquire) == 2 {
                break;
            }
            require(TURN.swap(0, AcqRel) == 1, 114);
            unsafe { require(SetEvent(event(0)) != 0, 115) };
        }
        calls += 1;
    }
    CALLS[index].store(calls, Relaxed);
    0
}
/// The same exchange through WaitOnAddress.
unsafe extern "system" fn address_ping(parameter: *mut c_void) -> u32 {
    let mine = parameter as u32;
    pin(mine as usize + 1);
    begin();
    for _ in 0..500 {
        loop {
            let seen = TURN.load(Acquire);
            if seen == mine {
                break;
            }
            let woke = unsafe {
                WaitOnAddress(
                    (&raw const TURN).cast(),
                    (&raw const seen).cast(),
                    4,
                    10_000,
                )
            };
            require(woke != 0, 120);
        }
        TURN.store(1 - mine, Release);
        unsafe { WakeByAddressSingle((&raw const TURN).cast()) };
    }
    0
}
/// A kernel mutex guards two plain updates that must never interleave.
unsafe extern "system" fn mutual_exclusion(_: *mut c_void) -> u32 {
    begin();
    for _ in 0..300 {
        unsafe { require(WaitForSingleObject(shared(), INFINITE) == 0, 130) };
        require(INSIDE.fetch_add(1, AcqRel) == 0, 131);
        PLAIN.store(PLAIN.load(Relaxed) + 1, Relaxed);
        require(INSIDE.fetch_sub(1, AcqRel) == 1, 132);
        unsafe { require(ReleaseMutex(shared()) != 0, 133) };
    }
    0
}
/// At most two holders, and every unit is returned.
unsafe extern "system" fn semaphore(parameter: *mut c_void) -> u32 {
    begin();
    for round in 0..300 {
        unsafe { require(WaitForSingleObject(shared(), 10_000) == 0, 140) };
        require(INSIDE.fetch_add(1, AcqRel) < 2, 141);
        if round % 16 == parameter as usize % 16 {
            unsafe { SwitchToThread() };
        }
        INSIDE.fetch_sub(1, AcqRel);
        let mut previous = -1;
        let previous = if round % 2 == 0 {
            null_mut()
        } else {
            &raw mut previous
        };
        unsafe { require(ReleaseSemaphore(shared(), 1, previous) != 0, 142) };
        require(
            previous.is_null() || matches!(unsafe { *previous }, 0 | 1),
            143,
        );
    }
    0
}
/// Every release wakes exactly one waiter. The last thread produces.
unsafe extern "system" fn consumer(parameter: *mut c_void) -> u32 {
    let index = parameter as usize;
    begin();
    let last = READY.load(Relaxed) as usize - 1;
    if index == last {
        for round in 0..last * 200 {
            unsafe { require(ReleaseSemaphore(shared(), 1, null_mut()) != 0, 150) };
            if round % 32 == 0 {
                unsafe { Sleep(0) };
            }
        }
    } else {
        for _ in 0..200 {
            unsafe { require(WaitForSingleObject(shared(), 10_000) == 0, 151) };
            PLAIN.fetch_add(1, Relaxed);
        }
    }
    0
}
unsafe extern "system" fn yielding(parameter: *mut c_void) -> u32 {
    let index = parameter as usize;
    begin();
    let mut calls = 0;
    while STOP.load(Relaxed) == 0 {
        unsafe { SwitchToThread() };
        calls += 1;
    }
    CALLS[index].store(calls, Relaxed);
    0
}

fn timeouts() {
    unsafe {
        for (handles, all) in [(1u32, 0), (2, 0), (2, 1)] {
            let start = microseconds();
            let pair = [event(0), event(1)];
            // One signaled member must not satisfy or be consumed by wait-all.
            if all == 1 {
                SetEvent(pair[0]);
            }
            require(
                WaitForMultipleObjects(handles, pair.as_ptr(), all, 60) == TIMEOUT,
                160,
            );
            // Windows can end a wait up to one clock interval early.
            require(microseconds() - start >= 44_000, 161);
        }
        let pair = [event(1), event(0)];
        require(WaitForMultipleObjects(2, pair.as_ptr(), 0, 0) == 1, 162);
        require(
            WaitForMultipleObjects(2, pair.as_ptr(), 0, 0) == TIMEOUT,
            163,
        );
        SetEvent(pair[0]);
        SetEvent(pair[1]);
        require(WaitForMultipleObjects(2, pair.as_ptr(), 1, 0) == 0, 164);
        require(WaitForSingleObject(pair[0], 0) == TIMEOUT, 165);
        require(SetEvent(null_mut()) == 0 && GetLastError() == 6, 166);
        require(ReleaseMutex(shared()) == 0 && GetLastError() == 288, 167);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let mut frequency = 0;
        require(
            QueryPerformanceFrequency(&mut frequency) != 0 && frequency > 0,
            2,
        );
        FREQUENCY.store(frequency as u64, Relaxed);
        for slot in &EVENTS {
            let handle = CreateEventW(null(), 0, 0, null());
            require(!handle.is_null(), 3);
            slot.store(handle as usize, Relaxed);
        }
        let cores = (GetActiveProcessorCount(0xffff) as usize).min(MAX / 2 - 1);
        print(b"cores", Some(cores as u64));

        for (threads, name) in [(1, b"one.rate".as_slice()), (cores, b"all.rate")] {
            let elapsed = run(private_event, threads, Some(400), 10);
            print(name, Some(total(threads) * 1_000_000 / elapsed));
        }
        let elapsed = run(ping, 2, Some(400), 20);
        print(
            b"ping.rate",
            Some(CALLS[1].load(Relaxed) * 1_000_000 / elapsed),
        );
        TURN.store(0, SeqCst);
        let elapsed = run(address_ping, 2, None, 30);
        print(b"address.rate", Some(500 * 1_000_000 / elapsed));

        let mutex = CreateMutexW(null(), 0, null());
        require(!mutex.is_null(), 4);
        SHARED.store(mutex as usize, Relaxed);
        let threads = cores * 2;
        let elapsed = run(mutual_exclusion, threads, None, 40);
        require(PLAIN.load(Relaxed) == threads as u32 * 300, 42);
        print(
            b"mutex.rate",
            Some(threads as u64 * 300 * 1_000_000 / elapsed),
        );
        timeouts();
        print(b"timeouts", None);

        let units = CreateSemaphoreW(null(), 2, 2, null());
        require(!units.is_null(), 5);
        SHARED.store(units as usize, Relaxed);
        run(semaphore, threads, None, 50);
        require(
            WaitForSingleObject(units, 0) == 0 && WaitForSingleObject(units, 0) == 0,
            52,
        );
        require(WaitForSingleObject(units, 0) == TIMEOUT, 53);
        print(b"semaphore", None);

        let queue = CreateSemaphoreW(null(), 0, i32::MAX, null());
        require(!queue.is_null(), 6);
        SHARED.store(queue as usize, Relaxed);
        PLAIN.store(0, SeqCst);
        run(consumer, threads + 1, None, 60);
        require(PLAIN.load(Relaxed) == threads as u32 * 200, 62);
        require(WaitForSingleObject(queue, 0) == TIMEOUT, 63);
        print(b"queue", None);

        let elapsed = run(yielding, threads, Some(300), 70);
        print(b"yield.rate", Some(total(threads) * 1_000_000 / elapsed));
        require(CALLS[..threads].iter().all(|v| v.load(Relaxed) > 0), 72);
        print(b"done", None);
        ExitProcess(0);
    }
}
