//! Run the same legacy string checks on Windows and DeadOS.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

const SENTINEL: u32 = 0x713;
const PAGE: usize = 4096;

#[repr(C)]
struct RegionOperands {
    address: *mut c_void,
    address_guard: usize,
    size: usize,
    size_guard: usize,
}

fn require(value: bool, code: u32) {
    if !value {
        unsafe { ExitProcess(code) }
    }
}

unsafe extern "system" fn unhandled(_: *mut ExceptionPointers) -> i32 {
    unsafe { ExitProcess(110) }
}

macro_rules! check_strings {
    ($unit:ty, $sample:expr, $base:expr, $len:ident, $cpy:ident, $cpyn:ident, $cat:ident) => {{
        let start = $base;
        let src: [$unit; 5] = $sample;
        let input = src.as_ptr();
        let mut buf = [0x58 as $unit; 12];
        let output = buf.as_mut_ptr();
        let bad = core::ptr::without_provenance::<$unit>(16);
        SetLastError(SENTINEL);
        require($len(input) == 4 && $len(null()) == 0, start);
        require($len(bad) == 0 && GetLastError() == SENTINEL, start + 1);
        require($cpyn(output, bad, 0) == output && buf[0] == 0x58, start + 2);
        require($cpyn(output, bad, 1).is_null() && buf[0] == 0x58, start + 3);
        require(
            $cpyn(output, input, 1) == output && buf[0] == 0 && buf[1] == 0x58,
            start + 4,
        );
        require($cpyn(output, input, 3) == output, start + 5);
        require(
            buf[0] == src[0] && buf[1] == src[1] && buf[2] == 0 && buf[3] == 0x58,
            start + 6,
        );
        require(
            $cat(output, input.add(2)) == output && $len(output) == 4,
            start + 7,
        );
        require(
            buf[2] == src[2] && buf[3] == src[3] && buf[4] == 0 && buf[5] == 0x58,
            start + 8,
        );
        require($cpyn(output, input, -1) == output && buf[4] == 0, start + 9);
        require(
            $cpy(output, input.add(3)) == output && buf[0] == src[3] && buf[1] == 0,
            start + 10,
        );
        require(
            $cat(output, bad).is_null()
                && $cpy(output, null()).is_null()
                && $cpy(null_mut(), input).is_null()
                && buf[0] == src[3]
                && buf[1] == 0
                && GetLastError() == SENTINEL,
            start + 11,
        );
    }};
}

macro_rules! check_edges {
    ($unit:ty, $page:expr, $base:expr, $len:ident, $cpy:ident, $cpyn:ident, $cat:ident) => {{
        let start = $base;
        let split = $page.add(PAGE).cast::<$unit>();
        let edge = split.sub(2);
        edge.write(0x61);
        edge.add(1).write(0x62);
        let mut buf = [0x58 as $unit; 8];
        let output = buf.as_mut_ptr();
        SetLastError(SENTINEL);
        require(
            $cpyn(output, edge, 2) == output && buf[0] == 0x61 && buf[1] == 0,
            start,
        );
        buf[2] = 0x58;
        require(
            $cpyn(output, edge, 3).is_null()
                && buf[0] == 0x61
                && buf[1] == 0x62
                && buf[2] == 0x58
                && GetLastError() == SENTINEL,
            start + 1,
        );
        require($len(edge) == 0 && GetLastError() == SENTINEL, start + 2);
        edge.add(1).write(0);
        require($len(edge) == 1, start + 3);
        let source = [0x71 as $unit, 0x72, 0x73, 0];
        require(
            $cpy(edge, source.as_ptr()).is_null()
                && edge.read() == 0x71
                && edge.add(1).read() == 0x72
                && GetLastError() == SENTINEL,
            start + 4,
        );
        edge.add(1).write(0);
        require(
            $cat(edge, source.as_ptr()).is_null()
                && edge.read() == 0x71
                && GetLastError() == SENTINEL,
            start + 5,
        );
        require($cpyn(split, source.as_ptr(), 0) == split, start + 6);
    }};
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        SetErrorMode(2);
        SetUnhandledExceptionFilter(Some(unhandled));
        check_strings!(
            u8,
            [0x81, 0x45, 0xfe, 0x64, 0],
            10,
            lstrlenA,
            lstrcpyA,
            lstrcpynA,
            lstrcatA
        );
        check_strings!(
            u16,
            [0xd83d, 0xde03, 0x03a9, 0x64, 0],
            30,
            lstrlenW,
            lstrcpyW,
            lstrcpynW,
            lstrcatW
        );

        let page = VirtualAlloc(null_mut(), PAGE * 2, 0x3000, 4).cast::<u8>();
        require(!page.is_null(), 50);
        let mut old = 0;
        require(
            VirtualProtect(page.add(PAGE).cast(), PAGE, 1, &mut old) != 0 && old == 4,
            51,
        );
        check_edges!(u8, page, 60, lstrlenA, lstrcpyA, lstrcpynA, lstrcatA);
        check_edges!(u16, page, 70, lstrlenW, lstrcpyW, lstrcpynW, lstrcatW);

        let readonly = page.cast::<u16>();
        readonly.write(0x75);
        readonly.add(1).write(0);
        let guard = usize::MAX / 3;
        let mut region = RegionOperands {
            address: page.add(3).cast(),
            address_guard: guard,
            size: 2,
            size_guard: guard,
        };
        require(
            NtProtectVirtualMemory(
                GetCurrentProcess(),
                &mut region.address,
                &mut region.size,
                2,
                &mut old,
            ) == 0
                && old == 4
                && region.address == page.cast()
                && region.size == PAGE
                && region.address_guard == guard
                && region.size_guard == guard,
            80,
        );
        SetLastError(SENTINEL);
        require(lstrcpyW(readonly, [0x76, 0].as_ptr()).is_null(), 81);
        require(
            lstrlenW(readonly) == 1 && readonly.read() == 0x75 && GetLastError() == SENTINEL,
            82,
        );
        require(VirtualFree(page.cast::<c_void>(), 0, 0x8000) != 0, 83);
        ExitProcess(0)
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
