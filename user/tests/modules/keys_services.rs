//! Registry access, volatile value lifetime and random provider comparison.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

const fn wide<const N: usize>(s: &[u8; N]) -> [u16; N] {
    let mut a = [0; N];
    let mut i = 0;
    while i < N {
        a[i] = s[i] as u16;
        i += 1;
    }
    a
}
use deados_bindings::advapi32::*;

unsafe fn exercise(key: Handle) -> Result<(), u32> {
    unsafe {
        let n = wide(b"Test\0");
        let value = 0x12345678u32.to_le_bytes();
        if RegSetValueExW(key, n.as_ptr(), 0, 4, value.as_ptr(), 4) != 0 {
            return Err(20);
        }
        let mut size = 2;
        let mut kind = 0;
        let mut data = [0u8; 4];
        if RegQueryValueExW(
            key,
            wide(b"test\0").as_ptr(),
            null_mut(),
            &mut kind,
            data.as_mut_ptr(),
            &mut size,
        ) != 234
            || size != 4
        {
            return Err(21);
        }
        if RegQueryValueExW(
            key,
            n.as_ptr(),
            null_mut(),
            &mut kind,
            data.as_mut_ptr(),
            &mut size,
        ) != 0
            || kind != 4
            || data != value
        {
            return Err(22);
        }
        if RegDeleteValueW(key, n.as_ptr()) != 0 || RegDeleteValueW(key, n.as_ptr()) != 2 {
            return Err(23);
        }
        if RegEnumKeyW(key, 0, [0u16; 20].as_mut_ptr(), 20) != 259 {
            return Err(24);
        }
        Ok(())
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let machine = 0x80000002u32 as i32 as isize as Handle;
        let user = 0x80000001u32 as i32 as isize as Handle;
        let mut key = null_mut();
        let path = wide(b"Software\\Microsoft\\Windows NT\\CurrentVersion\0");
        require(
            RegOpenKeyExW(machine, path.as_ptr(), 0, 0x20019, &mut key) == 0,
            1,
        );
        let mut size = 0;
        let mut kind = 0;
        let name = wide(b"CurrentMajorVersionNumber\0");
        require(
            RegQueryValueExW(
                key,
                name.as_ptr(),
                null_mut(),
                &mut kind,
                null_mut(),
                &mut size,
            ) == 0
                && kind == 4
                && size == 4,
            2,
        );
        let mut bytes = [0u8; 4];
        require(
            RegQueryValueExW(
                key,
                name.as_ptr(),
                null_mut(),
                &mut kind,
                bytes.as_mut_ptr(),
                &mut size,
            ) == 0
                && u32::from_le_bytes(bytes) == 10,
            3,
        );
        require(
            RegQueryValueExW(
                key,
                wide(b"NoSuchDeadOSValue\0").as_ptr(),
                null_mut(),
                null_mut(),
                null_mut(),
                &mut size,
            ) == 2,
            4,
        );
        require(RegCloseKey(key) == 0, 5);
        let software = wide(b"Software\0");
        require(
            RegOpenKeyA(machine, c"SOFTWARE".as_ptr().cast(), &mut key) == 0,
            6,
        );
        let mut child = null_mut();
        require(
            RegOpenKeyW(key, wide(b"Microsoft\0").as_ptr(), &mut child) == 0,
            7,
        );
        let mut text = [0u16; 256];
        require(
            RegEnumKeyW(child, 0, text.as_mut_ptr(), 256) == 0 && text[0] != 0,
            8,
        );
        require(RegCloseKey(child) == 0 && RegCloseKey(key) == 0, 9);
        require(RegCreateKeyW(user, software.as_ptr(), &mut key) == 0, 10);
        let mut unique = wide(b"DeadOSProbe0000000000000000\0");
        let mut number = (u64::from(GetCurrentProcessId()) << 32) | u64::from(GetTickCount());
        for c in &mut unique[11..27] {
            *c = b"0123456789abcdef"[(number & 15) as usize] as u16;
            number >>= 4;
        }
        let mut disposition = 0;
        require(
            RegCreateKeyExW(
                key,
                unique.as_ptr(),
                0,
                null_mut(),
                1,
                0xf003f,
                null(),
                &mut child,
                &mut disposition,
            ) == 0
                && disposition == 1,
            11,
        );
        let checked = exercise(child);
        let closed = RegCloseKey(child);
        let deleted = RegDeleteKeyW(key, unique.as_ptr());
        let missing = RegOpenKeyW(key, unique.as_ptr(), &mut child);
        require(
            RegCloseKey(key) == 0 && closed == 0 && deleted == 0 && missing == 2,
            12,
        );
        if let Err(code) = checked {
            ExitProcess(code)
        }
        let mut provider = 0;
        require(
            CryptAcquireContextA(&mut provider, null(), null(), 1, 0xf0000000) != 0,
            30,
        );
        let mut a = [0u8; 31];
        let mut b = [0u8; 31];
        require(
            CryptGenRandom(provider, 31, a.as_mut_ptr()) != 0
                && CryptGenRandom(provider, 31, b.as_mut_ptr()) != 0
                && a != b
                && a != [0; 31],
            31,
        );
        require(CryptReleaseContext(provider, 0) != 0, 32);
        require(CryptGenRandom(0, 4, bytes.as_mut_ptr()) == 0, 33);
        ExitProcess(0)
    }
}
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
