//! Run the same module name, load and search checks on Windows and DeadOS.
//!
//! The probe's directory holds module_name_dll.rs built for the probe's
//! machine as modansi.dll and for the other machine as wrongarch.dll and
//! skiparch.dll. Its `sub` directory holds the probe-machine build as
//! dirdll.dll and skiparch.dll. Nothing else of those names may be on the
//! search path.
#![no_std]
#![no_main]

use core::{ffi::c_void, ptr::null_mut};
use deados_bindings::*;

#[cfg(target_arch = "x86")]
core::arch::global_asm!(include_str!("../../win32/src/stack32.S"));
#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));

const SENTINEL: u32 = 0x711;
const FILL: u8 = 0x5a;
const INVALID_PARAMETER: u32 = 87;
const INSUFFICIENT_BUFFER: u32 = 122;
const MOD_NOT_FOUND: u32 = 126;
const BAD_EXE_FORMAT: u32 = 193;
/// The system directory a process names its system DLLs by. A 32-bit
/// process on Windows sees System32, which WoW64 redirects to SysWOW64.
const SYSTEM: &[u8] = b"system32";

fn require(value: bool, code: u32) {
    if !value {
        unsafe { ExitProcess(code) }
    }
}

fn error() -> u32 {
    unsafe { GetLastError() }
}

fn preset() {
    unsafe { SetLastError(SENTINEL) }
}

fn same_text(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
}

/// The directory and leaf of a full path, without the separator.
fn split(path: &[u8]) -> (&[u8], &[u8]) {
    let at = path.iter().rposition(|&c| c == b'\\').unwrap_or(0);
    (&path[..at], &path[at + 1..])
}

/// A NUL-terminated wide string built from the probe's directory.
struct Wide {
    units: [u16; 600],
    length: usize,
}

impl Wide {
    fn new(text: &[u8]) -> Self {
        let mut wide = Wide {
            units: [0; 600],
            length: 0,
        };
        wide.push(text);
        wide
    }
    fn push(&mut self, text: &[u8]) -> &mut Self {
        for &byte in text {
            self.units[self.length] = u16::from(byte);
            self.length += 1;
        }
        self.units[self.length] = 0;
        self
    }
    fn as_ptr(&self) -> *const u16 {
        self.units.as_ptr()
    }
}

struct Path {
    bytes: [u8; 600],
    length: usize,
}

impl Path {
    fn text(&self) -> &[u8] {
        &self.bytes[..self.length]
    }
}

/// GetModuleFileNameA with a buffer the caller can inspect past the result.
unsafe fn ansi_name(module: Handle) -> Path {
    let mut path = Path {
        bytes: [FILL; 600],
        length: 0,
    };
    preset();
    let length = unsafe { GetModuleFileNameA(module, path.bytes.as_mut_ptr(), 600) } as usize;
    require(length > 0 && length < 599, 900);
    require(error() == 0, 901);
    require(path.bytes[length] == 0, 902);
    path.length = length;
    path
}

/// The executable's own name: A and W agree, and truncation reports the
/// buffer size with ERROR_INSUFFICIENT_BUFFER after a NUL-terminated prefix.
unsafe fn own_name() -> Path {
    let mut wide = [0xa5a5u16; 600];
    preset();
    let length = unsafe { GetModuleFileNameW(null_mut(), wide.as_mut_ptr(), 600) } as usize;
    require(length > 3 && length < 590, 100);
    require(error() == 0, 101);
    require(wide[length] == 0 && wide[length + 1] == 0xa5a5, 102);
    let path = unsafe { ansi_name(null_mut()) };
    require(path.length == length, 103);
    require(
        wide[..length]
            .iter()
            .zip(path.text())
            .all(|(&w, &a)| w < 128 && w == u16::from(a)),
        104,
    );
    let size = length as u32;
    for (capacity, code) in [(size + 1, 110), (size, 120), (1, 130), (0, 140)] {
        let mut bytes = [FILL; 600];
        preset();
        let result = unsafe { GetModuleFileNameA(null_mut(), bytes.as_mut_ptr(), capacity) };
        let copied = capacity.min(size + 1) as usize;
        if capacity > size {
            require(result == size && error() == 0, code);
        } else {
            require(
                result == capacity && error() == INSUFFICIENT_BUFFER,
                code + 1,
            );
        }
        if copied > 0 {
            require(bytes[copied - 1] == 0, code + 2);
            require(bytes[..copied - 1] == path.bytes[..copied - 1], code + 3);
        }
        require(bytes[copied] == FILL, code + 4);
        let mut units = [0xa5a5u16; 600];
        preset();
        let result = unsafe { GetModuleFileNameW(null_mut(), units.as_mut_ptr(), capacity) };
        if capacity > size {
            require(result == size && error() == 0, code + 5);
        } else {
            require(
                result == capacity && error() == INSUFFICIENT_BUFFER,
                code + 6,
            );
        }
        if copied > 0 {
            require(units[copied - 1] == 0, code + 7);
            require(units[..copied - 1] == wide[..copied - 1], code + 8);
        }
        require(units[copied] == 0xa5a5, code + 9);
    }
    preset();
    require(
        unsafe { GetModuleFileNameA(null_mut(), core::ptr::null_mut(), 0) } == 0,
        150,
    );
    require(error() == INSUFFICIENT_BUFFER, 151);
    preset();
    require(
        unsafe { GetModuleFileNameW(null_mut(), core::ptr::null_mut(), 0) } == 0,
        152,
    );
    require(error() == INSUFFICIENT_BUFFER, 153);
    // An address inside the image is not a module handle.
    let inside = unsafe { GetModuleHandleW(core::ptr::null()) }.wrapping_byte_add(0x1000);
    let mut bytes = [FILL; 600];
    preset();
    require(
        unsafe { GetModuleFileNameA(inside, bytes.as_mut_ptr(), 600) } == 0,
        160,
    );
    require(error() == MOD_NOT_FOUND, 161);
    preset();
    require(
        unsafe { GetModuleFileNameA(inside, bytes.as_mut_ptr(), 0) } == 0,
        162,
    );
    require(error() == INSUFFICIENT_BUFFER, 163);
    path
}

/// A system module names this machine's system directory in both forms.
unsafe fn system_name() {
    let kernel32 = Wide::new(b"kernel32.dll");
    let module = unsafe { GetModuleHandleW(kernel32.as_ptr()) };
    require(!module.is_null(), 200);
    let path = unsafe { ansi_name(module) };
    let mut wide = [0u16; 600];
    let length = unsafe { GetModuleFileNameW(module, wide.as_mut_ptr(), 600) } as usize;
    require(length == path.length, 201);
    require(
        wide[..length]
            .iter()
            .zip(path.text())
            .all(|(&w, &a)| w == u16::from(a)),
        202,
    );
    let (directory, leaf) = split(path.text());
    require(same_text(leaf, b"kernel32.dll"), 203);
    require(same_text(split(directory).1, SYSTEM), 204);
}

unsafe fn procedure(module: Handle, name: &[u8]) -> usize {
    let address = unsafe { GetProcAddress(module, name.as_ptr()) };
    require(!address.is_null(), 390);
    address as usize
}

/// One process attach, whose lpReserved was NULL, as module_name_dll.rs
/// reports it.
const ATTACHED: u32 = 1 | (1 | 1 << 8) << 8;

unsafe fn state(module: Handle) -> u32 {
    let state: unsafe extern "system" fn() -> u32 =
        unsafe { core::mem::transmute(procedure(module, b"State\0")) };
    unsafe { state() }
}

/// Loading by bare name searches the application directory first, a loaded
/// name is reused in any case, and the last reference unloads it.
unsafe fn load_ansi(directory: &[u8]) {
    let invalid: [(unsafe fn() -> Handle, u32); 6] = [
        (|| unsafe { LoadLibraryA(core::ptr::null()) }, 300),
        (|| unsafe { LoadLibraryA(b"\0".as_ptr()) }, 302),
        (
            || unsafe { LoadLibraryExA(core::ptr::null(), null_mut(), 0) },
            304,
        ),
        (
            || unsafe { LoadLibraryExA(b"\0".as_ptr(), null_mut(), 0) },
            306,
        ),
        (
            || unsafe { LoadLibraryExW([0u16].as_ptr(), null_mut(), 0) },
            308,
        ),
        (
            || unsafe { LoadLibraryExA(b"modansi.dll\0".as_ptr(), 1 as Handle, 0) },
            310,
        ),
    ];
    for (call, code) in invalid {
        preset();
        require(unsafe { call() }.is_null(), code);
        require(error() == INVALID_PARAMETER, code + 1);
    }
    preset();
    let module = unsafe { LoadLibraryA(b"modansi.dll\0".as_ptr()) };
    require(!module.is_null(), 320);
    require(error() == SENTINEL, 321);
    require(unsafe { state(module) } == ATTACHED, 322);
    let path = unsafe { ansi_name(module) };
    let (parent, leaf) = split(path.text());
    require(
        same_text(parent, directory) && same_text(leaf, b"modansi.dll"),
        323,
    );
    require(
        unsafe { LoadLibraryA(b"MODANSI\0".as_ptr()) } == module,
        324,
    );
    require(
        unsafe { LoadLibraryExA(b"modansi.dll\0".as_ptr(), null_mut(), 0) } == module,
        325,
    );
    require(unsafe { state(module) } == ATTACHED, 326);
    let value: unsafe extern "system" fn() -> u32 =
        unsafe { core::mem::transmute(procedure(module, b"Value\0")) };
    require(unsafe { value() } == 0x5151, 327);
    let slot: unsafe extern "system" fn(*mut u32) =
        unsafe { core::mem::transmute(procedure(module, b"SetDetachSlot\0")) };
    static mut DETACHED: u32 = 0;
    unsafe { slot(&raw mut DETACHED) };
    let read = || unsafe { (&raw const DETACHED).read_volatile() };
    require(unsafe { FreeLibrary(module) } != 0 && read() == 0, 330);
    require(unsafe { FreeLibrary(module) } != 0 && read() == 0, 331);
    require(unsafe { FreeLibrary(module) } != 0, 332);
    require(read() == 0xd1, 333);
    let name = Wide::new(b"modansi.dll");
    preset();
    require(unsafe { GetModuleHandleW(name.as_ptr()) }.is_null(), 334);
    require(error() == MOD_NOT_FOUND, 335);
    // A new load maps fresh image data.
    let module = unsafe { LoadLibraryExA(b"modansi.dll\0".as_ptr(), null_mut(), 0) };
    require(!module.is_null(), 340);
    require(unsafe { state(module) } == ATTACHED, 341);
    require(unsafe { FreeLibrary(module) } != 0, 342);

    preset();
    require(
        unsafe { LoadLibraryA(b"nosuch.dll\0".as_ptr()) }.is_null(),
        350,
    );
    require(error() == MOD_NOT_FOUND, 351);
    preset();
    require(
        unsafe { LoadLibraryA(b"wrongarch.dll\0".as_ptr()) }.is_null(),
        352,
    );
    require(error() == BAD_EXE_FORMAT, 353);

    // A system DLL that is not yet loaded comes from this machine's directory.
    let user32 = Wide::new(b"user32.dll");
    require(unsafe { GetModuleHandleW(user32.as_ptr()) }.is_null(), 360);
    let module = unsafe { LoadLibraryA(b"user32.dll\0".as_ptr()) };
    require(!module.is_null(), 361);
    let path = unsafe { ansi_name(module) };
    let (parent, leaf) = split(path.text());
    require(same_text(leaf, b"user32.dll"), 362);
    require(same_text(split(parent).1, SYSTEM), 363);
    require(unsafe { FreeLibrary(module) } != 0, 364);
}

/// Load dirdll.dll and check where it came from, or that it was not found.
unsafe fn dirdll(found: Option<&[u8]>, code: u32) {
    preset();
    let module = unsafe { LoadLibraryA(b"dirdll.dll\0".as_ptr()) };
    match found {
        Some(directory) => {
            require(!module.is_null(), code);
            let path = unsafe { ansi_name(module) };
            require(same_text(split(path.text()).0, directory), code + 1);
            require(unsafe { FreeLibrary(module) } != 0, code + 2);
        }
        None => {
            require(module.is_null(), code + 3);
            require(error() == MOD_NOT_FOUND, code + 4);
        }
    }
}

unsafe fn set_directory(path: *const u16, code: u32) {
    preset();
    require(unsafe { SetDllDirectoryW(path) } != 0, code);
    require(error() == SENTINEL, code + 1);
}

unsafe fn change_directory(path: &Wide, code: u32) {
    require(unsafe { SetCurrentDirectoryW(path.as_ptr()) } != 0, code);
}

/// The DLL directory follows the application directory and replaces the
/// current directory; a relative one resolves against the current directory
/// at load time. An empty string only removes the current directory.
unsafe fn search(directory: &[u8]) {
    let mut sub = [0u8; 600];
    sub[..directory.len()].copy_from_slice(directory);
    sub[directory.len()..directory.len() + 4].copy_from_slice(b"\\sub");
    let sub = &sub[..directory.len() + 4];
    let home = Wide::new(directory);
    let nested = Wide::new(sub);
    unsafe {
        change_directory(&home, 400);
        dirdll(None, 401);
        set_directory(nested.as_ptr(), 410);
        dirdll(Some(sub), 412);
        preset();
        require(SetDllDirectoryW(Wide::new(b"a;b").as_ptr()) == 0, 420);
        require(error() == INVALID_PARAMETER, 421);
        dirdll(Some(sub), 422);
        set_directory(core::ptr::null(), 430);
        dirdll(None, 432);
        change_directory(&nested, 440);
        dirdll(Some(sub), 441);
        set_directory(Wide::new(b"").as_ptr(), 450);
        dirdll(None, 452);
        set_directory(core::ptr::null(), 460);
        dirdll(Some(sub), 462);
        change_directory(&home, 470);
        set_directory(Wide::new(b"sub").as_ptr(), 471);
        dirdll(Some(sub), 473);
        change_directory(&nested, 480);
        dirdll(None, 481);
        set_directory(core::ptr::null(), 490);
        change_directory(&home, 492);
    }
    static mut LONG: [u16; 32768] = [0; 32768];
    let long = unsafe { &mut *(&raw mut LONG) };
    long[..32767].fill(u16::from(b'x'));
    long[32766] = 0;
    unsafe { set_directory(long.as_ptr(), 495) };
    long[32766] = u16::from(b'x');
    long[32767] = 0;
    preset();
    require(unsafe { SetDllDirectoryW(long.as_ptr()) } == 0, 497);
    require(error() == INVALID_PARAMETER, 498);
    unsafe { set_directory(core::ptr::null(), 499) };
}

/// skiparch.dll in the application directory is built for the other
/// machine; the one in `sub`, then the current directory, is loadable.
unsafe fn other_machine(directory: &[u8]) -> u32 {
    let mut sub = Wide::new(directory);
    sub.push(b"\\sub");
    unsafe { change_directory(&sub, 500) };
    preset();
    let module = unsafe { LoadLibraryA(b"skiparch.dll\0".as_ptr()) };
    let result = if module.is_null() {
        // 0x10000 | error: the search stopped at the other machine's DLL.
        0x10000 | error()
    } else {
        let path = unsafe { ansi_name(module) };
        let loaded = split(path.text()).0;
        unsafe { FreeLibrary(module) };
        u32::from(loaded.len() == directory.len() + 4)
    };
    unsafe { change_directory(&Wide::new(directory), 501) };
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn start() -> ! {
    unsafe {
        let path = own_name();
        let directory = split(path.text()).0;
        system_name();
        load_ansi(directory);
        search(directory);
        let skipped = other_machine(directory);
        if skipped != EXPECT_OTHER_MACHINE {
            ExitProcess(0x5000_0000 | skipped)
        }
        preset();
        require(FreeResource(null_mut()) == 0 && error() == SENTINEL, 600);
        require(
            FreeResource(0x1234 as Handle) == 0 && error() == SENTINEL,
            601,
        );
        ExitProcess(0)
    }
}

/// Windows result for the other-machine DLL ahead of a loadable one.
const EXPECT_OTHER_MACHINE: u32 = 1;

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
