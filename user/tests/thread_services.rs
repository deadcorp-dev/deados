//! Same ordinary PE on NT 10 Windows and the DeadOS desktop.
#![no_std]
#![no_main]
extern crate deados_startup;
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::{AtomicU32, Ordering::*},
};
use win32::*;

static PHASE: AtomicU32 = AtomicU32::new(0);
static MAIN_ID: AtomicU32 = AtomicU32::new(0);
static CHILD_ID: AtomicU32 = AtomicU32::new(0);
static PID: AtomicU32 = AtomicU32::new(0);

fn require(valid: bool, failure: u32) {
    if !valid {
        unsafe { ExitProcess(failure) }
    }
}

fn spin_for(expected: u32, error: u32) {
    // No syscalls or yields in this loop. Main and the worker must both
    // receive a scheduling turn even on a one-core guest.
    // Pin values in both SYSCALL-clobbered GPRs and an SSE register. The
    // timer must save these even when the interrupted code makes no calls.
    let (rcx, r11, xmm): (u64, u64, u64);
    const MARK: u64 = 0xfedcba9876543210;
    unsafe {
        core::arch::asm!(
            "movq xmm0, rcx",
            "2: cmp dword ptr [rdx], r8d",
            "je 3f",
            "pause",
            "dec r9",
            "jnz 2b",
            "3: movq rax, xmm0",
            in("rdx") &PHASE,
            in("r8") u64::from(expected),
            inout("r9") 100_000_000u64 => _,
            inlateout("rcx") MARK => rcx,
            inlateout("r11") !MARK => r11,
            lateout("rax") xmm,
            lateout("xmm0") _,
            options(nostack),
        );
    }
    require(PHASE.load(Acquire) == expected, error);
    require(rcx == MARK && r11 == !MARK && xmm == MARK, 40);
}

unsafe extern "system" fn worker(parameter: *mut c_void) -> u32 {
    unsafe {
        require(parameter as usize == 0x1234, 10);
        let id = GetCurrentThreadId();
        require(id != 0 && id != MAIN_ID.load(Relaxed), 11);
        require(GetCurrentProcessId() == PID.load(Relaxed), 12);
        CHILD_ID.store(id, Release);
        SetLastError(0x8765);
        PHASE.store(1, Release);
        spin_for(2, 13);
        require(GetLastError() == 0x8765, 14);
        let mut status = 0;
        require(
            GetExitCodeThread(GetCurrentThread(), &mut status) != 0 && status == 259,
            15,
        );
        0x12345678
    }
}
unsafe extern "system" fn explicit_exit(parameter: *mut c_void) -> u32 {
    unsafe { ExitThread(parameter as usize as u32) }
}

#[inline(never)]
fn touch_stack() {
    // The PE commits only 64 KiB initially. Actually touch a larger stack
    // so the guest exercises growth against this worker's TEB and stack.
    let mut data = core::mem::MaybeUninit::<[u8; 98304]>::uninit();
    let bytes = data.as_mut_ptr().cast::<u8>();
    unsafe {
        for i in (0..98304).step_by(4096) {
            bytes.add(i).write_volatile((i / 4096) as u8);
        }
        for i in (0..98304).step_by(4096) {
            require(bytes.add(i).read_volatile() == (i / 4096) as u8, 44);
        }
    }
}

unsafe extern "system" fn final_worker(_: *mut c_void) -> u32 {
    // The primary calls ExitThread, but its process must remain alive.
    unsafe {
        Sleep(30);
    }
    let before: u64;
    let after: u64;
    unsafe {
        core::arch::asm!("mov {}, gs:[0x10]", out(reg) before, options(nostack, readonly, preserves_flags));
    }
    touch_stack();
    unsafe {
        core::arch::asm!("mov {}, gs:[0x10]", out(reg) after, options(nostack, readonly, preserves_flags));
    }
    require(after < before, 45);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        MAIN_ID.store(GetCurrentThreadId(), Relaxed);
        PID.store(GetCurrentProcessId(), Relaxed);
        SetLastError(0x4321);
        let mut id = 0;
        let thread = CreateThread(
            null(),
            0,
            Some(worker),
            0x1234usize as *mut c_void,
            0,
            &mut id,
        );
        require(!thread.is_null() && id != MAIN_ID.load(Relaxed), 20);
        spin_for(1, 21);
        require(id == CHILD_ID.load(Acquire), 22);
        let snapshot = CreateToolhelp32Snapshot(2, 0);
        require(snapshot != usize::MAX as Handle, 41);
        let mut entry: ProcessEntry = core::mem::zeroed();
        entry.size = core::mem::size_of::<ProcessEntry>() as u32;
        let mut found = false;
        let mut next = Process32FirstW(snapshot, &mut entry);
        while next != 0 {
            if entry.pid == PID.load(Relaxed) {
                found = entry.threads >= 2;
                break;
            }
            next = Process32NextW(snapshot, &mut entry);
        }
        require(CloseHandle(snapshot) != 0 && found, 42);
        let mut performance = PerformanceInformation::default();
        require(
            K32GetPerformanceInfo(
                &mut performance,
                core::mem::size_of::<PerformanceInformation>() as u32,
            ) != 0
                && performance.thread_count > performance.process_count,
            43,
        );
        require(GetLastError() == 0x4321, 23);
        let mut status = 0;
        require(
            GetExitCodeThread(thread, &mut status) != 0 && status == 259,
            24,
        );
        require(WaitForSingleObject(thread, 0) == 258, 25);
        require(WaitForSingleObject(thread, 15) == 258, 26);
        PHASE.store(2, Release);
        require(WaitForSingleObject(thread, 5000) == 0, 27);
        require(
            GetExitCodeThread(thread, &mut status) != 0 && status == 0x12345678,
            28,
        );
        require(CloseHandle(thread) != 0, 29);
        require(
            GetExitCodeThread(thread, &mut status) == 0 && GetLastError() == 6,
            30,
        );
        // Retire and reuse more stacks and thread slots than the kernel's
        // maximum simultaneous thread count. Wait for each unique result.
        for i in 1..=32 {
            let mut id = 0;
            let thread = CreateThread(
                null(),
                128 * 1024,
                Some(explicit_exit),
                i as usize as *mut c_void,
                0x10000,
                &mut id,
            );
            require(!thread.is_null() && id != 0, 31);
            require(WaitForSingleObject(thread, 5000) == 0, 32);
            require(
                GetExitCodeThread(thread, &mut status) != 0 && status == i,
                33,
            );
            require(CloseHandle(thread) != 0, 34);
        }
        let thread = CreateThread(null(), 0, Some(final_worker), null_mut(), 0, null_mut());
        require(!thread.is_null(), 35);
        require(CloseHandle(thread) != 0, 36);
        ExitThread(7);
    }
}
