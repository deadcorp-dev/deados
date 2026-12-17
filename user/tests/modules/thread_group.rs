//! Same-process worker checks its starting GROUP_AFFINITY before returning.
#![no_std]
#![no_main]
use core::ptr::{addr_of, null_mut};
#[repr(C)]
struct Group {
    mask: usize,
    group: u16,
    reserved: [u16; 3],
}
const _: () = assert!(size_of::<Group>() == size_of::<usize>() + 8);
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetLastError() -> u32;
    fn GetProcessAffinityMask(process: usize, mask: *mut usize, system: *mut usize) -> i32;
    fn GetThreadGroupAffinity(thread: usize, group: *mut Group) -> i32;
    fn InitializeProcThreadAttributeList(
        list: *mut usize,
        count: u32,
        flags: u32,
        size: *mut usize,
    ) -> i32;
    fn UpdateProcThreadAttribute(
        list: *mut usize,
        flags: u32,
        key: usize,
        value: *const Group,
        bytes: usize,
        old: usize,
        returned: usize,
    ) -> i32;
    fn DeleteProcThreadAttributeList(list: *mut usize);
    fn CreateRemoteThreadEx(
        process: usize,
        attrs: usize,
        stack: usize,
        entry: unsafe extern "system" fn(usize) -> u32,
        arg: usize,
        flags: u32,
        list: *mut usize,
        tid: *mut u32,
    ) -> usize;
    fn WaitForSingleObject(thread: usize, timeout: u32) -> u32;
    fn GetExitCodeThread(thread: usize, code: *mut u32) -> i32;
    fn CloseHandle(thread: usize) -> i32;
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe extern "system" fn worker(mask: usize) -> u32 {
    let mut group = Group {
        mask: 0,
        group: 1,
        reserved: [0; 3],
    };
    check(
        unsafe { GetThreadGroupAffinity(usize::MAX - 1, &mut group) } != 0,
        10,
    );
    check(group.mask == mask && group.group == 0, 11);
    42
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let (mut mask, mut system) = (0, 0);
        check(
            GetProcessAffinityMask(usize::MAX, &mut mask, &mut system) != 0 && mask != 0,
            1,
        );
        let group = Group {
            mask: mask & mask.wrapping_neg(),
            group: 0,
            reserved: [0; 3],
        };
        let mut bytes = 0;
        check(
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes) == 0
                && GetLastError() == 122,
            2,
        );
        let mut storage = core::mem::MaybeUninit::<[usize; 32]>::uninit();
        check(bytes > 0 && bytes <= size_of_val(&storage), 3);
        let list = storage.as_mut_ptr().cast();
        check(
            InitializeProcThreadAttributeList(list, 1, 0, &mut bytes) != 0,
            4,
        );
        check(
            UpdateProcThreadAttribute(list, 0, 0x30003, addr_of!(group), size_of::<Group>(), 0, 0)
                != 0,
            5,
        );
        let mut tid = 0;
        let thread = CreateRemoteThreadEx(usize::MAX, 0, 0, worker, group.mask, 0, list, &mut tid);
        DeleteProcThreadAttributeList(list);
        check(thread != 0 && tid != 0, 6);
        check(WaitForSingleObject(thread, 10000) == 0, 7);
        let mut code = 0;
        check(GetExitCodeThread(thread, &mut code) != 0 && code == 42, 8);
        check(CloseHandle(thread) != 0, 9);
        ExitProcess(0)
    }
}
