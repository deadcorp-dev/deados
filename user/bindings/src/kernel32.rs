//! kernel32.dll.
use core::ffi::c_void;

use crate::{
    FileTime, FindData, Handle, MemoryBasicInformation, MemoryStatus, PerformanceInformation,
    ProcessEntry, ProcessInformation, ProcessMemory, StartupInfo, SystemTime,
};

/// LPPROGRESS_ROUTINE. LARGE_INTEGER values are passed by value.
pub type CopyProgressRoutine = unsafe extern "system" fn(
    i64, i64, i64, i64, u32, u32, Handle, Handle, *mut c_void,
) -> u32;
pub const COPY_FILE_FAIL_IF_EXISTS: u32 = 1;
pub const CALLBACK_CHUNK_FINISHED: u32 = 0;
pub const CALLBACK_STREAM_SWITCH: u32 = 1;
pub const PROGRESS_CONTINUE: u32 = 0;
pub const PROGRESS_CANCEL: u32 = 1;
pub const PROGRESS_STOP: u32 = 2;
pub const PROGRESS_QUIET: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct SystemPowerStatus {
    pub line: u8,
    pub battery: u8,
    pub percent: u8,
    pub saver: u8,
    pub remaining: u32,
    pub full: u32,
}
const _: () = {
    assert!(size_of::<SystemPowerStatus>() == 12);
    assert!(align_of::<SystemPowerStatus>() == 4);
    assert!(core::mem::offset_of!(SystemPowerStatus, remaining) == 4);
    assert!(core::mem::offset_of!(SystemPowerStatus, full) == 8);
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SecurityAttributes {
    pub length: u32,
    pub descriptor: *mut c_void,
    pub inherit: i32,
}
const _: () = {
    assert!(size_of::<SecurityAttributes>() == 3 * size_of::<usize>());
    assert!(core::mem::offset_of!(SecurityAttributes, descriptor) == size_of::<usize>());
    assert!(core::mem::offset_of!(SecurityAttributes, inherit) == 2 * size_of::<usize>());
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CpInfo {
    pub max_char_size: u32,
    pub default_char: [u8; 2],
    pub lead_byte: [u8; 12],
}
const _: () = {
    assert!(size_of::<CpInfo>() == 20);
    assert!(core::mem::offset_of!(CpInfo, default_char) == 4);
    assert!(core::mem::offset_of!(CpInfo, lead_byte) == 6);
};
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ByHandleFileInformation {
    pub attributes: u32,
    pub created: FileTime,
    pub accessed: FileTime,
    pub written: FileTime,
    pub serial: u32,
    pub size_high: u32,
    pub size_low: u32,
    pub links: u32,
    pub index_high: u32,
    pub index_low: u32,
}
const _: () = {
    assert!(size_of::<ByHandleFileInformation>() == 52);
    assert!(core::mem::offset_of!(ByHandleFileInformation, created) == 4);
    assert!(core::mem::offset_of!(ByHandleFileInformation, serial) == 28);
    assert!(core::mem::offset_of!(ByHandleFileInformation, index_low) == 48);
};
#[repr(C)]
pub struct InitOnce {
    pub ptr: usize,
}
pub type InitCallback =
    unsafe extern "system" fn(*mut InitOnce, *mut c_void, *mut *mut c_void) -> i32;
#[repr(C)]
pub struct ConditionVariable {
    pub ptr: usize,
}
#[repr(C)]
#[cfg_attr(target_pointer_width = "64", repr(align(16)))]
pub struct SListEntry {
    pub next: *mut SListEntry,
}
const _: () = {
    assert!(size_of::<InitOnce>() == size_of::<usize>());
    assert!(size_of::<ConditionVariable>() == size_of::<usize>());
    assert!(core::mem::offset_of!(SListEntry, next) == 0);
    assert!(
        size_of::<SListEntry>()
            == if cfg!(target_pointer_width = "64") {
                16
            } else {
                4
            }
    );
};
pub type PoolCallback = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void);
pub type PoolWaitCallback = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void, u32);
/// PROCESS_HEAP_ENTRY. The region and movable-block records share storage.
#[repr(C)]
pub struct ProcessHeapEntry {
    pub data: *mut c_void,
    pub bytes: u32,
    pub overhead: u8,
    pub region_index: u8,
    pub flags: u16,
    pub details: HeapEntryDetails,
}
#[repr(C)]
pub union HeapEntryDetails {
    pub region: HeapRegion,
    pub block: HeapEntryBlock,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HeapRegion {
    pub committed: u32,
    pub uncommitted: u32,
    pub first: *mut c_void,
    pub last: *mut c_void,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HeapEntryBlock {
    pub memory: Handle,
    pub reserved: [u32; 3],
}
const _: () = {
    let word = size_of::<usize>();
    assert!(size_of::<ProcessHeapEntry>() == 16 + 3 * word);
    assert!(align_of::<ProcessHeapEntry>() == word);
    assert!(core::mem::offset_of!(ProcessHeapEntry, flags) == word + 6);
    assert!(core::mem::offset_of!(ProcessHeapEntry, details) == word + 8);
    assert!(core::mem::offset_of!(HeapRegion, first) == 8);
};
/// INPUT_RECORD and its KEY_EVENT_RECORD view (wincontypes.h).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct InputRecord {
    pub kind: u16,
    pub event: InputEvent,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub union InputEvent {
    pub key: KeyEventRecord,
    pub raw: [u32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct KeyEventRecord {
    pub down: i32,
    pub repeat: u16,
    pub virtual_key: u16,
    pub scan: u16,
    pub character: u16,
    pub control_state: u32,
}
const _: () = {
    assert!(size_of::<InputRecord>() == 20);
    assert!(align_of::<InputRecord>() == 4);
    assert!(core::mem::offset_of!(InputRecord, event) == 4);
    assert!(size_of::<KeyEventRecord>() == 16);
    assert!(core::mem::offset_of!(KeyEventRecord, character) == 10);
    assert!(core::mem::offset_of!(KeyEventRecord, control_state) == 12);
};
/// OVERLAPPED with the file-offset view of the union.
#[repr(C)]
#[derive(Default)]
pub struct Overlapped {
    pub internal: usize,
    pub internal_high: usize,
    pub offset: u32,
    pub offset_high: u32,
    pub event: Handle,
}
const _: () = {
    let word = size_of::<usize>();
    assert!(size_of::<Overlapped>() == 3 * word + 8);
    assert!(core::mem::offset_of!(Overlapped, offset) == 2 * word);
    assert!(core::mem::offset_of!(Overlapped, event) == 2 * word + 8);
};
#[cfg_attr(target_arch = "x86", link(name = "kernel32", kind = "raw-dylib", import_name_type = "undecorated"))]
#[cfg_attr(not(target_arch = "x86"), link(name = "kernel32", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn CompareStringEx(
        name: *const u16,
        flags: u32,
        left: *const u16,
        left_count: i32,
        right: *const u16,
        right_count: i32,
        version: *const c_void,
        reserved: *mut c_void,
        parameter: isize,
    ) -> i32;
    pub fn GetLocaleInfoEx(name: *const u16, kind: u32, buffer: *mut u16, capacity: i32) -> i32;
    pub fn LCMapStringEx(
        name: *const u16,
        flags: u32,
        source: *const u16,
        count: i32,
        target: *mut u16,
        capacity: i32,
        version: *const c_void,
        reserved: *mut c_void,
        parameter: isize,
    ) -> i32;
    pub fn LCMapStringW(
        locale: u32,
        flags: u32,
        source: *const u16,
        count: i32,
        target: *mut u16,
        capacity: i32,
    ) -> i32;
    pub fn GetCPInfo(page: u32, info: *mut CpInfo) -> i32;
    pub fn IsValidCodePage(page: u32) -> i32;
    pub fn GetOEMCP() -> u32;
    pub fn GetConsoleCP() -> u32;
    pub fn IsValidLocale(locale: u32, flags: u32) -> i32;
    pub fn EnumSystemLocalesW(
        callback: Option<unsafe extern "system" fn(*mut u16) -> i32>,
        flags: u32,
    ) -> i32;
    pub fn GetUserDefaultLCID() -> u32;
    pub fn GetCommandLineA() -> *mut u8;
    pub fn AreFileApisANSI() -> i32;
    pub fn FindFirstFileExW(
        pattern: *const u16,
        level: u32,
        data: *mut c_void,
        search: u32,
        filter: *const c_void,
        flags: u32,
    ) -> Handle;
    pub fn CompareFileTime(first: *const FileTime, second: *const FileTime) -> i32;
    pub fn GetFileTime(
        file: Handle,
        created: *mut FileTime,
        accessed: *mut FileTime,
        written: *mut FileTime,
    ) -> i32;
    pub fn GetFileType(file: Handle) -> u32;
    pub fn GetFileInformationByHandle(file: Handle, info: *mut ByHandleFileInformation) -> i32;
    pub fn GetFileInformationByHandleEx(
        file: Handle,
        class: u32,
        data: *mut c_void,
        bytes: u32,
    ) -> i32;
    pub fn SetFileInformationByHandle(
        file: Handle,
        class: u32,
        data: *const c_void,
        bytes: u32,
    ) -> i32;
    pub fn SetFileTime(
        file: Handle,
        creation: *const FileTime,
        access: *const FileTime,
        write: *const FileTime,
    ) -> i32;
    pub fn GetDiskFreeSpaceW(
        root: *const u16,
        sectors: *mut u32,
        bytes: *mut u32,
        free: *mut u32,
        total: *mut u32,
    ) -> i32;
    pub fn GetDiskFreeSpaceExW(
        directory: *const u16,
        available: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
    pub fn CreateEventExW(
        attributes: *const c_void,
        name: *const u16,
        flags: u32,
        access: u32,
    ) -> Handle;
    pub fn CreateSemaphoreExW(
        attributes: *const c_void,
        initial: i32,
        maximum: i32,
        name: *const u16,
        flags: u32,
        access: u32,
    ) -> Handle;
    pub fn InitOnceExecuteOnce(
        once: *mut InitOnce,
        callback: Option<InitCallback>,
        parameter: *mut c_void,
        context: *mut *mut c_void,
    ) -> i32;
    pub fn SleepConditionVariableSRW(
        condition: *mut ConditionVariable,
        lock: *mut crate::SrwLock,
        timeout: u32,
        flags: u32,
    ) -> i32;
    pub fn WakeAllConditionVariable(condition: *mut ConditionVariable);
    pub fn WakeConditionVariable(condition: *mut ConditionVariable);
    pub fn InterlockedPushEntrySList(
        head: *mut crate::SListHeader,
        entry: *mut SListEntry,
    ) -> *mut SListEntry;
    pub fn InterlockedFlushSList(head: *mut crate::SListHeader) -> *mut SListEntry;
    pub fn SwitchToThread() -> i32;
    pub fn FlushProcessWriteBuffers();
    pub fn CreateThreadpoolWork(
        callback: Option<PoolCallback>,
        context: *mut c_void,
        environment: *const c_void,
    ) -> *mut c_void;
    pub fn CreateThreadpoolWait(
        callback: Option<PoolWaitCallback>,
        context: *mut c_void,
        environment: *const c_void,
    ) -> *mut c_void;
    pub fn CreateThreadpoolTimer(
        callback: Option<PoolCallback>,
        context: *mut c_void,
        environment: *const c_void,
    ) -> *mut c_void;
    pub fn SubmitThreadpoolWork(work: *mut c_void);
    pub fn SetThreadpoolWait(wait: *mut c_void, handle: Handle, timeout: *const FileTime);
    pub fn SetThreadpoolTimer(timer: *mut c_void, due: *const FileTime, period: u32, window: u32);
    pub fn CloseThreadpoolWork(work: *mut c_void);
    pub fn CloseThreadpoolWait(wait: *mut c_void);
    pub fn CloseThreadpoolTimer(timer: *mut c_void);
    pub fn WaitForThreadpoolWaitCallbacks(wait: *mut c_void, cancel: i32);
    pub fn WaitForThreadpoolWorkCallbacks(work: *mut c_void, cancel: i32);
    pub fn WaitForThreadpoolTimerCallbacks(timer: *mut c_void, cancel: i32);
    pub fn FreeLibraryWhenCallbackReturns(instance: *mut c_void, module: Handle);
    pub fn GetModuleHandleExW(flags: u32, name: *const u16, result: *mut Handle) -> i32;
    pub fn FreeLibraryAndExitThread(module: Handle, code: u32) -> !;
    pub fn EncodePointer(value: *mut c_void) -> *mut c_void;
    pub fn DecodePointer(value: *mut c_void) -> *mut c_void;
    pub fn RtlCaptureStackBackTrace(
        skip: u32,
        count: u32,
        frames: *mut *mut c_void,
        hash: *mut u32,
    ) -> u16;
    pub fn CreateHardLinkW(link: *const u16, target: *const u16, security: *mut c_void) -> i32;
    pub fn CreateSymbolicLinkW(link: *const u16, target: *const u16, flags: u32) -> u8;
    pub fn FormatMessageA(
        flags: u32,
        source: *const c_void,
        id: u32,
        language: u32,
        buffer: *mut u8,
        size: u32,
        args: *const *const u8,
    ) -> u32;
    pub fn FormatMessageW(
        flags: u32,
        source: *const c_void,
        id: u32,
        language: u32,
        buffer: *mut u16,
        size: u32,
        args: *const *const u8,
    ) -> u32;
    pub fn FlsAlloc(callback: Option<unsafe extern "system" fn(*mut c_void)>) -> u32;
    pub fn FlsFree(index: u32) -> i32;
    pub fn FlsGetValue(index: u32) -> *mut c_void;
    pub fn FlsSetValue(index: u32, value: *mut c_void) -> i32;
    pub fn ConvertThreadToFiberEx(data: *mut c_void, flags: u32) -> *mut c_void;
    pub fn ConvertFiberToThread() -> i32;
    pub fn CreateFiberEx(
        commit: usize, reserve: usize, flags: u32,
        start: unsafe extern "system" fn(*mut c_void), data: *mut c_void,
    ) -> *mut c_void;
    pub fn SwitchToFiber(fiber: *mut c_void);
    pub fn DeleteFiber(fiber: *mut c_void);
    pub fn IsThreadAFiber() -> i32;
    pub fn HeapQueryInformation(
        heap: Handle,
        class: u32,
        information: *mut c_void,
        length: usize,
        returned: *mut usize,
    ) -> i32;
    pub fn HeapCompact(heap: Handle, flags: u32) -> usize;
    pub fn HeapWalk(heap: Handle, entry: *mut crate::ProcessHeapEntry) -> i32;
    pub fn HeapValidate(heap: Handle, flags: u32, block: *const c_void) -> i32;
    pub fn RtlUnwind(
        target: *mut c_void,
        ip: *mut c_void,
        record: *mut crate::ExceptionRecord,
        value: *mut c_void,
    );
    pub fn SetLocalTime(input: *const crate::SystemTime) -> i32;
    pub fn SystemTimeToTzSpecificLocalTime(
        zone: *const crate::TimeZoneInformation,
        input: *const crate::SystemTime,
        output: *mut crate::SystemTime,
    ) -> i32;
    pub fn TzSpecificLocalTimeToSystemTime(
        zone: *const crate::TimeZoneInformation,
        input: *const crate::SystemTime,
        output: *mut crate::SystemTime,
    ) -> i32;
    pub fn Beep(frequency: u32, duration: u32) -> i32;
    pub fn GetNumberOfConsoleInputEvents(handle: Handle, count: *mut u32) -> i32;
    pub fn PeekConsoleInputA(
        handle: Handle,
        buffer: *mut crate::InputRecord,
        length: u32,
        read: *mut u32,
    ) -> i32;
    pub fn ReadConsoleInputW(
        handle: Handle,
        buffer: *mut crate::InputRecord,
        length: u32,
        read: *mut u32,
    ) -> i32;
    pub fn WriteConsoleInputW(
        handle: Handle,
        buffer: *const crate::InputRecord,
        length: u32,
        written: *mut u32,
    ) -> i32;
    pub fn CreatePipe(
        reader: *mut Handle,
        writer: *mut Handle,
        security: *const c_void,
        size: u32,
    ) -> i32;
    pub fn PeekNamedPipe(
        handle: Handle,
        buffer: *mut c_void,
        size: u32,
        read: *mut u32,
        available: *mut u32,
        remaining: *mut u32,
    ) -> i32;
    pub fn LockFileEx(
        handle: Handle,
        flags: u32,
        reserved: u32,
        low: u32,
        high: u32,
        overlapped: *mut crate::Overlapped,
    ) -> i32;
    pub fn UnlockFileEx(
        handle: Handle,
        reserved: u32,
        low: u32,
        high: u32,
        overlapped: *mut crate::Overlapped,
    ) -> i32;
    pub fn SleepConditionVariableCS(
        condition: *mut crate::ConditionVariable,
        section: *mut crate::CriticalSection,
        timeout: u32,
    ) -> i32;
    pub fn InitializeConditionVariable(condition: *mut crate::ConditionVariable);
    pub fn GetTempPath2W(capacity: u32, output: *mut u16) -> u32;
    pub fn GetSystemTimePreciseAsFileTime(output: *mut FileTime);
    pub fn OutputDebugStringA(text: *const u8);
    pub fn OutputDebugStringW(text: *const u16);
    pub fn IsDebuggerPresent() -> i32;
    pub fn GetVersion() -> u32;
    pub fn GetVersionExA(information: *mut crate::OsVersionInfoA) -> i32;
    pub fn GetVersionExW(information: *mut crate::OsVersionInfo) -> i32;
    pub fn VerifyVersionInfoA(
        information: *const crate::OsVersionInfoExA,
        type_mask: u32,
        condition_mask: u64,
    ) -> i32;
    pub fn VerifyVersionInfoW(
        information: *const crate::OsVersionInfoEx,
        type_mask: u32,
        condition_mask: u64,
    ) -> i32;
    pub fn VerSetConditionMask(condition_mask: u64, type_mask: u32, condition: u8) -> u64;
    pub fn DuplicateHandle(
        source_process: Handle,
        source: Handle,
        target_process: Handle,
        output: *mut Handle,
        desired_access: u32,
        inherit: i32,
        options: u32,
    ) -> i32;
    pub fn GetHandleInformation(handle: Handle, flags: *mut u32) -> i32;
    pub fn GetPrivateProfileIntA(
        section: *const u8,
        key: *const u8,
        default: i32,
        file: *const u8,
    ) -> u32;
    pub fn GetPrivateProfileIntW(
        section: *const u16,
        key: *const u16,
        default: i32,
        file: *const u16,
    ) -> u32;
    pub fn GetPrivateProfileStringA(
        section: *const u8,
        key: *const u8,
        default: *const u8,
        output: *mut u8,
        size: u32,
        file: *const u8,
    ) -> u32;
    pub fn GetPrivateProfileStringW(
        section: *const u16,
        key: *const u16,
        default: *const u16,
        output: *mut u16,
        size: u32,
        file: *const u16,
    ) -> u32;
    pub fn GetPrivateProfileStructA(
        section: *const u8,
        key: *const u8,
        data: *mut c_void,
        size: u32,
        file: *const u8,
    ) -> i32;
    pub fn GetPrivateProfileStructW(
        section: *const u16,
        key: *const u16,
        data: *mut c_void,
        size: u32,
        file: *const u16,
    ) -> i32;
    pub fn WritePrivateProfileSectionA(section: *const u8, entries: *const u8, file: *const u8) -> i32;
    pub fn WritePrivateProfileSectionW(
        section: *const u16,
        entries: *const u16,
        file: *const u16,
    ) -> i32;
    pub fn WritePrivateProfileStringA(
        section: *const u8,
        key: *const u8,
        value: *const u8,
        file: *const u8,
    ) -> i32;
    pub fn WritePrivateProfileStringW(
        section: *const u16,
        key: *const u16,
        value: *const u16,
        file: *const u16,
    ) -> i32;
    pub fn WritePrivateProfileStructA(
        section: *const u8,
        key: *const u8,
        data: *const c_void,
        size: u32,
        file: *const u8,
    ) -> i32;
    pub fn WritePrivateProfileStructW(
        section: *const u16,
        key: *const u16,
        data: *const c_void,
        size: u32,
        file: *const u16,
    ) -> i32;
    pub fn SetUnhandledExceptionFilter(
        filter: Option<crate::ExceptionFilter>,
    ) -> Option<crate::ExceptionFilter>;
    pub fn UnhandledExceptionFilter(exception: *mut crate::ExceptionPointers) -> i32;
    pub fn RaiseException(code: u32, flags: u32, count: u32, arguments: *const usize);
    pub fn GetErrorMode() -> u32;
    pub fn SetErrorMode(mode: u32) -> u32;
    pub fn GetThreadErrorMode() -> u32;
    pub fn SetThreadErrorMode(mode: u32, old: *mut u32) -> i32;
    pub fn GetCurrentProcess() -> Handle;
    pub fn GetStartupInfoW(output: *mut StartupInfo);
    pub fn Sleep(milliseconds: u32);
    pub fn FindResourceW(module: Handle, name: *const u16, kind: *const u16) -> Handle;
    pub fn FindResourceExW(
        module: Handle,
        kind: *const u16,
        name: *const u16,
        language: u16,
    ) -> Handle;
    pub fn LoadResource(module: Handle, resource: Handle) -> Handle;
    pub fn LockResource(resource: Handle) -> *const c_void;
    pub fn FreeResource(resource: Handle) -> i32;
    pub fn SizeofResource(module: Handle, resource: Handle) -> u32;
    pub fn GetModuleHandleW(name: *const u16) -> Handle;
    pub fn ExitProcess(code: u32) -> !;
    pub fn CreateThread(
        attributes: *const c_void,
        stack_bytes: usize,
        entry: Option<unsafe extern "system" fn(*mut c_void) -> u32>,
        parameter: *mut c_void,
        flags: u32,
        tid: *mut u32,
    ) -> Handle;
    pub fn ExitThread(code: u32) -> !;
    pub fn GetCurrentThread() -> Handle;
    pub fn GetExitCodeThread(thread: Handle, output: *mut u32) -> i32;
    pub fn SuspendThread(thread: Handle) -> u32;
    pub fn ResumeThread(thread: Handle) -> u32;
    pub fn GetPriorityClass(process: Handle) -> u32;
    pub fn SetPriorityClass(process: Handle, class: u32) -> i32;
    pub fn GetThreadPriority(thread: Handle) -> i32;
    pub fn SetThreadPriority(thread: Handle, priority: i32) -> i32;
    pub fn TlsAlloc() -> u32;
    pub fn TlsFree(index: u32) -> i32;
    pub fn TlsGetValue(index: u32) -> *mut c_void;
    pub fn TlsSetValue(index: u32, value: *mut c_void) -> i32;
    pub fn GetLocalTime(time: *mut SystemTime);
    pub fn GetSystemPowerStatus(status: *mut SystemPowerStatus) -> i32;
    pub fn GetSystemTime(time: *mut SystemTime);
    pub fn GetSystemTimeAsFileTime(time: *mut FileTime);
    pub fn FileTimeToSystemTime(input: *const FileTime, output: *mut SystemTime) -> i32;
    pub fn SystemTimeToFileTime(input: *const SystemTime, output: *mut FileTime) -> i32;
    pub fn FileTimeToLocalFileTime(input: *const FileTime, output: *mut FileTime) -> i32;
    pub fn QueryPerformanceCounter(value: *mut i64) -> i32;
    pub fn QueryPerformanceFrequency(value: *mut i64) -> i32;
    pub fn GetTickCount() -> u32;
    pub fn GetDynamicTimeZoneInformation(output: *mut crate::DynamicTimeZoneInformation) -> u32;
    pub fn GetTimeZoneInformation(output: *mut crate::TimeZoneInformation) -> u32;
    pub fn GetDateFormatW(
        locale: u32,
        flags: u32,
        date: *const SystemTime,
        format: *const u16,
        output: *mut u16,
        count: i32,
    ) -> i32;
    pub fn GetTimeFormatW(
        locale: u32,
        flags: u32,
        time: *const SystemTime,
        format: *const u16,
        output: *mut u16,
        count: i32,
    ) -> i32;
    pub fn CreateProcessA(
        application: *const u8,
        command_line: *mut u8,
        process_attributes: *const c_void,
        thread_attributes: *const c_void,
        inherit_handles: i32,
        flags: u32,
        environment: *const c_void,
        directory: *const u8,
        startup: *const crate::StartupInfoA,
        information: *mut ProcessInformation,
    ) -> i32;
    pub fn CreateProcessW(
        application: *const u16,
        command_line: *mut u16,
        process_attributes: *const c_void,
        thread_attributes: *const c_void,
        inherit_handles: i32,
        flags: u32,
        environment: *const c_void,
        directory: *const u16,
        startup: *const StartupInfo,
        information: *mut ProcessInformation,
    ) -> i32;
    pub fn CloseHandle(handle: Handle) -> i32;
    pub fn GetCommandLineW() -> *const u16;
    pub fn GetLastError() -> u32;
    pub fn SetLastError(error: u32);
    pub fn GetProcessHeap() -> Handle;
    pub fn VirtualAlloc(
        address: *mut c_void,
        bytes: usize,
        allocation_type: u32,
        protection: u32,
    ) -> *mut c_void;
    pub fn VirtualFree(address: *mut c_void, bytes: usize, free_type: u32) -> i32;
    pub fn CreateFileMappingW(
        file: Handle,
        attributes: *const c_void,
        protect: u32,
        size_high: u32,
        size_low: u32,
        name: *const u16,
    ) -> Handle;
    pub fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> Handle;
    pub fn MapViewOfFile(
        mapping: Handle,
        access: u32,
        offset_high: u32,
        offset_low: u32,
        bytes: usize,
    ) -> *mut c_void;
    pub fn MapViewOfFileEx(
        mapping: Handle,
        access: u32,
        offset_high: u32,
        offset_low: u32,
        bytes: usize,
        base: *mut c_void,
    ) -> *mut c_void;
    pub fn UnmapViewOfFile(base: *const c_void) -> i32;
    pub fn FlushViewOfFile(base: *const c_void, bytes: usize) -> i32;
    pub fn VirtualProtect(
        address: *mut c_void,
        bytes: usize,
        protection: u32,
        old: *mut u32,
    ) -> i32;
    pub fn VirtualProtectEx(
        process: Handle,
        address: *mut c_void,
        bytes: usize,
        protection: u32,
        old: *mut u32,
    ) -> i32;
    pub fn VirtualQuery(
        address: *const c_void,
        information: *mut MemoryBasicInformation,
        length: usize,
    ) -> usize;
    pub fn VirtualQueryEx(
        process: Handle,
        address: *const c_void,
        information: *mut MemoryBasicInformation,
        length: usize,
    ) -> usize;
    pub fn HeapAlloc(heap: Handle, flags: u32, bytes: usize) -> *mut c_void;
    pub fn HeapReAlloc(heap: Handle, flags: u32, address: *mut c_void, bytes: usize) -> *mut c_void;
    pub fn HeapFree(heap: Handle, flags: u32, address: *mut c_void) -> i32;
    pub fn LoadLibraryA(name: *const u8) -> Handle;
    pub fn LoadLibraryExA(name: *const u8, file: Handle, flags: u32) -> Handle;
    pub fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
    pub fn SetDllDirectoryW(path: *const u16) -> i32;
    pub fn GetProcAddress(module: Handle, symbol: *const u8) -> *const c_void;
    pub fn FreeLibrary(module: Handle) -> i32;
    pub fn ExpandEnvironmentStringsA(source: *const u8, dest: *mut u8, size: u32) -> u32;
    pub fn ExpandEnvironmentStringsW(source: *const u16, dest: *mut u16, size: u32) -> u32;
    pub fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
    pub fn GetFileAttributesW(path: *const u16) -> u32;
    pub fn GetFileAttributesA(path: *const u8) -> u32;
    pub fn GetTempFileNameW(
        directory: *const u16,
        prefix: *const u16,
        unique: u32,
        output: *mut u16,
    ) -> u32;
    pub fn GetTempPathW(capacity: u32, output: *mut u16) -> u32;
    pub fn GetFullPathNameW(
        name: *const u16,
        capacity: u32,
        output: *mut u16,
        file_part: *mut *mut u16,
    ) -> u32;
    pub fn MulDiv(number: i32, numerator: i32, denominator: i32) -> i32;
    pub fn GetShortPathNameA(path: *const u8, buffer: *mut u8, capacity: u32) -> u32;
    pub fn GetShortPathNameW(path: *const u16, buffer: *mut u16, capacity: u32) -> u32;
    pub fn GetLongPathNameA(path: *const u8, buffer: *mut u8, capacity: u32) -> u32;
    pub fn GetLongPathNameW(path: *const u16, buffer: *mut u16, capacity: u32) -> u32;
    pub fn GetLogicalDrives() -> u32;
    pub fn GetLogicalDriveStringsW(count: u32, buffer: *mut u16) -> u32;
    pub fn GetDriveTypeW(root: *const u16) -> u32;
    pub fn GetVolumeInformationW(
        root: *const u16,
        label: *mut u16,
        label_size: u32,
        serial: *mut u32,
        maximum: *mut u32,
        flags: *mut u32,
        filesystem: *mut u16,
        filesystem_size: u32,
    ) -> i32;
    pub fn CreateFileW(
        path: *const u16,
        access: u32,
        sharing: u32,
        security: *const c_void,
        disposition: u32,
        attributes: u32,
        template: Handle,
    ) -> Handle;
    pub fn CreateFileA(
        path: *const u8,
        access: u32,
        sharing: u32,
        security: *const c_void,
        disposition: u32,
        attributes: u32,
        template: Handle,
    ) -> Handle;
    pub fn ReadFile(
        file: Handle,
        data: *mut c_void,
        length: u32,
        read: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    pub fn WriteFile(
        file: Handle,
        data: *const c_void,
        length: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    pub fn GetFileSizeEx(file: Handle, size: *mut i64) -> i32;
    pub fn GetFileSize(file: Handle, high: *mut u32) -> u32;
    pub fn FlushFileBuffers(file: Handle) -> i32;
    pub fn MoveFileW(from: *const u16, to: *const u16) -> i32;
    pub fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    pub fn ReplaceFileW(
        replaced: *const u16,
        replacement: *const u16,
        backup: *const u16,
        flags: u32,
        exclude: *mut c_void,
        reserved: *mut c_void,
    ) -> i32;
    pub fn DeleteFileW(path: *const u16) -> i32;
    pub fn GetCurrentProcessId() -> u32;
    pub fn GetCurrentThreadId() -> u32;
    pub fn GetTickCount64() -> u64;
    pub fn CreateDirectoryW(path: *const u16, security: *const c_void) -> i32;
    pub fn GetEnvironmentVariableW(name: *const u16, value: *mut u16, size: u32) -> u32;
    pub fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32;
    pub fn GetEnvironmentStringsW() -> *mut u16;
    pub fn FreeEnvironmentStringsW(block: *mut u16) -> i32;
    pub fn GetStdHandle(kind: u32) -> Handle;
    pub fn SetStdHandle(kind: u32, handle: Handle) -> i32;
    pub fn HeapSetInformation(
        heap: Handle,
        class: u32,
        information: *const c_void,
        length: usize,
    ) -> i32;
    pub fn GetConsoleMode(console: Handle, mode: *mut u32) -> i32;
    pub fn AllocConsole() -> i32;
    pub fn FreeConsole() -> i32;
    pub fn GetConsoleWindow() -> Handle;
    pub fn GetConsoleProcessList(ids: *mut u32, capacity: u32) -> u32;
    pub fn SetConsoleMode(console: Handle, mode: u32) -> i32;
    pub fn ReadConsoleA(
        handle: Handle, data: *mut u8, count: u32, read: *mut u32, control: *const c_void,
    ) -> i32;
    pub fn ReadConsoleW(
        console: Handle,
        data: *mut u16,
        length: u32,
        read: *mut u32,
        input_control: *mut c_void,
    ) -> i32;
    pub fn GetConsoleOutputCP() -> u32;
    pub fn ReadConsoleOutputCharacterW(
        console: Handle,
        data: *mut u16,
        length: u32,
        position: crate::Coord,
        read: *mut u32,
    ) -> i32;
    pub fn WriteConsoleA(
        console: Handle,
        data: *const u8,
        length: u32,
        written: *mut u32,
        reserved: *mut c_void,
    ) -> i32;
    pub fn WriteConsoleW(
        console: Handle,
        data: *const u16,
        length: u32,
        written: *mut u32,
        reserved: *mut c_void,
    ) -> i32;
    pub fn SetConsoleTitleW(title: *const u16) -> i32;
    pub fn SetConsoleTextAttribute(console: Handle, attribute: u16) -> i32;
    pub fn GetConsoleScreenBufferInfo(console: Handle, information: *mut c_void) -> i32;
    pub fn SetConsoleCursorPosition(console: Handle, position: u32) -> i32;
    pub fn FillConsoleOutputCharacterW(
        console: Handle,
        character: u16,
        length: u32,
        position: u32,
        written: *mut u32,
    ) -> i32;
    pub fn FillConsoleOutputAttribute(
        console: Handle,
        attribute: u16,
        length: u32,
        position: u32,
        written: *mut u32,
    ) -> i32;
    pub fn GetCurrentDirectoryW(size: u32, path: *mut u16) -> u32;
    pub fn SetCurrentDirectoryW(path: *const u16) -> i32;
    pub fn SetCurrentDirectoryA(path: *const u8) -> i32;
    pub fn GetSystemDirectoryA(buffer: *mut u8, size: u32) -> u32;
    pub fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
    pub fn FindFirstFileW(pattern: *const u16, data: *mut FindData) -> Handle;
    pub fn FindNextFileW(search: Handle, data: *mut FindData) -> i32;
    pub fn FindClose(search: Handle) -> i32;
    pub fn RemoveDirectoryW(path: *const u16) -> i32;
    pub fn CopyFileExW(
        source: *const u16,
        destination: *const u16,
        progress: Option<CopyProgressRoutine>,
        context: *mut c_void,
        cancel: *const i32,
        flags: u32,
    ) -> i32;
    pub fn CopyFileW(source: *const u16, destination: *const u16, fail_if_exists: i32) -> i32;
    pub fn SetFilePointerEx(file: Handle, offset: i64, position: *mut i64, origin: u32) -> i32;
    pub fn SetFilePointer(file: Handle, low: i32, high: *mut i32, origin: u32) -> u32;
    pub fn SetEndOfFile(file: Handle) -> i32;
    pub fn SetHandleInformation(handle: Handle, mask: u32, flags: u32) -> i32;
    pub fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
    pub fn CreateEventW(
        attributes: *const c_void,
        manual: i32,
        initial: i32,
        name: *const u16,
    ) -> Handle;
    pub fn CreateEventA(
        attributes: *const c_void,
        manual: i32,
        initial: i32,
        name: *const u8,
    ) -> Handle;
    pub fn CreateMutexW(attributes: *const c_void, initial_owner: i32, name: *const u16) -> Handle;
    pub fn CreateMutexA(attributes: *const c_void, initial_owner: i32, name: *const u8) -> Handle;
    pub fn CreateSemaphoreW(
        attributes: *const c_void,
        initial: i32,
        maximum: i32,
        name: *const u16,
    ) -> Handle;
    pub fn CreateSemaphoreA(
        attributes: *const c_void,
        initial: i32,
        maximum: i32,
        name: *const u8,
    ) -> Handle;
    pub fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> Handle;
    pub fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> Handle;
    pub fn OpenSemaphoreW(access: u32, inherit: i32, name: *const u16) -> Handle;
    pub fn SetEvent(handle: Handle) -> i32;
    pub fn ResetEvent(handle: Handle) -> i32;
    pub fn ReleaseSemaphore(handle: Handle, release: i32, previous: *mut i32) -> i32;
    pub fn WaitForMultipleObjects(
        count: u32,
        handles: *const Handle,
        all: i32,
        timeout: u32,
    ) -> u32;
    pub fn InitializeCriticalSection(section: *mut crate::CriticalSection);
    pub fn InitializeCriticalSectionAndSpinCount(
        section: *mut crate::CriticalSection,
        spin: u32,
    ) -> i32;
    pub fn InitializeCriticalSectionEx(
        section: *mut crate::CriticalSection,
        spin: u32,
        flags: u32,
    ) -> i32;
    pub fn EnterCriticalSection(section: *mut crate::CriticalSection);
    pub fn TryEnterCriticalSection(section: *mut crate::CriticalSection) -> i32;
    pub fn LeaveCriticalSection(section: *mut crate::CriticalSection);
    pub fn DeleteCriticalSection(section: *mut crate::CriticalSection);
    pub fn InitializeSRWLock(lock: *mut crate::SrwLock);
    pub fn AcquireSRWLockExclusive(lock: *mut crate::SrwLock);
    pub fn AcquireSRWLockShared(lock: *mut crate::SrwLock);
    pub fn TryAcquireSRWLockExclusive(lock: *mut crate::SrwLock) -> u8;
    pub fn TryAcquireSRWLockShared(lock: *mut crate::SrwLock) -> u8;
    pub fn ReleaseSRWLockExclusive(lock: *mut crate::SrwLock);
    pub fn ReleaseSRWLockShared(lock: *mut crate::SrwLock);
    pub fn ReleaseMutex(mutex: Handle) -> i32;
    pub fn GetExitCodeProcess(process: Handle, code: *mut u32) -> i32;
    pub fn SetConsoleCtrlHandler(
        handler: Option<unsafe extern "system" fn(u32) -> i32>,
        add: i32,
    ) -> i32;
    pub fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        source: *const u8,
        bytes: i32,
        target: *mut u16,
        units: i32,
    ) -> i32;
    pub fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        source: *const u16,
        units: i32,
        target: *mut u8,
        bytes: i32,
        default_character: *const u8,
        used_default: *mut i32,
    ) -> i32;
    pub fn GetACP() -> u32;
    pub fn GetStringTypeW(info_type: u32, source: *const u16, count: i32, types: *mut u16) -> i32;
    pub fn GetStringTypeExW(
        locale: u32,
        info_type: u32,
        source: *const u16,
        count: i32,
        types: *mut u16,
    ) -> i32;
    pub fn GetStringTypeA(
        locale: u32,
        info_type: u32,
        source: *const u8,
        count: i32,
        types: *mut u16,
    ) -> i32;
    pub fn GetStringTypeExA(
        locale: u32,
        info_type: u32,
        source: *const u8,
        count: i32,
        types: *mut u16,
    ) -> i32;
    pub fn CompareStringA(
        locale: u32,
        flags: u32,
        left: *const u8,
        left_count: i32,
        right: *const u8,
        right_count: i32,
    ) -> i32;
    pub fn CompareStringW(
        locale: u32,
        flags: u32,
        left: *const u16,
        left_count: i32,
        right: *const u16,
        right_count: i32,
    ) -> i32;
    pub fn GetLocaleInfoA(locale: u32, kind: u32, buffer: *mut u8, capacity: i32) -> i32;
    pub fn GetLocaleInfoW(locale: u32, kind: u32, buffer: *mut u16, capacity: i32) -> i32;
    pub fn lstrcmpA(left: *const u8, right: *const u8) -> i32;
    pub fn lstrcmpW(left: *const u16, right: *const u16) -> i32;
    pub fn lstrcmpiA(left: *const u8, right: *const u8) -> i32;
    pub fn lstrcmpiW(left: *const u16, right: *const u16) -> i32;
    pub fn GlobalAlloc(flags: u32, bytes: usize) -> Handle;
    pub fn GlobalFree(memory: Handle) -> Handle;
    pub fn GlobalLock(memory: Handle) -> *mut c_void;
    pub fn GlobalUnlock(memory: Handle) -> i32;
    pub fn GlobalSize(memory: Handle) -> usize;
    pub fn GlobalFlags(memory: Handle) -> u32;
    pub fn GlobalHandle(memory: *const c_void) -> Handle;
    pub fn GlobalReAlloc(memory: Handle, bytes: usize, flags: u32) -> Handle;
    pub fn LocalAlloc(flags: u32, bytes: usize) -> Handle;
    pub fn LocalFree(memory: Handle) -> Handle;
    pub fn LocalLock(memory: Handle) -> *mut c_void;
    pub fn LocalUnlock(memory: Handle) -> i32;
    pub fn LocalSize(memory: Handle) -> usize;
    pub fn LocalFlags(memory: Handle) -> u32;
    pub fn LocalHandle(memory: *const c_void) -> Handle;
    pub fn LocalReAlloc(memory: Handle, bytes: usize, flags: u32) -> Handle;
    pub fn lstrlenA(string: *const u8) -> i32;
    pub fn lstrlenW(string: *const u16) -> i32;
    pub fn lstrcpyA(output: *mut u8, input: *const u8) -> *mut u8;
    pub fn lstrcpyW(output: *mut u16, input: *const u16) -> *mut u16;
    pub fn lstrcpynA(output: *mut u8, input: *const u8, capacity: i32) -> *mut u8;
    pub fn lstrcpynW(output: *mut u16, input: *const u16, capacity: i32) -> *mut u16;
    pub fn lstrcatA(output: *mut u8, input: *const u8) -> *mut u8;
    pub fn lstrcatW(output: *mut u16, input: *const u16) -> *mut u16;
    pub fn CompareStringOrdinal(
        first: *const u16,
        first_len: i32,
        second: *const u16,
        second_len: i32,
        ignore_case: i32,
    ) -> i32;
    pub fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
    pub fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    pub fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    pub fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    pub fn TerminateProcess(process: Handle, code: u32) -> i32;
    pub fn IsProcessCritical(process: Handle, critical: *mut i32) -> i32;
    pub fn GetProcessTimes(
        process: Handle,
        created: *mut FileTime,
        ended: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> i32;
    pub fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
    pub fn GetSystemInfo(info: *mut crate::SystemInfo);
    pub fn GetNativeSystemInfo(info: *mut crate::SystemInfo);
    pub fn IsProcessorFeaturePresent(feature: u32) -> i32;
    pub fn InitializeSListHead(head: *mut crate::SListHeader);
    pub fn SetThreadExecutionState(flags: u32) -> u32;
    pub fn ReadProcessMemory(
        process: Handle,
        address: *const c_void,
        buffer: *mut c_void,
        bytes: usize,
        copied: *mut usize,
    ) -> i32;
    pub fn GetActiveProcessorCount(group_number: u16) -> u32;
    pub fn GetCurrentProcessorNumber() -> u32;
    pub fn GetProcessAffinityMask(
        process: Handle,
        process_mask: *mut usize,
        system_mask: *mut usize,
    ) -> i32;
    pub fn SetProcessAffinityMask(process: Handle, mask: usize) -> i32;
    pub fn SetThreadAffinityMask(thread: Handle, mask: usize) -> usize;
    pub fn GetActiveProcessorGroupCount() -> u16;
    pub fn K32GetProcessMemoryInfo(process: Handle, info: *mut ProcessMemory, size: u32) -> i32;
    pub fn K32EmptyWorkingSet(process: Handle) -> i32;
    pub fn SetProcessWorkingSetSize(process: Handle, min: usize, max: usize) -> i32;
    pub fn GlobalMemoryStatus(status: *mut crate::LegacyMemoryStatus);
    pub fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
    pub fn K32GetPerformanceInfo(info: *mut PerformanceInformation, size: u32) -> i32;
    pub fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
    pub fn GetModuleFileNameA(module: Handle, path: *mut u8, maximum: u32) -> u32;
    pub fn GetModuleFileNameW(module: Handle, path: *mut u16, maximum: u32) -> u32;
    pub fn QueryFullProcessImageNameW(
        process: Handle,
        flags: u32,
        path: *mut u16,
        chars: *mut u32,
    ) -> i32;
}

// WaitOnAddress is exported through the Windows synchronization API-set;
// it is not a native Windows KERNEL32 export.
#[link(name = "api-ms-win-core-synch-l1-2-0", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn WaitOnAddress(
        address: *const c_void,
        compare: *const c_void,
        size: usize,
        timeout: u32,
    ) -> i32;
    pub fn WakeByAddressSingle(address: *const c_void);
    pub fn WakeByAddressAll(address: *const c_void);
}
