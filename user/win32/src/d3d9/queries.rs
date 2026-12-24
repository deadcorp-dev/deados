//! IDirect3DQuery9. Draws, query transitions and reset checks share
//! the device lock. Completed results stay on the query until reissue.
use super::child::{Child, Interface};
use super::*;
use crate::graphics_api::timing;
use core::ffi::c_void;

const EVENT: u32 = 8;
const OCCLUSION: u32 = 9;
const TIMESTAMP: u32 = 10;
const DISJOINT: u32 = 11;
const FREQUENCY: u32 = 12;
const END: u32 = 1;
const BEGIN: u32 = 2;

#[derive(Clone, Copy)]
enum Status {
    Fresh,
    Counting { device: *mut Device, start: u32 },
    Measuring(timing::Interval),
    Ready(u64),
}
pub(super) struct Data {
    kind: u32,
    status: Status,
}
type Query = Child<Data>;

impl Drop for Data {
    fn drop(&mut self) {
        if let Status::Counting { device, .. } = self.status {
            // A live query owns a device reference. Child::release drops
            // it under the device lock even if the caller never issued END.
            unsafe { (*device).frames.counting -= 1 };
        }
    }
}

impl Interface for Data {
    const IID: Guid = crate::guid(0xd9771460_a695_4f26_bbd3_27b840b541cc);
    const BLOCKS_RESET: bool = true;
    fn methods() -> &'static [Method] {
        static TABLE: [Method; 8] = [
            Method(Query::query as _),
            Method(Query::add as _),
            Method(Query::release as _),
            Method(Query::get_device as _),
            Method(kind as _),
            Method(bytes as _),
            Method(issue as _),
            Method(get_data as _),
        ];
        &TABLE
    }
}

pub(super) unsafe extern "system" fn create(
    d: *mut Device,
    kind: u32,
    out: *mut *mut Query,
) -> i32 {
    unsafe {
        let _guard = device::lock(d);
        if !out.is_null() {
            out.write(ptr::null_mut());
        }
        if (*d).queries_lost {
            return INVALID;
        }
        if !matches!(kind, EVENT | OCCLUSION | TIMESTAMP | DISJOINT | FREQUENCY)
            || matches!(kind, TIMESTAMP | DISJOINT | FREQUENCY) && timing::frequency().is_none()
        {
            return NOT_AVAILABLE;
        }
        if !out.is_null() {
            match Query::create(
                d,
                Data {
                    kind,
                    status: Status::Fresh,
                },
                false,
            ) {
                Ok(q) => out.write(q),
                Err(hr) => return hr,
            }
        }
        OK
    }
}

unsafe extern "system" fn kind(q: *mut Query) -> u32 {
    unsafe { (*q).value.kind }
}

unsafe extern "system" fn bytes(q: *mut Query) -> u32 {
    match unsafe { kind(q) } {
        TIMESTAMP | FREQUENCY => 8,
        _ => 4,
    }
}

unsafe extern "system" fn issue(q: *mut Query, flags: u32) -> i32 {
    unsafe {
        let d = (*q).device;
        let _guard = device::lock(d);
        if (*d).queries_lost {
            return INVALID;
        }
        let current = (*q).value.status;
        // Signal an event or take a completion timestamp only after earlier
        // draws have crossed the device fence, without reading color back.
        if matches!(
            (kind(q), flags),
            (EVENT | TIMESTAMP | FREQUENCY, END) | (DISJOINT, BEGIN | END)
        ) && !deados_softgl::flush_device()
        {
            return DEVICE_LOST;
        }
        (*q).value.status = match (kind(q), flags) {
            (OCCLUSION, BEGIN) => {
                if !matches!(current, Status::Counting { .. }) {
                    (*d).frames.counting += 1;
                }
                Status::Counting {
                    device: d,
                    start: (*d).samples,
                }
            }
            (DISJOINT, BEGIN) => match timing::Interval::begin() {
                Some(range) => Status::Measuring(range),
                None => return NOT_AVAILABLE,
            },
            (EVENT, END) => Status::Ready(1),
            (OCCLUSION, END) => {
                let Status::Counting { start, .. } = current else {
                    return INVALID;
                };
                (*d).frames.counting -= 1;
                Status::Ready(u64::from((*d).samples.wrapping_sub(start)))
            }
            (TIMESTAMP, END) => match timing::timestamp() {
                Some(t) => Status::Ready(t),
                None => return NOT_AVAILABLE,
            },
            (FREQUENCY, END) => match timing::frequency() {
                Some(hz) => Status::Ready(hz),
                None => return NOT_AVAILABLE,
            },
            (DISJOINT, END) => {
                let Status::Measuring(range) = current else {
                    return INVALID;
                };
                let Some((_, changed)) = range.end() else {
                    return NOT_AVAILABLE;
                };
                Status::Ready(u64::from(changed))
            }
            _ => return INVALID,
        };
        OK
    }
}

unsafe extern "system" fn get_data(q: *mut Query, out: *mut c_void, size: u32, flags: u32) -> i32 {
    unsafe {
        let d = (*q).device;
        let _guard = device::lock(d);
        if (*d).queries_lost || flags & !1 != 0 || size != 0 && (out.is_null() || size > bytes(q)) {
            return INVALID;
        }
        // Unissued queries are signaled, with no defined data.
        let result = match (*q).value.status {
            Status::Counting { .. } | Status::Measuring(_) => return 1,
            Status::Fresh => return OK,
            Status::Ready(value) => value,
        };
        if size != 0 {
            // The SDK results are scalar BOOL, DWORD or UINT64. A shorter
            // read on the Windows HAL copies the requested low bytes.
            ptr::copy_nonoverlapping(result.to_le_bytes().as_ptr(), out.cast(), size as usize);
        }
        OK
    }
}
