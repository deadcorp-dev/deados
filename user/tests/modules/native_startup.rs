//! AMD64 native and Win32 provider interoperability. Exit code identifies the failed check.
#![no_std]
#![no_main]
#[path = "native_startup/engine.rs"]
mod engine;
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use win32::{CloseHandle, ConditionVariable, ExitProcess, GetLastError, Handle, InitOnce, SrwLock};

#[repr(C)]
#[derive(Default)]
struct Counted<T> {
    length: u16,
    maximum: u16,
    buffer: *const T,
}
type Wide = Counted<u16>;
type Ansi = Counted<u8>;
type OnceFn = unsafe extern "system" fn(*mut InitOnce, *mut c_void, *mut *mut c_void) -> u32;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtDuplicateObject(
        process: Handle,
        source: Handle,
        target: Handle,
        out: *mut Handle,
        access: u32,
        attributes: u32,
        options: u32,
    ) -> i32;
    fn NtReadVirtualMemory(
        process: Handle,
        address: *const u8,
        output: *mut u8,
        len: usize,
        copied: *mut usize,
    ) -> i32;
    fn RtlCompareMemory(a: *const u8, b: *const u8, n: usize) -> usize;
    fn RtlInitAnsiString(dest: *mut Ansi, s: *const u8);
    fn RtlAnsiStringToUnicodeString(dest: *mut Wide, src: *const Ansi, allocate: u8) -> i32;
    fn RtlCompareUnicodeString(a: *const Wide, b: *const Wide, ignore: u8) -> i32;
    fn RtlEqualUnicodeString(a: *const Wide, b: *const Wide, ignore: u8) -> u8;
    fn RtlDuplicateUnicodeString(flags: u32, src: *const Wide, dest: *mut Wide) -> i32;
    fn RtlFreeUnicodeString(s: *mut Wide);
    fn RtlAllocateHeap(heap: Handle, flags: u32, size: usize) -> *mut u8;
    fn RtlReAllocateHeap(heap: Handle, flags: u32, old: *mut u8, size: usize) -> *mut u8;
    fn RtlFreeHeap(heap: Handle, flags: u32, old: *mut u8) -> u8;
    fn RtlGetLastWin32Error() -> u32;
    fn RtlSetLastWin32Error(error: u32);
    fn RtlQueryPerformanceCounter(time: *mut i64) -> u32;
    fn RtlRunOnceInitialize(once: *mut InitOnce);
    fn RtlRunOnceExecuteOnce(
        once: *mut InitOnce,
        callback: OnceFn,
        arg: *mut c_void,
        out: *mut *mut c_void,
    ) -> i32;
    fn RtlAcquireSRWLockExclusive(lock: *mut SrwLock);
    fn RtlAcquireSRWLockShared(lock: *mut SrwLock);
    fn RtlReleaseSRWLockExclusive(lock: *mut SrwLock);
    fn RtlReleaseSRWLockShared(lock: *mut SrwLock);
    fn RtlSleepConditionVariableSRW(
        cv: *mut ConditionVariable,
        lock: *mut SrwLock,
        time: *const i64,
        flags: u32,
    ) -> i32;
    fn RtlWakeAllConditionVariable(cv: *mut ConditionVariable);
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateWaitableTimerExA(
        security: *const c_void,
        name: *const u8,
        flags: u32,
        access: u32,
    ) -> Handle;
    fn SetWaitableTimerEx(
        timer: Handle,
        due: *const i64,
        period: i32,
        callback: usize,
        param: usize,
        wake: usize,
        tolerance: u32,
    ) -> i32;
}

#[link(name = "api-ms-win-security-base-l1-1-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateWellKnownSid(kind: u32, domain: *const u8, out: *mut u8, len: *mut u32) -> i32;
}

fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe extern "system" fn init(_: *mut InitOnce, arg: *mut c_void, out: *mut *mut c_void) -> u32 {
    if arg.is_null() {
        return 0;
    }
    unsafe { out.write(arg) };
    1
}

unsafe fn strings() {
    unsafe {
        let mut a = Ansi::default();
        RtlInitAnsiString(&mut a, b"Ab\0".as_ptr());
        check(a.length == 2 && a.maximum == 3, 1);
        let mut buf = [99u16; 3];
        let mut output = Wide {
            buffer: buf.as_mut_ptr(),
            length: 0,
            maximum: 4,
        };
        check(
            RtlAnsiStringToUnicodeString(&mut output, &a, 0) as u32 == 0x80000005 && buf[0] == 99,
            2,
        );
        output.maximum = 6;
        check(
            RtlAnsiStringToUnicodeString(&mut output, &a, 0) == 0
                && buf == [65, 98, 0]
                && output.length == 4,
            3,
        );
        let mut owned = Wide::default();
        RtlInitAnsiString(&mut a, b"aB\0".as_ptr());
        check(
            RtlAnsiStringToUnicodeString(&mut owned, &a, 1) == 0 && owned.length == 4,
            4,
        );
        check(
            RtlCompareUnicodeString(&owned, &output, 0) > 0
                && RtlEqualUnicodeString(&owned, &output, 1) != 0,
            5,
        );
        let mut dup = Wide::default();
        check(
            RtlDuplicateUnicodeString(2, &owned, &mut dup) as u32 == 0xc000000d,
            6,
        );
        for flags in [0, 1] {
            check(
                RtlDuplicateUnicodeString(flags, &owned, &mut dup) == 0
                    && dup.buffer != owned.buffer
                    && dup.length == 4
                    && dup.maximum == 4 + 2 * flags as u16
                    && RtlEqualUnicodeString(&owned, &dup, 0) != 0,
                7,
            );
            RtlFreeUnicodeString(&mut dup);
            check(dup.buffer.is_null(), 8);
        }
        RtlFreeUnicodeString(&mut owned);
        let empty = Wide::default();
        check(
            RtlDuplicateUnicodeString(3, &empty, &mut dup) == 0
                && dup.maximum == 2
                && *dup.buffer == 0,
            9,
        );
        RtlFreeUnicodeString(&mut dup);
    }
}

#[repr(C)]
struct ProtoEnt {
    name: *const u8,
    aliases: *const *const u8,
    number: i16,
}

unsafe fn protocols() {
    unsafe fn matches(p: *const u8, text: &[u8]) -> bool {
        !p.is_null()
            && text
                .iter()
                .enumerate()
                .all(|(i, b)| unsafe { *p.add(i) } == *b)
    }
    use win32::ws2_32::*;
    unsafe {
        let mut data = core::mem::MaybeUninit::<WsaData>::uninit();
        check(WSAStartup(0x202, data.as_mut_ptr()) == 0, 28);
        let module = win32::LoadLibraryA(c"wsock32.dll".as_ptr().cast());
        check(!module.is_null(), 29);
        let a = win32::GetProcAddress(module, 53usize as *const u8);
        let b = win32::GetProcAddress(module, 54usize as *const u8);
        check(!a.is_null() && !b.is_null(), 30);
        let by_name: unsafe extern "system" fn(*const u8) -> *const ProtoEnt =
            core::mem::transmute(a);
        let by_number: unsafe extern "system" fn(i32) -> *const ProtoEnt = core::mem::transmute(b);
        let tcp = by_name(c"TcP".as_ptr().cast());
        check(
            !tcp.is_null()
                && (*tcp).number == 6
                && matches((*tcp).name, b"tcp\0")
                && !(*tcp).aliases.is_null()
                && matches(*(*tcp).aliases, b"TCP\0")
                && (*(*tcp).aliases.add(1)).is_null(),
            31,
        );
        let udp = by_number(17);
        check(
            !udp.is_null() && (*udp).number == 17 && matches((*udp).name, b"udp\0"),
            32,
        );
        check(by_number(-1).is_null() && WSAGetLastError() == 11004, 33);
        check(
            by_name(c"not-a-protocol".as_ptr().cast()).is_null() && WSAGetLastError() == 11004,
            34,
        );
        check(win32::FreeLibrary(module) != 0 && WSACleanup() == 0, 35);
    }
}

unsafe fn objects() {
    unsafe {
        let me = win32::GetCurrentProcess();
        let event = win32::CreateEventW(null(), 0, 1, null());
        let mut dup = null_mut();
        check(
            !event.is_null() && NtDuplicateObject(me, event, me, &mut dup, 0, 0, 2) == 0,
            10,
        );
        check(
            CloseHandle(event) != 0
                && win32::WaitForSingleObject(dup, 0) == 0
                && CloseHandle(dup) != 0,
            11,
        );
        let mut bytes = [0u8; 4];
        let mut n = 0;
        check(
            NtReadVirtualMemory(me, b"abcd".as_ptr(), bytes.as_mut_ptr(), 4, &mut n) == 0
                && n == 4
                && bytes == *b"abcd",
            12,
        );
        check(
            RtlCompareMemory(bytes.as_ptr(), b"abxy".as_ptr(), 4) == 2,
            13,
        );
        let heap = win32::GetProcessHeap();
        let p = RtlAllocateHeap(heap, 8, 16);
        check(!p.is_null() && *p == 0, 14);
        *p = 17;
        let p = RtlReAllocateHeap(heap, 8, p, 128);
        check(
            !p.is_null() && *p == 17 && *p.add(127) == 0 && RtlFreeHeap(heap, 0, p) != 0,
            15,
        );
        let mut size = 0;
        let mut sid = [0u8; 16];
        check(
            CreateWellKnownSid(26, null(), null_mut(), &mut size) == 0
                && GetLastError() == 122
                && size == 16,
            16,
        );
        check(
            CreateWellKnownSid(26, null(), sid.as_mut_ptr(), &mut size) != 0
                && sid == [1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 32, 2, 0, 0],
            17,
        );
        let timer = CreateWaitableTimerExA(null(), null(), 0, 0x1f0003);
        check(
            !timer.is_null() && SetWaitableTimerEx(timer, &-10000, 0, 0, 0, 0, 0) != 0,
            18,
        );
        check(
            win32::WaitForSingleObject(timer, 2000) == 0 && CloseHandle(timer) != 0,
            19,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        engine::background_launch();
        strings();
        objects();
        protocols();
        engine::run();
        RtlSetLastWin32Error(234);
        check(GetLastError() == 234, 20);
        win32::SetLastError(87);
        check(RtlGetLastWin32Error() == 87, 21);
        let mut tick = 0;
        check(RtlQueryPerformanceCounter(&mut tick) != 0 && tick > 0, 22);
        let mut once = InitOnce { ptr: 123 };
        RtlRunOnceInitialize(&mut once);
        let mut out = null_mut();
        check(
            once.ptr == 0
                && RtlRunOnceExecuteOnce(&mut once, init, null_mut(), &mut out) as u32
                    == 0xc0000001,
            23,
        );
        let arg = (&raw mut tick).cast();
        check(
            RtlRunOnceExecuteOnce(&mut once, init, arg, &mut out) == 0 && out == arg,
            24,
        );
        out = null_mut();
        check(
            RtlRunOnceExecuteOnce(&mut once, init, null_mut(), &mut out) == 0 && out == arg,
            25,
        );
        let mut cv = ConditionVariable { ptr: 0 };
        let mut lock = SrwLock { ptr: 0 };
        RtlAcquireSRWLockExclusive(&mut lock);
        check(
            RtlSleepConditionVariableSRW(&mut cv, &mut lock, &-10000, 0) == 0x102,
            26,
        );
        RtlReleaseSRWLockExclusive(&mut lock);
        RtlAcquireSRWLockShared(&mut lock);
        check(
            RtlSleepConditionVariableSRW(&mut cv, &mut lock, &0, 1) == 0x102,
            27,
        );
        RtlReleaseSRWLockShared(&mut lock);
        RtlWakeAllConditionVariable(&mut cv);
        ExitProcess(0);
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
