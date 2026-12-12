//! File times, directory queries, Shell allocation and legacy formatting.
#![no_std]
#![no_main]
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::{ole32::*, rpcrt4::Uuid, shell32::*, *};

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn file_times() {
    unsafe {
        let mut path = [0; 260];
        require(
            GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 260) > 0,
            1,
        );
        let f = CreateFileW(path.as_ptr(), 0x80000000, 7, null(), 3, 0, null_mut());
        require(f != usize::MAX as Handle, 2);
        let mut info = ByHandleFileInformation::default();
        require(GetFileInformationByHandle(f, &mut info) != 0, 3);
        let mut c = FileTime::default();
        let mut a = c;
        let mut w = c;
        require(GetFileTime(f, &mut c, &mut a, &mut w) != 0, 4);
        require(
            CompareFileTime(&c, &info.created) == 0
                && CompareFileTime(&a, &info.accessed) == 0
                && CompareFileTime(&w, &info.written) == 0,
            5,
        );
        require(
            GetFileTime(f, null_mut(), null_mut(), &mut w) != 0
                && GetFileTime(f, null_mut(), null_mut(), null_mut()) != 0,
            6,
        );
        require(CloseHandle(f) != 0, 7);
        let first = FileTime {
            low: u32::MAX,
            high: 0x7fff_ffff,
        };
        let second = FileTime {
            low: 0,
            high: 0x8000_0000,
        };
        require(
            CompareFileTime(&first, &second) == -1 && CompareFileTime(&second, &first) == 1,
            8,
        );
        let mut sentinel = first;
        require(
            GetFileTime(null_mut(), &mut sentinel, null_mut(), null_mut()) == 0
                && GetLastError() == 6
                && CompareFileTime(&sentinel, &first) == 0,
            9,
        );
    }
}
unsafe fn paths() {
    unsafe {
        let mut bytes = [0xaau8; 260];
        let mut path = [0u16; 260];
        let n = GetSystemDirectoryW(path.as_mut_ptr(), 260);
        require(
            n > 0 && n < 260 && GetSystemDirectoryA(null_mut(), 0) == n + 1,
            10,
        );
        require(
            GetSystemDirectoryA(bytes.as_mut_ptr(), n) == n + 1 && bytes[0] == 0xaa,
            11,
        );
        require(
            GetSystemDirectoryA(bytes.as_mut_ptr(), 260) == n && bytes[n as usize] == 0,
            12,
        );
        require((0..n as usize).all(|i| u16::from(bytes[i]) == path[i]), 13);
        require(
            SHGetFolderPathW(null_mut(), 0x24, null_mut(), 0, path.as_mut_ptr()) == 0,
            14,
        );
        require(
            SHGetFolderPathA(null_mut(), 0x24, null_mut(), 0, bytes.as_mut_ptr()) == 0,
            15,
        );
        let mut desktop = null_mut();
        require(
            SHGetDesktopFolder(&mut desktop) == 0 && !desktop.is_null(),
            16,
        );
        let v = &*(*desktop).vtable;
        let mut item = null_mut();
        require(
            (v.parse)(
                desktop,
                null_mut(),
                null_mut(),
                path.as_mut_ptr(),
                null_mut(),
                &mut item,
                null_mut(),
            ) == 0
                && !item.is_null(),
            17,
        );
        (v.release)(desktop);
        let mut out = [0u8; 260];
        require(SHGetPathFromIDListA(item, out.as_mut_ptr()) != 0, 18);
        let n = out.iter().position(|&x| x == 0).unwrap();
        require(n >= 3 && out[..=n].eq_ignore_ascii_case(&bytes[..=n]), 19);

        let mut obj = null_mut();
        require(SHGetMalloc(&mut obj) == 0 && !obj.is_null(), 20);
        let m = &**obj.cast::<*const MallocVtable>();
        (m.free)(obj, item.cast());
        let iid = Uuid {
            data1: 2,
            data2: 0,
            data3: 0,
            data4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46],
        };
        let mut other = null_mut();
        require(
            (m.unknown.query)(obj, &iid, &mut other) == 0 && !other.is_null(),
            21,
        );
        (m.unknown.release)(other);
        require(
            (m.get_size)(obj, null_mut()) == usize::MAX && (m.did_alloc)(obj, null_mut()) == -1,
            22,
        );
        let p = (m.alloc)(obj, 0);
        require(!p.is_null(), 23);
        (m.free)(obj, p);
        let p = (m.realloc)(obj, null_mut(), 17);
        require(
            !p.is_null() && (m.get_size)(obj, p) >= 17 && (m.did_alloc)(obj, p) == 1,
            24,
        );
        p.cast::<u8>().write_bytes(0x5a, 17);
        let q = (m.realloc)(obj, p, 2048);
        require(
            !q.is_null()
                && (m.get_size)(obj, q) >= 2048
                && (0..17).all(|i| q.cast::<u8>().add(i).read() == 0x5a),
            25,
        );
        require((m.realloc)(obj, q, 0).is_null(), 26);
        (m.free)(obj, null_mut());
        (m.heap_minimize)(obj);
        let p = (m.alloc)(obj, 12);
        require(!p.is_null(), 27);
        (m.unknown.release)(obj);
        CoTaskMemFree(p);
    }
}
unsafe fn formatting() {
    unsafe {
        let mut out = [0xaau8; 128];
        let wide = [65u16, 66, 0];
        let n = wsprintfA(
            out.as_mut_ptr(),
            b"%s %S %05d %04X %u %% %I64d\0".as_ptr(),
            b"cd\0".as_ptr(),
            wide.as_ptr(),
            -12i32,
            254u32,
            u32::MAX,
            4567891111i64,
        );
        let expected = b"cd AB -0012 00FE 4294967295 % 4567891111\0";
        require(
            n == expected.len() as i32 - 1
                && out[..expected.len()] == *expected
                && out[expected.len()] == 0xaa,
            28,
        );
        let n = wsprintfA(
            out.as_mut_ptr(),
            b"%5.3s/%-4d/%c/%#x\0".as_ptr(),
            b"ABCDE\0".as_ptr(),
            4i32,
            65u32,
            31u32,
        );
        let expected = b"  ABC/4   /A/0x1f\0";
        require(
            n == expected.len() as i32 - 1 && out[..expected.len()] == *expected,
            29,
        );
        let mut w = [0u16; 32];
        let f = [37u16, 115, 47, 37, 83, 0];
        require(
            wsprintfW(w.as_mut_ptr(), f.as_ptr(), wide.as_ptr(), b"cd\0".as_ptr()) == 5
                && w[..6] == [65, 66, 47, 99, 100, 0],
            30,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        require(CoInitializeEx(null_mut(), 2) >= 0, 31);
        file_times();
        paths();
        formatting();
        CoUninitialize();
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
