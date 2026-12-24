//! IDirect3DVertexBuffer and IDirect3DVertexBuffer7. A buffer retains its DirectDraw parent, whose
//! surface guard also serializes device draws and external lock counts.
use super::*;
use crate::d3d9::legacy::{VertexLayout, VertexSource};
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use deados_bindings::ddraw::{StridedData, VertexBufferDesc7 as Desc};

const IID6: [u8; 16] = guid(0x7a503555_4a83_11d1_a5db_00a0c90367f8);
const IID: [u8; 16] = guid(0xf5049e7d_4861_11d2_a407_00a0c90629a8);
const OPTIMIZED: u32 = 0x80000000;
const FROZEN: i32 = dd(2060);
const LOCKED: i32 = dd(2062);
const TOO_MANY: i32 = dd(2085);
const BAD_FORMAT: i32 = dd(2048);
const BAD_TYPE: i32 = dd(737);
const MAX_VERTICES: u32 = 65535;

static TABLE: [Method; 9] = table!(
    identify,
    retain_buffer,
    release_buffer,
    lock,
    unlock,
    process,
    describe,
    optimize,
    process_strided
);

#[repr(C)]
pub(super) struct Buffer {
    table: *const Method,
    dx6: bool,
    refs: AtomicU32,
    parent: *mut Device,
    desc: Desc,
    stride: usize,
    state: UnsafeCell<State>,
}

struct State {
    // Allocated once. No resize or slice borrow can invalidate an
    // outstanding lock pointer, including during another Lock call.
    words: Vec<u32>,
    locks: u32,
    prepared: Option<VertexLayout>,
}

impl Buffer {
    fn guard(&self) -> crate::d3d9::Guard {
        // The parent reference outlives every guard.
        unsafe { crate::d3d9::Guard::new(&raw const (*self.parent).surface_lock) }
    }

    fn window(&self, first: u32, count: u32) -> bool {
        first
            .checked_add(count)
            .is_some_and(|end| end <= self.desc.vertices)
    }

    /// The caller holds the parent's guard. The complete window has
    /// already been checked, including the first vertex.
    unsafe fn data(&self, first: u32) -> *mut u8 {
        unsafe {
            (*self.state.get())
                .words
                .as_mut_ptr()
                .cast::<u8>()
                .add(first as usize * self.stride)
        }
    }

    /// The caller holds the parent's guard. Layouts are immutable once
    /// prepared. Before optimization the parser uses a temporary layout.
    unsafe fn read(&self, first: u32, count: u32, f: impl FnOnce(VertexSource<'_>) -> i32) -> i32 {
        if !self.window(first, count) {
            return INVALID;
        }
        let data = unsafe { self.data(first) };
        let temp;
        let format = match unsafe { &(*self.state.get()).prepared } {
            Some(layout) => layout,
            None => {
                let Some(layout) = VertexLayout::new(self.desc.fvf) else {
                    return BAD_FORMAT;
                };
                temp = layout;
                &temp
            }
        };
        f(format.packed(data, count))
    }
}

pub(super) unsafe extern "system" fn create(
    this: *mut *const Method,
    input: *const Desc,
    out: *mut *mut Buffer,
    flags: u32,
) -> i32 {
    unsafe { allocate(owner(this), input, out, flags, false) }
}

pub(super) unsafe fn allocate(
    parent: *mut Device,
    input: *const Desc,
    out: *mut *mut Buffer,
    flags: u32,
    dx6: bool,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    if input.is_null() {
        return INVALID;
    }
    let mut desc = unsafe { input.read_unaligned() };
    if desc.vertices == 0 || desc.caps & OPTIMIZED != 0 {
        return INVALID;
    }
    if desc.vertices > MAX_VERTICES {
        return TOO_MANY;
    }
    // SYSTEMMEMORY, WRITEONLY and DONOTCLIP. The last two are hints.
    if desc.caps & !0x10801 != 0 || flags & !0x1d != 0 {
        return UNSUPPORTED;
    }
    let Some(layout) = VertexLayout::new(desc.fvf) else {
        return BAD_FORMAT;
    };
    let stride = layout.stride();
    let Some(size) = stride.checked_mul(desc.vertices as usize) else {
        return MEMORY;
    };
    let mut words = Vec::new();
    if words.try_reserve_exact(size / 4).is_err() {
        return MEMORY;
    }
    words.resize(size / 4, 0);
    desc.size = size_of::<Desc>() as u32;
    unsafe {
        let hr = object(
            Buffer {
                table: TABLE.as_ptr(),
                dx6,
                refs: AtomicU32::new(1),
                parent,
                desc,
                stride,
                state: UnsafeCell::new(State {
                    words,
                    locks: 0,
                    prepared: None,
                }),
            },
            out,
        );
        if hr == 0 {
            add_ref(parent, dx6);
        }
        hr
    }
}

unsafe extern "system" fn identify(
    p: *mut Buffer,
    iid: *const [u8; 16],
    out: *mut *mut Buffer,
) -> i32 {
    if iid.is_null() || out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        let id = iid.read_unaligned();
        if id != IUNKNOWN && id != if (*p).dx6 { IID6 } else { IID } {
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

pub(super) unsafe extern "system" fn release_buffer(p: *mut Buffer) -> u32 {
    let n = unsafe { (*p).refs.fetch_sub(1, Ordering::AcqRel) } - 1;
    if n == 0 {
        unsafe {
            let parent = (*p).parent;
            let dx6 = (*p).dx6;
            destroy(p);
            drop_ref(parent, dx6);
        }
    }
    n
}

unsafe extern "system" fn describe(p: *mut Buffer, out: *mut Desc) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    let b = unsafe { &*p };
    let _guard = b.guard();
    unsafe {
        let optimized = (*b.state.get()).prepared.is_some();
        // Windows preserves the caller's dwSize, even when it is zero.
        (&raw mut (*out).caps).write_unaligned(b.desc.caps | if optimized { OPTIMIZED } else { 0 });
        (&raw mut (*out).fvf).write_unaligned(b.desc.fvf);
        (&raw mut (*out).vertices).write_unaligned(b.desc.vertices);
    }
    0
}

unsafe extern "system" fn lock(
    p: *mut Buffer,
    flags: u32,
    out: *mut *mut u8,
    len: *mut u32,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    let b = unsafe { &*p };
    let _guard = b.guard();
    let state = unsafe { &mut *b.state.get() };
    if state.prepared.is_some() {
        return FROZEN;
    }
    // WAIT, READONLY, WRITEONLY, NOSYSLOCK, NOOVERWRITE, DISCARD and
    // DONOTWAIT all access the same synchronous CPU store.
    if flags & !0x7831 != 0 {
        return UNSUPPORTED;
    }
    let Some(n) = state.locks.checked_add(1) else {
        return LOCKED;
    };
    state.locks = n;
    unsafe {
        out.write(state.words.as_mut_ptr().cast());
        if !len.is_null() {
            len.write_unaligned((state.words.len() * 4) as u32);
        }
    }
    0
}

unsafe extern "system" fn unlock(p: *mut Buffer) -> i32 {
    let b = unsafe { &*p };
    let _guard = b.guard();
    let state = unsafe { &mut *b.state.get() };
    state.locks = state.locks.saturating_sub(1);
    0
}

unsafe fn same_device(b: &Buffer, dev: *mut HalDevice) -> bool {
    !dev.is_null()
        && unsafe {
            let table = if b.dx6 {
                dx6::DEVICE_TABLE.as_ptr()
            } else {
                METHODS.as_ptr()
            };
            (*dev).table == table && (*(*dev).target).owner == b.parent
        }
}

unsafe extern "system" fn optimize(p: *mut Buffer, dev: *mut HalDevice, flags: u32) -> i32 {
    let b = unsafe { &*p };
    if flags != 0 || !unsafe { same_device(b, dev) } {
        return INVALID;
    }
    let _guard = b.guard();
    let state = unsafe { &mut *b.state.get() };
    if state.prepared.is_some() {
        return FROZEN;
    }
    if state.locks != 0 {
        return LOCKED;
    }
    let Some(layout) = VertexLayout::new(b.desc.fvf) else {
        return BAD_FORMAT;
    };
    state.prepared = Some(layout);
    0
}

// The draw consumes all attributes before returning. Separately, Windows
// retains the last successfully drawn buffer until the next input change
// or device destruction. A failed draw must leave that reference intact.
pub(super) unsafe fn submit(
    dev: *mut HalDevice,
    buffer: *mut Buffer,
    f: impl FnOnce(&mut Renderer) -> i32,
) -> i32 {
    unsafe {
        sampled(dev, |r| {
            let hr = f(r);
            if hr == 0 && buffer != (*dev).buffer {
                if !buffer.is_null() {
                    retain_buffer(buffer);
                }
                let old = (*dev).buffer;
                (*dev).buffer = buffer;
                if !old.is_null() {
                    release_buffer(old);
                }
            }
            hr
        })
    }
}

unsafe fn draw_buffer(
    dev: *mut HalDevice,
    kind: u32,
    p: *mut Buffer,
    first: u32,
    count: u32,
    indices: *const u16,
    n: u32,
    flags: u32,
) -> i32 {
    if p.is_null() || unsafe { (*p).table != TABLE.as_ptr() || !same_device(&*p, dev) } {
        return INVALID;
    }
    if flags & !0x1d != 0 {
        return UNSUPPORTED;
    }
    unsafe {
        submit(dev, p, |r| {
            if count == 0 || n == 0 {
                return 0;
            }
            (*p).read(first, count, |src| {
                r.draw_input(kind, src, indices, n, flags)
            })
        })
    }
}

pub(super) unsafe extern "system" fn draw_vb(
    dev: *mut HalDevice,
    kind: u32,
    p: *mut Buffer,
    first: u32,
    count: u32,
    flags: u32,
) -> i32 {
    unsafe { draw_buffer(dev, kind, p, first, count, ptr::null(), count, flags) }
}

// The DirectX 6 indexed method addresses the entire buffer, without
// the starting vertex and window length added in IDirect3DDevice7.
pub(super) unsafe extern "system" fn indexed_vb6(
    dev: *mut HalDevice,
    kind: u32,
    p: *mut Buffer,
    indices: *const u16,
    n: u32,
    flags: u32,
) -> i32 {
    if p.is_null() || unsafe { (*p).table != TABLE.as_ptr() } {
        return INVALID;
    }
    unsafe { indexed_vb(dev, kind, p, 0, (*p).desc.vertices, indices, n, flags) }
}

pub(super) unsafe extern "system" fn indexed_vb(
    dev: *mut HalDevice,
    kind: u32,
    p: *mut Buffer,
    first: u32,
    count: u32,
    indices: *const u16,
    n: u32,
    flags: u32,
) -> i32 {
    if indices.is_null() && n != 0 {
        return INVALID;
    }
    unsafe { draw_buffer(dev, kind, p, first, count, indices, n, flags) }
}

unsafe fn with_streams(
    fvf: u32,
    data: *const StridedData,
    count: u32,
    f: impl FnOnce(VertexSource<'_>) -> i32,
) -> i32 {
    if data.is_null() {
        return INVALID;
    }
    if fvf & 0xe != 2 {
        return BAD_TYPE;
    }
    if count > MAX_VERTICES {
        return TOO_MANY;
    }
    let Some(mut layout) = VertexLayout::new(fvf) else {
        return BAD_FORMAT;
    };
    let Some(input) = layout.strided(unsafe { data.read_unaligned() }, count) else {
        return INVALID;
    };
    f(input)
}

unsafe fn draw_streams(
    dev: *mut HalDevice,
    kind: u32,
    fvf: u32,
    data: *const StridedData,
    count: u32,
    indices: *const u16,
    n: u32,
    flags: u32,
) -> i32 {
    if flags & !0x1d != 0 {
        return UNSUPPORTED;
    }
    unsafe {
        with_streams(fvf, data, count, |src| {
            submit(dev, ptr::null_mut(), |r| {
                r.draw_input(kind, src, indices, n, flags)
            })
        })
    }
}

pub(super) unsafe extern "system" fn draw_strided(
    dev: *mut HalDevice,
    kind: u32,
    fvf: u32,
    data: *const StridedData,
    count: u32,
    flags: u32,
) -> i32 {
    unsafe { draw_streams(dev, kind, fvf, data, count, ptr::null(), count, flags) }
}

pub(super) unsafe extern "system" fn indexed_strided(
    dev: *mut HalDevice,
    kind: u32,
    fvf: u32,
    data: *const StridedData,
    count: u32,
    indices: *const u16,
    n: u32,
    flags: u32,
) -> i32 {
    if indices.is_null() {
        return INVALID;
    }
    unsafe { draw_streams(dev, kind, fvf, data, count, indices, n, flags) }
}

unsafe fn write_vertices(
    p: *mut Buffer,
    op: u32,
    first: u32,
    count: u32,
    dev: *mut HalDevice,
    flags: u32,
    read: impl FnOnce(&mut Renderer, &VertexLayout, *mut u8, bool, bool) -> i32,
) -> i32 {
    let b = unsafe { &*p };
    if !unsafe { same_device(b, dev) } || !b.window(first, count) {
        return INVALID;
    }
    if op & !0x401 != 0 || flags & !1 != 0 {
        return UNSUPPORTED;
    }
    unsafe {
        with_target(dev, |r, _| {
            if (*b.state.get()).prepared.is_some() {
                return FROZEN;
            }
            let Some(layout) = VertexLayout::new(b.desc.fvf) else {
                return BAD_FORMAT;
            };
            let light = op & 0x400 != 0;
            if light {
                let hr = bind_viewport_lights(dev, r);
                if hr != 0 {
                    return hr;
                }
            }
            read(r, &layout, b.data(first), light, flags & 1 == 0)
        })
    }
}

unsafe extern "system" fn process(
    p: *mut Buffer,
    op: u32,
    first: u32,
    count: u32,
    source: *mut Buffer,
    start: u32,
    dev: *mut HalDevice,
    flags: u32,
) -> i32 {
    if source.is_null()
        || source == p
        || unsafe { (*source).table != TABLE.as_ptr() || (*source).parent != (*p).parent }
    {
        return INVALID;
    }
    unsafe {
        write_vertices(
            p,
            op,
            first,
            count,
            dev,
            flags,
            |r, format, dest, light, copy| {
                (*source).read(start, count, |src| {
                    r.process(src, format, dest, light, copy)
                })
            },
        )
    }
}

unsafe extern "system" fn process_strided(
    p: *mut Buffer,
    op: u32,
    first: u32,
    count: u32,
    data: *const StridedData,
    fvf: u32,
    dev: *mut HalDevice,
    flags: u32,
) -> i32 {
    unsafe {
        write_vertices(
            p,
            op,
            first,
            count,
            dev,
            flags,
            |r, format, dest, light, copy| {
                with_streams(fvf, data, count, |src| {
                    r.process(src, format, dest, light, copy)
                })
            },
        )
    }
}
