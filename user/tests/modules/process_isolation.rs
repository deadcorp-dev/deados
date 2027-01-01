//! The process, token, job and handle rules that a sandbox broker and its
//! restricted children depend on. The exit status has one bit per failed
//! group. Each failed check also writes its source line to standard output
//! and the debugger. The probe changes only processes that it starts.
#![no_std]
#![no_main]
use core::ffi::c_void;
use core::mem::{size_of, zeroed};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use win32::{Handle, ProcessInformation, StartupInfo};

macro_rules! import {
    ($library:literal { $($body:tt)* }) => {
        #[cfg_attr(
            target_arch = "x86",
            link(name = $library, kind = "raw-dylib", import_name_type = "undecorated")
        )]
        #[cfg_attr(not(target_arch = "x86"), link(name = $library, kind = "raw-dylib"))]
        unsafe extern "system" { $($body)* }
    };
}
import!("kernel32" {
    fn AddVectoredExceptionHandler(first: u32, handler: unsafe extern "system" fn(*const Pointers) -> i32) -> *mut c_void;
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
    fn CreateEventW(security: *const c_void, manual: i32, state: i32, name: *const u16) -> Handle;
    fn CreateFileMappingW(file: Handle, security: *const c_void, protection: u32, high: u32, low: u32, name: *const u16) -> Handle;
    fn CreateFileW(name: *const u16, access: u32, share: u32, security: *const c_void, mode: u32, flags: u32, template: Handle) -> Handle;
    fn CreateIoCompletionPort(file: Handle, port: Handle, key: usize, threads: u32) -> Handle;
    fn CreateJobObjectW(security: *const c_void, name: *const u16) -> Handle;
    fn CreateNamedPipeW(name: *const u16, mode: u32, kind: u32, instances: u32, output: u32, input: u32, timeout: u32, security: *const c_void) -> Handle;
    fn CreatePipe(read: *mut Handle, write: *mut Handle, security: *const c_void, size: u32) -> i32;
    fn CreateProcessW(name: *const u16, line: *mut u16, process: *const c_void, thread: *const c_void, inherit: i32, flags: u32, environment: *const c_void, folder: *const u16, startup: *const StartupInfo, information: *mut ProcessInformation) -> i32;
    fn DuplicateHandle(source: Handle, handle: Handle, target: Handle, result: *mut Handle, access: u32, inherit: i32, options: u32) -> i32;
    fn ExitProcess(status: u32) -> !;
    fn GetCommandLineW() -> *const u16;
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
    fn GetExitCodeProcess(process: Handle, status: *mut u32) -> i32;
    fn GetHandleInformation(handle: Handle, flags: *mut u32) -> i32;
    fn GetLastError() -> u32;
    fn GetModuleFileNameW(module: Handle, name: *mut u16, capacity: u32) -> u32;
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn GetProcAddress(module: Handle, name: *const u8) -> *const c_void;
    fn GetProcessId(process: Handle) -> u32;
    fn GetProcessMitigationPolicy(process: Handle, policy: i32, data: *mut c_void, size: usize) -> i32;
    fn GetQueuedCompletionStatus(port: Handle, bytes: *mut u32, key: *mut usize, overlapped: *mut usize, timeout: u32) -> i32;
    fn GetStdHandle(which: u32) -> Handle;
    fn LoadLibraryW(name: *const u16) -> Handle;
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn OutputDebugStringA(text: *const u8);
    fn ReadProcessMemory(process: Handle, address: *const c_void, data: *mut c_void, size: usize, count: *mut usize) -> i32;
    fn ResumeThread(thread: Handle) -> u32;
    fn SetEvent(event: Handle) -> i32;
    fn QueryInformationJobObject(job: Handle, class: i32, out: *mut c_void, size: u32, used: *mut u32) -> i32;
    fn SetInformationJobObject(job: Handle, class: i32, data: *const c_void, size: u32) -> i32;
    fn SetLastError(error: u32);
    fn SetProcessMitigationPolicy(policy: i32, data: *const c_void, size: usize) -> i32;
    fn TerminateJobObject(job: Handle, status: u32) -> i32;
    fn TerminateProcess(process: Handle, status: u32) -> i32;
    fn VirtualAlloc(address: *const c_void, size: usize, kind: u32, protection: u32) -> *mut c_void;
    fn VirtualAllocEx(process: Handle, address: *const c_void, size: usize, kind: u32, protection: u32) -> *mut c_void;
    fn VirtualProtect(address: *const c_void, size: usize, protection: u32, old: *mut u32) -> i32;
    fn VirtualProtectEx(process: Handle, address: *const c_void, size: usize, protection: u32, old: *mut u32) -> i32;
    fn WaitForSingleObject(handle: Handle, timeout: u32) -> u32;
    fn WriteFile(file: Handle, data: *const c_void, size: u32, written: *mut u32, overlapped: *mut c_void) -> i32;
    fn WriteProcessMemory(process: Handle, address: *const c_void, data: *const c_void, size: usize, count: *mut usize) -> i32;
});
import!("advapi32" {
    fn CreateProcessAsUserW(token: Handle, name: *const u16, line: *mut u16, process: *const c_void, thread: *const c_void, inherit: i32, flags: u32, environment: *const c_void, folder: *const u16, startup: *const StartupInfo, information: *mut ProcessInformation) -> i32;
    fn CreateRestrictedToken(token: Handle, flags: u32, disabled: u32, disable: *const Group, deleted: u32, delete: *const c_void, restricted: u32, restrict: *const Group, result: *mut Handle) -> i32;
    fn DuplicateTokenEx(token: Handle, access: u32, security: *const c_void, level: i32, kind: i32, result: *mut Handle) -> i32;
    fn GetTokenInformation(token: Handle, class: i32, data: *mut c_void, size: u32, needed: *mut u32) -> i32;
    fn ImpersonateSelf(level: i32) -> i32;
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn OpenThreadToken(thread: Handle, access: u32, own: i32, token: *mut Handle) -> i32;
    fn RevertToSelf() -> i32;
    fn SetTokenInformation(token: Handle, class: i32, data: *const c_void, size: u32) -> i32;
});
import!("ntdll" {
    fn NtOpenProcess(process: *mut Handle, access: u32, attributes: *const Attributes, client: *const Client) -> u32;
    fn NtOpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> u32;
    fn NtOpenProcessTokenEx(process: Handle, access: u32, attributes: u32, token: *mut Handle) -> u32;
    fn NtOpenThread(thread: *mut Handle, access: u32, attributes: *const Attributes, client: *const Client) -> u32;
    fn NtOpenThreadToken(thread: Handle, access: u32, own: i32, token: *mut Handle) -> u32;
    fn NtQueryInformationProcess(process: Handle, class: i32, data: *mut c_void, size: u32, needed: *mut u32) -> u32;
    fn NtSetInformationThread(thread: Handle, class: i32, data: *const c_void, size: u32) -> u32;
    #[cfg(target_arch = "x86_64")]
    fn NtUnmapViewOfSection(process: Handle, base: *const c_void) -> u32;
    fn NtWriteVirtualMemory(process: Handle, address: *const c_void, data: *const c_void, size: usize, count: *mut usize) -> u32;
    fn RtlNtStatusToDosError(status: u32) -> u32;
});

#[repr(C)]
struct Pointers {
    record: *const Record,
    context: *const c_void,
}
#[repr(C)]
struct Record {
    code: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Group {
    sid: *const c_void,
    attributes: u32,
}
#[repr(C)]
struct Attributes {
    size: u32,
    root: Handle,
    name: *const c_void,
    flags: u32,
    descriptor: *const c_void,
    quality: *const c_void,
}
#[repr(C)]
struct Client {
    process: usize,
    thread: usize,
}
#[repr(C)]
struct Association {
    key: usize,
    port: Handle,
}

const MEMORY: u32 = 0;
const IMAGE: u32 = 1;
#[cfg(target_arch = "x86_64")]
const STUBS: u32 = 2;
const OPENS: u32 = 3;
const DUPLICATES: u32 = 4;
const JOB_PORT: u32 = 5;
const THREAD_TOKEN: u32 = 6;
const INTEGRITY: u32 = 7;
const LABELS: u32 = 8;
const HANDLES: u32 = 9;
const SIGNERS: u32 = 10;
const STRICT: u32 = 11;
const DYNAMIC_CODE: u32 = 12;
const LOCKDOWN: u32 = 13;
const SETUP: u32 = 20;

const OWN: Handle = -1isize as Handle;
const OWN_THREAD: Handle = -2isize as Handle;
const INVALID: Handle = OWN;
const ACCESS_DENIED: u32 = 5;
const SUSPENDED: u32 = 4;
const DETACHED: u32 = 8;
const LOW: u32 = 0x1000;

static FAILED: AtomicU32 = AtomicU32::new(0);
macro_rules! check {
    ($ok:expr, $group:expr) => {
        check($ok, $group, line!())
    };
}
fn check(ok: bool, group: u32, line: u32) {
    if ok {
        return;
    }
    FAILED.fetch_or(1 << group, AcqRel);
    let mut text = *b"failed line 00000\n\0";
    let mut rest = line;
    for digit in text[12..17].iter_mut().rev() {
        *digit = b'0' + (rest % 10) as u8;
        rest /= 10;
    }
    unsafe {
        let error = GetLastError();
        let mut written = 0;
        WriteFile(
            GetStdHandle(-11i32 as u32),
            text.as_ptr().cast(),
            18,
            &mut written,
            null_mut(),
        );
        OutputDebugStringA(text.as_ptr());
        SetLastError(error);
    }
}
/// Whether a call failed with the given last error.
fn refused(result: usize, error: u32) -> bool {
    result == 0 && unsafe { GetLastError() } == error
}
fn wide<const N: usize>(text: &[u8]) -> [u16; N] {
    let mut out = [0; N];
    for (to, from) in out.iter_mut().zip(text) {
        *to = u16::from(*from);
    }
    out
}
/// `prefix` followed by the process ID in hexadecimal.
fn named(prefix: &[u8], pid: u32) -> [u16; 64] {
    let mut out = wide::<64>(prefix);
    for i in 0..8 {
        out[prefix.len() + i] = u16::from(b"0123456789abcdef"[(pid >> (28 - 4 * i)) as usize & 15]);
    }
    out
}

/// Start this program again with a one-letter role and the caller's PID.
unsafe fn launch(role: u8, flags: u32, token: Handle) -> Option<ProcessInformation> {
    unsafe {
        let mut path = [0u16; 512];
        if GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 512) - 1 >= 511 {
            check!(false, SETUP);
            return None;
        }
        let mut line = named(b"probe ? ", GetCurrentProcessId());
        line[6] = u16::from(role);
        let mut startup: StartupInfo = zeroed();
        startup.size = size_of::<StartupInfo>() as u32;
        let mut information: ProcessInformation = zeroed();
        let ok = if token.is_null() {
            CreateProcessW(
                path.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                1,
                flags,
                null(),
                null(),
                &startup,
                &mut information,
            )
        } else {
            CreateProcessAsUserW(
                token,
                path.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                flags,
                null(),
                null(),
                &startup,
                &mut information,
            )
        };
        check!(ok != 0, SETUP);
        (ok != 0).then_some(information)
    }
}
/// Wait for a child that runs its own checks and merge its result.
unsafe fn collect(child: &ProcessInformation, group: u32) {
    unsafe {
        let mut status = !0;
        check!(WaitForSingleObject(child.process, 20_000) == 0, group);
        check!(GetExitCodeProcess(child.process, &mut status) != 0, group);
        check!(status == 0, group);
        if status < 1 << 21 {
            FAILED.fetch_or(status, AcqRel);
        }
        TerminateProcess(child.process, 1);
        release(child);
    }
}
unsafe fn run(role: u8, group: u32) {
    unsafe {
        if let Some(child) = launch(role, 0, null_mut()) {
            collect(&child, group);
        }
    }
}
unsafe fn release(child: &ProcessInformation) {
    unsafe {
        CloseHandle(child.thread);
        CloseHandle(child.process);
    }
}
unsafe fn stop(child: &ProcessInformation) {
    unsafe {
        TerminateProcess(child.process, 9);
        WaitForSingleObject(child.process, 5000);
        release(child);
    }
}

fn ntdll(name: &[u8]) -> *const u8 {
    unsafe {
        GetProcAddress(
            GetModuleHandleW(wide::<16>(b"ntdll.dll").as_ptr()),
            name.as_ptr(),
        )
        .cast()
    }
}

unsafe fn memory(child: &ProcessInformation) {
    unsafe {
        let process = child.process;
        let base = VirtualAllocEx(process, null(), 0x5000, 0x2000, 1).cast::<u8>();
        check!(!base.is_null(), MEMORY);
        check!(
            VirtualAllocEx(process, base.cast(), 0x3000, 0x1000, 4).cast() == base,
            MEMORY
        );
        let data = *b"sixteen  letters";
        let mut back = [0u8; 16];
        let mut count = 0;
        check!(
            WriteProcessMemory(process, base.cast(), data.as_ptr().cast(), 16, &mut count) != 0
                && count == 16,
            MEMORY
        );
        check!(
            ReadProcessMemory(
                process,
                base.cast(),
                back.as_mut_ptr().cast(),
                16,
                &mut count
            ) != 0
                && back == data,
            MEMORY
        );
        // The native service honors the page protection. It reports how much
        // it wrote before the first page that refuses the write.
        let mut old = 0;
        let second = base.add(0x1000);
        for protection in [1, 2, 0x10, 0x20] {
            check!(
                VirtualProtectEx(process, second.cast(), 0x1000, protection, &mut old) != 0,
                MEMORY
            );
            count = 99;
            check!(
                NtWriteVirtualMemory(process, second.cast(), data.as_ptr().cast(), 16, &mut count)
                    == 0x8000_000d
                    && count == 0,
                MEMORY
            );
            count = 99;
            check!(
                NtWriteVirtualMemory(
                    process,
                    second.sub(6).cast(),
                    data.as_ptr().cast(),
                    16,
                    &mut count
                ) == 0x8000_000d
                    && count == 6,
                MEMORY
            );
        }
        check!(old == 0x10, MEMORY);
        count = 99;
        check!(
            NtWriteVirtualMemory(
                process,
                base.add(0x4000).cast(),
                data.as_ptr().cast(),
                16,
                &mut count
            ) == 0x8000_000d
                && count == 0,
            MEMORY
        );
        // WriteProcessMemory lifts the protection of executable pages only.
        check!(
            WriteProcessMemory(process, second.cast(), data.as_ptr().cast(), 16, &mut count) != 0
                && count == 16,
            MEMORY
        );
        check!(
            VirtualProtectEx(process, second.cast(), 0x1000, 2, &mut old) != 0 && old == 0x20,
            MEMORY
        );
        SetLastError(0);
        check!(
            refused(
                WriteProcessMemory(process, second.cast(), data.as_ptr().cast(), 16, &mut count)
                    as usize,
                998
            ),
            MEMORY
        );
        check!(
            refused(
                WriteProcessMemory(
                    process,
                    second.sub(6).cast(),
                    data.as_ptr().cast(),
                    16,
                    &mut count
                ) as usize,
                299
            ),
            MEMORY
        );
        check!(
            refused(
                VirtualProtectEx(process, second.cast(), 0x1000, 8, &mut old) as usize,
                87
            ),
            MEMORY
        );
        check!(
            refused(
                VirtualProtectEx(process, second.cast(), 0x1000, 0x80, &mut old) as usize,
                87
            ),
            MEMORY
        );
        for protection in [0x20, 0x40] {
            check!(
                !VirtualAllocEx(process, null(), 0x1000, 0x3000, protection).is_null(),
                MEMORY
            );
        }
        // The handle decides. Win32 needs both rights, the service only one.
        let write = OpenProcess(0x20, 0, child.process_id);
        check!(!write.is_null(), MEMORY);
        count = 99;
        check!(
            refused(
                WriteProcessMemory(write, base.cast(), data.as_ptr().cast(), 16, &mut count)
                    as usize,
                ACCESS_DENIED
            ) && count == 99,
            MEMORY
        );
        check!(
            NtWriteVirtualMemory(write, base.cast(), data.as_ptr().cast(), 16, &mut count) == 0
                && count == 16,
            MEMORY
        );
        check!(
            refused(
                VirtualAllocEx(write, null(), 0x1000, 0x3000, 4) as usize,
                ACCESS_DENIED
            ),
            MEMORY
        );
        check!(
            refused(
                ReadProcessMemory(write, base.cast(), back.as_mut_ptr().cast(), 16, &mut count)
                    as usize,
                ACCESS_DENIED
            ),
            MEMORY
        );
        CloseHandle(write);
    }
}
/// Patch code of a system library in the child, as a broker does before the
/// first instruction runs. No other process may see the change.
unsafe fn image(child: &ProcessInformation) {
    unsafe {
        let process = child.process;
        let code = ntdll(b"NtUnmapViewOfSection\0");
        let original = core::slice::from_raw_parts(code, 16);
        let mut seen = [0u8; 16];
        let (mut count, mut old) = (0, 0);
        check!(
            ReadProcessMemory(
                process,
                code.cast(),
                seen.as_mut_ptr().cast(),
                16,
                &mut count
            ) != 0
                && seen == *original,
            IMAGE
        );
        let patch = [0xccu8; 16];
        check!(
            NtWriteVirtualMemory(process, code.cast(), patch.as_ptr().cast(), 16, &mut count)
                == 0x8000_000d,
            IMAGE
        );
        check!(
            VirtualProtectEx(process, code.cast(), 16, 0x80, &mut old) != 0 && old == 0x20,
            IMAGE
        );
        check!(
            NtWriteVirtualMemory(process, code.cast(), patch.as_ptr().cast(), 16, &mut count) == 0
                && count == 16,
            IMAGE
        );
        check!(
            VirtualProtectEx(process, code.cast(), 16, 0x20, &mut old) != 0 && old == 0x40,
            IMAGE
        );
        check!(
            ReadProcessMemory(
                process,
                code.cast(),
                seen.as_mut_ptr().cast(),
                16,
                &mut count
            ) != 0
                && seen == patch,
            IMAGE
        );
        check!(*original != patch, IMAGE);
        if let Some(other) = launch(b'z', SUSPENDED, null_mut()) {
            check!(
                ReadProcessMemory(
                    other.process,
                    code.cast(),
                    seen.as_mut_ptr().cast(),
                    16,
                    &mut count
                ) != 0
                    && seen == *original,
                IMAGE
            );
            stop(&other);
        }
    }
}
/// A broker copies the system call stubs of NTDLL. They must be position
/// independent and have the documented register convention.
#[cfg(target_arch = "x86_64")]
unsafe fn stubs() {
    unsafe {
        for name in [
            b"NtCreateFile\0".as_slice(),
            b"NtOpenFile\0",
            b"NtQueryAttributesFile\0",
            b"NtQueryFullAttributesFile\0",
            b"NtSetInformationFile\0",
            b"NtMapViewOfSection\0",
            b"NtUnmapViewOfSection\0",
            b"NtCreateSection\0",
            b"NtOpenProcess\0",
            b"NtOpenThread\0",
            b"NtOpenProcessToken\0",
            b"NtOpenProcessTokenEx\0",
            b"NtOpenThreadToken\0",
            b"NtOpenThreadTokenEx\0",
            b"NtSetInformationThread\0",
        ] {
            let code = ntdll(name);
            check!(!code.is_null(), STUBS);
            if !code.is_null() {
                let code = core::slice::from_raw_parts(code, 32);
                check!(
                    code[..4] == [0x4c, 0x8b, 0xd1, 0xb8] && code[6..8] == [0, 0],
                    STUBS
                );
                check!(
                    code.windows(3).take(20).any(|w| w == [0x0f, 0x05, 0xc3]),
                    STUBS
                );
            }
        }
        let copy = VirtualAlloc(null(), 0x1000, 0x3000, 0x40).cast::<u8>();
        core::ptr::copy_nonoverlapping(ntdll(b"NtUnmapViewOfSection\0"), copy, 32);
        let moved: unsafe extern "system" fn(Handle, *const c_void) -> u32 =
            core::mem::transmute(copy);
        let free = 0x10_0000_0000 as *const c_void;
        check!(
            moved(OWN, free) == NtUnmapViewOfSection(OWN, free) && moved(OWN, free) == 0xc000_0019,
            STUBS
        );
        check!(moved(0x7ffc as Handle, free) == 0xc000_0008, STUBS);
    }
}
unsafe fn opens(child: &ProcessInformation) {
    unsafe {
        let mut attributes: Attributes = zeroed();
        attributes.size = size_of::<Attributes>() as u32;
        let (pid, tid) = (child.process_id as usize, child.thread_id as usize);
        let client = |process, thread| Client { process, thread };
        let mut handle = null_mut();
        let mut flags = 9;
        check!(
            NtOpenProcess(&mut handle, 0x1000, &attributes, &client(pid, 0)) == 0,
            OPENS
        );
        check!(
            GetProcessId(handle) == child.process_id
                && GetHandleInformation(handle, &mut flags) != 0
                && flags == 0,
            OPENS
        );
        CloseHandle(handle);
        check!(
            NtOpenProcess(&mut handle, 0x1000, &attributes, &client(pid, tid)) == 0,
            OPENS
        );
        CloseHandle(handle);
        attributes.flags = 2;
        check!(
            NtOpenThread(&mut handle, 0x40, &attributes, &client(0, tid)) == 0,
            OPENS
        );
        check!(
            GetHandleInformation(handle, &mut flags) != 0 && flags == 1,
            OPENS
        );
        CloseHandle(handle);
        attributes.flags = 0;
        let own = GetCurrentProcessId() as usize;
        check!(
            NtOpenProcess(&mut handle, 0x1000, &attributes, &client(own, tid)) == 0xc000_000b,
            OPENS
        );
        check!(
            NtOpenThread(&mut handle, 0x40, &attributes, &client(own, tid)) == 0xc000_000b,
            OPENS
        );
        check!(
            NtOpenProcess(&mut handle, 0x1000, &attributes, &client(0x7fff_fff0, 0)) == 0xc000_000b,
            OPENS
        );
        check!(
            NtOpenProcess(&mut handle, 0x1000, &attributes, null()) == 0xc000_0030,
            OPENS
        );
        check!(
            NtOpenThread(&mut handle, 0x40, &attributes, null()) == 0xc000_0030,
            OPENS
        );

        check!(
            NtOpenProcessToken(child.process, 8, &mut handle) == 0,
            OPENS
        );
        let own_token = token(8);
        check!(
            level(handle) == level(own_token) && level(own_token) >= 0x2000,
            OPENS
        );
        CloseHandle(own_token);
        CloseHandle(handle);
        check!(NtOpenProcessTokenEx(OWN, 8, 2, &mut handle) == 0, OPENS);
        check!(
            GetHandleInformation(handle, &mut flags) != 0 && flags == 1,
            OPENS
        );
        CloseHandle(handle);
        check!(
            NtOpenProcessToken(0x7ffc as Handle, 8, &mut handle) == 0xc000_0008,
            OPENS
        );
        check!(
            NtOpenThreadToken(OWN_THREAD, 8, 1, &mut handle) == 0xc000_007c,
            OPENS
        );
        check!(ImpersonateSelf(2) != 0, OPENS);
        check!(NtOpenThreadToken(OWN_THREAD, 8, 1, &mut handle) == 0, OPENS);
        CloseHandle(handle);
        check!(RevertToSelf() != 0, OPENS);
        for (status, error) in [
            (0xc000_000b, 87),
            (0xc000_0030, 87),
            (0xc000_007c, 1008),
            (0xc000_00a8, 1349),
            (0xc000_0003, 87),
            (0xc000_00a5, 1346),
            (0xc000_0002, 1),
            (0xc000_0059, 1306),
            (0xc000_010b, 1367),
            (0x8000_0002, 998),
            (0xc000_0428, 577),
        ] {
            check!(RtlNtStatusToDosError(status) == error, OPENS);
        }
    }
}
unsafe fn duplicates(child: &ProcessInformation) {
    unsafe {
        let event = CreateEventW(null(), 1, 1, null());
        let mut copy = null_mut();
        // Bits that the object type does not define are dropped.
        check!(
            DuplicateHandle(OWN, event, OWN, &mut copy, 0x10_8000, 0, 0) != 0,
            DUPLICATES
        );
        check!(WaitForSingleObject(copy, 0) == 0, DUPLICATES);
        check!(refused(SetEvent(copy) as usize, ACCESS_DENIED), DUPLICATES);
        CloseHandle(copy);
        check!(
            DuplicateHandle(OWN, event, OWN, &mut copy, 0x8000, 0, 0) != 0,
            DUPLICATES
        );
        check!(
            WaitForSingleObject(copy, 0) == !0 && GetLastError() == ACCESS_DENIED,
            DUPLICATES
        );
        CloseHandle(copy);
        // Reserved bits are refused.
        for bit in [0x40_0000, 0x80_0000] {
            check!(
                refused(
                    DuplicateHandle(OWN, event, OWN, &mut copy, 0x10_0000 | bit, 0, 0) as usize,
                    ACCESS_DENIED
                ),
                DUPLICATES
            );
        }
        let name = named(b"Local\\deados-duplicate-", GetCurrentProcessId());
        let original = CreateEventW(null(), 1, 1, name.as_ptr());
        check!(
            refused(
                OpenEventW(0x10_8000, 0, name.as_ptr()) as usize,
                ACCESS_DENIED
            ),
            DUPLICATES
        );
        CloseHandle(original);
        check!(
            DuplicateHandle(OWN, OWN, OWN, &mut copy, 0x1000, 0, 0) != 0,
            DUPLICATES
        );
        check!(GetProcessId(copy) == GetCurrentProcessId(), DUPLICATES);
        check!(
            refused(TerminateProcess(copy, 1) as usize, ACCESS_DENIED),
            DUPLICATES
        );
        CloseHandle(copy);
        // A broker moves handles into a child that has not run yet.
        check!(
            DuplicateHandle(OWN, event, child.process, &mut copy, 0x10_0000, 0, 0) != 0,
            DUPLICATES
        );
        let mut back = null_mut();
        check!(
            DuplicateHandle(child.process, copy, OWN, &mut back, 0, 0, 3) != 0,
            DUPLICATES
        );
        check!(
            WaitForSingleObject(back, 0) == 0 && refused(SetEvent(back) as usize, ACCESS_DENIED),
            DUPLICATES
        );
        check!(
            refused(
                DuplicateHandle(child.process, copy, OWN, &mut copy, 0, 0, 2) as usize,
                6
            ),
            DUPLICATES
        );
        CloseHandle(back);
        CloseHandle(event);
    }
}

unsafe fn next(port: Handle) -> Option<(u32, usize, usize)> {
    unsafe {
        let (mut message, mut key, mut value) = (0, 0, 0);
        (GetQueuedCompletionStatus(port, &mut message, &mut key, &mut value, 3000) != 0)
            .then_some((message, key, value))
    }
}
unsafe fn silent(port: Handle) -> bool {
    unsafe {
        let (mut message, mut key, mut value) = (0, 0, 0);
        GetQueuedCompletionStatus(port, &mut message, &mut key, &mut value, 100) == 0
    }
}
unsafe fn job_port() {
    unsafe {
        let port = CreateIoCompletionPort(INVALID, null_mut(), 0, 1);
        let job = CreateJobObjectW(null(), null());
        let set = |class, data: *const c_void, size: usize| {
            SetInformationJobObject(job, class, data, size as u32) as usize
        };
        let size = size_of::<Association>();
        let mut association = Association { key: 5, port };
        check!(
            refused(set(7, (&raw const association).cast(), size - 1), 24),
            JOB_PORT
        );
        association.port = 0x7ffc as Handle;
        check!(
            refused(set(7, (&raw const association).cast(), size), 6),
            JOB_PORT
        );
        association.port = port;
        let Some(first) = launch(b'z', SUSPENDED, null_mut()) else {
            return;
        };
        check!(AssignProcessToJobObject(job, first.process) != 0, JOB_PORT);
        // An association also announces the processes already in the job.
        check!(set(7, (&raw const association).cast(), size) != 0, JOB_PORT);
        check!(
            next(port) == Some((6, 5, first.process_id as usize)),
            JOB_PORT
        );
        check!(
            refused(set(7, (&raw const association).cast(), size), 87),
            JOB_PORT
        );
        let Some(second) = launch(b'z', SUSPENDED, null_mut()) else {
            return;
        };
        check!(AssignProcessToJobObject(job, second.process) != 0, JOB_PORT);
        check!(
            next(port) == Some((6, 5, second.process_id as usize)),
            JOB_PORT
        );
        stop(&first);
        check!(
            next(port) == Some((7, 5, first.process_id as usize)),
            JOB_PORT
        );
        TerminateProcess(second.process, 0xc000_0005);
        check!(
            next(port) == Some((8, 5, second.process_id as usize)),
            JOB_PORT
        );
        check!(next(port) == Some((4, 5, 0)), JOB_PORT);
        release(&second);
        // Terminating the whole job reports only that it became empty.
        let Some(third) = launch(b'z', SUSPENDED, null_mut()) else {
            return;
        };
        check!(AssignProcessToJobObject(job, third.process) != 0, JOB_PORT);
        check!(
            next(port) == Some((6, 5, third.process_id as usize)),
            JOB_PORT
        );
        check!(TerminateJobObject(job, 3) != 0, JOB_PORT);
        check!(next(port) == Some((4, 5, 0)) && silent(port), JOB_PORT);
        release(&third);
        // JOB_OBJECT_LIMIT_ACTIVE_PROCESS with one process.
        let mut limits = [0u8; if cfg!(target_arch = "x86") { 48 } else { 64 }];
        limits[16] = 8;
        limits[if cfg!(target_arch = "x86") { 28 } else { 40 }] = 1;
        check!(set(2, limits.as_ptr().cast(), limits.len()) != 0, JOB_PORT);
        let Some(fourth) = launch(b'z', SUSPENDED, null_mut()) else {
            return;
        };
        let Some(fifth) = launch(b'z', SUSPENDED, null_mut()) else {
            return;
        };
        check!(AssignProcessToJobObject(job, fourth.process) != 0, JOB_PORT);
        check!(
            next(port) == Some((6, 5, fourth.process_id as usize)),
            JOB_PORT
        );
        check!(
            refused(AssignProcessToJobObject(job, fifth.process) as usize, 1816),
            JOB_PORT
        );
        check!(next(port) == Some((3, 5, 0)), JOB_PORT);
        stop(&fifth);
        // A null port ends the association.
        association.port = null_mut();
        check!(set(7, (&raw const association).cast(), size) != 0, JOB_PORT);
        stop(&fourth);
        check!(silent(port), JOB_PORT);
        CloseHandle(job);
        CloseHandle(port);
    }
}

/// A browser gives each of its children a job, and a client keeps all of its
/// helpers in one.
unsafe fn job_capacity() {
    unsafe {
        let mut jobs = [null_mut(); 20];
        for job in &mut jobs {
            *job = CreateJobObjectW(null(), null());
            check!(!job.is_null(), JOB_PORT);
        }
        for _ in 0..10 {
            let Some(child) = launch(b'z', SUSPENDED, null_mut()) else {
                break;
            };
            check!(
                AssignProcessToJobObject(jobs[0], child.process) != 0,
                JOB_PORT
            );
            release(&child);
        }
        // JobObjectBasicProcessIdList
        let (mut list, mut used) = ([0usize; 16], 0);
        let got = QueryInformationJobObject(
            jobs[0],
            3,
            list.as_mut_ptr().cast(),
            size_of_val(&list) as u32,
            &mut used,
        );
        let counts = list.as_ptr().cast::<[u32; 2]>().read();
        check!(got != 0 && counts == [10, 10], JOB_PORT);
        check!(TerminateJobObject(jobs[0], 3) != 0, JOB_PORT);
        for &job in &jobs {
            CloseHandle(job);
        }
    }
}

/// The integrity level of a token, or zero when the query fails.
unsafe fn level(token: Handle) -> u32 {
    unsafe {
        let mut data = [0usize; 16];
        let mut size = 0;
        if GetTokenInformation(
            token,
            25,
            data.as_mut_ptr().cast(),
            size_of_val(&data) as u32,
            &mut size,
        ) == 0
        {
            return !0;
        }
        (data[0] as *const u32).add(2).read()
    }
}
unsafe fn set_level(token: Handle, level: u32) -> i32 {
    #[repr(C, align(8))]
    struct Sid([u8; 8], u32);
    unsafe {
        let sid = Sid([1, 1, 0, 0, 0, 0, 0, 16], level);
        let label = Group {
            sid: (&raw const sid).cast(),
            attributes: 0x20,
        };
        SetTokenInformation(
            token,
            25,
            (&raw const label).cast(),
            (size_of::<Group>() + 12) as u32,
        )
    }
}
unsafe fn token(access: u32) -> Handle {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(OWN, access, &mut token) == 0 {
            null_mut()
        } else {
            token
        }
    }
}
unsafe fn thread_token(child: &ProcessInformation) {
    unsafe {
        let own = token(0xa);
        let mut impersonation = null_mut();
        check!(
            DuplicateTokenEx(own, 0xc, null(), 2, 2, &mut impersonation) != 0,
            THREAD_TOKEN
        );
        let set = |class, token: &Handle, size| {
            NtSetInformationThread(child.thread, class, (&raw const *token).cast(), size)
        };
        let size = size_of::<Handle>() as u32;
        check!(
            set(5, &impersonation, size - 1) == 0xc000_0004,
            THREAD_TOKEN
        );
        check!(
            set(5, &own, size) == 0xc000_00a8 || set(5, &own, size) == 0xc000_0022,
            THREAD_TOKEN
        );
        check!(
            NtSetInformationThread(child.thread, 5, null(), size) == 0xc000_0005,
            THREAD_TOKEN
        );
        check!(
            NtSetInformationThread(0x7ffc as Handle, 5, (&raw const impersonation).cast(), size)
                == 0xc000_0008,
            THREAD_TOKEN
        );
        let mut found = null_mut();
        check!(
            refused(
                OpenThreadToken(child.thread, 8, 1, &mut found) as usize,
                1008
            ),
            THREAD_TOKEN
        );
        check!(set(5, &impersonation, size) == 0, THREAD_TOKEN);
        check!(
            OpenThreadToken(child.thread, 8, 1, &mut found) != 0,
            THREAD_TOKEN
        );
        CloseHandle(found);
        check!(set(5, &null_mut(), size) == 0, THREAD_TOKEN);
        check!(
            refused(
                OpenThreadToken(child.thread, 8, 1, &mut found) as usize,
                1008
            ),
            THREAD_TOKEN
        );
        CloseHandle(impersonation);
        CloseHandle(own);
    }
}

/// Role `i`: lower the integrity of this live process in two steps.
unsafe fn lowered(parent: u32) {
    unsafe {
        let (adjust, query) = (token(0x80), token(8));
        let start = level(query);
        check!(
            refused(set_level(query, LOW) as usize, ACCESS_DENIED),
            INTEGRITY
        );
        check!(
            refused(set_level(adjust, start + LOW) as usize, 1314),
            INTEGRITY
        );
        let event = named(b"Local\\deados-medium-", parent);
        let pipe = named(b"\\\\.\\pipe\\deados-medium-", parent);
        let own_event = CreateEventW(null(), 1, 0, null());
        for next in [LOW, 0] {
            check!(
                set_level(adjust, next) != 0 && level(query) == next,
                INTEGRITY
            );
            check!(refused(set_level(adjust, start) as usize, 1314), INTEGRITY);
            // The token and process keep the label of their creation.
            for access in [0x20, 0x40, 0x80, 0x100, 0x1_0000, 0x4_0000] {
                check!(refused(token(access) as usize, ACCESS_DENIED), INTEGRITY);
            }
            for access in [1, 2, 4, 8, 0x10, 0x2_0000] {
                let read = token(access);
                check!(!read.is_null(), INTEGRITY);
                CloseHandle(read);
            }
            check!(
                refused(
                    OpenProcess(0x1f_ffff, 0, GetCurrentProcessId()) as usize,
                    ACCESS_DENIED
                ),
                INTEGRITY
            );
            // No write up and, for processes, no read up.
            let limited = OpenProcess(0x1000, 0, parent);
            check!(!limited.is_null(), LABELS);
            CloseHandle(limited);
            for access in [0x10, 0x20, 0x8, 0x40, 0x400] {
                check!(
                    refused(OpenProcess(access, 0, parent) as usize, ACCESS_DENIED),
                    LABELS
                );
            }
            check!(
                refused(OpenEventW(2, 0, event.as_ptr()) as usize, ACCESS_DENIED),
                LABELS
            );
            let wait = OpenEventW(0x10_0000, 0, event.as_ptr());
            check!(!wait.is_null(), LABELS);
            CloseHandle(wait);
            SetLastError(0);
            check!(
                CreateFileW(pipe.as_ptr(), 0xc000_0000, 0, null(), 3, 0, null_mut()) == INVALID
                    && GetLastError() == ACCESS_DENIED,
                LABELS
            );
            // Handles opened earlier and new private objects keep working.
            check!(SetEvent(own_event) != 0, LABELS);
            let private = CreateEventW(null(), 1, 0, null());
            check!(SetEvent(private) != 0, LABELS);
            CloseHandle(private);
            let (mut read, mut write) = (null_mut(), null_mut());
            check!(CreatePipe(&mut read, &mut write, null(), 0) != 0, LABELS);
            CloseHandle(read);
            CloseHandle(write);
            // Only an untrusted process may not add names.
            let mut name = named(b"Local\\deados-lowered-", GetCurrentProcessId());
            let new = CreateEventW(null(), 1, 0, name.as_ptr());
            check!(
                if next == LOW {
                    SetEvent(new) != 0
                } else {
                    refused(new as usize, ACCESS_DENIED)
                },
                LABELS
            );
            CloseHandle(new);
            name = named(b"\\\\.\\pipe\\deados-lowered-", GetCurrentProcessId());
            let new = CreateNamedPipeW(name.as_ptr(), 3, 0, 1, 0, 0, 0, null());
            check!((new != INVALID) == (next == LOW), LABELS);
            if next == LOW {
                let client = CreateFileW(name.as_ptr(), 0xc000_0000, 0, null(), 3, 0, null_mut());
                check!(client != INVALID, LABELS);
                CloseHandle(client);
                CloseHandle(new);
            }
        }
    }
}
unsafe fn integrity() {
    unsafe {
        let event = CreateEventW(
            null(),
            1,
            1,
            named(b"Local\\deados-medium-", GetCurrentProcessId()).as_ptr(),
        );
        let pipe = CreateNamedPipeW(
            named(b"\\\\.\\pipe\\deados-medium-", GetCurrentProcessId()).as_ptr(),
            3,
            0,
            2,
            0,
            0,
            0,
            null(),
        );
        check!(!event.is_null() && pipe != INVALID, SETUP);
        run(b'i', INTEGRITY);
        CloseHandle(pipe);
        CloseHandle(event);
    }
}

unsafe fn handles() {
    unsafe {
        static mut TABLE: [u32; 4096] = [0; 4096];
        let table = &raw mut TABLE;
        let event = CreateEventW(null(), 1, 1, null());
        let others = [(); 2].map(|()| CreateEventW(null(), 1, 1, null()));
        let mut used = 0;
        let query = |process, size, used: &mut u32| {
            NtQueryInformationProcess(process, 58, table.cast(), size, used)
        };
        check!(
            query(OWN, 16384, &mut used) == 0 && used >= 4 && used % 4 == 0,
            HANDLES
        );
        let all = core::slice::from_raw_parts(table.cast::<u32>(), used as usize / 4);
        check!(
            all.contains(&(event as u32)) && all.windows(2).all(|pair| pair[0] < pair[1]),
            HANDLES
        );
        CloseHandle(event);
        check!(query(OWN, 16384, &mut used) == 0, HANDLES);
        check!(
            !(0..used as usize / 4).any(|i| (*table)[i] == event as u32),
            HANDLES
        );
        check!(query(OWN, 8, &mut used) == 0 && used == 8, HANDLES);
        check!(query(OWN, 3, &mut used) == 0xc000_0004, HANDLES);
        check!(
            query(0x7ffc as Handle, 64, &mut used) == 0xc000_0008,
            HANDLES
        );
        let limited = OpenProcess(0x1000, 0, GetCurrentProcessId());
        check!(query(limited, 64, &mut used) == 0xc000_0022, HANDLES);
        CloseHandle(limited);
        for other in others {
            CloseHandle(other);
        }
    }
}

unsafe fn policy(class: i32) -> u32 {
    unsafe {
        let mut value = !0;
        check!(
            GetProcessMitigationPolicy(OWN, class, (&raw mut value).cast(), 4) != 0,
            SETUP
        );
        value
    }
}
unsafe fn set_policy(class: i32, value: u32) -> usize {
    unsafe { SetProcessMitigationPolicy(class, (&raw const value).cast(), 4) as usize }
}
/// Role `g`: accept only system images.
unsafe fn signers() {
    unsafe {
        let mut path = [0u16; 512];
        GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 512);
        let file = CreateFileW(path.as_ptr(), 0xa000_0000, 1, null(), 3, 0, null_mut());
        let map = |kind| CreateFileMappingW(file, null(), kind, 0, 0, null());
        let before = map(0x0100_0002);
        // DeadOS has no image sections of I386 files.
        check!(!before.is_null() || cfg!(target_arch = "x86"), SIGNERS);
        check!(policy(8) == 0, SIGNERS);
        check!(refused(set_policy(8, 0x100), 87), SIGNERS);
        check!(set_policy(8, 1) != 0 && policy(8) & 1 == 1, SIGNERS);
        check!(refused(set_policy(8, 0), ACCESS_DENIED), SIGNERS);
        check!(refused(map(0x0100_0002) as usize, 577), SIGNERS);
        let plain = map(2);
        check!(!plain.is_null(), SIGNERS);
        check!(
            !LoadLibraryW(wide::<16>(b"version.dll").as_ptr()).is_null(),
            SIGNERS
        );
        CloseHandle(plain);
        CloseHandle(before);
        CloseHandle(file);
    }
}

static RAISED: AtomicUsize = AtomicUsize::new(0);
unsafe extern "system" fn continue_invalid_handle(pointers: *const Pointers) -> i32 {
    if unsafe { (*(*pointers).record).code } != 0xc000_0008 {
        return 0;
    }
    RAISED.fetch_add(1, AcqRel);
    -1
}
/// Role `s`: raise an exception for handles that do not exist.
unsafe fn strict() {
    unsafe {
        let missing = 0x7ffc as Handle;
        let event = CreateEventW(null(), 1, 1, null());
        AddVectoredExceptionHandler(1, continue_invalid_handle);
        let raises = |count: usize, line| check(RAISED.swap(0, AcqRel) == count, STRICT, line);
        check!(refused(SetEvent(missing) as usize, 6), STRICT);
        raises(0, line!());
        check!(policy(3) == 0, STRICT);
        check!(
            refused(set_policy(3, 1), 87)
                && refused(set_policy(3, 2), 87)
                && refused(set_policy(3, 7), 87),
            STRICT
        );
        check!(set_policy(3, 3) != 0 && policy(3) == 3, STRICT);
        check!(refused(set_policy(3, 0), ACCESS_DENIED), STRICT);
        // WOW64 does not preserve the status when the handler continues.
        let native = cfg!(target_arch = "x86_64");
        check!(refused(SetEvent(missing) as usize, 6) || !native, STRICT);
        raises(1, line!());
        check!(WaitForSingleObject(missing, 0) == !0, STRICT);
        raises(1, line!());
        check!(ResumeThread(missing) == !0, STRICT);
        raises(1, line!());
        let mut found = null_mut();
        check!(
            NtOpenProcessToken(missing, 8, &mut found) == 0xc000_0008 || !native,
            STRICT
        );
        raises(1, line!());
        check!(
            DuplicateHandle(missing, event, OWN, &mut found, 0, 0, 2) == 0,
            STRICT
        );
        raises(1, line!());
        // Closing and duplicating a missing handle only fail, and so does
        // any use of a null or wrong handle.
        check!(refused(CloseHandle(missing) as usize, 6), STRICT);
        check!(
            refused(
                DuplicateHandle(OWN, missing, OWN, &mut found, 0, 0, 2) as usize,
                6
            ),
            STRICT
        );
        check!(refused(SetEvent(null_mut()) as usize, 6), STRICT);
        check!(
            refused(ResumeThread(event).wrapping_add(1) as usize, 6),
            STRICT
        );
        check!(SetEvent(event) != 0, STRICT);
        raises(0, line!());
    }
}
/// Role `d`: refuse new executable memory, here and in the child.
unsafe fn dynamic_code() {
    unsafe {
        let Some(child) = launch(b'z', SUSPENDED, null_mut()) else {
            return;
        };
        check!(set_policy(2, 1) != 0 && policy(2) == 1, DYNAMIC_CODE);
        check!(
            refused(VirtualAlloc(null(), 0x1000, 0x3000, 0x20) as usize, 1655),
            DYNAMIC_CODE
        );
        check!(
            refused(
                VirtualAllocEx(child.process, null(), 0x1000, 0x3000, 0x40) as usize,
                1655
            ),
            DYNAMIC_CODE
        );
        let data = VirtualAlloc(null(), 0x1000, 0x3000, 4);
        let mut old = 0;
        check!(
            !data.is_null() && refused(VirtualProtect(data, 0x1000, 0x20, &mut old) as usize, 1655),
            DYNAMIC_CODE
        );
        // Image code may become writable but not executable again.
        let code = GetProcAddress(
            LoadLibraryW(wide::<16>(b"version.dll").as_ptr()),
            b"GetFileVersionInfoW\0".as_ptr(),
        );
        check!(
            VirtualProtect(code, 1, 4, &mut old) != 0 && old == 0x20,
            DYNAMIC_CODE
        );
        check!(
            refused(VirtualProtect(code, 1, 0x20, &mut old) as usize, 1655),
            DYNAMIC_CODE
        );
        stop(&child);
        // That library can no longer run its exit routine.
        TerminateProcess(OWN, FAILED.load(Acquire));
    }
}

/// A primary token without usable groups or privileges. Its main thread
/// starts with a wider token, which it gives up when it is ready.
unsafe fn lockdown() {
    unsafe {
        #[repr(C, align(8))]
        struct Sid([u8; 12]);
        let own = token(0xf01ff);
        static mut USER: [usize; 32] = [0; 32];
        static mut GROUPS: [usize; 1024] = [0; 1024];
        let mut size = 0;
        check!(
            GetTokenInformation(
                own,
                1,
                (&raw mut USER).cast(),
                size_of::<[usize; 32]>() as u32,
                &mut size
            ) != 0,
            SETUP
        );
        check!(
            GetTokenInformation(
                own,
                2,
                (&raw mut GROUPS).cast(),
                size_of::<[usize; 1024]>() as u32,
                &mut size
            ) != 0,
            SETUP
        );
        let mut sids = [Group {
            sid: null(),
            attributes: 0,
        }; 128];
        sids[0].sid = USER[0] as *const c_void;
        let groups = (&raw const GROUPS).cast::<usize>().add(1).cast::<Group>();
        let mut count = 1;
        for i in 0..(GROUPS[0] as u32 as usize).min(127) {
            let group = *groups.add(i);
            // The mandatory label is not a group for these calls.
            if group.attributes & 0x20 == 0 {
                sids[count].sid = group.sid;
                count += 1;
            }
        }
        let pid = GetCurrentProcessId();
        let event = CreateEventW(null(), 1, 1, named(b"Local\\deados-event-", pid).as_ptr());
        let section = CreateFileMappingW(
            INVALID,
            null(),
            4,
            0,
            4096,
            named(b"Local\\deados-section-", pid).as_ptr(),
        );
        let pipe = CreateNamedPipeW(
            named(b"\\\\.\\pipe\\deados-pipe-", pid).as_ptr(),
            2,
            0,
            1,
            0,
            0,
            0,
            null(),
        );
        check!(
            !event.is_null() && !section.is_null() && pipe != INVALID,
            SETUP
        );
        let nobody = Sid([1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let none = Group {
            sid: (&raw const nobody).cast(),
            attributes: 0,
        };
        let (mut primary, mut initial, mut impersonation) = (null_mut(), null_mut(), null_mut());
        check!(
            CreateRestrictedToken(
                own,
                1,
                count as u32,
                sids.as_ptr(),
                0,
                null(),
                1,
                &none,
                &mut primary
            ) != 0,
            LOCKDOWN
        );
        check!(
            CreateRestrictedToken(
                own,
                1,
                0,
                null(),
                0,
                null(),
                count as u32,
                sids.as_ptr(),
                &mut initial
            ) != 0,
            LOCKDOWN
        );
        check!(
            DuplicateTokenEx(initial, 0xf01ff, null(), 2, 2, &mut impersonation) != 0,
            LOCKDOWN
        );
        if let Some(child) = launch(b'l', SUSPENDED | DETACHED, primary) {
            check!(
                NtSetInformationThread(
                    child.thread,
                    5,
                    (&raw const impersonation).cast(),
                    size_of::<Handle>() as u32
                ) == 0,
                LOCKDOWN
            );
            check!(ResumeThread(child.thread) == 1, LOCKDOWN);
            collect(&child, LOCKDOWN);
        }
        for handle in [impersonation, initial, primary, own, event, section, pipe] {
            CloseHandle(handle);
        }
    }
}
/// Role `l`: compare the access before and after giving up the first token.
unsafe fn locked(parent: u32) {
    unsafe {
        let mut path = [0u16; 512];
        GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 512);
        let open = || CreateFileW(path.as_ptr(), 0x8000_0000, 1, null(), 3, 0, null_mut());
        let file = open();
        check!(file != INVALID, LOCKDOWN);
        CloseHandle(file);
        let adjust = token(0x80);
        check!(set_level(adjust, 0) != 0, LOCKDOWN);
        CloseHandle(adjust);
        check!(RevertToSelf() != 0, LOCKDOWN);
        SetLastError(0);
        check!(
            open() == INVALID && GetLastError() == ACCESS_DENIED,
            LOCKDOWN
        );
        // The default access lists of the parent's objects do not admit it.
        for pid in [parent, GetCurrentProcessId()] {
            for access in [0x1000, 1, 0x10_0000] {
                check!(
                    refused(OpenProcess(access, 0, pid) as usize, ACCESS_DENIED),
                    LOCKDOWN
                );
            }
        }
        check!(
            refused(
                OpenEventW(
                    0x10_0000,
                    0,
                    named(b"Local\\deados-event-", parent).as_ptr()
                ) as usize,
                ACCESS_DENIED
            ),
            LOCKDOWN
        );
        check!(
            refused(
                OpenFileMappingW(4, 0, named(b"Local\\deados-section-", parent).as_ptr()) as usize,
                ACCESS_DENIED
            ),
            LOCKDOWN
        );
        SetLastError(0);
        let pipe = named(b"\\\\.\\pipe\\deados-pipe-", parent);
        check!(
            CreateFileW(pipe.as_ptr(), 0x8000_0000, 0, null(), 3, 0, null_mut()) == INVALID
                && GetLastError() == ACCESS_DENIED,
            LOCKDOWN
        );
        check!(refused(token(8) as usize, ACCESS_DENIED), LOCKDOWN);
        check!(
            refused(
                CreateEventW(
                    null(),
                    1,
                    0,
                    named(b"Local\\deados-locked-", GetCurrentProcessId()).as_ptr()
                ) as usize,
                ACCESS_DENIED
            ),
            LOCKDOWN
        );
        // An API set contract is no file that the token could refuse.
        check!(
            LoadLibraryW(wide::<16>(b"version.dll").as_ptr()).is_null(),
            LOCKDOWN
        );
        let contract = LoadLibraryW(wide::<40>(b"api-ms-win-core-realtime-l1-1-1.dll").as_ptr());
        check!(
            !contract.is_null()
                && !GetProcAddress(contract, c"QueryInterruptTimePrecise".as_ptr().cast())
                    .is_null(),
            LOCKDOWN
        );
        // Private objects, memory and its own pseudo handles remain usable.
        let event = CreateEventW(null(), 1, 0, null());
        check!(
            SetEvent(event) != 0 && WaitForSingleObject(event, 0) == 0,
            LOCKDOWN
        );
        check!(
            !VirtualAlloc(null(), 0x1000, 0x3000, 0x40).is_null(),
            LOCKDOWN
        );
        let mut own = null_mut();
        check!(
            DuplicateHandle(OWN, OWN, OWN, &mut own, 0x1000, 0, 0) != 0
                && GetProcessId(own) == GetCurrentProcessId(),
            LOCKDOWN
        );
        let mut thread = null_mut();
        check!(
            DuplicateHandle(OWN, OWN_THREAD, OWN, &mut thread, 0, 0, 2) != 0
                && GetCurrentThreadId() != 0,
            LOCKDOWN
        );
    }
}

/// The role and the parent's process ID, when this is a child.
unsafe fn role() -> Option<(u8, u32)> {
    unsafe {
        let line = GetCommandLineW();
        if [b'p', b'r', b'o', b'b', b'e', b' ']
            .iter()
            .enumerate()
            .any(|(i, c)| *line.add(i) != u16::from(*c))
        {
            return None;
        }
        let parent = (8..16).fold(0, |value, i| {
            let digit = *line.add(i) as u32;
            value << 4 | if digit >= 97 { digit - 87 } else { digit - 48 }
        });
        Some((*line.add(6) as u8, parent))
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        match role() {
            Some((b'i', parent)) => lowered(parent),
            Some((b'g', _)) => signers(),
            Some((b's', _)) => strict(),
            Some((b'd', _)) => dynamic_code(),
            Some((b'l', parent)) => locked(parent),
            Some(_) => {}
            None => {
                if let Some(child) = launch(b'z', SUSPENDED, null_mut()) {
                    memory(&child);
                    image(&child);
                    opens(&child);
                    duplicates(&child);
                    thread_token(&child);
                    stop(&child);
                }
                #[cfg(target_arch = "x86_64")]
                stubs();
                job_port();
                job_capacity();
                integrity();
                handles();
                run(b'g', SIGNERS);
                run(b's', STRICT);
                run(b'd', DYNAMIC_CODE);
                lockdown();
            }
        }
        ExitProcess(FAILED.load(Acquire))
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(1 << 30) }
}
