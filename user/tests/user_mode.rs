//! Executable source for the real PE/user-mode/kernel-boundary verification.
#![no_std]
#![no_main]
use core::arch::asm;
#[repr(C)]
struct UnicodeString {length:u16,maximum:u16,padding:u32,buffer:*const u16}
static TEXT:[u16;19]=[68,101,97,100,79,83,32,117,115,101,114,32,112,114,111,99,101,115,115];
unsafe fn call(service:u64,first:u64,second:u64)->u64 {
    let mut status=service;
    unsafe {asm!("syscall",inlateout("rax")status,in("r10")first,in("rdx")second,
        lateout("rcx") _,lateout("r11") _,options(nostack));}
    status
}
#[unsafe(no_mangle)]
pub extern "system" fn start()->! {
    let selector:u16;
    unsafe {asm!("mov {0:x}, cs",out(reg)selector,options(nomem,nostack,preserves_flags));}
    let yielded=unsafe {call(0x46,u64::from(selector),0)};
    let string=UnicodeString {length:38,maximum:38,padding:0,buffer:TEXT.as_ptr()};
    let displayed=unsafe {call(0x31,(&raw const string) as u64,0)};
    unsafe {call(0x2c,u64::MAX,u64::from(yielded!=0 || displayed!=0));}
    loop {core::hint::spin_loop();}
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>)->! {
    unsafe {call(0x2c,u64::MAX,1);}
    loop {core::hint::spin_loop();}
}
