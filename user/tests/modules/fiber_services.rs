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

static mut SLOT: u32 = 0;
static mut DROPS: usize = 0;
unsafe extern "system" fn cleanup(data: *mut c_void) {
    unsafe {
        DROPS += data as usize;
    }
}
unsafe extern "system" fn run(parent: *mut c_void) {
    unsafe {
        require(IsThreadAFiber() != 0 && FlsGetValue(SLOT).is_null(), 10);
        require(FlsSetValue(SLOT, 2 as _) != 0, 11);
        SwitchToFiber(parent);
        require(FlsGetValue(SLOT) as usize == 2, 12);
        require(FlsSetValue(SLOT, 3 as _) != 0, 13);
        SwitchToFiber(parent);
        ExitProcess(14)
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        require(IsThreadAFiber() == 0, 1);
        require(ConvertFiberToThread() == 0 && GetLastError() == 1281, 2);
        SLOT = FlsAlloc(Some(cleanup));
        require(SLOT != u32::MAX && FlsSetValue(SLOT, 5 as _) != 0, 3);
        let parent = ConvertThreadToFiberEx(null_mut(), 1);
        require(!parent.is_null() && IsThreadAFiber() != 0, 4);
        require(
            ConvertThreadToFiberEx(null_mut(), 0).is_null() && GetLastError() == 1280,
            5,
        );
        let child = CreateFiberEx(0, 0, 1, run, parent);
        require(!child.is_null(), 6);
        SwitchToFiber(child);
        require(FlsGetValue(SLOT) as usize == 5, 7);
        SwitchToFiber(child);
        DeleteFiber(child);
        require(DROPS == 3, 8);
        require(
            ConvertFiberToThread() != 0
                && IsThreadAFiber() == 0
                && FlsFree(SLOT) != 0
                && DROPS == 8,
            9,
        );
        let h = GetProcessWindowStation();
        let mut n = 0;
        require(
            !h.is_null()
                && GetUserObjectInformationW(h, 2, null_mut(), 0, &mut n) == 0
                && GetLastError() == 122
                && n == 16,
            15,
        );
        let mut buf = [0u16; 16];
        require(
            GetUserObjectInformationW(h, 2, buf.as_mut_ptr().cast(), 32, &mut n) != 0
                && buf[..8] == [87, 105, 110, 83, 116, 97, 48, 0],
            16,
        );
        require(
            GetUserObjectInformationW(h, 1, buf.as_mut_ptr().cast(), 32, &mut n) != 0
                && n == 12
                && buf[4] & 1 == 1,
            17,
        );
        require(
            GetUserObjectInformationW(h, 3, buf.as_mut_ptr().cast(), 32, &mut n) != 0 && n == 28,
            18,
        );
        require(AllocConsole() != 0, 19);
        let input = GetStdHandle(-10i32 as u32);
        let key = |virtual_key, character| InputRecord {
            kind: 1,
            event: InputEvent {
                key: KeyEventRecord {
                    down: 1,
                    virtual_key,
                    scan: 0,
                    character,
                    repeat: 1,
                    control_state: 0,
                },
            },
        };
        let keys = [key(81, 113), key(13, 13)];
        require(
            WriteConsoleInputW(input, keys.as_ptr(), 2, &mut n) != 0 && n == 2,
            20,
        );
        let mut line = [0u8; 8];
        require(
            ReadConsoleA(input, line.as_mut_ptr(), 8, &mut n, null()) != 0
                && n == 3
                && &line[..3] == b"q\r\n",
            21,
        );
        require(FreeConsole() != 0, 22);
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
