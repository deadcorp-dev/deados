//! Buffer storage has an independent COM lifetime. The CPU mapping and
//! interpreter are mutually exclusive. No mapped bytes are read by
//! SetExecuteData, which Windows accepts even during a Lock interval.
use super::*;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use deados_bindings::ddraw::{ExecuteBufferDesc as Desc, ExecuteData};

const IID: [u8; 16] = guid(0x4417c145_33ad_11cf_816f_0000c020156e);
const LOCKED: i32 = dd(714);
const NOT_LOCKED: i32 = dd(715);
static TABLE: [Method; 10] = table!(
    query_buffer,
    retain_buffer,
    release_buffer,
    no3,
    lock,
    unlock,
    set_data,
    get_data,
    no5,
    no2
);

#[repr(C)]
pub(super) struct Buffer {
    table: *const Method,
    refs: AtomicU32,
    device_id: u64,
    busy: AtomicBool,
    state: UnsafeCell<State>,
}
struct State {
    bytes: Vec<u8>,
    data: ExecuteData,
    mapped: bool,
}

impl Buffer {
    fn access(&self, f: impl FnOnce(&mut State) -> i32) -> i32 {
        // Only this guard accesses the Vec header. While mapped, the
        // caller exclusively owns the allocation up to Unlock.
        let _guard = unsafe { crate::d3d9::Guard::new(&self.busy) };
        unsafe { f(&mut *self.state.get()) }
    }
}

pub(super) unsafe extern "system" fn create_buffer(
    device: *mut HalDevice,
    input: *const Desc,
    out: *mut *mut Buffer,
    outer: Handle,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    if input.is_null() || unsafe { (*input).size } as usize != size_of::<Desc>() {
        return INVALID;
    }
    let d = unsafe { input.read() };
    if d.flags & 1 == 0 || d.buffer_size == 0 {
        return INVALID;
    }
    // D3DDEB_BUFSIZE, optional D3DDEB_CAPS with system memory.
    if outer != 0 || d.flags & !3 != 0 || d.flags & 2 != 0 && d.caps & !1 != 0 {
        return UNSUPPORTED;
    }
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(d.buffer_size as usize).is_err() {
        return MEMORY;
    }
    bytes.resize(d.buffer_size as usize, 0);
    unsafe {
        object(
            Buffer {
                table: TABLE.as_ptr(),
                refs: AtomicU32::new(1),
                device_id: (*device).execute_id,
                busy: AtomicBool::new(false),
                state: UnsafeCell::new(State {
                    bytes,
                    data: ExecuteData::default(),
                    mapped: false,
                }),
            },
            out,
        )
    }
}

unsafe extern "system" fn query_buffer(
    p: *mut Buffer,
    iid: *const [u8; 16],
    out: *mut *mut Buffer,
) -> i32 {
    if iid.is_null() || out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if !matches!(iid.read_unaligned(), IID | IUNKNOWN) {
            return NO_INTERFACE;
        }
        retain_buffer(p);
        out.write(p);
    }
    0
}
unsafe extern "system" fn retain_buffer(p: *mut Buffer) -> u32 {
    unsafe { (*p).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
unsafe extern "system" fn release_buffer(p: *mut Buffer) -> u32 {
    let n = unsafe { (*p).refs.fetch_sub(1, Ordering::AcqRel) } - 1;
    if n == 0 {
        unsafe { destroy(p) }
    }
    n
}

unsafe extern "system" fn lock(p: *mut Buffer, out: *mut Desc) -> i32 {
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<Desc>() {
        return INVALID;
    }
    unsafe {
        (*p).access(|s| {
            if s.mapped {
                return LOCKED;
            }
            s.mapped = true;
            out.write(Desc {
                size: size_of::<Desc>() as u32,
                flags: 4, // D3DDEB_LPDATA
                caps: 0,
                buffer_size: s.bytes.len() as u32,
                data: s.bytes.as_mut_ptr(),
            });
            0
        })
    }
}
unsafe extern "system" fn unlock(p: *mut Buffer) -> i32 {
    unsafe {
        (*p).access(|s| {
            if !s.mapped {
                return NOT_LOCKED;
            }
            s.mapped = false;
            0
        })
    }
}

unsafe extern "system" fn set_data(p: *mut Buffer, input: *const ExecuteData) -> i32 {
    if input.is_null() || unsafe { (*input).size } as usize != size_of::<ExecuteData>() {
        return INVALID;
    }
    let data = unsafe { input.read() };
    unsafe {
        (*p).access(|s| {
            if let Err(hr) = commands::ranges(&data, s.bytes.len()) {
                return hr;
            }
            s.data = data;
            0
        })
    }
}
unsafe extern "system" fn get_data(p: *mut Buffer, out: *mut ExecuteData) -> i32 {
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<ExecuteData>() {
        return INVALID;
    }
    unsafe {
        (*p).access(|s| {
            out.write(s.data);
            0
        })
    }
}

pub(super) unsafe extern "system" fn execute(
    device: *mut HalDevice,
    p: *mut Buffer,
    view: *mut View,
    flags: u32,
) -> i32 {
    if p.is_null()
        || !matches!(flags, 1 | 2)
        || unsafe { (*p).table != TABLE.as_ptr() || (*p).device_id != (*device).execute_id }
    {
        return INVALID;
    }
    // Always acquire the buffer before the target. No command calls back
    // into the application or reacquires either guard.
    unsafe {
        (*p).access(|s| {
            if s.mapped {
                return LOCKED;
            }
            with_target(device, |renderer, _| {
                let viewport = match viewport::for_execute(device, view) {
                    Ok(v) => v,
                    Err(hr) => return hr,
                };
                let hr = (*view).lights.bind(renderer);
                if hr != 0 {
                    return hr;
                }
                match commands::run(
                    renderer,
                    &mut (*device).matrices,
                    |name| {
                        if name == 0 {
                            Some(Material::default())
                        } else {
                            dx5::material(device, name).map(|m| m.color)
                        }
                    },
                    &viewport,
                    &s.bytes,
                    &mut s.data,
                ) {
                    Ok(()) => 0,
                    Err(hr) => hr,
                }
            })
        })
    }
}
