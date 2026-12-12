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
use core::sync::atomic::{AtomicPtr, Ordering};
type Exchange = unsafe extern "C" fn(u32) -> u32;
static READY: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static GO: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static PROC: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

unsafe extern "system" fn worker(old: *mut c_void) -> u32 {
    unsafe {
        if !old.is_null() {
            SetEvent(READY.load(Ordering::Acquire));
            if WaitForSingleObject(GO.load(Ordering::Acquire), 30000) != 0 {
                return 10;
            }
        }
        let exchange: Exchange = core::mem::transmute(PROC.load(Ordering::Acquire));
        let initial = if old.is_null() { 42 } else { 40 };
        if exchange(155) != initial || exchange(0) != 155 {
            return 11;
        }
        0
    }
}
unsafe fn join(h: Handle, code: u32) {
    let mut status = 99;
    unsafe {
        require(
            WaitForSingleObject(h, 30000) == 0
                && GetExitCodeThread(h, &mut status) != 0
                && status == 0,
            code,
        );
        CloseHandle(h);
    }
}
unsafe fn exchange(h: Handle) -> Exchange {
    unsafe {
        let p = GetProcAddress(h, c"Exchange".as_ptr().cast());
        require(!p.is_null(), 8);
        core::mem::transmute(p)
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let ready = CreateEventW(null(), 1, 0, null());
        let go = CreateEventW(null(), 1, 0, null());
        READY.store(ready, Ordering::Release);
        GO.store(go, Ordering::Release);
        let old = CreateThread(null(), 0, Some(worker), 1 as _, 0, null_mut());
        require(!old.is_null() && WaitForSingleObject(ready, 30000) == 0, 1);
        let first = LoadLibraryA(c"late.dll".as_ptr().cast());
        if first.is_null() {
            ExitProcess(GetLastError())
        }
        let change = exchange(first);
        require(change(80) == 41, 3);
        PROC.store(change as *mut c_void, Ordering::Release);
        SetEvent(go);
        join(old, 4);
        let new = CreateThread(null(), 0, Some(worker), null_mut(), 0, null_mut());
        join(new, 5);
        require(change(81) == 80, 6);
        let second = LoadLibraryA(c"other.dll".as_ptr().cast());
        require(!second.is_null(), 7);
        let change2 = exchange(second);
        require(change2(91) == 41 && change(82) == 81, 9);
        require(FreeLibrary(first) != 0, 12);
        // Thread initialization must skip the newly vacant slot without
        // terminating the scan or renumbering the second DLL.
        PROC.store(change2 as *mut c_void, Ordering::Release);
        join(
            CreateThread(null(), 0, Some(worker), null_mut(), 0, null_mut()),
            16,
        );
        require(
            LoadLibraryA(c"reject.dll".as_ptr().cast()).is_null() && GetLastError() == 1114,
            13,
        );
        let again = LoadLibraryA(c"late.dll".as_ptr().cast());
        require(
            !again.is_null() && exchange(again)(10) == 41 && change2(92) == 91,
            14,
        );
        require(FreeLibrary(second) != 0 && FreeLibrary(again) != 0, 15);
        CloseHandle(go);
        CloseHandle(ready);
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
