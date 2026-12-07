//! Authored public clock/calendar calls; identical binary runs on Windows/DeadOS.
#![no_std]
#![no_main]
use core::ffi::c_void;
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SystemTime {
    year: u16,
    month: u16,
    weekday: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}
#[repr(C)]
#[derive(Default)]
struct Zone {
    bias: i32,
    standard_name: [u16; 32],
    standard_date: SystemTime,
    standard_bias: i32,
    daylight_name: [u16; 32],
    daylight_date: SystemTime,
    daylight_bias: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FileTime {
    low: u32,
    high: u32,
}
impl FileTime {
    fn new(value: u64) -> Self {
        Self {
            low: value as u32,
            high: (value >> 32) as u32,
        }
    }
    fn value(self) -> u64 {
        u64::from(self.low) | (u64::from(self.high) << 32)
    }
}
#[link(name = "api-ms-win-core-profile-l1-1-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn QueryPerformanceCounter(value: *mut i64) -> i32;
    fn QueryPerformanceFrequency(value: *mut i64) -> i32;
}
#[link(name = "api-ms-win-core-sysinfo-l1-1-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetTickCount() -> u32;
    fn GetTickCount64() -> u64;
    fn GetSystemTimeAsFileTime(value: *mut FileTime);
    fn GetSystemTime(value: *mut SystemTime);
    fn GetLocalTime(value: *mut SystemTime);
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn FileTimeToSystemTime(input: *const FileTime, output: *mut SystemTime) -> i32;
    fn SystemTimeToFileTime(input: *const SystemTime, output: *mut FileTime) -> i32;
    fn FileTimeToLocalFileTime(input: *const FileTime, output: *mut FileTime) -> i32;
    fn GetTimeZoneInformation(output: *mut Zone) -> u32;
    fn GetLastError() -> u32;
    fn SetLastError(error: u32);
    fn ExitProcess(code: u32) -> !;
    fn Sleep(milliseconds: u32);
    fn GetDateFormatW(
        locale: u32,
        flags: u32,
        input: *const SystemTime,
        picture: *const u16,
        output: *mut u16,
        capacity: i32,
    ) -> i32;
    fn GetTimeFormatW(
        locale: u32,
        flags: u32,
        input: *const SystemTime,
        picture: *const u16,
        output: *mut u16,
        capacity: i32,
    ) -> i32;
}
fn wide(text: &str) -> [u16; 128] {
    let mut result = [0; 128];
    for (out, byte) in result.iter_mut().zip(text.bytes()) {
        *out = u16::from(byte);
    }
    result
}
unsafe fn formatting() {
    unsafe {
        let date = SystemTime {
            year: 2000,
            month: 2,
            day: 29,
            weekday: 99,
            hour: 999,
            ..SystemTime::default()
        };
        let time = SystemTime {
            hour: 13,
            minute: 5,
            second: 9,
            milliseconds: 123,
            ..SystemTime::default()
        };
        for (is_date, picture, expected) in [
            (true, "ddd',' MMM dd yy", "Tue, Feb 29 00"),
            (
                true,
                "dddd, d MMMM yyyy 'era' gg",
                "Tuesday, 29 February 2000 era A.D.",
            ),
            (true, "y yy yyyy yyyyy", "0 00 2000 2000"),
            (
                false,
                "h hh H HH m mm s ss t tt",
                "1 01 13 13 5 05 9 09 P PM",
            ),
            (false, "'abc''bar' HH:mm:ss", "abc'bar 13:05:09"),
            (false, "", ""),
        ] {
            let picture = wide(picture);
            let expected_wide = wide(expected);
            let api = if is_date {
                GetDateFormatW
            } else {
                GetTimeFormatW
            };
            let input = if is_date { &date } else { &time };
            let needed = api(0x409, 0, input, picture.as_ptr(), core::ptr::null_mut(), 0);
            require(needed == expected.len() as i32 + 1, 1860);
            let mut output = [0xa5a5u16; 128];
            SetLastError(0x1234);
            require(
                api(
                    0x409,
                    0,
                    input,
                    picture.as_ptr(),
                    output.as_mut_ptr(),
                    needed,
                ) == needed
                    && GetLastError() == 0x1234,
                1861,
            );
            for (actual, expected) in output
                .iter()
                .zip(expected_wide.iter())
                .take(needed as usize)
            {
                require(actual == expected, 1862);
            }
            require(output.get(needed as usize) == Some(&0xa5a5), 1863);
            if needed > 1 {
                require(
                    api(
                        0x409,
                        0,
                        input,
                        picture.as_ptr(),
                        output.as_mut_ptr(),
                        needed - 1,
                    ) == 0
                        && GetLastError() == 122,
                    1864,
                );
            }
        }
        let mut output = [0u16; 128];
        let mut invalid = date;
        invalid.year = 1900;
        require(
            GetDateFormatW(
                0x409,
                0,
                &invalid,
                core::ptr::null(),
                output.as_mut_ptr(),
                128,
            ) == 0
                && GetLastError() == 87,
            1865,
        );
        require(
            GetTimeFormatW(
                0x409,
                0x100000,
                &time,
                core::ptr::null(),
                output.as_mut_ptr(),
                128,
            ) == 0
                && GetLastError() == 1004,
            1866,
        );
        let picture = wide("h:mm:ss tt");
        require(
            GetTimeFormatW(
                0x409,
                0x80000000,
                &time,
                picture.as_ptr(),
                output.as_mut_ptr(),
                128,
            ) == 0
                && GetLastError() == 1004,
            1869,
        );
        let expected = wide("13:05:09 PM");
        require(
            GetTimeFormatW(0x409, 8, &time, picture.as_ptr(), output.as_mut_ptr(), 128) == 12,
            1867,
        );
        for i in 0..12 {
            require(output[i] == expected[i], 1868);
        }
    }
}
unsafe fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) };
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        // Independent epoch/weekday, millennium leap day, sub-millisecond and signed-boundary vectors.
        let vectors = [
            (0, [1601, 1, 1, 1, 0, 0, 0, 0]),
            (116_444_736_000_000_000, [1970, 1, 4, 1, 0, 0, 0, 0]),
            (125_962_560_000_000_000, [2000, 2, 2, 29, 0, 0, 0, 0]),
            (116_444_736_001_239_999, [1970, 1, 4, 1, 0, 0, 0, 123]),
            (i64::MAX as u64, [30828, 9, 4, 14, 2, 48, 5, 477]),
        ];
        for (index, (file, expected)) in vectors.into_iter().enumerate() {
            let mut time = SystemTime::default();
            SetLastError(0x1234);
            require(
                FileTimeToSystemTime(&FileTime::new(file), &mut time) != 0,
                1800 + index as u32,
            );
            let actual = [
                time.year,
                time.month,
                time.weekday,
                time.day,
                time.hour,
                time.minute,
                time.second,
                time.milliseconds,
            ];
            require(
                actual == expected && GetLastError() == 0x1234,
                1810 + index as u32,
            );
            if time.year <= 30827 {
                time.weekday = 99; // documented ignored input field
                let mut back = FileTime::default();
                require(
                    SystemTimeToFileTime(&time, &mut back) != 0
                        && back.value() == file / 10000 * 10000,
                    1820 + index as u32,
                );
            }
        }
        let mut output = SystemTime::default();
        require(
            FileTimeToSystemTime(&FileTime::new(1 << 63), &mut output) == 0 && GetLastError() == 87,
            1830,
        );
        let mut file = FileTime::default();
        for (year, month, day) in [(1900, 2, 29), (2000, 4, 31), (1600, 12, 31), (30828, 1, 1)] {
            let time = SystemTime {
                year,
                month,
                day,
                ..SystemTime::default()
            };
            require(
                SystemTimeToFileTime(&time, &mut file) == 0 && GetLastError() == 87,
                1831,
            );
        }
        let (mut frequency, mut before, mut after) = (0, 0, 0);
        require(
            QueryPerformanceFrequency(&mut frequency) != 0 && frequency > 0,
            1832,
        );
        require(QueryPerformanceCounter(&mut before) != 0, 1833);
        let tick = GetTickCount64();
        let tick32 = GetTickCount();
        require(tick32.wrapping_sub(tick as u32) < 1000, 1834);
        let mut wall_before = FileTime::default();
        GetSystemTimeAsFileTime(&mut wall_before);
        Sleep(25);
        require(
            QueryPerformanceCounter(&mut after) != 0 && after > before,
            1835,
        );
        let elapsed = ((after - before) as u64 * 1000)
            .checked_div(frequency as u64)
            .unwrap_or(0);
        require(
            elapsed >= 10 && elapsed < 10000 && GetTickCount64() - tick >= 10,
            1836,
        );
        let mut wall_after = FileTime::default();
        GetSystemTimeAsFileTime(&mut wall_after);
        require(
            wall_after.value() > wall_before.value()
                && wall_after.value() - wall_before.value() < 100_000_000,
            1837,
        );
        GetSystemTime(&mut output);
        require(
            SystemTimeToFileTime(&output, &mut file) != 0
                && file.value().abs_diff(wall_after.value()) < 30_000_000,
            1838,
        );
        let mut zone = Zone::default();
        let zone_id = GetTimeZoneInformation(&mut zone);
        require(zone_id <= 2, 1839);
        let bias = i64::from(
            zone.bias
                + if zone_id == 2 {
                    zone.daylight_bias
                } else {
                    zone.standard_bias
                },
        );
        let mut local_file = FileTime::default();
        require(
            FileTimeToLocalFileTime(&wall_after, &mut local_file) != 0
                && local_file.value() as i64 == wall_after.value() as i64 - bias * 60 * 10_000_000,
            1840,
        );
        GetLocalTime(&mut output);
        require(
            SystemTimeToFileTime(&output, &mut file) != 0
                && file.value().abs_diff(local_file.value()) < 30_000_000,
            1841,
        );
        formatting();
        ExitProcess(0);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, value: i32, n: usize) -> *mut c_void {
    for i in 0..n {
        unsafe {
            dst.cast::<u8>().add(i).write_volatile(value as u8);
        }
    }
    dst
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(1842) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    for i in 0..n {
        let a = unsafe { a.cast::<u8>().add(i).read_volatile() };
        let b = unsafe { b.cast::<u8>().add(i).read_volatile() };
        if a != b {
            return i32::from(a) - i32::from(b);
        }
    }
    0
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    for i in 0..n {
        unsafe {
            dst.cast::<u8>()
                .add(i)
                .write_volatile(src.cast::<u8>().add(i).read_volatile())
        };
    }
    dst
}
