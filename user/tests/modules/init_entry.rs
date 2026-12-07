//! Observable attach/detach with an ordinary imported dependency.
#![no_std]
#[link(name = "init_sink", kind = "raw-dylib")]
unsafe extern "system" {
    fn Record(id: u32, reason: u32, reserved: usize, module: usize, ready: u32);
}
#[cfg(not(init_back))]
#[link(name = "init_back", kind = "raw-dylib")]
unsafe extern "system" {
    fn BackReady() -> u32;
}
static mut STATE: u32 = 0;
#[cfg_attr(init_back, unsafe(export_name = "BackReady"))]
#[cfg_attr(not(init_back), unsafe(export_name = "Ready"))]
pub extern "system" fn ready() -> u32 {
    unsafe { STATE }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn initialize(module: usize, reason: u32, reserved: usize) -> i32 {
    unsafe {
        if reason == 1 {
            STATE = 1;
        }
        if reason == 0 {
            STATE = 0;
        }
        let ready = {
            #[cfg(init_back)]
            {
                STATE
            }
            #[cfg(not(init_back))]
            {
                BackReady()
            }
        };
        let id = if cfg!(init_back) {
            1
        } else if cfg!(init_fail) {
            3
        } else {
            2
        };
        Record(id, reason, reserved, module, ready);
        if reason == 1 && (module == 0 || ready != 1 || cfg!(init_fail)) {
            0
        } else {
            1
        }
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
