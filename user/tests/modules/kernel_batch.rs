//! Paired NT 10 and DeadOS probe for process, power and machine services.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

const SENTINEL: u32 = 0x711;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

const CONTINUOUS: u32 = 0x80000000;

unsafe fn machine() {
    unsafe {
        let mut info = SystemInfo::default();
        let mut native = SystemInfo::default();
        SetLastError(SENTINEL);
        GetSystemInfo(&mut info);
        GetNativeSystemInfo(&mut native);
        require(GetLastError() == SENTINEL, 10);
        require(
            info.architecture == if usize::BITS == 64 { 9 } else { 0 },
            11,
        );
        require(
            info.processor_type == if usize::BITS == 64 { 8664 } else { 586 },
            12,
        );
        require(
            native.architecture == 9 && native.processor_type == 8664,
            13,
        );
        require(
            info.maximum_address
                == if usize::BITS == 64 {
                    0x7ffffffeffffu64 as usize
                } else {
                    0x7ffeffff
                },
            14,
        );
        require(
            native.maximum_address
                == if usize::BITS == 32 {
                    0xfffeffff
                } else {
                    info.maximum_address
                },
            15,
        );
        for value in [info, native] {
            require(value.reserved == 0 && value.minimum_address == 65536, 16);
            require(
                value.page_size == 4096 && value.allocation_granularity == 65536,
                17,
            );
            require(
                value.level >= 6 && value.revision != 0 && value.processors > 0,
                18,
            );
            require(
                value.active_mask.count_ones() == value.processors.min(usize::BITS),
                19,
            );
        }
        for feature in [2, 3, 6, 8, 9, 10, 12] {
            require(IsProcessorFeaturePresent(feature) != 0, 20 + feature);
        }
        require(
            IsProcessorFeaturePresent(64) == 0
                && IsProcessorFeaturePresent(u32::MAX) == 0
                && GetLastError() == SENTINEL,
            33,
        );
        let mut heads = [
            SListHeader {
                words: [usize::MAX; 2],
            },
            SListHeader { words: [7; 2] },
        ];
        InitializeSListHead(heads.as_mut_ptr());
        require(heads[0].words == [0; 2] && heads[1].words == [7; 2], 34);
    }
}

unsafe extern "system" fn worker(_: *mut c_void) -> u32 {
    unsafe { SetThreadExecutionState(CONTINUOUS | 2) }
}

unsafe fn power() {
    unsafe {
        SetLastError(SENTINEL);
        require(
            SetThreadExecutionState(CONTINUOUS | 1) == CONTINUOUS && GetLastError() == SENTINEL,
            40,
        );
        require(SetThreadExecutionState(2) == CONTINUOUS | 1, 41);
        require(SetThreadExecutionState(0) == CONTINUOUS | 1, 42);
        require(
            SetThreadExecutionState(CONTINUOUS | 4) == 0 && GetLastError() == 87,
            43,
        );
        require(
            SetThreadExecutionState(0x40) == 0 && GetLastError() == 87,
            44,
        );
        let t = CreateThread(null(), 0, Some(worker), null_mut(), 0, null_mut());
        require(!t.is_null() && WaitForSingleObject(t, 15000) == 0, 45);
        let mut code = 0;
        require(
            GetExitCodeThread(t, &mut code) != 0 && code == CONTINUOUS && CloseHandle(t) != 0,
            46,
        );
        require(
            SetThreadExecutionState(CONTINUOUS | 3) == CONTINUOUS | 1,
            47,
        );
        require(SetThreadExecutionState(CONTINUOUS) == CONTINUOUS | 3, 48);
    }
}

unsafe fn memory() {
    unsafe {
        let process = GetCurrentProcess();
        let vm = OpenProcess(0x10, 0, GetCurrentProcessId());
        let query = OpenProcess(0x1000, 0, GetCurrentProcessId());
        require(!vm.is_null() && !query.is_null(), 50);
        let region = VirtualAlloc(null_mut(), 8192, 0x3000, 4).cast::<u8>();
        require(!region.is_null(), 51);
        let src = region.add(4092);
        src.cast::<u32>().write(0x12345678);
        let mut output = [0xffu8; 8];
        let dest = output.as_mut_ptr().cast();
        let mut n = 99;
        SetLastError(SENTINEL);
        require(
            ReadProcessMemory(vm, src.cast(), dest, 8, &mut n) != 0
                && n == 8
                && GetLastError() == SENTINEL,
            52,
        );
        require(output == [0x78, 0x56, 0x34, 0x12, 0, 0, 0, 0], 53);
        require(
            ReadProcessMemory(process, src.cast(), dest, 4, null_mut()) != 0,
            54,
        );
        for (h, err) in [(query, 5), (null_mut(), 6)] {
            n = 77;
            require(
                ReadProcessMemory(h, src.cast(), dest, 4, &mut n) == 0
                    && GetLastError() == err
                    && n == 0,
                55,
            );
        }
        n = 99;
        require(
            ReadProcessMemory(null_mut(), null(), null_mut(), 0, &mut n) != 0 && n == 0,
            56,
        );
        let mut old = 0;
        require(
            VirtualProtect(region.add(4096).cast(), 4096, 1, &mut old) != 0,
            57,
        );
        output.fill(0xaa);
        require(
            ReadProcessMemory(vm, src.cast(), dest, 8, &mut n) == 0
                && GetLastError() == 299
                && n == 0
                && output == [0xaa; 8],
            58,
        );
        require(
            ReadProcessMemory(
                process,
                [0xaau8; 16].as_ptr().cast(),
                src.sub(4).cast(),
                16,
                &mut n,
            ) == 0
                && GetLastError() == 299
                && n == 8,
            59,
        );
        require(src.cast::<u32>().read() == 0xaaaaaaaa, 60);
        require(
            ReadProcessMemory(process, null(), dest, 1, &mut n) == 0
                && GetLastError() == 299
                && n == 0,
            61,
        );
        require(
            VirtualFree(region.cast(), 0, 0x8000) != 0
                && CloseHandle(vm) != 0
                && CloseHandle(query) != 0,
            62,
        );
    }
}

const GATE: [u16; 14] = [68, 101, 97, 100, 79, 83, 66, 97, 116, 99, 104, 49, 55, 0];

unsafe fn launch() {
    unsafe {
        let mut path = [0u8; 260];
        let count = GetModuleFileNameA(null_mut(), path.as_mut_ptr(), 260);
        require(count > 0 && count < 260, 70);
        let mut info = ProcessInformation::new();
        let startup = StartupInfoA::new();
        let mut line = *b"!x\xe9\0";
        let env = b"TEST=A\xe9\0\0";
        require(
            CreateProcessA(
                path.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                0x4000,
                env.as_ptr().cast(),
                null(),
                &startup,
                &mut info,
            ) != 0,
            71,
        );
        require(
            line == *b"!x\xe9\0" && WaitForSingleObject(info.process, 15000) == 0,
            72,
        );
        let mut result = 0;
        require(
            GetExitCodeProcess(info.process, &mut result) != 0 && result == 123,
            73,
        );
        let mut n = 99;
        require(
            ReadProcessMemory(
                info.process,
                path.as_ptr().cast(),
                (&raw mut result).cast(),
                1,
                &mut n,
            ) == 0
                && GetLastError() == 299
                && n == 0,
            74,
        );
        require(
            CloseHandle(info.thread) != 0 && CloseHandle(info.process) != 0,
            75,
        );
        // A live child with a Unicode environment. The shared version word
        // is readable before entry, and the gate prevents an exit race.
        let gate = CreateEventW(null(), 1, 0, GATE.as_ptr());
        require(!gate.is_null(), 90);
        let wide = [84u16, 69, 83, 84, 61, 0x3bb, 0, 0];
        let mut unicode = *b"+\0";
        require(
            CreateProcessA(
                path.as_ptr(),
                unicode.as_mut_ptr(),
                null(),
                null(),
                0,
                0x400,
                wide.as_ptr().cast(),
                null(),
                &startup,
                &mut info,
            ) != 0,
            91,
        );
        let mut version = 0u32;
        require(
            ReadProcessMemory(
                info.process,
                0x7ffe026cusize as *const c_void,
                (&raw mut version).cast(),
                4,
                &mut n,
            ) != 0
                && version == 10
                && n == 4,
            92,
        );
        require(
            SetEvent(gate) != 0 && WaitForSingleObject(info.process, 15000) == 0,
            93,
        );
        require(
            GetExitCodeProcess(info.process, &mut result) != 0 && result == 124,
            94,
        );
        require(
            CloseHandle(info.thread) != 0
                && CloseHandle(info.process) != 0
                && CloseHandle(gate) != 0,
            95,
        );
        require(
            CreateProcessA(
                b"missing-deados-batch-test.exe\0".as_ptr(),
                null_mut(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &startup,
                &mut info,
            ) == 0
                && GetLastError() == 2,
            76,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let line = GetCommandLineW();
        if *line == 43 {
            let gate = OpenEventW(0x100000, 0, GATE.as_ptr());
            require(
                !gate.is_null() && WaitForSingleObject(gate, 15000) == 0 && CloseHandle(gate) != 0,
                96,
            );
            let mut out = [0u16; 4];
            require(
                GetEnvironmentVariableW([84, 69, 83, 84, 0].as_ptr(), out.as_mut_ptr(), 4) == 1
                    && out[0] == 0x3bb,
                97,
            );
            ExitProcess(124)
        }
        if *line == 33 {
            require(
                *line.add(1) == 120 && *line.add(2) == 233 && *line.add(3) == 0,
                81,
            );
            let mut out = [0u16; 4];
            require(
                GetEnvironmentVariableW([84, 69, 83, 84, 0].as_ptr(), out.as_mut_ptr(), 4) == 2
                    && out == [65, 233, 0, 0],
                82,
            );
            require(GetPriorityClass(GetCurrentProcess()) == 0x4000, 83);
            ExitProcess(123)
        }
        machine();
        power();
        memory();
        launch();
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
