//! COM initialization, task memory, factory and drop registration comparison.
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
use core::sync::atomic::{AtomicU32, Ordering};
use deados_bindings::{ole32::*, rpcrt4::Uuid};
static REFS: AtomicU32 = AtomicU32::new(1);
const UNKNOWN: Uuid = Uuid {
    data1: 0,
    data2: 0,
    data3: 0,
    data4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46],
};
const FACTORY: Uuid = Uuid {
    data1: 1,
    ..UNKNOWN
};
unsafe extern "system" fn query(this: *mut c_void, id: *const Uuid, out: *mut *mut c_void) -> i32 {
    unsafe {
        *out = null_mut();
        if *id != UNKNOWN && *id != FACTORY {
            return 0x80004002u32 as i32;
        }
        add(this);
        *out = this;
        0
    }
}
unsafe extern "system" fn add(_this: *mut c_void) -> u32 {
    REFS.fetch_add(1, Ordering::Relaxed) + 1
}
unsafe extern "system" fn release(_this: *mut c_void) -> u32 {
    REFS.fetch_sub(1, Ordering::Relaxed) - 1
}
unsafe extern "system" fn create(
    this: *mut c_void,
    _outer: *mut c_void,
    id: *const Uuid,
    out: *mut *mut c_void,
) -> i32 {
    unsafe { query(this, id, out) }
}
unsafe extern "system" fn lock(_this: *mut c_void, _on: i32) -> i32 {
    0
}
static TABLE: ClassFactoryVtable = ClassFactoryVtable {
    unknown: UnknownVtable {
        query,
        add_ref: add,
        release,
    },
    create,
    lock,
};

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mem = CoTaskMemAlloc(0);
        require(!mem.is_null(), 1);
        CoTaskMemFree(mem);
        CoTaskMemFree(null_mut());
        let mut id = Uuid::default();
        require(CoCreateGuid(&mut id) == 0 && id != Uuid::default(), 2);
        let mut text = [0u16; 39];
        require(StringFromGUID2(&UNKNOWN, text.as_mut_ptr(), 38) == 0, 3);
        require(
            StringFromGUID2(&UNKNOWN, text.as_mut_ptr(), 39) == 39
                && text == wide(b"{00000000-0000-0000-C000-000000000046}\0"),
            4,
        );
        require(
            CoInitializeEx(null_mut(), 0) == 0 && CoInitializeEx(null_mut(), 0) == 1,
            5,
        );
        require(CoInitialize(null_mut()) as u32 == 0x80010106, 6);
        CoUninitialize();
        CoUninitialize();
        require(
            OleInitialize(null_mut()) == 0 && OleInitialize(null_mut()) == 1,
            7,
        );
        OleUninitialize();
        let mut object = null_mut();
        require(
            CoCreateInstance(&id, null_mut(), 1, &UNKNOWN, &mut object) as u32 == 0x80040154
                && object.is_null(),
            8,
        );
        let mut table = &TABLE as *const ClassFactoryVtable;
        let factory = (&raw mut table).cast::<c_void>();
        let mut cookie = 0;
        require(
            CoRegisterClassObject(&id, factory, 1, 1, &mut cookie) == 0 && cookie != 0,
            9,
        );
        require(
            CoCreateInstance(&id, null_mut(), 1, &UNKNOWN, &mut object) == 0 && object == factory,
            10,
        );
        release(object);
        let mut moniker = wide(b"clsid:00000000-0000-0000-0000-000000000000:\0");
        require(StringFromGUID2(&id, text.as_mut_ptr(), 39) == 39, 11);
        moniker[6..42].copy_from_slice(&text[1..37]);
        require(
            CoGetObject(moniker.as_ptr(), null_mut(), &FACTORY, &mut object) == 0
                && object == factory,
            12,
        );
        release(object);
        require(
            CoRevokeClassObject(cookie) == 0 && REFS.load(Ordering::Relaxed) == 1,
            13,
        );
        let w = CreateWindowExW(
            0,
            wide(b"STATIC\0").as_ptr(),
            null(),
            0x80000000,
            0,
            0,
            40,
            40,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        require(!w.is_null(), 14);
        require(
            RegisterDragDrop(w, factory) == 0 && REFS.load(Ordering::Relaxed) > 1,
            15,
        );
        require(RegisterDragDrop(w, factory) as u32 == 0x80040101, 16);
        require(
            RevokeDragDrop(w) == 0 && REFS.load(Ordering::Relaxed) == 1,
            17,
        );
        require(RevokeDragDrop(w) as u32 == 0x80040100, 18);
        require(DestroyWindow(w) != 0, 19);
        OleUninitialize();
        require(CoInitializeEx(null_mut(), 0) == 0, 20);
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
