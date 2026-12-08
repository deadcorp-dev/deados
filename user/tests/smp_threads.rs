//! Unchanged native/DeadOS PE. Prove actual logical CPU identities and
//! translation retirement when another worker has used a shared virtual page.
#![no_std]
#![no_main]
extern crate deados_startup;
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*},
};
use win32::ntdll::{
    NtQuerySystemInformation, ProcessorPerformanceInformation,
    SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION,
};
use win32::*;

static READY: AtomicU32 = AtomicU32::new(0);
static PHASE: AtomicU32 = AtomicU32::new(0);
static SEEN: AtomicU64 = AtomicU64::new(0);
static ADDRESS: AtomicUsize = AtomicUsize::new(0);
static OBSERVED: AtomicU32 = AtomicU32::new(0);
static CORES: AtomicU32 = AtomicU32::new(0);

fn require(good: bool, code: u32) {
    if !good {
        unsafe { ExitProcess(code) }
    }
}

fn sample() {
    unsafe {
        let cpu = GetCurrentProcessorNumber();
        require(cpu < CORES.load(Relaxed) && cpu < 64, 10);
        SEEN.fetch_or(1u64 << cpu, Relaxed);
    }
}

fn until(condition: impl Fn() -> bool, failure: u32) {
    for i in 0..100_000_000 {
        if condition() {
            return;
        }
        if i & 2047 == 0 {
            sample();
        }
        core::hint::spin_loop();
    }
    require(false, failure);
}

#[inline(never)]
fn touch_stack() {
    let mut stack = core::mem::MaybeUninit::<[u8; 98304]>::uninit();
    let at = stack.as_mut_ptr().cast::<u8>();
    unsafe {
        for offset in (0..98304).step_by(4096) {
            at.add(offset).write_volatile((offset / 4096) as u8);
        }
        for offset in (0..98304).step_by(4096) {
            require(at.add(offset).read_volatile() == (offset / 4096) as u8, 38);
        }
    }
}

unsafe extern "system" fn worker(parameter: *mut c_void) -> u32 {
    let id = parameter as usize as u32;
    unsafe {
        SetLastError(0xabcd);
    }
    sample();
    require(unsafe { GetLastError() } == 0xabcd, 39);
    touch_stack();
    READY.fetch_add(1, Release);
    until(|| PHASE.load(Acquire) != 0, 11);
    if id == 1 {
        for (phase, expected) in [(1, 0x12345678u32), (2, 0xabcdef01)] {
            until(|| PHASE.load(Acquire) >= phase, 12);
            let at = ADDRESS.load(Acquire) as *const AtomicU32;
            require(!at.is_null(), 13);
            require(unsafe { (*at).load(Acquire) } == expected, 14);
            // All reads of this mapping finish before the next remap.
            OBSERVED.store(phase, Release);
        }
    }
    until(|| PHASE.load(Acquire) == 3, 15);
    id + 100
}

fn times(records: &mut [ProcessorPerformanceInformation; 64]) {
    let mut returned = 0;
    unsafe {
        require(
            NtQuerySystemInformation(
                SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION,
                records.as_mut_ptr().cast(),
                core::mem::size_of_val(records) as u32,
                &mut returned,
            ) == 0
                && returned >= 48,
            16,
        );
    }
}

unsafe extern "system" fn fault_worker(_: *mut c_void) -> u32 {
    // When multiple CPUs are available, wait until this context actually
    // runs away from processor zero. The synchronous exception is deliberate.
    until(
        || unsafe { GetActiveProcessorCount(0xffff) == 1 || GetCurrentProcessorNumber() != 0 },
        40,
    );
    unsafe {
        core::arch::asm!("ud2", options(noreturn));
    }
}

unsafe extern "system" fn spin_worker(_: *mut c_void) -> u32 {
    READY.store(1, Release);
    until(|| PHASE.load(Acquire) == 4, 41);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let cores = GetActiveProcessorCount(0xffff);
        require(cores > 0 && cores <= 64, 20);
        CORES.store(cores, Relaxed);
        let tail = win32::command::command_tail(win32::command::command_line());
        let (argument, _) = win32::command::argument(tail);
        if argument == [102, 97, 117, 108, 116] {
            SetErrorMode(2);
            require(
                !CreateThread(null(), 0, Some(fault_worker), null_mut(), 0, null_mut()).is_null(),
                42,
            );
            // The faulting worker terminates the entire process, not just
            // its own context. It must not return execution to this loop.
            until(|| false, 43);
            ExitProcess(43);
        }
        let workers = (cores.min(4) - 1).max(1);
        let mut before: [ProcessorPerformanceInformation; 64] = core::mem::zeroed();
        let mut after: [ProcessorPerformanceInformation; 64] = core::mem::zeroed();
        times(&mut before);
        let mut handles = [null_mut(); 3];
        for i in 0..workers {
            handles[i as usize] = CreateThread(
                null(),
                0,
                Some(worker),
                (i + 1) as usize as *mut c_void,
                0,
                null_mut(),
            );
            require(!handles[i as usize].is_null(), 21);
        }
        until(|| READY.load(Acquire) == workers, 22);
        // The workers remain runnable while this thread samples its CPU.
        // A four-core guest must actually execute CPL3 on all four.
        until(|| SEEN.load(Relaxed).count_ones() >= cores.min(4), 23);
        // NT's per-CPU accounting is coarser than the hardware clock. Keep
        // all workers runnable for several accounting intervals as well.
        let (mut frequency, mut start, mut now) = (0i64, 0i64, 0i64);
        require(
            QueryPerformanceFrequency(&mut frequency) != 0
                && QueryPerformanceCounter(&mut start) != 0,
            35,
        );
        for _ in 0..100_000 {
            for _ in 0..8192 {
                core::hint::spin_loop();
            }
            sample();
            require(QueryPerformanceCounter(&mut now) != 0, 36);
            if now - start >= frequency / 5 {
                break;
            }
        }
        require(now - start >= frequency / 5, 37);
        let memory = VirtualAlloc(null_mut(), 4096, 0x3000, 4);
        require(!memory.is_null(), 24);
        memory.cast::<AtomicU32>().write(AtomicU32::new(0x12345678));
        ADDRESS.store(memory as usize, Release);
        PHASE.store(1, Release);
        until(|| OBSERVED.load(Acquire) == 1, 25);
        require(VirtualFree(memory, 0, 0x8000) != 0, 26);
        let blocker = VirtualAlloc(0x3000000000usize as *mut c_void, 4096, 0x3000, 4);
        require(!blocker.is_null(), 27);
        // The blocker is deliberately at a different virtual address.
        // Recommit the exact address the worker accessed.
        let desired = memory;
        let replacement = VirtualAlloc(desired, 4096, 0x3000, 4);
        require(
            !replacement.is_null() && (desired.is_null() || replacement == memory),
            28,
        );
        replacement
            .cast::<AtomicU32>()
            .write(AtomicU32::new(0xabcdef01));
        ADDRESS.store(replacement as usize, Release);
        PHASE.store(2, Release);
        until(|| OBSERVED.load(Acquire) == 2, 29);
        PHASE.store(3, Release);
        for i in 0..workers {
            let thread = handles[i as usize];
            require(WaitForSingleObject(thread, 5000) == 0, 30);
            let mut code = 0;
            require(
                GetExitCodeThread(thread, &mut code) != 0 && code == i + 101,
                31,
            );
            require(CloseHandle(thread) != 0, 32);
        }
        require(
            VirtualFree(replacement, 0, 0x8000) != 0 && VirtualFree(blocker, 0, 0x8000) != 0,
            33,
        );
        times(&mut after);
        let mut increased = 0;
        for i in 0..cores as usize {
            if after[i].user_time > before[i].user_time {
                increased += 1;
            }
        }
        require(increased >= cores.min(4), 34);
        // Leave a live worker executing against this root when ExitProcess
        // retires the process, even though its handle has already closed.
        READY.store(0, Relaxed);
        let thread = CreateThread(null(), 0, Some(spin_worker), null_mut(), 0, null_mut());
        require(!thread.is_null() && CloseHandle(thread) != 0, 44);
        until(|| READY.load(Acquire) == 1, 45);
        ExitProcess(0);
    }
}
