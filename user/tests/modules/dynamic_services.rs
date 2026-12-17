//! Dynamic condition entry points, timeout and wake with a critical section, temp path and precise clock.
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

static mut CONDITION: ConditionVariable = ConditionVariable { ptr: 0 };
static mut LOCK: CriticalSection = unsafe { core::mem::zeroed() };
static mut DONE: bool = false;
unsafe extern "system" fn worker(_: *mut c_void) -> u32 {
    unsafe {
        EnterCriticalSection(&raw mut LOCK);
        DONE = true;
        WakeAllConditionVariable(&raw mut CONDITION);
        LeaveCriticalSection(&raw mut LOCK);
    }
    0
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let sync = LoadLibraryA(c"api-ms-win-core-synch-l1-2-0.dll".as_ptr().cast());
        require(!sync.is_null(), 1);
        for name in [
            c"SleepConditionVariableCS",
            c"WakeAllConditionVariable",
            c"InitializeConditionVariable",
            c"SleepConditionVariableSRW",
            c"WakeConditionVariable",
        ] {
            require(!GetProcAddress(sync, name.as_ptr().cast()).is_null(), 2);
        }
        require(FreeLibrary(sync) != 0, 3);
        InitializeConditionVariable(&raw mut CONDITION);
        // Observed on Windows build 26100. Never dereference the marker.
        InitializeCriticalSection(&raw mut LOCK);
        require(LOCK.debug_info == usize::MAX, 21);
        EnterCriticalSection(&raw mut LOCK);
        require(
            SleepConditionVariableCS(&raw mut CONDITION, &raw mut LOCK, 10) == 0
                && GetLastError() == 1460,
            4,
        );
        let t = CreateThread(null(), 0, Some(worker), null_mut(), 0, null_mut());
        require(!t.is_null(), 5);
        while !DONE {
            require(
                SleepConditionVariableCS(&raw mut CONDITION, &raw mut LOCK, 5000) != 0,
                6,
            );
        }
        LeaveCriticalSection(&raw mut LOCK);
        require(WaitForSingleObject(t, 5000) == 0 && CloseHandle(t) != 0, 7);
        DeleteCriticalSection(&raw mut LOCK);
        require(LOCK.debug_info == 0, 22);
        require(InitializeCriticalSectionAndSpinCount(&raw mut LOCK, 4000) != 0, 23);
        require(LOCK.debug_info == usize::MAX, 24);
        DeleteCriticalSection(&raw mut LOCK);
        require(InitializeCriticalSectionEx(&raw mut LOCK, 4000, 0x01000000) != 0, 25);
        require(LOCK.debug_info == usize::MAX, 26);
        DeleteCriticalSection(&raw mut LOCK);
        let mut a = [0u16; 300];
        let mut b = [0u16; 300];
        let n = GetTempPathW(300, a.as_mut_ptr());
        require(
            n != 0
                && n < 300
                && GetTempPath2W(300, b.as_mut_ptr()) == n
                && a[..n as usize] == b[..n as usize],
            8,
        );
        let mut ft: FileTime = core::mem::zeroed();
        GetSystemTimePreciseAsFileTime(&mut ft);
        let first = (ft.high, ft.low);
        Sleep(15);
        GetSystemTimePreciseAsFileTime(&mut ft);
        require(first.0 != 0 && (ft.high, ft.low) > first, 9);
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
