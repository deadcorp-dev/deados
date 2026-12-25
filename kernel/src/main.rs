#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

mod arch;
#[cfg(target_arch = "x86_64")]
mod drivers;
// Drivers offer more than this kernel uses so far.
#[cfg(target_arch = "riscv64")]
#[allow(dead_code, unused_imports)]
#[path = "drivers/riscv64.rs"]
mod drivers;
#[cfg(target_arch = "x86_64")]
mod init;
#[cfg(target_arch = "x86_64")]
#[path = "io/runtime.rs"]
mod io;
#[cfg(target_arch = "x86_64")]
#[path = "process/runtime.rs"]
mod process;
#[cfg(target_arch = "x86_64")]
mod syscall;

#[cfg(target_arch = "x86_64")]
#[unsafe(no_mangle)]
unsafe extern "C" fn kernel_main(magic: u32, address: u32, slide: u64) -> ! {
    arch::physical::set_image_slide(slide);
    // SAFETY: entry.S establishes the processor, stack and immutable boot loan.
    unsafe { init::start(magic, address) }
}

#[cfg(target_arch = "x86_64")]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    drivers::bootlog::fatal(format_args!("deados: panic {info}"));
    arch::stop(0x11)
}

#[cfg(not(any(
    target_arch = "x86_64",
    target_arch = "aarch64",
    target_arch = "riscv64"
)))]
compile_error!("DeadOS has no kernel entry for this architecture");
