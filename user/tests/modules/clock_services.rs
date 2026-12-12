//! Time zones, console input and control registration. Append k to wait for a physical K key.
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

unsafe extern "system" fn control(_: u32) -> i32 {
    1
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut tz: TimeZoneInformation = core::mem::zeroed();
        tz.bias = 300;
        let mut utc = SystemTime {
            year: 2024,
            month: 7,
            day: 1,
            hour: 3,
            minute: 15,
            ..Default::default()
        };
        let mut local = SystemTime::default();
        let mut back = SystemTime::default();
        require(
            SystemTimeToTzSpecificLocalTime(&tz, &utc, &mut local) != 0
                && (local.month, local.day, local.hour, local.minute) == (6, 30, 22, 15),
            1,
        );
        tz.standard_date = SystemTime {
            month: 11,
            day: 1,
            hour: 2,
            ..Default::default()
        };
        tz.daylight_date = SystemTime {
            month: 3,
            day: 2,
            hour: 2,
            ..Default::default()
        };
        tz.daylight_bias = -60;
        require(
            SystemTimeToTzSpecificLocalTime(&tz, &utc, &mut local) != 0
                && local.hour == 23
                && local.day_of_week == 0,
            2,
        );
        require(
            TzSpecificLocalTimeToSystemTime(&tz, &local, &mut back) != 0
                && back.month == 7
                && back.day == 1
                && back.hour == 3,
            3,
        );
        utc.month = 1;
        require(
            SystemTimeToTzSpecificLocalTime(&tz, &utc, &mut local) != 0
                && local.year == 2023
                && local.hour == 22,
            4,
        );
        utc.month = 13;
        require(SetLocalTime(&utc) == 0 && GetLastError() == 87, 5);

        require(Beep(660, 35) != 0, 7);
        require(AllocConsole() != 0, 8);
        require(
            SetConsoleCtrlHandler(Some(control), 1) != 0
                && SetConsoleCtrlHandler(Some(control), 0) != 0,
            9,
        );
        let handle = GetStdHandle(-10i32 as u32);
        let mut n = 0;
        let mut data = [InputRecord {
            kind: 0,
            event: InputEvent { raw: [0; 4] },
        }; 16];
        require(GetNumberOfConsoleInputEvents(handle, &mut n) != 0, 10);
        while n != 0 {
            require(
                ReadConsoleInputW(handle, data.as_mut_ptr(), 16, &mut n) != 0,
                11,
            );
            require(GetNumberOfConsoleInputEvents(handle, &mut n) != 0, 12);
        }
        let key = InputRecord {
            kind: 1,
            event: InputEvent {
                key: KeyEventRecord {
                    down: 1,
                    virtual_key: 81,
                    scan: 16,
                    character: 113,
                    repeat: 1,
                    control_state: 0,
                },
            },
        };
        require(
            WriteConsoleInputW(handle, &key, 1, &mut n) != 0 && n == 1,
            13,
        );
        require(
            PeekConsoleInputA(handle, data.as_mut_ptr(), 16, &mut n) != 0
                && n >= 1
                && data[0].kind == 1
                && data[0].event.key.character as u8 == 113,
            14,
        );
        require(
            GetNumberOfConsoleInputEvents(handle, &mut n) != 0 && n >= 1,
            15,
        );
        require(
            ReadConsoleInputW(handle, data.as_mut_ptr(), 1, &mut n) != 0
                && n == 1
                && data[0].event.key.character == 113,
            16,
        );
        require(
            GetNumberOfConsoleInputEvents(null_mut(), &mut n) == 0 && GetLastError() == 6,
            19,
        );
        require(
            SystemTimeToTzSpecificLocalTime(null(), &back, &mut local) != 0,
            20,
        );
        let mut cmd = GetCommandLineW();
        while cmd.read_volatile() != 0 {
            cmd = cmd.add(1);
        }
        if cmd.sub(1).read() == 107 {
            loop {
                require(
                    ReadConsoleInputW(handle, data.as_mut_ptr(), 1, &mut n) != 0 && n == 1,
                    17,
                );
                if data[0].kind == 1
                    && data[0].event.key.down != 0
                    && data[0].event.key.virtual_key == 75
                {
                    break;
                }
            }
        }
        require(FreeConsole() != 0, 18);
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
