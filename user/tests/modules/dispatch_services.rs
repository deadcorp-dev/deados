//! Access masks, condition waits, initialization retries and list entries.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

use core::sync::atomic::{AtomicU32, Ordering};
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut CV: ConditionVariable = ConditionVariable { ptr: 0 };
static READY: AtomicU32 = AtomicU32::new(0);
static INITIALIZATIONS: AtomicU32 = AtomicU32::new(0);
unsafe extern "system" fn worker(_: *mut c_void) -> u32 {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        READY.store(1, Ordering::Release);
        WakeConditionVariable(&raw mut CV);
        ReleaseSRWLockExclusive(&raw mut LOCK);
    }
    0
}
unsafe extern "system" fn init(_: *mut InitOnce, p: *mut c_void, context: *mut *mut c_void) -> i32 {
    INITIALIZATIONS.fetch_add(1, Ordering::Relaxed);
    if p.is_null() {
        return 0;
    }
    unsafe {
        *context = p;
    }
    1
}
#[repr(align(16))]
struct Entry(SListEntry);
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let event = CreateEventExW(null(), null(), 3, 0x100000);
        require(
            !event.is_null()
                && WaitForSingleObject(event, 0) == 0
                && WaitForSingleObject(event, 0) == 0,
            1,
        );
        require(
            ResetEvent(event) == 0 && GetLastError() == 5 && CloseHandle(event) != 0,
            2,
        );
        let sem = CreateSemaphoreExW(null(), 1, 2, null(), 0, 0x1f0003);
        require(
            !sem.is_null()
                && WaitForSingleObject(sem, 0) == 0
                && WaitForSingleObject(sem, 0) == 258,
            3,
        );
        require(
            ReleaseSemaphore(sem, 1, null_mut()) != 0 && CloseHandle(sem) != 0,
            4,
        );
        let mut once = InitOnce { ptr: 0 };
        let mut ctx = null_mut();
        let value = 0x1000 as *mut c_void;
        require(
            InitOnceExecuteOnce(&mut once, Some(init), null_mut(), &mut ctx) == 0,
            5,
        );
        require(
            InitOnceExecuteOnce(&mut once, Some(init), value, &mut ctx) != 0 && ctx == value,
            6,
        );
        ctx = null_mut();
        require(
            InitOnceExecuteOnce(&mut once, Some(init), null_mut(), &mut ctx) != 0
                && ctx == value
                && INITIALIZATIONS.load(Ordering::Relaxed) == 2,
            7,
        );
        let mut head = SListHeader { words: [0; 2] };
        let mut a = Entry(SListEntry { next: null_mut() });
        let mut b = Entry(SListEntry { next: null_mut() });
        InitializeSListHead(&mut head);
        require(InterlockedPushEntrySList(&mut head, &mut a.0).is_null(), 8);
        require(
            InterlockedPushEntrySList(&mut head, &mut b.0) == &raw mut a.0
                && b.0.next == &raw mut a.0,
            9,
        );
        require(
            InterlockedFlushSList(&mut head) == &raw mut b.0
                && InterlockedFlushSList(&mut head).is_null(),
            10,
        );
        AcquireSRWLockShared(&raw mut LOCK);
        require(
            SleepConditionVariableSRW(&raw mut CV, &raw mut LOCK, 1, 1) == 0
                && GetLastError() == 1460,
            11,
        );
        ReleaseSRWLockShared(&raw mut LOCK);
        AcquireSRWLockExclusive(&raw mut LOCK);
        let thread = CreateThread(null(), 0, Some(worker), null_mut(), 0, null_mut());
        require(!thread.is_null(), 12);
        while READY.load(Ordering::Acquire) == 0 {
            require(
                SleepConditionVariableSRW(&raw mut CV, &raw mut LOCK, 10000, 0) != 0,
                13,
            );
        }
        ReleaseSRWLockExclusive(&raw mut LOCK);
        WakeAllConditionVariable(&raw mut CV);
        FlushProcessWriteBuffers();
        SwitchToThread();
        require(
            WaitForSingleObject(thread, 10000) == 0 && CloseHandle(thread) != 0,
            14,
        );
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    output: *mut c_void,
    input: *const c_void,
    count: usize,
) -> *mut c_void {
    let dest = output.cast::<u8>();
    let source = input.cast::<u8>();
    for index in 0..count {
        unsafe {
            dest.add(index)
                .write_volatile(source.add(index).read_volatile())
        };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(output: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let dest = output.cast::<u8>();
    for index in 0..count {
        unsafe { dest.add(index).write_volatile(value as u8) };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let left = left.cast::<u8>();
    let right = right.cast::<u8>();
    for index in 0..count {
        let left = unsafe { left.add(index).read_volatile() };
        let right = unsafe { right.add(index).read_volatile() };
        if left != right {
            return i32::from(left) - i32::from(right);
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
