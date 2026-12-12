//! Automation string ownership, vector copy, cleanup and dispatch parameters.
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

const fn wide<const N: usize>(s: &[u8; N]) -> [u16; N] {
    let mut a = [0; N];
    let mut i = 0;
    while i < N {
        a[i] = s[i] as u16;
        i += 1;
    }
    a
}
use deados_bindings::oleaut32::*;
#[unsafe(no_mangle)]
static _fltused: i32 = 0;
fn integer(n: i32) -> Variant {
    Variant {
        kind: 3,
        reserved: [0; 3],
        value: VariantValue { int: n },
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        require(
            SysAllocString(null()).is_null() && SysStringLen(null()) == 0,
            1,
        );
        let text = SysAllocStringLen(wide(b"A\0B").as_ptr(), 3);
        require(
            !text.is_null()
                && SysStringLen(text) == 3
                && *text.add(2) == 66
                && *text.add(3) == 0
                && *text.cast::<u32>().sub(1) == 6,
            2,
        );
        let mut v = integer(55);
        VariantInit(&mut v);
        require(v.kind == 0, 3);
        v.kind = 8;
        v.value.pointer = text.cast();
        require(
            VariantClear(&mut v) == 0 && v.kind == 0 && VariantClear(&mut v) == 0,
            4,
        );
        let array = SafeArrayCreateVector(8, -2, 2);
        require(
            !array.is_null()
                && (*array).dimensions == 1
                && (*array).bounds[0].lower == -2
                && (*array).bounds[0].count == 2
                && (*array).element_size as usize == size_of::<usize>()
                && (*array).features & 0x100 == 0x100,
            5,
        );
        let mut data = null_mut();
        require(
            SafeArrayAccessData(array, &mut data) == 0 && !data.is_null() && (*array).locks == 1,
            6,
        );
        let first = SysAllocString(wide(b"one\0").as_ptr());
        data.cast::<*mut u16>().write(first);
        require(SafeArrayDestroy(array) as u32 == 0x8002000d, 7);
        require(SafeArrayUnaccessData(array) == 0 && (*array).locks == 0, 8);
        let mut copy = null_mut();
        require(
            SafeArrayCopy(array, &mut copy) == 0 && copy != array && !copy.is_null(),
            9,
        );
        require(SafeArrayAccessData(copy, &mut data) == 0, 10);
        let second = data.cast::<*mut u16>().read();
        require(
            second != first && SysStringLen(second) == 3 && *second == 111,
            11,
        );
        require(
            SafeArrayUnaccessData(copy) == 0 && SafeArrayDestroy(array) == 0,
            12,
        );
        v.kind = 0x2008;
        v.value.pointer = copy.cast();
        require(VariantClear(&mut v) == 0 && v.kind == 0, 13);
        let mut args = [integer(19), integer(-25)];
        let mut params = DispParams {
            args: args.as_mut_ptr(),
            ids: null_mut(),
            count: 2,
            named: 0,
        };
        let mut index = 999;
        require(
            DispGetParam(&params, 0, 3, &mut v, &mut index) == 0
                && v.kind == 3
                && v.value.int == -25,
            14,
        );
        require(
            DispGetParam(&params, 1, 5, &mut v, &mut index) == 0
                && v.kind == 5
                && v.value.real == 19.0,
            15,
        );
        require(
            DispGetParam(&params, 3, 3, &mut v, &mut index) as u32 == 0x80020004,
            16,
        );
        params.named = 1;
        let mut dispid = 77i32;
        params.ids = &raw mut dispid;
        require(
            DispGetParam(&params, 77, 3, &mut v, null_mut()) == 0 && v.value.int == 19,
            17,
        );
        require(VariantClear(&mut v) == 0, 18);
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
