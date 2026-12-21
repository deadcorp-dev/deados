//! Architecture boundary of the shared provider: the system-service transport
//! and TEB/PEB/process-parameter access. Every other module is written once
//! for both pointer widths.
//!
//! x64 enters a service with SYSCALL (RAX number; R10, RDX, R8, R9; later
//! arguments from RSP+40). A 32-bit thread stores the same four register
//! arguments as 64-bit slots at [ESP+8..ESP+40) and later ones at
//! [ESP+40+8n], enters with INT 0x2E and receives a 64-bit result in EDX:EAX.
//! As on WoW64, this layer owns that conversion; the kernel performs none.
use core::arch::asm;
use core::mem::offset_of;

/// All guest threads currently run on the BSP. CPUID serializes the
/// instruction stream on this logical processor for both guest ABIs.
pub(crate) fn serialize_instructions() {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::__cpuid;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::__cpuid;
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
    core::hint::black_box(__cpuid(0));
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
}

/// Service with up to eleven 64-bit arguments; returns the full 64-bit result.
#[cfg(target_arch = "x86_64")]
#[inline]
pub(crate) unsafe fn service(number: u64, arguments: &[u64]) -> u64 {
    let mut slots = [0u64; 11];
    slots[..arguments.len()].copy_from_slice(arguments);
    let result: u64;
    unsafe {
        if arguments.len() <= 4 {
            asm!("syscall", inlateout("rax") number => result, in("r10") slots[0],
                in("rdx") slots[1], in("r8") slots[2], in("r9") slots[3],
                lateout("rcx") _, lateout("r11") _, options(nostack));
        } else {
            asm!("sub rsp, 104",
                "mov rcx, [{extra}]", "mov [rsp+40], rcx", "mov rcx, [{extra}+8]", "mov [rsp+48], rcx",
                "mov rcx, [{extra}+16]", "mov [rsp+56], rcx", "mov rcx, [{extra}+24]", "mov [rsp+64], rcx",
                "mov rcx, [{extra}+32]", "mov [rsp+72], rcx", "mov rcx, [{extra}+40]", "mov [rsp+80], rcx",
                "mov rcx, [{extra}+48]", "mov [rsp+88], rcx", "syscall", "add rsp, 104",
                extra = in(reg) slots[4..].as_ptr(), inlateout("rax") number => result,
                in("r10") slots[0], in("rdx") slots[1], in("r8") slots[2], in("r9") slots[3],
                out("rcx") _, lateout("r11") _);
        }
    }
    result
}

/// Service with up to eleven 64-bit arguments; returns the full 64-bit result.
#[cfg(target_arch = "x86")]
#[inline]
pub(crate) unsafe fn service(number: u64, arguments: &[u64]) -> u64 {
    // Slot 0 stands where a native caller's return address would be.
    let mut frame = [0u64; 12];
    frame[1..1 + arguments.len()].copy_from_slice(arguments);
    let low: u32;
    let high: u32;
    unsafe {
        // The kernel takes no user-stack space below ESP and preserves every
        // register except EAX and EDX.
        asm!("mov {saved}, esp", "mov esp, {frame}", "int 0x2e", "mov esp, {saved}",
            frame = in(reg) frame.as_mut_ptr(), saved = out(reg) _,
            inlateout("eax") number as u32 => low, lateout("edx") high);
    }
    (u64::from(high) << 32) | u64::from(low)
}

/// A handle or other signed pointer-sized value in its 64-bit service slot.
/// Pseudo handles such as -1 must stay negative for a 32-bit caller.
#[inline]
pub(crate) const fn signed(value: usize) -> u64 {
    value as isize as i64 as u64
}

/// TEB and PEB field offsets (public symbols; TEB32 and PEB32 for x86).
pub(crate) mod offsets {
    #[cfg(target_pointer_width = "64")]
    mod width {
        pub const TEB_STACK_BASE: usize = 0x08;
        pub const TEB_STACK_LIMIT: usize = 0x10;
        pub const TEB_PROCESS_ID: usize = 0x40;
        pub const TEB_THREAD_ID: usize = 0x48;
        pub const TEB_TLS_POINTER: usize = 0x58;
        pub const TEB_PEB: usize = 0x60;
        pub const TEB_LAST_ERROR: usize = 0x68;
        pub const TEB_FLS_DATA: usize = 0x17c8;
        pub const PEB_IMAGE_BASE: usize = 0x10;
        pub const PEB_LDR: usize = 0x18;
        pub const PEB_LOADER_LOCK: usize = 0x110;
        pub const PEB_PARAMETERS: usize = 0x20;
        pub const PEB_PROCESS_HEAP: usize = 0x30;
        pub const PEB_OS_MAJOR_VERSION: usize = 0x118;
        pub const PEB_OS_MINOR_VERSION: usize = 0x11c;
        pub const PEB_OS_BUILD_NUMBER: usize = 0x120;
        pub const PEB_OS_CSD_VERSION: usize = 0x122;
        pub const PEB_OS_PLATFORM_ID: usize = 0x124;
    }
    #[cfg(target_pointer_width = "32")]
    mod width {
        pub const TEB_STACK_BASE: usize = 0x04;
        pub const TEB_STACK_LIMIT: usize = 0x08;
        pub const TEB_PROCESS_ID: usize = 0x20;
        pub const TEB_THREAD_ID: usize = 0x24;
        pub const TEB_TLS_POINTER: usize = 0x2c;
        pub const TEB_PEB: usize = 0x30;
        pub const TEB_LAST_ERROR: usize = 0x34;
        pub const TEB_FLS_DATA: usize = 0xfb4;
        pub const PEB_IMAGE_BASE: usize = 0x08;
        pub const PEB_LDR: usize = 0x0c;
        pub const PEB_LOADER_LOCK: usize = 0xa0;
        pub const PEB_PARAMETERS: usize = 0x10;
        pub const PEB_PROCESS_HEAP: usize = 0x18;
        pub const PEB_OS_MAJOR_VERSION: usize = 0xa4;
        pub const PEB_OS_MINOR_VERSION: usize = 0xa8;
        pub const PEB_OS_BUILD_NUMBER: usize = 0xac;
        pub const PEB_OS_CSD_VERSION: usize = 0xae;
        pub const PEB_OS_PLATFORM_ID: usize = 0xb0;
    }
    pub use width::*;
}

/// Read a pointer-sized TEB field of the current thread.
#[inline]
pub(crate) fn teb_word(offset: usize) -> usize {
    let value: usize;
    unsafe {
        #[cfg(target_arch = "x86_64")]
        asm!("mov {}, gs:[{}]", out(reg) value, in(reg) offset, options(nostack, readonly, preserves_flags));
        #[cfg(target_arch = "x86")]
        asm!("mov {}, fs:[{}]", out(reg) value, in(reg) offset, options(nostack, readonly, preserves_flags));
    }
    value
}

/// Read a 32-bit TEB field of the current thread.
#[inline]
pub(crate) fn teb_u32(offset: usize) -> u32 {
    let value: u32;
    unsafe {
        #[cfg(target_arch = "x86_64")]
        asm!("mov {:e}, gs:[{}]", out(reg) value, in(reg) offset, options(nostack, readonly, preserves_flags));
        #[cfg(target_arch = "x86")]
        asm!("mov {:e}, fs:[{}]", out(reg) value, in(reg) offset, options(nostack, readonly, preserves_flags));
    }
    value
}

/// Write a 32-bit TEB field of the current thread.
#[inline]
pub(crate) fn set_teb_u32(offset: usize, value: u32) {
    unsafe {
        #[cfg(target_arch = "x86_64")]
        asm!("mov gs:[{}], {:e}", in(reg) offset, in(reg) value, options(nostack, preserves_flags));
        #[cfg(target_arch = "x86")]
        asm!("mov fs:[{}], {:e}", in(reg) offset, in(reg) value, options(nostack, preserves_flags));
    }
}

#[inline]
pub(crate) fn peb() -> *mut u8 {
    teb_word(offsets::TEB_PEB) as *mut u8
}

/// UNICODE_STRING in the process's own pointer width.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct UnicodeString {
    pub length: u16,
    pub maximum: u16,
    pub buffer: *mut u16,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Directory {
    pub path: UnicodeString,
    pub handle: usize,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct DriveDirectory {
    pub flags: u16,
    pub length: u16,
    pub timestamp: u32,
    pub path: UnicodeString,
}
/// RTL_USER_PROCESS_PARAMETERS in the process's pointer width. The kernel
/// serializes the same layout (crates/parameters, from Wine's declarations).
#[repr(C)]
pub(crate) struct ProcessParameters {
    pub allocation: u32,
    pub size: u32,
    pub flags: u32,
    pub debug_flags: u32,
    pub console: usize,
    pub console_flags: u32,
    pub input: usize,
    pub output: usize,
    pub error: usize,
    pub current: Directory,
    pub dll: UnicodeString,
    pub image: UnicodeString,
    pub command: UnicodeString,
    pub environment: *mut u16,
    /// StartingX, StartingY, CountX, CountY, CountCharsX, CountCharsY,
    /// FillAttribute, WindowFlags, ShowWindowFlags.
    pub window: [u32; 9],
    pub title: UnicodeString,
    pub desktop: UnicodeString,
    pub shell: UnicodeString,
    pub runtime: UnicodeString,
    pub drives: [DriveDirectory; 32],
    pub environment_size: usize,
}
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(offset_of!(ProcessParameters, input) == 0x20);
    assert!(offset_of!(ProcessParameters, current) == 0x38);
    assert!(offset_of!(ProcessParameters, command) == 0x70);
    assert!(offset_of!(ProcessParameters, environment) == 0x80);
    assert!(offset_of!(ProcessParameters, window) == 0x88);
    assert!(offset_of!(ProcessParameters, title) == 0xb0);
    assert!(offset_of!(ProcessParameters, runtime) == 0xe0);
    assert!(offset_of!(ProcessParameters, environment_size) == 0x3f0);
};
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(offset_of!(ProcessParameters, input) == 0x18);
    assert!(offset_of!(ProcessParameters, current) == 0x24);
    assert!(offset_of!(ProcessParameters, image) == 0x38);
    assert!(offset_of!(ProcessParameters, command) == 0x40);
    assert!(offset_of!(ProcessParameters, environment) == 0x48);
    assert!(offset_of!(ProcessParameters, environment_size) == 0x290);
};

#[inline]
pub(crate) fn parameters() -> *mut ProcessParameters {
    unsafe { peb().add(offsets::PEB_PARAMETERS).cast::<*mut ProcessParameters>().read() }
}
