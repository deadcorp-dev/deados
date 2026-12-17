//! Build this file once as tlsdep.dll (--cfg dependency) and once as an
//! executable. The import forces both TLS templates into the startup graph.
#![no_std]
#![no_main]

type Callback = unsafe extern "system" fn(usize, u32, usize);
#[repr(C)]
pub struct Directory {
    start: *const u32,
    end: *const u32,
    index: *mut u32,
    callbacks: *const Option<Callback>,
    zero: u32,
    flags: u32,
}
const _: () = {
    assert!(size_of::<Directory>() == size_of::<usize>() * 4 + 8);
    assert!(core::mem::offset_of!(Directory, index) == size_of::<usize>() * 2);
};
static INITIAL: [u32; 2] = [if cfg!(dependency) { 41 } else { 0x80000000 }, 0];
static mut INDEX: u32 = u32::MAX;
static CALLBACKS: [Option<Callback>; 2] = [Some(notify), None];
#[unsafe(no_mangle)]
pub static mut _tls_used: Directory = Directory {
    start: INITIAL.as_ptr(),
    end: INITIAL.as_ptr().wrapping_add(2),
    index: &raw mut INDEX,
    callbacks: CALLBACKS.as_ptr(),
    zero: 0,
    flags: 0x00300000,
};
unsafe fn block(index: usize) -> *mut u32 {
    let vector: *mut *mut u32;
    unsafe {
        #[cfg(target_arch = "x86_64")]
        core::arch::asm!("mov {},gs:[0x58]",out(reg) vector,options(nostack,readonly));
        #[cfg(target_arch = "x86")]
        core::arch::asm!("mov {},fs:[0x2c]",out(reg) vector,options(nostack,readonly));
        vector.add(index).read_volatile()
    }
}
unsafe extern "system" fn notify(_: usize, reason: u32, _: usize) {
    if reason == 1 {
        unsafe {
            let index = (&raw const INDEX).read_volatile();
            if index != u32::MAX {
                let p = block(index as usize);
                if p.read_volatile() == INITIAL[0] && p.add(1).read_volatile() == 0 {
                    p.add(1).write_volatile(1);
                }
            }
        }
    }
}
#[cfg(dependency)]
#[unsafe(no_mangle)]
pub extern "C" fn DependencySlot() -> u32 {
    unsafe {
        let index = (&raw const INDEX).read_volatile();
        if index == u32::MAX {
            return 101;
        }
        let p = block(index as usize);
        if p.read_volatile() != 41 {
            return 102;
        }
        if p.add(1).read_volatile() != 1 {
            return 103;
        }
        index
    }
}
#[cfg(dependency)]
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_: usize, _: u32, _: usize) -> i32 {
    i32::from(unsafe { GetCurrentThreadId() } != 0)
}
#[cfg(not(dependency))]
#[link(name = "tlsdep", kind = "raw-dylib")]
unsafe extern "C" {
    fn DependencySlot() -> u32;
}
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "kernel32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(target_arch = "x86_64", link(name = "kernel32", kind = "raw-dylib"))]
unsafe extern "system" {
    #[cfg(dependency)]
    fn GetCurrentThreadId() -> u32;
    #[cfg(not(dependency))]
    fn ExitProcess(code: u32) -> !;
}
#[cfg(not(dependency))]
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        if (&raw const INDEX).read_volatile() != 0 {
            ExitProcess(1)
        }
        let first = block(0);
        if first.read_volatile() != 0x80000000 || first.add(1).read_volatile() != 1 {
            ExitProcess(2)
        }
        let dep = DependencySlot();
        if dep == 0 {
            ExitProcess(3)
        }
        if dep >= 100 {
            ExitProcess(dep)
        }
        if first.read_volatile() != 0x80000000 {
            ExitProcess(4)
        }
        ExitProcess(0)
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop()
    }
}
