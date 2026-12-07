//! Observe CRT callbacks and real DLL detach around each termination API.
#![no_std]
#![no_main]
use core::ptr;
type Callback = unsafe extern "C" fn() -> i32;
type AtExit = unsafe extern "C" fn();
#[link(name = "msvcrt", kind = "raw-dylib")]
unsafe extern "C" {
    fn atexit(callback: Option<AtExit>) -> i32;
    fn _onexit(callback: Option<Callback>) -> Option<Callback>;
    fn _cexit();
    fn _c_exit();
    fn exit(code: i32) -> !;
    fn _exit(code: i32) -> !;
}
#[link(name = "init_front", kind = "raw-dylib")]
unsafe extern "system" {
    fn Ready() -> u32;
}
#[link(name = "init_sink", kind = "raw-dylib")]
unsafe extern "system" {
    fn Record(id: u32, reason: u32, reserved: usize, module: usize, ready: u32);
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn GetEnvironmentVariableW(name: *const u16, output: *mut u16, count: u32) -> u32;
}
static mut MODE: u16 = 0;
unsafe fn event(id: u32) {
    unsafe {
        Record(id, 5, 0, GetModuleHandleW(ptr::null()), Ready());
    }
}
unsafe extern "C" fn first() {
    unsafe {
        event(41);
    }
}
unsafe extern "C" fn late() {
    unsafe {
        event(43);
    }
}
unsafe extern "C" fn second() -> i32 {
    unsafe {
        event(42);
        if MODE == 54 && atexit(Some(late)) != 0 {
            ExitProcess(1650);
        }
    }
    17 // _onexit callback return values are not process exit codes.
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        let key = [
            68u16, 69, 65, 68, 79, 83, 95, 69, 88, 73, 84, 95, 77, 79, 68, 69, 0,
        ];
        let mut mode = [0u16; 2];
        if GetEnvironmentVariableW(key.as_ptr(), mode.as_mut_ptr(), 2) != 1 {
            ExitProcess(1651);
        }
        MODE = mode[0];
        event(30);
        if atexit(Some(first)) != 0 {
            ExitProcess(1652);
        }
        let registered = _onexit(Some(second));
        if registered.map(|f| f as usize) != Some(second as *const () as usize) {
            ExitProcess(1653);
        }
        match MODE {
            48 => exit(37),
            49 => _exit(38),
            50 => {
                _cexit();
                event(31);
                _cexit();
                event(32);
                ExitProcess(39);
            }
            51 => {
                _c_exit();
                event(31);
                exit(40);
            }
            52 => ExitProcess(41),
            53 => {
                _cexit();
                event(31);
                if atexit(Some(late)) != 0 {
                    ExitProcess(1654);
                }
                exit(42);
            }
            54 => exit(43),
            55 => {
                _c_exit();
                event(31);
                ExitProcess(44);
            }
            56 => {
                _cexit();
                event(31);
                if atexit(Some(late)) != 0 {
                    ExitProcess(1654);
                }
                ExitProcess(45);
            }
            57 => {
                _c_exit();
                _cexit();
                event(31);
                if atexit(Some(late)) != 0 {
                    ExitProcess(1654);
                }
                ExitProcess(46);
            }
            _ => ExitProcess(1655),
        }
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(1656) }
}
