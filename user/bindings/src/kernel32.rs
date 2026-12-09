//! kernel32.dll.
use core::ffi::c_void;

use crate::{
    FileTime, FindData, Handle, MemoryBasicInformation, MemoryStatus, PerformanceInformation,
    ProcessEntry, ProcessInformation, ProcessMemory, StartupInfo, SystemTime,
};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn SetUnhandledExceptionFilter(
        filter: Option<crate::ExceptionFilter>,
    ) -> Option<crate::ExceptionFilter>;
    pub fn UnhandledExceptionFilter(exception: *mut crate::ExceptionPointers) -> i32;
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
    pub fn GetThreadPriority(thread: Handle) -> i32;
    pub fn SetThreadPriority(thread: Handle, priority: i32) -> i32;
    pub fn TlsAlloc() -> u32;
    pub fn TlsFree(index: u32) -> i32;
    pub fn TlsGetValue(index: u32) -> *mut c_void;
    pub fn TlsSetValue(index: u32, value: *mut c_void) -> i32;
    pub fn GetLocalTime(time: *mut SystemTime);
    pub fn GetSystemTime(time: *mut SystemTime);
    pub fn GetSystemTimeAsFileTime(time: *mut FileTime);
    pub fn FileTimeToSystemTime(input: *const FileTime, output: *mut SystemTime) -> i32;
    pub fn SystemTimeToFileTime(input: *const SystemTime, output: *mut FileTime) -> i32;
    pub fn FileTimeToLocalFileTime(input: *const FileTime, output: *mut FileTime) -> i32;
    pub fn QueryPerformanceCounter(value: *mut i64) -> i32;
    pub fn QueryPerformanceFrequency(value: *mut i64) -> i32;
    pub fn GetTickCount() -> u32;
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
    pub fn HeapFree(heap: Handle, flags: u32, address: *mut c_void) -> i32;
    pub fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
    pub fn GetProcAddress(module: Handle, symbol: *const u8) -> *const c_void;
    pub fn FreeLibrary(module: Handle) -> i32;
    pub fn ExpandEnvironmentStringsW(source: *const u16, dest: *mut u16, size: u32) -> u32;
    pub fn GetFileAttributesW(path: *const u16) -> u32;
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
    pub fn FlushFileBuffers(file: Handle) -> i32;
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
    pub fn SetConsoleMode(console: Handle, mode: u32) -> i32;
    pub fn ReadConsoleW(
        console: Handle,
        data: *mut u16,
        length: u32,
        read: *mut u32,
        input_control: *mut c_void,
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
    pub fn FindFirstFileW(pattern: *const u16, data: *mut FindData) -> Handle;
    pub fn FindNextFileW(search: Handle, data: *mut FindData) -> i32;
    pub fn FindClose(search: Handle) -> i32;
    pub fn RemoveDirectoryW(path: *const u16) -> i32;
    pub fn CopyFileW(source: *const u16, destination: *const u16, fail_if_exists: i32) -> i32;
    pub fn SetFilePointerEx(file: Handle, offset: i64, position: *mut i64, origin: u32) -> i32;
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
    pub fn GlobalLock(memory: Handle) -> *mut c_void;
    pub fn GlobalUnlock(memory: Handle) -> i32;
    pub fn GlobalSize(memory: Handle) -> usize;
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
    pub fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
    pub fn K32GetPerformanceInfo(info: *mut PerformanceInformation, size: u32) -> i32;
    pub fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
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
