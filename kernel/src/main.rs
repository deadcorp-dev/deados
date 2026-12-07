#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

#[path = "arch/x86_64/mod.rs"]
mod arch;
mod drivers;
mod init;
#[path = "io/runtime.rs"]
mod io;
#[path = "process/runtime.rs"]
mod process;
mod syscall;

#[unsafe(no_mangle)]
unsafe extern "C" fn kernel_main(magic: u32, address: u32) -> ! {
    // SAFETY: entry.S establishes the processor, stack and immutable boot loan.
    unsafe { init::start(magic, address) }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    use core::fmt::Write;
    let _ = writeln!(drivers::serial::Serial::emergency(), "deados: panic {info}");
    arch::stop(0x11)
}
