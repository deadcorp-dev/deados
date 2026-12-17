//! Flat i386 frame chains. No FPO reconstruction or segmented addresses.
use super::*;
#[repr(C)]
#[derive(Clone, Copy)]
struct Address {
    offset: u64,
    segment: u16,
    mode: u32,
}
#[repr(C)]
pub struct Frame {
    pc: Address,
    ret: Address,
    frame: Address,
    stack: Address,
    backing: Address,
    table: *mut c_void,
    args: [u64; 4],
    far: i32,
    virtual_frame: i32,
    reserved: [u64; 3],
    kd: [u64; 14],
}
const _: () = {
    assert!(size_of::<Address>() == 16);
    assert!(core::mem::offset_of!(Frame, args) == 88);
    assert!(core::mem::offset_of!(Frame, virtual_frame) == 124);
    assert!(core::mem::offset_of!(Frame, kd) == 152);
    assert!(size_of::<Frame>() == 264);
};
type Read = unsafe extern "system" fn(Handle, u64, *mut c_void, u32, *mut u32) -> i32;
unsafe fn pair(h: Handle, fp: u64, read: Option<Read>) -> Option<[u32; 2]> {
    if fp == 0 || fp > u64::from(u32::MAX) - 7 || fp & 3 != 0 {
        return None;
    }
    let mut data = [0u32; 2];
    let out = data.as_mut_ptr().cast();
    let ok = if let Some(cb) = read {
        let mut n = 0;
        unsafe { cb(h, fp, out, 8, &mut n) != 0 && n == 8 }
    } else {
        let mut n = 0;
        unsafe { process::ReadProcessMemory(h, fp as *const c_void, out, 8, &mut n) != 0 && n == 8 }
    };
    ok.then_some(data)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StackWalk64(
    machine: u32,
    h: Handle,
    _thread: Handle,
    f: *mut Frame,
    _ctx: *mut c_void,
    read: Option<Read>,
    _table: usize,
    _base: usize,
    _translate: usize,
) -> i32 {
    if f.is_null() {
        return fail(87);
    }
    if machine != 0x14c {
        return fail(50);
    }
    let (mut pc, mut sp, mut fp, started) =
        unsafe { ((*f).pc, (*f).stack, (*f).frame, (*f).virtual_frame != 0) };
    if pc.mode != 3
        || sp.mode != 3
        || fp.mode != 3
        || pc.offset == 0
        || pc.offset > u32::MAX as u64
        || sp.offset > fp.offset
    {
        return 0;
    }
    let Some([prev, ret]) = (unsafe { pair(h, fp.offset, read) }) else {
        return 0;
    };
    let next = if started {
        if ret == 0 || u64::from(prev) < fp.offset + 8 {
            return 0;
        }
        pc.offset = ret.into();
        sp.offset = fp.offset + 8;
        fp.offset = prev.into();
        let Some([_, ret]) = (unsafe { pair(h, fp.offset, read) }) else {
            return 0;
        };
        ret
    } else {
        ret
    };
    unsafe {
        (*f).pc = pc;
        (*f).stack = sp;
        (*f).frame = fp;
        (*f).ret = Address {
            offset: next.into(),
            segment: pc.segment,
            mode: 3,
        };
        (*f).table = ptr::null_mut();
        (*f).args = [0; 4];
        (*f).far = 0;
        (*f).virtual_frame = 1;
    }
    1
}
