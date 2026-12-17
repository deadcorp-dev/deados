//! Read the default audio endpoint's properties without opening a stream.
#![no_std]
#![no_main]
#[unsafe(no_mangle)]
pub static _fltused: i32 = 0;
use core::{ffi::c_void, ptr::null_mut};
use deados_bindings::{ExitProcess, audio::*, ole32::*, oleaut32::Variant, rpcrt4::Uuid};
#[cfg_attr(
    target_arch = "x86",
    link(name = "ole32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "ole32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn PropVariantClear(value: *mut Variant) -> i32;
}
#[repr(C)]
struct Key {
    fmt: Uuid,
    id: u32,
}
type Obj = *mut c_void;
#[repr(C)]
struct Store {
    unknown: UnknownVtable,
    count: unsafe extern "system" fn(Obj, *mut u32) -> i32,
    at: unsafe extern "system" fn(Obj, u32, *mut Key) -> i32,
    get: unsafe extern "system" fn(Obj, *const Key, *mut Variant) -> i32,
    set: usize,
    commit: usize,
}
unsafe fn table<'a, T>(object: Obj) -> &'a T {
    unsafe { &**object.cast::<*const T>() }
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        check(CoInitializeEx(null_mut(), 0) >= 0, 1);
        let mut en = null_mut();
        check(
            CoCreateInstance(&CLSID_ENUMERATOR, null_mut(), 1, &IID_ENUMERATOR, &mut en) == 0
                && !en.is_null(),
            2,
        );
        let e = table::<EnumeratorVtable>(en);
        let mut dev = null_mut();
        check(
            (e.default_endpoint)(en, 0, 1, &mut dev) == 0 && !dev.is_null(),
            3,
        );
        let d = table::<DeviceVtable>(dev);
        let mut store = null_mut();
        check(
            (d.properties)(dev, 0, &mut store) == 0 && !store.is_null(),
            4,
        );
        let mut client = null_mut();
        check(
            (d.activate)(dev, &IID_CLIENT, 1, null_mut(), &mut client) == 0 && !client.is_null(),
            12,
        );
        let c = table::<ClientVtable>(client);
        let mut mix = null_mut();
        check((c.mix)(client, &mut mix) == 0 && !mix.is_null(), 13);
        check(
            (c.initialize)(client, 0, 0, 1_000_000, 0, mix, core::ptr::null()) == 0,
            14,
        );
        CoTaskMemFree(mix.cast());
        let mut volume = null_mut();
        check(
            (c.service)(client, &IID_STREAM_VOLUME, &mut volume) == 0 && !volume.is_null(),
            15,
        );
        let levels = table::<StreamVolumeVtable>(volume);
        let mut channels = 0;
        check(
            (levels.count)(volume, &mut channels) == 0 && channels >= 2,
            16,
        );
        let mut values = [0.0; 32];
        check(
            channels <= 32 && (levels.get_all)(volume, channels, values.as_mut_ptr()) == 0,
            17,
        );
        check(values[0] == 1.0 && values[1] == 1.0, 18);
        check((levels.set)(volume, 0, 0.25) == 0, 19);
        check((levels.set)(volume, channels, 0.5) as u32 == 0x80070057, 20);
        check((levels.set)(volume, 1, 1.1) as u32 == 0x80070057, 21);
        check(
            (levels.set_all)(volume, 1, values.as_ptr()) as u32 == 0x80070057,
            22,
        );
        let mut level = 0.0;
        check(
            (levels.get)(volume, 0, &mut level) == 0 && level == 0.25,
            23,
        );
        values[0] = 0.5;
        values[1] = 0.75;
        check((levels.set_all)(volume, channels, values.as_ptr()) == 0, 24);
        check(
            (levels.get)(volume, 1, &mut level) == 0 && level == 0.75,
            25,
        );
        (levels.unknown.release)(volume);
        (c.unknown.release)(client);
        (d.unknown.release)(dev);
        (e.unknown.release)(en);
        let s = table::<Store>(store);
        let mut count = 0;
        check((s.count)(store, &mut count) == 0 && count > 0, 5);
        let mut key = Key {
            fmt: Uuid::default(),
            id: 0,
        };
        check((s.at)(store, 0, &mut key) == 0, 6);
        let mut v = core::mem::zeroed::<Variant>();
        key.fmt = Uuid {
            data1: 0xa45c254e,
            data2: 0xdf1c,
            data3: 0x4efd,
            data4: [0x80, 0x20, 0x67, 0xd1, 0x46, 0xa8, 0x50, 0xe0],
        };
        key.id = 14;
        check(
            (s.get)(store, &key, &mut v) == 0
                && v.kind == 31
                && !v.value.pointer.is_null()
                && *v.value.pointer.cast::<u16>() != 0,
            7,
        );
        check(PropVariantClear(&mut v) == 0 && v.kind == 0, 8);
        key.fmt = Uuid {
            data1: 0xf19f064d,
            data2: 0x082c,
            data3: 0x4e27,
            data4: [0xbc, 0x73, 0x68, 0x82, 0xa1, 0xbb, 0x8e, 0x4c],
        };
        key.id = 0;
        check(
            (s.get)(store, &key, &mut v) == 0
                && v.kind == 65
                && v.value.record[0] as u32 >= 18
                && v.value.record[1] != 0,
            9,
        );
        check(PropVariantClear(&mut v) == 0 && v.kind == 0, 10);
        key.fmt = Uuid::default();
        key.id = 0x789;
        check((s.get)(store, &key, &mut v) == 0 && v.kind == 0, 11);
        (s.unknown.release)(store);
        CoUninitialize();
        ExitProcess(0)
    }
}
