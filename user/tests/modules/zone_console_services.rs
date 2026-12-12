//! Compare the current time zone and the OEM 437 console with Windows.
//! With a trailing +, require the UTC profile and exercise interactive input.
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

fn name(field: &[u16]) -> &[u16] {
    let end = field.iter().position(|&x| x == 0).unwrap();
    &field[..end]
}

unsafe fn zone(utc: bool) {
    unsafe {
        // Deliberately offset the records, with a sentinel on each side.
        let mut bytes = [0xa5u8; 434];
        let output = bytes
            .as_mut_ptr()
            .add(1)
            .cast::<DynamicTimeZoneInformation>();
        SetLastError(SENTINEL);
        let id = GetDynamicTimeZoneInformation(output);
        require(id <= 2, 10);
        require(matches!(GetLastError(), 0 | SENTINEL), 22);
        SetLastError(SENTINEL);
        require(
            GetDynamicTimeZoneInformation(output) == id && GetLastError() == SENTINEL,
            23,
        );
        require(bytes[0] == 0xa5 && bytes[430..] == [0xa5; 4], 11);
        let info = output.read_unaligned();
        let mut legacy = [0xa5u8; 174];
        let old = legacy.as_mut_ptr().add(1).cast::<TimeZoneInformation>();
        SetLastError(SENTINEL);
        require(
            GetTimeZoneInformation(old) == id && GetLastError() == SENTINEL,
            12,
        );
        require(legacy[0] == 0xa5 && legacy[173] == 0xa5, 13);
        let old = old.read_unaligned();
        require(
            info.bias == old.bias
                && info.standard_date == old.standard_date
                && info.daylight_date == old.daylight_date
                && info.standard_bias == old.standard_bias
                && info.daylight_bias == old.daylight_bias,
            14,
        );
        require(
            name(&info.standard_name) == name(&old.standard_name)
                && name(&info.daylight_name) == name(&old.daylight_name),
            15,
        );
        require(
            !name(&info.time_zone_key_name).is_empty() && info.dynamic_daylight_time_disabled <= 1,
            16,
        );
        let mut now = FileTime::default();
        let mut local = FileTime::default();
        GetSystemTimeAsFileTime(&mut now);
        let bias = i64::from(info.bias)
            + i64::from(if id == 2 {
                info.daylight_bias
            } else {
                info.standard_bias
            });
        require(
            FileTimeToLocalFileTime(&now, &mut local) != 0
                && local.ticks() as i64 == now.ticks() as i64 - bias * 600_000_000,
            17,
        );
        if utc {
            require(
                id == 0
                    && info.bias == 0
                    && info.daylight_bias == 0
                    && info.standard_bias == 0
                    && info.standard_date == SystemTime::default()
                    && info.daylight_date == SystemTime::default(),
                18,
            );
            require(
                name(&info.time_zone_key_name)
                    .iter()
                    .copied()
                    .eq("UTC".encode_utf16())
                    && info.dynamic_daylight_time_disabled == 0,
                19,
            );
            for field in [&info.standard_name, &info.daylight_name] {
                require(
                    name(field)
                        .iter()
                        .copied()
                        .eq("Coordinated Universal Time".encode_utf16()),
                    20,
                );
                require(field[27..] == [0xa5a5; 5], 21);
            }
        }
    }
}

fn write(handle: Handle, data: &[u8]) {
    unsafe {
        let mut n = 0xcafe;
        SetLastError(SENTINEL);
        let result = WriteConsoleA(handle, data.as_ptr(), data.len() as u32, &mut n, null_mut());
        require(
            result != 0 && n as usize == data.len() && GetLastError() == SENTINEL,
            30,
        );
    }
}

fn info(handle: Handle) -> ConsoleScreenBufferInfo {
    let mut result = ConsoleScreenBufferInfo::default();
    require(
        unsafe { GetConsoleScreenBufferInfo(handle, (&raw mut result).cast()) } != 0,
        31,
    );
    result
}

fn cells(handle: Handle, x: i16, y: i16, expected: &[u16]) {
    let mut data = [0xcccc; 16];
    let mut n = 0xcafe;
    unsafe {
        SetLastError(SENTINEL);
        require(
            ReadConsoleOutputCharacterW(
                handle,
                data.as_mut_ptr(),
                expected.len() as u32,
                Coord { x, y },
                &mut n,
            ) != 0
                && GetLastError() == SENTINEL,
            32,
        );
    }
    require(
        n as usize == expected.len()
            && &data[..expected.len()] == expected
            && data[expected.len()] == 0xcccc,
        33,
    );
}

unsafe fn console(interactive: bool) {
    unsafe {
        require(AllocConsole() != 0, 34);
        let output = GetStdHandle(-11i32 as u32);
        let input = GetStdHandle(-10i32 as u32);
        require(GetConsoleOutputCP() == 437, 35);
        let mut n = 0xcafe;
        for handle in [null_mut(), input, usize::MAX as Handle] {
            require(
                WriteConsoleA(handle, b"a".as_ptr(), 1, &mut n, null_mut()) == 0
                    && GetLastError() == 6
                    && n == 0xcafe,
                36,
            );
        }
        require(
            WriteConsoleW(input, [65].as_ptr(), 1, &mut n, null_mut()) == 0
                && GetLastError() == 6
                && n == 0xcafe,
            37,
        );
        require(
            WriteConsoleA(output, null(), 1, &mut n, null_mut()) == 0
                && GetLastError() == 998
                && n == 0xcafe,
            38,
        );
        require(
            WriteConsoleA(output, null(), 0, &mut n, null_mut()) != 0 && n == 0,
            39,
        );
        require(SetConsoleCursorPosition(output, 0) != 0, 40);
        write(output, b"OEM 437: \x80\xc4\x82");
        cells(output, 9, 0, &[0xc7, 0x2500, 0xe9]);
        require(info(output).cursor.x == 12, 41);
        require(
            WriteConsoleA(output, b"\n".as_ptr(), 1, null_mut(), null_mut()) != 0,
            42,
        );
        write(output, b"A\0B\tC\x08D\x07E");
        cells(output, 0, 1, &[65, 32, 66, 32, 32, 32, 32, 32, 68, 69]);
        require(
            info(output).cursor.x == 10 && info(output).cursor.y == 1,
            43,
        );
        let size = info(output).size;
        let mut data = [0xcccc; 4];
        require(
            ReadConsoleOutputCharacterW(
                output,
                data.as_mut_ptr(),
                4,
                Coord {
                    x: size.x - 1,
                    y: size.y - 1,
                },
                &mut n,
            ) != 0
                && n == 1
                && data[1..] == [0; 3],
            44,
        );
        require(
            ReadConsoleOutputCharacterW(
                output,
                data.as_mut_ptr(),
                4,
                Coord { x: -1, y: 0 },
                &mut n,
            ) != 0
                && n == 0,
            45,
        );
        n = 0xcafe;
        require(
            ReadConsoleOutputCharacterW(input, data.as_mut_ptr(), 4, Coord::default(), &mut n) == 0
                && GetLastError() == 6
                && n == 0,
            46,
        );
        cells(output, size.x - 1, 0, &[32, 65, 32, 66]);
        require(
            WriteConsoleW(
                output,
                [13, 10, 87, 58, 32, 0xc7, 0x2500, 0xe9].as_ptr(),
                8,
                &mut n,
                null_mut(),
            ) != 0
                && n == 8,
            47,
        );
        cells(output, 3, 2, &[0xc7, 0x2500, 0xe9]);
        if interactive {
            write(output, b"\r\nType ok: ");
            let mut line = [0u16; 16];
            require(
                ReadConsoleW(input, line.as_mut_ptr(), 16, &mut n, null_mut()) != 0
                    && n == 4
                    && line[..4] == [111, 107, 13, 10],
                48,
            );
            cells(output, 9, 3, &[111, 107]);
        }
        require(FreeConsole() != 0, 49);
        n = 0xcafe;
        require(
            WriteConsoleA(output, b"a".as_ptr(), 1, &mut n, null_mut()) == 0
                && GetLastError() == 6
                && n == 0xcafe,
            50,
        );
        require(GetConsoleOutputCP() == 0 && GetLastError() == 6, 51);
    }
}

unsafe extern "system" fn fault(pointers: *mut ExceptionPointers) -> i32 {
    unsafe {
        let record = &*(*pointers).record;
        require(
            record.code == 0xc0000005 && record.count == 2 && record.information[..2] == [1, 0],
            60,
        );
        ExitProcess(0)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        SetErrorMode(2);
        let command = GetCommandLineW();
        let length = lstrlenW(command);
        let interactive = length > 1 && *command.add(length as usize - 1) == 43;
        zone(interactive);
        console(interactive);
        SetUnhandledExceptionFilter(Some(fault));
        GetDynamicTimeZoneInformation(null_mut());
        ExitProcess(61)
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
