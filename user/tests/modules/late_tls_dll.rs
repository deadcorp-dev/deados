//! PE static TLS fixture for late_tls_services. Build with and without
//! --cfg reject_attach to exercise the loader's failed attach path.
//! --cfg wide gives late_tls_growth a template of several pages.
#![no_std]
use deados_bindings::GetCurrentThreadId;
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
const _: () = assert!(size_of::<Directory>() == size_of::<usize>() * 4 + 8);
const WORDS: usize = if cfg!(wide) { 6000 } else { 1 };
static INITIAL: [u32; WORDS] = {
    let mut words = [0; WORDS];
    words[WORDS - 1] = 77;
    words[0] = 40;
    words
};
static mut INDEX: u32 = 0;
static CALLBACKS: [Option<Callback>; 2] = [Some(notify), None];
#[unsafe(no_mangle)]
pub static mut _tls_used: Directory = Directory {
    start: (&raw const INITIAL).cast(),
    end: (&raw const INITIAL).wrapping_add(1).cast(),
    index: &raw mut INDEX,
    callbacks: CALLBACKS.as_ptr(),
    zero: 0,
    flags: 0x00300000,
};
unsafe fn block() -> *mut u32 {
    unsafe {
        let vector: *mut *mut u32;
        // TEB.ThreadLocalStoragePointer, as used by PE static TLS code.
        #[cfg(target_arch = "x86_64")]
        core::arch::asm!("mov {},gs:[0x58]",out(reg) vector,options(nostack,readonly));
        #[cfg(target_arch = "x86")]
        core::arch::asm!("mov {},fs:[0x2c]",out(reg) vector,options(nostack,readonly));
        *vector.add((&raw const INDEX).read_volatile() as usize)
    }
}
/// Read the word at `index` of the calling thread's block.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Word(index: usize) -> u32 {
    unsafe { block().add(index % WORDS).read_volatile() }
}
/// Change every word of the calling thread's block.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Fill(value: u32) {
    for index in 0..WORDS {
        unsafe { block().add(index).write_volatile(value) }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Exchange(value: u32) -> u32 {
    unsafe {
        let block = block();
        let before = block.read_volatile();
        block.write_volatile(value);
        before
    }
}
unsafe extern "system" fn notify(_: usize, reason: u32, _: usize) {
    if matches!(reason, 1 | 2) {
        unsafe {
            let initial = Exchange(0);
            Exchange(initial.wrapping_add(reason));
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllMain(_: usize, reason: u32, _: usize) -> i32 {
    if reason != 1 {
        return 1;
    }
    i32::from(
        unsafe { GetCurrentThreadId() } != 0
            && unsafe { Exchange(41) } == 41
            && !cfg!(reject_attach),
    )
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop()
    }
}
