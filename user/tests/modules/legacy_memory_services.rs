//! Exercise Win32 local and global memory on Windows and DeadOS.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

const MOVEABLE: u32 = 0x02;
const ZERO: u32 = 0x40;
const MODIFY: u32 = 0x80;
const SENTINEL: u32 = 0x711;

struct Memory {
    alloc: unsafe extern "system" fn(u32, usize) -> Handle,
    free: unsafe extern "system" fn(Handle) -> Handle,
    lock: unsafe extern "system" fn(Handle) -> *mut c_void,
    unlock: unsafe extern "system" fn(Handle) -> i32,
    size: unsafe extern "system" fn(Handle) -> usize,
    flags: unsafe extern "system" fn(Handle) -> u32,
    handle: unsafe extern "system" fn(*const c_void) -> Handle,
    realloc: unsafe extern "system" fn(Handle, usize, u32) -> Handle,
}

static GLOBAL: Memory = Memory {
    alloc: GlobalAlloc,
    free: GlobalFree,
    lock: GlobalLock,
    unlock: GlobalUnlock,
    size: GlobalSize,
    flags: GlobalFlags,
    handle: GlobalHandle,
    realloc: GlobalReAlloc,
};
static LOCAL: Memory = Memory {
    alloc: LocalAlloc,
    free: LocalFree,
    lock: LocalLock,
    unlock: LocalUnlock,
    size: LocalSize,
    flags: LocalFlags,
    handle: LocalHandle,
    realloc: LocalReAlloc,
};

fn require(value: bool, code: u32) {
    if !value {
        unsafe { ExitProcess(code) }
    }
}

unsafe fn all_equal(data: *const u8, range: core::ops::Range<usize>, value: u8) -> bool {
    range
        .into_iter()
        .all(|index| unsafe { data.add(index).read_volatile() } == value)
}

unsafe fn verify(memory: &Memory, global: bool, code: u32) {
    unsafe {
        SetLastError(SENTINEL);
        require(
            (memory.free)(null_mut()).is_null() && GetLastError() == SENTINEL,
            code,
        );
        require(
            (memory.lock)(null_mut()).is_null() && GetLastError() == SENTINEL,
            code + 1,
        );
        require(
            (memory.flags)(null_mut()) == 0x8000 && GetLastError() != 0,
            code + 2,
        );
        require(
            (memory.handle)(null()).is_null() && GetLastError() != 0,
            code + 3,
        );
        require(
            (memory.alloc)(4, 17).is_null() && GetLastError() == 87,
            code + 4,
        );
        require(
            (memory.alloc)(MOVEABLE, usize::MAX).is_null() && GetLastError() == 8,
            code + 5,
        );

        SetLastError(SENTINEL);
        let empty_fixed = (memory.alloc)(ZERO, 0);
        require(
            !empty_fixed.is_null() && GetLastError() == SENTINEL,
            code + 6,
        );
        require((memory.size)(empty_fixed) == usize::from(global), code + 7);
        require((memory.free)(empty_fixed).is_null(), code + 8);

        let fixed = (memory.alloc)(ZERO, 17);
        require(!fixed.is_null(), code + 9);
        let data = (memory.lock)(fixed).cast::<u8>();
        require(data.cast() == fixed && all_equal(data, 0..17, 0), code + 10);
        require(
            (memory.flags)(fixed) == 0 && (memory.handle)(data.cast()) == fixed,
            code + 11,
        );
        SetLastError(SENTINEL);
        require(
            (memory.unlock)(fixed) == i32::from(global)
                && GetLastError() == if global { SENTINEL } else { 158 },
            code + 12,
        );
        data.write(0x5a);
        let converted = (memory.realloc)(fixed, 0, MODIFY | MOVEABLE);
        require(
            !converted.is_null() && (converted != fixed) == global,
            code + 13,
        );
        require((memory.size)(converted) >= 17, code + 14);
        let data = (memory.lock)(converted).cast::<u8>();
        require(!data.is_null() && data.read() == 0x5a, code + 15);
        require((memory.free)(converted).is_null(), code + 16);

        let movable = (memory.alloc)(MOVEABLE, 0);
        require(!movable.is_null(), code + 17);
        SetLastError(SENTINEL);
        require(
            (memory.size)(movable) == 0 && GetLastError() == SENTINEL,
            code + 18,
        );
        require((memory.flags)(movable) == 0x4000, code + 19);
        require(
            (memory.lock)(movable).is_null() && GetLastError() == 157,
            code + 20,
        );
        require(
            (memory.unlock)(movable) == 0 && GetLastError() == 158,
            code + 21,
        );
        require((memory.realloc)(movable, 29, ZERO) == movable, code + 22);
        let data = (memory.lock)(movable).cast::<u8>();
        require(
            !data.is_null() && (memory.lock)(movable) == data.cast(),
            code + 23,
        );
        require(
            (memory.handle)(data.cast()) == movable
                && (memory.flags)(movable) == 2
                && (memory.flags)(data.cast()) == 2
                && (memory.size)(movable) >= 29
                && all_equal(data, 0..29, 0),
            code + 24,
        );
        require((memory.realloc)(movable, 0, MOVEABLE).is_null(), code + 25);
        for index in 0..29 {
            data.add(index).write_volatile(0xa6);
        }
        SetLastError(SENTINEL);
        require(
            (memory.unlock)(movable) != 0 && GetLastError() == SENTINEL,
            code + 26,
        );
        require(
            (memory.unlock)(movable) == 0 && GetLastError() == 0,
            code + 27,
        );
        require(
            (memory.unlock)(movable) == 0 && GetLastError() == 158,
            code + 28,
        );
        require(
            (memory.realloc)(movable, usize::MAX, MOVEABLE).is_null() && GetLastError() == 8,
            code + 29,
        );
        require(
            (memory.realloc)(movable, 8195, MOVEABLE | ZERO) == movable,
            code + 30,
        );
        let data = (memory.lock)(movable).cast::<u8>();
        require(
            !data.is_null()
                && all_equal(data, 0..29, 0xa6)
                && all_equal(data, 29..8195, 0)
                && (memory.size)(movable) >= 8195
                && (memory.handle)(data.cast()) == movable,
            code + 31,
        );
        require(
            (memory.unlock)(movable) == 0 && GetLastError() == 0,
            code + 32,
        );
        require((memory.realloc)(movable, 0, MOVEABLE) == movable, code + 33);
        require(
            (memory.size)(movable) == 0 && (memory.flags)(movable) == 0x4000,
            code + 34,
        );
        require((memory.free)(movable).is_null(), code + 35);
    }
}

unsafe fn churn() -> bool {
    unsafe {
        for bytes in 32..112 {
            let movable = GlobalAlloc(MOVEABLE | ZERO, bytes);
            let fixed = LocalAlloc(ZERO, bytes);
            if movable.is_null() || fixed.is_null() {
                return false;
            }
            let data = GlobalLock(movable).cast::<u8>();
            if data.is_null() || data.read_volatile() != 0 || GlobalHandle(data.cast()) != movable {
                return false;
            }
            if !LocalFree(fixed).is_null() || !GlobalFree(movable).is_null() {
                return false;
            }
        }
    }
    true
}

unsafe extern "system" fn worker(_: *mut c_void) -> u32 {
    u32::from(!unsafe { churn() })
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        verify(&GLOBAL, true, 10);
        verify(&LOCAL, false, 60);
        let first = CreateThread(null(), 0, Some(worker), null_mut(), 0, null_mut());
        let second = CreateThread(null(), 0, Some(worker), null_mut(), 0, null_mut());
        require(!first.is_null() && !second.is_null(), 110);
        require(churn(), 111);
        for thread in [first, second] {
            let mut status = u32::MAX;
            require(
                WaitForSingleObject(thread, 10000) == 0
                    && GetExitCodeThread(thread, &mut status) != 0
                    && status == 0
                    && CloseHandle(thread) != 0,
                112,
            );
        }
        ExitProcess(0)
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
