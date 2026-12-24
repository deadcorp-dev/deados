//! Recording uses one allocator at a time. Submission snapshots the
//! stream so a Reset on a new allocator can immediately reuse the list.
use super::indirect::Call;
use super::resource::Op;
use super::*;
use alloc::collections::VecDeque;

pub(super) fn supported(kind: u32) -> bool {
    matches!(kind, 0 | 2 | 3) // DIRECT, COMPUTE and COPY all allow buffer copies
}

#[repr(C)]
pub(super) struct Allocator {
    header: Header,
    kind: u32,
    recording: bool,
    generation: u64,
    pending: usize,
}

#[repr(C)]
pub(super) struct List {
    header: Header,
    kind: u32,
    allocator: Pin<Allocator>,
    generation: u64,
    open: bool,
    error: i32,
    graphics: graphics::Bindings,
    ops: Vec<Op>,
}
impl Drop for List {
    fn drop(&mut self) {
        if self.open {
            unsafe {
                (*self.allocator.0).recording = false;
            }
        }
    }
}

#[repr(C)]
pub(super) struct Queue {
    pub(super) header: Header,
    pub(super) desc: QueueDesc,
    jobs: VecDeque<Job>,
}

impl Queue {
    pub(super) fn idle(&self) -> bool {
        self.jobs.is_empty()
    }
}

pub(super) unsafe extern "system" fn queue(
    d: *mut Device,
    desc: *const QueueDesc,
    iid: *const Guid,
    out: Out,
) -> i32 {
    if desc.is_null() {
        return ARG;
    }
    let mut desc = unsafe { desc.read_unaligned() };
    if !supported(desc.kind) || desc.node_mask > 1 {
        return ARG;
    }
    if desc.priority != 0 || desc.flags != 0 {
        return UNSUPPORTED;
    }
    desc.node_mask = 1;
    let _guard = lock();
    unsafe {
        let hr = validate(d, QUEUE, iid, out);
        if hr != 0 {
            return hr;
        }
        if (*d).queues.try_reserve(1).is_err() {
            return MEMORY;
        }
        let hr = publish(
            Queue {
                header: Header::new(d, QUEUE, &QUEUE_TABLE),
                desc,
                jobs: VecDeque::new(),
            },
            out,
        );
        if hr == 0 {
            (*d).queues.push(out.read().cast());
        }
        hr
    }
}
pub(super) unsafe extern "system" fn description(
    q: *mut Queue,
    out: *mut QueueDesc,
) -> *mut QueueDesc {
    unsafe {
        out.write_unaligned((*q).desc);
    }
    out
}

pub(super) unsafe extern "system" fn allocator(
    d: *mut Device,
    kind: u32,
    iid: *const Guid,
    out: Out,
) -> i32 {
    if !supported(kind) {
        return UNSUPPORTED;
    }
    let _guard = lock();
    unsafe {
        let hr = validate(d, ALLOCATOR, iid, out);
        if hr != 0 {
            return hr;
        }
        publish(
            Allocator {
                header: Header::new(d, ALLOCATOR, &ALLOCATOR_TABLE),
                kind,
                recording: false,
                generation: 0,
                pending: 0,
            },
            out,
        )
    }
}
pub(super) unsafe extern "system" fn recycle(a: *mut Allocator) -> i32 {
    let _guard = lock();
    unsafe {
        if (*a).recording || (*a).pending != 0 {
            return FAIL;
        }
        (*a).generation = (*a).generation.wrapping_add(1);
    }
    0
}

unsafe fn usable(d: *mut Device, a: *mut Allocator, kind: u32) -> bool {
    unsafe { belongs(a, &ALLOCATOR_TABLE, d) && (*a).kind == kind && !(*a).recording }
}

pub(super) unsafe extern "system" fn list(
    d: *mut Device,
    node: u32,
    kind: u32,
    a: *mut Allocator,
    pipeline: *mut Pipeline,
    iid: *const Guid,
    out: Out,
) -> i32 {
    if !supported(kind) {
        return UNSUPPORTED;
    }
    let _guard = lock();
    unsafe {
        if node > 1 || !usable(d, a, kind) {
            return ARG;
        }
        let hr = validate(d, LIST, iid, out);
        if hr != 0 {
            return hr;
        }
        let graphics = match graphics::Bindings::initial(d, kind, pipeline) {
            Ok(state) => state,
            Err(hr) => return hr,
        };
        (*a).recording = true;
        // List::drop clears the allocator on failed allocation, too.

        publish(
            List {
                header: Header::new(d, LIST, &LIST_TABLE),
                kind,
                allocator: Pin::new(a),
                generation: (*a).generation,
                open: true,
                error: 0,
                graphics,
                ops: Vec::new(),
            },
            out,
        )
    }
}
pub(super) unsafe extern "system" fn kind(l: *mut List) -> u32 {
    unsafe { (*l).kind }
}
pub(super) unsafe extern "system" fn close(l: *mut List) -> i32 {
    let _guard = lock();
    unsafe {
        if !(*l).open {
            return FAIL;
        }
        (*l).open = false;
        (*(*l).allocator.0).recording = false;
        (*l).error
    }
}
pub(super) unsafe extern "system" fn reset(
    l: *mut List,
    a: *mut Allocator,
    pipeline: *mut Pipeline,
) -> i32 {
    let _guard = lock();
    unsafe {
        if (*l).open {
            return FAIL;
        }
        if (*l).error != 0 {
            return (*l).error;
        }
        let d = (*l).header.owner;
        if (*d).failure != 0 {
            return REMOVED;
        }
        if !usable(d, a, (*l).kind) {
            return ARG;
        }
        (*l).graphics = match graphics::Bindings::initial(d, (*l).kind, pipeline) {
            Ok(state) => state,
            Err(hr) => return hr,
        };
        (*a).recording = true;
        (*l).allocator = Pin::new(a);
        (*l).generation = (*a).generation;
        (*l).ops.clear();
        (*l).open = true;
    }
    0
}

unsafe fn record(l: *mut List, f: impl FnOnce(*mut Device) -> Result<Op, i32>) {
    unsafe {
        if !(*l).open || (*l).error != 0 {
            return;
        }
        match f((*l).header.owner) {
            Ok(op) => {
                if (*l).ops.try_reserve(1).is_err() {
                    (*l).error = MEMORY;
                } else {
                    (*l).ops.push(op);
                }
            }
            Err(hr) => (*l).error = hr,
        }
    }
}

pub(super) unsafe fn update(
    l: *mut List,
    f: impl FnOnce(*mut Device, &mut graphics::Bindings) -> Result<(), i32>,
) {
    unsafe { bind(l, false, f) }
}

pub(super) unsafe fn bind(
    l: *mut List,
    allow_compute: bool,
    f: impl FnOnce(*mut Device, &mut graphics::Bindings) -> Result<(), i32>,
) {
    let _guard = lock();
    unsafe {
        if !(*l).open || (*l).error != 0 {
            return;
        }
        if (*l).kind != 0 && !(allow_compute && (*l).kind == 2) {
            (*l).error = ARG;
        } else if let Err(hr) = f((*l).header.owner, &mut (*l).graphics) {
            (*l).error = hr;
        }
    }
}

pub(super) unsafe extern "system" fn indirect(
    l: *mut List,
    signature: *mut indirect::Signature,
    max: u32,
    args: *mut Resource,
    offset: u64,
    count: *mut Resource,
    count_offset: u64,
) {
    let _guard = lock();
    unsafe {
        record(l, |d| {
            let records =
                indirect::Records::new(d, signature, max, args, offset, count, count_offset)?;
            let compute = (*signature).compute();
            if (*l).kind != 0 && !(compute && (*l).kind == 2) {
                return Err(ARG);
            }
            let state = &mut (*l).graphics;
            let op = if compute {
                Op::Dispatch(
                    graphics::Dispatch::record(d, state, Call::Indirect(records))?,
                    Vec::new(),
                )
            } else {
                Op::Draw(
                    graphics::Snapshot::record(d, state, Call::Indirect(records))?,
                    Vec::new(),
                )
            };
            state.reset_indirect(&*signature)?;
            Ok(op)
        });
    }
}

pub(super) unsafe extern "system" fn dispatch(l: *mut List, x: u32, y: u32, z: u32) {
    let _guard = lock();
    unsafe {
        let groups = [x, y, z];
        if !matches!((*l).kind, 0 | 2) || groups.iter().any(|&v| v > 65535) {
            return record(l, |_| Err(ARG));
        }
        if !groups.contains(&0) {
            record(l, |d| {
                graphics::Dispatch::record(d, &(*l).graphics, Call::Direct(groups))
                    .map(|p| Op::Dispatch(p, Vec::new()))
            });
        }
    }
}

pub(super) unsafe fn draw(l: *mut List, args: crate::dxgi::d3d11::draw12::Arguments) {
    let _guard = lock();
    unsafe {
        if (*l).kind != 0 {
            return record(l, |_| Err(ARG));
        }
        if args.count != 0 && args.instances != 0 {
            record(l, |d| {
                graphics::Snapshot::record(d, &(*l).graphics, Call::Direct(args))
                    .map(|d| Op::Draw(d, Vec::new()))
            });
        }
    }
}

pub(super) unsafe fn unsupported(l: *mut List) {
    let _guard = lock();
    unsafe { record(l, |_| Err(FAIL)) }
}

pub(super) unsafe extern "system" fn copy(
    l: *mut List,
    to: *mut Resource,
    dst: u64,
    from: *mut Resource,
    src: u64,
    n: u64,
) {
    let _guard = lock();
    unsafe { record(l, |d| Op::copy(d, to, dst, from, src, Some(n))) }
}

pub(super) unsafe extern "system" fn texture(
    l: *mut List,
    to: *const TextureCopyLocation,
    x: u32,
    y: u32,
    z: u32,
    from: *const TextureCopyLocation,
    area: *const CopyBox,
) {
    let _guard = lock();
    unsafe {
        record(l, |d| Op::texture(d, to, x, y, z, from, area));
    }
}

pub(super) unsafe extern "system" fn clear(
    l: *mut List,
    handle: usize,
    color: *const [f32; 4],
    count: u32,
    rects: *const deados_bindings::Rect,
) {
    unsafe {
        clear_rects(l, count, rects, |d| {
            let p = views::resolve(d, handle)?;
            if color.is_null() {
                return Err(ARG);
            }
            let format = Color8::view((*p).desc.format).ok_or(ARG)?;
            let channels = format.channels(
                color
                    .read_unaligned()
                    .map(|v| crate::dxgi::unorm(v, 255) as u8),
            );
            Ok((p, u32::from_le_bytes(channels), 0))
        });
    }
}

pub(super) unsafe extern "system" fn clear_depth(
    l: *mut List,
    handle: usize,
    flags: u32,
    depth: f32,
    stencil: u8,
    count: u32,
    rects: *const deados_bindings::Rect,
) {
    unsafe {
        clear_rects(l, count, rects, |d| {
            let (p, read_only) = views::resolve_depth(d, handle)?;
            let format = (*p).desc.format;
            let allowed = (1 << resource::planes(format)) - 1;
            if flags == 0
                || flags & (!allowed | read_only) != 0
                || (flags & 1 != 0 && depth.is_nan())
            {
                return Err(ARG);
            }
            let depth = if flags & 1 != 0 {
                depth.clamp(0., 1.)
            } else {
                0.
            };
            let word = match format {
                resource::D16 => crate::dxgi::d3d11::quantize(depth, crate::dxgi::d3d11::MAX16),
                resource::D24S8 => {
                    crate::dxgi::d3d11::quantize(depth, crate::dxgi::d3d11::MAX24)
                        | u32::from(stencil) << 24
                }
                _ => depth.to_bits(),
            };
            Ok((p, word, flags))
        });
    }
}

unsafe fn clear_rects(
    l: *mut List,
    count: u32,
    rects: *const deados_bindings::Rect,
    resolve: impl FnOnce(*mut Device) -> Result<(*mut Resource, u32, u32), i32>,
) {
    let _guard = lock();
    unsafe {
        if (*l).kind != 0
            || (count != 0 && rects.is_null())
            || count as usize > isize::MAX as usize / size_of::<deados_bindings::Rect>()
        {
            return record(l, |_| Err(ARG));
        }
        let (p, value, planes) = match resolve((*l).header.owner) {
            Ok(view) => view,
            Err(hr) => return record(l, |_| Err(hr)),
        };
        for i in 0..count.max(1) as usize {
            let area = if count == 0 {
                ptr::null()
            } else {
                rects.add(i)
            };
            record(l, |_| Op::clear(p, value, planes, area));
            if (*l).error != 0 || !(*l).open {
                break;
            }
        }
    }
}

pub(super) unsafe extern "system" fn whole(l: *mut List, to: *mut Resource, from: *mut Resource) {
    let _guard = lock();
    unsafe { record(l, |d| Op::copy(d, to, 0, from, 0, None)) }
}

pub(super) unsafe extern "system" fn barriers(l: *mut List, n: u32, b: *const ResourceBarrier) {
    let _guard = lock();
    unsafe {
        if n > 0 && (b.is_null() || n as usize > isize::MAX as usize / size_of::<ResourceBarrier>())
        {
            return record(l, |_| Err(ARG));
        }
        for i in 0..n as usize {
            record(l, |d| Op::transition(d, b.add(i), (*l).kind));
            if (*l).error != 0 || !(*l).open {
                break;
            }
        }
    }
}

struct Batch {
    allocators: Vec<Pin<Allocator>>,
    ops: Vec<Op>,
}
impl Drop for Batch {
    fn drop(&mut self) {
        for a in &self.allocators {
            unsafe {
                (*a.0).pending -= 1;
            }
        }
    }
}

impl Batch {
    unsafe fn push(&mut self, d: *mut Device, kind: u32, l: *mut List) -> Result<(), i32> {
        unsafe {
            if !belongs(l, &LIST_TABLE, d) || (*l).kind != kind || (*l).error != 0 {
                return Err(ARG);
            }
            if (*l).open {
                return Err(FAIL);
            }
            let a = (*l).allocator.0;
            if (*a).generation != (*l).generation
                || (*a).header.refs == 0
                || !(*l).ops.iter().all(Op::alive)
            {
                return Err(ARG);
            }
            self.allocators.try_reserve(1).map_err(|_| MEMORY)?;
            self.ops.try_reserve((*l).ops.len()).map_err(|_| MEMORY)?;
            (*a).pending += 1;
            self.allocators.push(Pin::new(a));
            for op in &(*l).ops {
                self.ops.push(match op {
                    Op::Draw(draw, _) => Op::Draw(draw.clone(), draw.bind()?),
                    Op::Dispatch(dispatch, _) => Op::Dispatch(dispatch.clone(), dispatch.bind()?),
                    _ => op.clone(),
                });
            }
            Ok(())
        }
    }
}

enum Job {
    Wait(Pin<Fence>, u64),
    Signal(Pin<Fence>, u64),
    Execute(Batch),
    Present(Pin<Resource>, Handle),
}

// Each pass consumes ready queue heads. Stop as soon as every remaining
// head is a future wait. Either a CPU signal or another queue submission
// can make more work ready, without a worker thread or a polling loop.
pub(super) unsafe fn drain(d: *mut Device) -> i32 {
    unsafe {
        loop {
            let mut progress = false;
            for &q in &(*d).queues {
                let Some(head) = (*q).jobs.front() else {
                    continue;
                };
                if let Job::Wait(f, n) = head
                    && (*f.0).value < *n
                {
                    continue;
                }
                progress = true;
                match (*q).jobs.pop_front().unwrap() {
                    Job::Wait(..) => (),
                    Job::Signal(f, n) => fence::complete(f.0, n),
                    Job::Present(buffer, window) => {
                        let hr = swap::display(buffer.0, window);
                        if hr < 0 {
                            fail(d, hr);
                            return REMOVED;
                        }
                    }
                    Job::Execute(batch) => {
                        if !Op::execute(&batch.ops, (*q).desc.kind == 3) {
                            fail(d, ARG);
                            return REMOVED;
                        }
                    }
                }
            }
            if !progress {
                return 0;
            }
        }
    }
}

unsafe fn enqueue(q: *mut Queue, job: Job) -> i32 {
    unsafe {
        if (*q).jobs.try_reserve(1).is_err() {
            return MEMORY;
        }
        (*q).jobs.push_back(job);
        drain((*q).header.owner)
    }
}

// Preserve ordering with pending GPU waits. The job owns the resource
// independently of the swap chain, so a queue never pins itself.
pub(super) unsafe fn present(q: *mut Queue, buffer: *mut Resource, window: Handle) -> i32 {
    unsafe {
        if (*q).idle() {
            swap::display(buffer, window)
        } else {
            enqueue(q, Job::Present(Pin::new(buffer), window))
        }
    }
}

unsafe fn sync(q: *mut Queue, f: *mut Fence, n: u64, job: fn(Pin<Fence>, u64) -> Job) -> i32 {
    let _guard = lock();
    unsafe {
        let d = (*q).header.owner;
        if (*d).failure != 0 {
            return REMOVED;
        }
        if !belongs(f, &FENCE_TABLE, d) {
            return ARG;
        }
        enqueue(q, job(Pin::new(f), n))
    }
}
pub(super) unsafe extern "system" fn signal(q: *mut Queue, f: *mut Fence, n: u64) -> i32 {
    unsafe { sync(q, f, n, Job::Signal) }
}
pub(super) unsafe extern "system" fn wait(q: *mut Queue, f: *mut Fence, n: u64) -> i32 {
    unsafe { sync(q, f, n, Job::Wait) }
}

pub(super) unsafe extern "system" fn execute(q: *mut Queue, count: u32, lists: *const *mut List) {
    let _guard = lock();
    unsafe {
        let d = (*q).header.owner;
        if (*d).failure != 0 || count == 0 {
            return;
        }
        if lists.is_null() || count as usize > isize::MAX as usize / size_of::<*mut List>() {
            return fail(d, ARG);
        }
        let mut batch = Batch {
            allocators: Vec::new(),
            ops: Vec::new(),
        };
        for i in 0..count as usize {
            if let Err(hr) = batch.push(d, (*q).desc.kind, lists.add(i).read_unaligned()) {
                // ExecuteCommandLists drops an unclosed list. Reusing an
                // invalidated allocator is a device-removal error.
                if hr != FAIL {
                    fail(d, hr);
                }
                return;
            }
        }
        let hr = enqueue(q, Job::Execute(batch));
        if hr == MEMORY {
            fail(d, hr);
        }
    }
}
