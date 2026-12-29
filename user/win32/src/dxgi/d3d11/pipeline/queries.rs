//! D3D10/11 single-stream queries. Events follow the submission timeline.
//! Measurements resolve both boundaries for exact counters and timing.
use super::*;
use crate::graphics_api::timing;

const ASYNC: Guid = guid(0x4b35d0cd_1e15_4258_9c98_1b1333f6dd3b);
const QUERY: Guid = guid(0xd6c00747_87b7_425e_b84d_44d108560afd);
const PREDICATE: Guid = guid(0x9eb576dd_9f77_4d86_81aa_8bab5fe490e2);
const TEN_ASYNC: Guid = guid(0x9b7e4c0d_342c_4106_a19f_4f2704f689f0);
const TEN_QUERY: Guid = guid(0x9b7e4c0e_342c_4106_a19f_4f2704f689f0);
const TEN_PREDICATE: Guid = guid(0x9b7e4c10_342c_4106_a19f_4f2704f689f0);

const EVENT: u32 = 0;
const OCCLUSION: u32 = 1;
const TIMESTAMP: u32 = 2;
const DISJOINT: u32 = 3;
const VISIBLE: u32 = 5;
const STATISTICS: u32 = 6;
const OVERFLOW: u32 = 7;

#[derive(Clone, Copy)]
#[repr(C)]
pub(in super::super) struct QueryDesc {
    kind: u32,
    flags: u32,
}
impl QueryDesc {
    fn predicate(self) -> bool {
        matches!(self.kind, VISIBLE | OVERFLOW)
    }
    fn bytes(self) -> u32 {
        match self.kind {
            STATISTICS | DISJOINT => 16,
            OCCLUSION | TIMESTAMP => 8,
            _ => 4,
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub(super) struct Statistics {
    written: u64,
    needed: u64,
}
#[repr(C)]
struct ClockInfo {
    frequency: u64,
    disjoint: i32,
}
const _: () = {
    assert!(size_of::<ClockInfo>() == 16 && core::mem::offset_of!(ClockInfo, disjoint) == 8);
    assert!(align_of::<ClockInfo>() == 8);
    assert!(size_of::<QueryDesc>() == 8 && core::mem::offset_of!(QueryDesc, flags) == 4);
    assert!(size_of::<Statistics>() == 16 && core::mem::offset_of!(Statistics, needed) == 8);
    assert!(align_of::<Statistics>() == 8 && align_of::<QueryDesc>() == 4);
};

// Counters belong to the command stream, independently of ClearState.
// Each query holds its own baseline so overlapping intervals and
// releasing a still-open query require no active list or extra pins.
#[derive(Clone, Copy, Default)]
pub(in super::super) struct Counters {
    pub(super) samples: u64,
    pub(super) stream: Statistics,
}
impl Statistics {
    pub(super) fn emitted(&mut self, written: bool) {
        self.needed = self.needed.wrapping_add(1);
        self.written = self.written.wrapping_add(u64::from(written));
    }
}
impl Counters {
    fn since(self, base: Self) -> Self {
        Self {
            samples: self.samples.wrapping_sub(base.samples),
            stream: Statistics {
                written: self.stream.written.wrapping_sub(base.stream.written),
                needed: self.stream.needed.wrapping_sub(base.stream.needed),
            },
        }
    }
}

#[derive(Clone, Copy)]
enum Status {
    New,
    Measuring(Counters),
    Ready(Counters),
    Event(deados_softgl::stream::Fence),
    Timing(timing::Interval),
    Timestamp(u64),
    Interval(u64, bool),
}

#[repr(C)]
pub(in super::super) struct QueryObject {
    table: *const Method,
    refs: AtomicU64,
    device: *mut Device,
    api: Api,
    desc: QueryDesc,
    status: Status,
}
impl Interface for QueryObject {
    unsafe fn supports(this: *mut Self, id: Guid) -> bool {
        let (api, desc) = unsafe { ((*this).api, (*this).desc) };
        if api == Api::Eleven {
            matches!(id, CHILD | ASYNC | QUERY) || desc.predicate() && id == PREDICATE
        } else {
            matches!(id, TEN_CHILD | TEN_ASYNC | TEN_QUERY)
                || desc.predicate() && id == TEN_PREDICATE
        }
    }
    unsafe fn refs(this: *mut Self) -> *const AtomicU64 {
        unsafe { &raw const (*this).refs }
    }
    unsafe fn device(this: *mut Self) -> *mut Device {
        unsafe { (*this).device }
    }
    unsafe fn destroy(this: *mut Self) {
        unsafe {
            if (*this).measuring_samples() {
                // A worker can release an unfinished query while the
                // context is drawing. Do not write its sample counters.
                (*(*this).device).measuring.fetch_sub(1, Ordering::Relaxed);
            }
            dealloc(this.cast(), Layout::new::<Self>())
        }
    }
}

fn table(api: Api) -> *const Method {
    if api == Api::Eleven {
        QUERY_TABLE.as_ptr()
    } else {
        QUERY_TABLE10.as_ptr()
    }
}

pub(in super::super) unsafe extern "system" fn create_query<const PRED: bool>(
    d: *mut Device,
    desc: *const QueryDesc,
    out: *mut *mut QueryObject,
) -> i32 {
    unsafe {
        if !out.is_null() {
            out.write(ptr::null_mut());
        }
        let Some(&desc) = desc.as_ref() else {
            return ARG;
        };
        if PRED && !desc.predicate()
            || desc.flags != 0 && !(desc.kind == VISIBLE && desc.flags == 1)
        {
            return ARG;
        }
        match desc.kind {
            EVENT | OCCLUSION | VISIBLE | STATISTICS | OVERFLOW => (),
            TIMESTAMP | DISJOINT if timing::frequency().is_some() => (),
            TIMESTAMP | DISJOINT | 4 => return UNSUPPORTED,
            _ => return ARG,
        }
        if out.is_null() {
            return 1;
        }
        let api = (*d).api;
        let obj = allocate(QueryObject {
            table: table(api),
            refs: AtomicU64::new(1),
            device: d,
            api,
            desc,
            status: Status::New,
        });
        if obj.is_null() {
            return MEMORY;
        }
        add(d);
        out.write(obj);
        0
    }
}

pub(in super::super) unsafe extern "system" fn query_device(
    q: *mut QueryObject,
    out: *mut *mut Device,
) {
    unsafe { owner((*q).device, out) }
}
pub(in super::super) unsafe extern "system" fn query_desc(
    q: *mut QueryObject,
    out: *mut QueryDesc,
) {
    if !out.is_null() {
        unsafe { out.write((*q).desc) }
    }
}
pub(in super::super) unsafe extern "system" fn query_bytes(q: *mut QueryObject) -> u32 {
    unsafe { (*q).desc.bytes() }
}

unsafe fn belongs(ctx: *mut Immediate, q: *mut QueryObject) -> bool {
    unsafe { !q.is_null() && compatible(ctx, q, table((*(*ctx).device).api)) }
}

pub(in super::super) unsafe extern "system" fn begin_query(
    ctx: *mut Immediate,
    q: *mut QueryObject,
) {
    unsafe {
        if !belongs(ctx, q)
            || matches!((*q).desc.kind, EVENT | TIMESTAMP)
            || (*ctx).state.predication.object.0 == q
        {
            return fault(ctx);
        }
        resolve_draws(ctx);
        (*q).status = if (*q).desc.kind == DISJOINT {
            let Some(range) = timing::Interval::begin() else {
                return fault(ctx);
            };
            Status::Timing(range)
        } else {
            if matches!((*q).desc.kind, OCCLUSION | VISIBLE) && !(*q).measuring_samples() {
                (*(*ctx).device).measuring.fetch_add(1, Ordering::Relaxed);
            }
            Status::Measuring((*ctx).counters)
        };
    }
}
pub(in super::super) unsafe extern "system" fn end_query(ctx: *mut Immediate, q: *mut QueryObject) {
    unsafe {
        if !belongs(ctx, q) || (*ctx).state.predication.object.0 == q {
            return fault(ctx);
        }
        if (*q).desc.kind == EVENT {
            // Preserve a submitted color target for sampling or Present.
            // An event observes ordering, never the contents of a plane.
            flush_commands(ctx);
            if reason((*ctx).device) != 0 {
                return;
            }
            (*q).status = match crate::graphics_api::coverage::capture_fence() {
                Ok(Some(fence)) => Status::Event(fence),
                Ok(None) => Status::Ready(Counters::default()),
                Err(()) => return fault(ctx),
            };
            return;
        }
        resolve_draws(ctx);
        if !crate::graphics_api::coverage::finish_streams() {
            return fault(ctx);
        }
        let current = (*ctx).counters;
        (*q).status = match (*q).status {
            _ if (*q).desc.kind == TIMESTAMP => {
                let Some(ticks) = timing::timestamp() else {
                    return fault(ctx);
                };
                Status::Timestamp(ticks)
            }
            Status::Timing(range) => {
                let Some((hz, changed)) = range.end() else {
                    return fault(ctx);
                };
                Status::Interval(hz, changed)
            }
            Status::Measuring(base) => {
                if (*q).measuring_samples() {
                    (*(*ctx).device).measuring.fetch_sub(1, Ordering::Relaxed);
                }
                Status::Ready(current.since(base))
            }
            _ => return fault(ctx),
        };
    }
}
impl QueryObject {
    fn measuring_samples(&self) -> bool {
        matches!(self.desc.kind, OCCLUSION | VISIBLE) && matches!(self.status, Status::Measuring(_))
    }

    fn boolean(&self, counts: Counters) -> bool {
        match self.desc.kind {
            EVENT => true,
            VISIBLE => counts.samples != 0,
            OVERFLOW => counts.stream.written != counts.stream.needed,
            _ => unreachable!(),
        }
    }
}

pub(in super::super) unsafe extern "system" fn query_data(
    ctx: *mut Immediate,
    q: *mut QueryObject,
    out: *mut c_void,
    bytes: u32,
    flags: u32,
) -> i32 {
    unsafe {
        if !belongs(ctx, q) {
            return ARG;
        }
        let q = &*q;
        if flags & !1 != 0
            || q.desc.flags != 0
            || bytes != 0 && (out.is_null() || bytes != q.desc.bytes())
        {
            return ARG;
        }
        let failure = reason(q.device);
        if failure != 0 {
            return failure;
        }
        match q.status {
            Status::Event(fence) => {
                match fence.wait(0) {
                    Ok(deados_softgl::stream::Completion::Pending) => return 1, // S_FALSE
                    Ok(_) if bytes != 0 => out.cast::<u32>().write_unaligned(1),
                    Ok(_) => (),
                    Err(()) => {
                        fault(ctx);
                        return reason(q.device);
                    }
                }
            }
            Status::New | Status::Measuring(_) | Status::Timing(_) => return INVALID,
            _ if bytes == 0 => (),
            Status::Timestamp(ticks) => out.cast::<u64>().write_unaligned(ticks),
            Status::Interval(frequency, changed) => {
                let info = out.cast::<ClockInfo>();
                (&raw mut (*info).frequency).write_unaligned(frequency);
                (&raw mut (*info).disjoint).write_unaligned(i32::from(changed));
            }
            Status::Ready(counts) => match q.desc.kind {
                STATISTICS => out.cast::<Statistics>().write_unaligned(counts.stream),
                OCCLUSION => out.cast::<u64>().write_unaligned(counts.samples),
                _ => out
                    .cast::<u32>()
                    .write_unaligned(u32::from(q.boolean(counts))),
            },
        }
        0
    }
}

pub(in super::super) unsafe extern "system" fn begin10(q: *mut QueryObject) {
    unsafe { begin_query(&raw mut (*(*q).device).context, q) }
}
pub(in super::super) unsafe extern "system" fn end10(q: *mut QueryObject) {
    unsafe { end_query(&raw mut (*(*q).device).context, q) }
}
pub(in super::super) unsafe extern "system" fn data10(
    q: *mut QueryObject,
    out: *mut c_void,
    bytes: u32,
    flags: u32,
) -> i32 {
    unsafe { query_data(&raw mut (*(*q).device).context, q, out, bytes, flags) }
}

#[derive(Default)]
pub(super) struct Predication {
    object: Slot<QueryObject>,
    value: i32,
    skip: bool,
}
pub(in super::super) unsafe extern "system" fn set_predication(
    ctx: *mut Immediate,
    q: *mut QueryObject,
    value: i32,
) {
    unsafe {
        // The bound object cannot be reissued. Cache the comparison
        // once, including for hinted predicates that prohibit GetData.
        let skip = if q.is_null() {
            false
        } else {
            if !belongs(ctx, q) || !(*q).desc.predicate() {
                return fault(ctx);
            }
            let Status::Ready(counts) = (*q).status else {
                return fault(ctx);
            };
            (*q).boolean(counts) == (value != 0)
        };
        let pred = &mut (*ctx).state.predication;
        pred.object.set(q);
        pred.value = value;
        pred.skip = skip;
    }
}
pub(in super::super) unsafe extern "system" fn get_predication(
    ctx: *mut Immediate,
    out: *mut *mut QueryObject,
    value: *mut i32,
) {
    unsafe {
        let pred = &(*ctx).state.predication;
        pred.object.get(out);
        if !value.is_null() {
            value.write(pred.value);
        }
    }
}
impl Pipeline {
    pub(in super::super) fn skip_command(&self) -> bool {
        self.predication.skip
    }
}
