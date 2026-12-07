//! Authored callback observer, retained independently of the observed DLLs.
#![no_std]
use core::ffi::c_void;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Event {
    pub id: u32,
    pub reason: u32,
    pub reserved: u32,
    pub ready: u32,
    pub module: u64,
    pub sequence: u64,
}
static mut EVENTS: [Event; 64] = [Event {
    id: 0,
    reason: 0,
    reserved: 0,
    ready: 0,
    module: 0,
    sequence: 0,
}; 64];
static mut COUNT: usize = 0;
static mut OUTPUT: usize = 0;
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetEnvironmentVariableW(name: *const u16, out: *mut u16, count: u32) -> u32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: *const c_void,
        creation: u32,
        flags: u32,
        template: usize,
    ) -> usize;
    fn WriteFile(
        file: usize,
        data: *const c_void,
        bytes: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn FlushFileBuffers(file: usize) -> i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Record(
    id: u32,
    reason: u32,
    reserved: usize,
    module: usize,
    ready: u32,
) {
    unsafe {
        let event = Event {
            id,
            reason,
            reserved: u32::from(reserved != 0),
            ready,
            module: module as u64,
            sequence: COUNT as u64,
        };
        if COUNT < 64 {
            (&raw mut EVENTS).cast::<Event>().add(COUNT).write(event);
            COUNT += 1;
        }
        if OUTPUT == 0 {
            let name: [u16; 18] = [
                68, 69, 65, 68, 79, 83, 95, 73, 78, 73, 84, 95, 84, 82, 65, 67, 69, 0,
            ];
            let mut path = [0u16; 512];
            let n = GetEnvironmentVariableW(name.as_ptr(), path.as_mut_ptr(), 512);
            OUTPUT = if n != 0 && n < 512 {
                CreateFileW(path.as_ptr(), 0x40000000, 7, core::ptr::null(), 2, 0x80, 0)
            } else {
                usize::MAX
            };
        }
        if OUTPUT != usize::MAX {
            let mut n = 0;
            WriteFile(
                OUTPUT,
                (&raw const event).cast(),
                size_of::<Event>() as u32,
                &mut n,
                core::ptr::null_mut(),
            );
            FlushFileBuffers(OUTPUT);
        }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn Count() -> u32 {
    unsafe { COUNT as u32 }
}
#[unsafe(no_mangle)]
pub extern "system" fn Reset() {
    unsafe {
        COUNT = 0;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadEvent(index: u32, out: *mut Event) -> i32 {
    if out.is_null() || index as usize >= unsafe { COUNT } {
        return 0;
    }
    unsafe {
        out.write(
            (&raw const EVENTS)
                .cast::<Event>()
                .add(index as usize)
                .read(),
        );
    }
    1
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(destination: *mut c_void, value: i32, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe {
            destination.cast::<u8>().add(i).write_volatile(value as u8);
        }
    }
    destination
}
