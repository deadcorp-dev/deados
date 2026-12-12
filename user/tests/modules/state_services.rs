//! Process heap, thread-local cleanup and targeted unwind.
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
static CLEAN: AtomicU32 = AtomicU32::new(0);
unsafe extern "system" fn cleanup(data: *mut c_void) {
    CLEAN.fetch_add(data as u32, Ordering::AcqRel);
}
unsafe extern "system" fn worker(key: *mut c_void) -> u32 {
    let key = key as u32;
    unsafe {
        if !FlsGetValue(key).is_null() || FlsSetValue(key, 3 as *mut c_void) == 0 {
            return 1;
        }
    }
    0
}

#[cfg(target_arch = "x86")]
unsafe extern "C" fn handler(
    record: *mut ExceptionRecord,
    _frame: *mut c_void,
    _context: *mut Context,
    _dispatch: *mut c_void,
) -> i32 {
    unsafe {
        require((*record).flags & 2 != 0 && (*record).code == 0xc0000027, 20);
    }
    CLEAN.fetch_add(8, Ordering::AcqRel);
    1
}
#[cfg(target_arch = "x86")]
#[unsafe(naked)]
unsafe extern "C" fn unwind() -> u32 {
    core::arch::naked_asm!(
 "lea ecx, [{handler}]",
 "push ecx","push dword ptr fs:[0]","mov edx,esp",
 "push ecx","push edx","mov fs:[0],esp",
 "push 73","push 0","lea ecx,[2f]","push ecx","push edx","call {unwind}",
 "jmp 3f",
 "2:","mov eax,74",
 "3:","add esp,8","pop dword ptr fs:[0]","add esp,4","ret",
 handler=sym handler, unwind=sym RtlUnwind)
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
unsafe extern "C" fn unwind() -> u32 {
    core::arch::naked_asm!(
 "sub rsp,40","mov rcx,rsp","lea rdx,[rip+2f]","xor r8d,r8d","mov r9d,73","call {unwind}","xor eax,eax","2:","add rsp,40","ret",
 unwind=sym RtlUnwind)
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let heap = GetProcessHeap();
        let p = HeapAlloc(heap, 0, 85);
        require(
            !p.is_null() && HeapValidate(heap, 0, p) != 0 && HeapValidate(heap, 0, null()) != 0,
            1,
        );
        let mut mode = u32::MAX;
        let mut bytes = 0;
        require(
            HeapQueryInformation(heap, 0, (&raw mut mode).cast(), 4, &mut bytes) != 0
                && mode <= 2
                && bytes == 4,
            2,
        );
        let mut entry: ProcessHeapEntry = core::mem::zeroed();
        let mut found = false;
        let mut entries = 0;
        while HeapWalk(heap, &mut entry) != 0 {
            if entry.data == p && entry.flags & 4 != 0 && entry.bytes >= 85 {
                found = true;
            }
            entries += 1;
            require(entries < 65536, 3);
        }
        require(GetLastError() == 259 && found, 4);
        require(
            HeapFree(heap, 0, p) != 0 && HeapValidate(heap, 0, null()) != 0,
            5,
        );
        require(HeapCompact(heap, 0) > 0, 6);
        require(IsThreadAFiber() == 0, 7);
        let key = FlsAlloc(Some(cleanup));
        require(key != u32::MAX, 8);
        SetLastError(999);
        require(FlsGetValue(key).is_null() && GetLastError() == 87, 9);
        require(FlsSetValue(key, null_mut()) != 0, 16);
        SetLastError(999);
        require(FlsGetValue(key).is_null() && GetLastError() == 0, 17);
        require(FlsSetValue(key, 2 as *mut c_void) != 0, 10);
        let thread = CreateThread(null(), 0, Some(worker), key as *mut c_void, 0, null_mut());
        let mut code = 0;
        require(
            !thread.is_null()
                && WaitForSingleObject(thread, 5000) == 0
                && GetExitCodeThread(thread, &mut code) != 0
                && code == 0
                && CloseHandle(thread) != 0,
            11,
        );
        require(
            FlsGetValue(key) as usize == 2 && CLEAN.load(Ordering::Acquire) == 3,
            12,
        );
        require(FlsFree(key) != 0 && CLEAN.load(Ordering::Acquire) == 5, 13);
        require(FlsFree(key) == 0 && GetLastError() == 87, 14);
        let result = unwind();
        require(result == 73, 100 + result);
        #[cfg(target_arch = "x86")]
        require(CLEAN.load(Ordering::Acquire) == 13, 15);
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
