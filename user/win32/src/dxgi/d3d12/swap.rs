//! Windowed DXGI flip chains backed by D3D12 direct queues. A flip
//! advances an index, preserving the identity of every GetBuffer slot.
use super::*;
use crate::dxgi::{self, INVALID, window::*};
use resource::BackBuffer;

const SWAP1: Guid = guid(0x790a45f7_0d42_4876_983a_0a55cfe6f4aa);
const SWAP2: Guid = guid(0xa8be2ac4_199f_4946_b331_79599fb98de7);
const SWAP3: Guid = guid(0x94d99bdb_f1f8_4ab0_b236_7da0170edab1);
const TEST: u32 = 1;
const DO_NOT_WAIT: u32 = 8;
const OCCLUDED: i32 = 0x087a0001;
const ACCESS_DENIED: i32 = 0x80070005u32 as i32;
const STILL_DRAWING: i32 = 0x887a000au32 as i32;

#[repr(C)]
struct Chain {
    table: *const Method,
    refs: u32,
    factory: This,
    queue: Pin<Queue>,
    window: Handle,
    desc: Desc1,
    full: FullDesc,
    buffers: Vec<BackBuffer>,
    index: u32,
    presents: u32,
}
type Swap = *mut Chain;

pub(in crate::dxgi) unsafe fn is_queue(raw: This) -> bool {
    unsafe { !raw.is_null() && raw.cast::<*const Method>().read() == QUEUE_TABLE.as_ptr() }
}

unsafe fn buffers(
    d: *mut Device,
    window: Handle,
    desc: &mut Desc1,
) -> Result<Vec<BackBuffer>, i32> {
    if !(2..=16).contains(&desc.count) || desc.samples != 1 || desc.quality != 0 {
        return Err(INVALID);
    }
    if !matches!(desc.format, RGBA | 87)
        || !matches!(desc.effect, 3 | 4)
        || desc.stereo != 0
        || !matches!(desc.alpha, 0 | 3)
        || desc.scaling != 0
        || desc.usage != 0x20
        || desc.flags != 0
    {
        return Err(UNSUPPORTED);
    }
    let (w, h) = client(window).ok_or(INVALID)?;
    if desc.width == 0 {
        desc.width = w.max(1);
    }
    if desc.height == 0 {
        desc.height = h.max(1);
    }
    let mut result = Vec::new();
    result
        .try_reserve_exact(desc.count as usize)
        .map_err(|_| MEMORY)?;
    for _ in 0..desc.count {
        result.push(unsafe { BackBuffer::new(d, desc.width, desc.height, desc.format)? });
    }
    Ok(result)
}

pub(in crate::dxgi) unsafe fn legacy(
    factory: This,
    raw: This,
    desc: *const ChainDesc,
    out: dxgi::Out,
) -> i32 {
    if desc.is_null() {
        if !out.is_null() {
            unsafe { out.write(ptr::null_mut()) };
        }
        return INVALID;
    }
    let sd = unsafe { desc.read_unaligned() };
    let modern = Desc1 {
        width: sd.width,
        height: sd.height,
        format: sd.format,
        stereo: 0,
        samples: sd.samples,
        quality: sd.quality,
        usage: sd.usage,
        count: sd.count,
        scaling: 0,
        effect: sd.effect,
        alpha: 0,
        flags: sd.flags,
    };
    let full = FullDesc {
        refresh: sd.refresh,
        scan: sd.scan,
        scaling: sd.scaling,
        windowed: sd.windowed,
    };
    unsafe {
        create(
            factory,
            raw,
            sd.window,
            &modern,
            &full,
            ptr::null_mut(),
            out,
        )
    }
}

pub(in crate::dxgi) unsafe extern "system" fn create(
    factory: This,
    raw: This,
    window: Handle,
    desc: *const Desc1,
    full: *const FullDesc,
    restrict: This,
    out: dxgi::Out,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if window == 0 || raw.is_null() || desc.is_null() {
            return INVALID;
        }
        if !is_queue(raw) || !restrict.is_null() {
            return UNSUPPORTED;
        }
        let mut desc = desc.read_unaligned();
        let full = if full.is_null() {
            FullDesc {
                refresh: [0, 1],
                scan: 0,
                scaling: 0,
                windowed: 1,
            }
        } else {
            full.read_unaligned()
        };
        if full.windowed == 0 || full.scan != 0 || full.scaling != 0 {
            return UNSUPPORTED;
        }
        let _guard = lock();
        let q = raw.cast::<Queue>();
        if (*q).desc.kind != 0 {
            return INVALID;
        }
        let d = (*q).header.owner;
        if (*d).failure != 0 {
            return REMOVED;
        }
        if (*d).flip_windows.contains(&window) {
            return ACCESS_DENIED;
        }
        if (*d).flip_windows.try_reserve(1).is_err() {
            return MEMORY;
        }
        let buffers = match buffers(d, window, &mut desc) {
            Ok(v) => v,
            Err(hr) => return hr,
        };
        let p = alloc(Layout::new::<Chain>()).cast::<Chain>();
        if p.is_null() {
            return MEMORY;
        }
        dxgi::add(factory);
        p.write(Chain {
            table: TABLE.as_ptr(),
            refs: 1,
            factory,
            queue: Pin::new(q),
            window,
            desc,
            full,
            buffers,
            index: 0,
            presents: 0,
        });
        (*d).flip_windows.push(window);
        out.write(p.cast());
        0
    }
}

unsafe extern "system" fn query_chain(c: Swap, id: *const Guid, out: *mut Swap) -> i32 {
    if out.is_null() {
        return 0x80004003u32 as i32;
    }
    unsafe {
        out.write(ptr::null_mut());
        if id.is_null()
            || !matches!(
                id.read_unaligned(),
                UNKNOWN | dxgi::OBJECT | SUBOBJECT | SWAP | SWAP1 | SWAP2 | SWAP3
            )
        {
            return NO_INTERFACE;
        }
        retain(c);
        out.write(c);
    }
    0
}
unsafe extern "system" fn retain(c: Swap) -> u32 {
    let _guard = lock();
    unsafe {
        (*c).refs += 1;
        (*c).refs
    }
}
unsafe extern "system" fn release_chain(c: Swap) -> u32 {
    let _guard = lock();
    unsafe {
        (*c).refs -= 1;
        let n = (*c).refs;
        if n == 0 {
            let d = (*(*c).queue.0).header.owner;
            (*d).flip_windows.retain(|&w| w != (*c).window);
            dxgi::release((*c).factory);
            ptr::drop_in_place(c);
            dealloc(c.cast(), Layout::new::<Chain>());
        }
        n
    }
}
unsafe extern "system" fn factory(c: Swap, id: *const Guid, out: dxgi::Out) -> i32 {
    unsafe { dxgi::query((*c).factory, id, out) }
}
unsafe extern "system" fn device(c: Swap, id: *const Guid, out: Out) -> i32 {
    unsafe { parent((*c).queue.0.cast(), id, out) }
}
unsafe extern "system" fn buffer(c: Swap, i: u32, id: *const Guid, out: Out) -> i32 {
    let _guard = lock();
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        let Some(b) = (&(*c).buffers).get(i as usize) else {
            return INVALID;
        };
        identify(b.0.cast(), id, out)
    }
}
unsafe extern "system" fn resize(
    c: Swap,
    count: u32,
    w: u32,
    h: u32,
    format: u32,
    flags: u32,
) -> i32 {
    unsafe { resize1(c, count, w, h, format, flags, ptr::null(), ptr::null()) }
}
unsafe extern "system" fn resize1(
    c: Swap,
    count: u32,
    w: u32,
    h: u32,
    format: u32,
    flags: u32,
    nodes: *const u32,
    queues: *const This,
) -> i32 {
    let _guard = lock();
    unsafe {
        let chain = &mut *c;
        let q = chain.queue.0;
        let d = (*q).header.owner;
        if (*d).failure != 0 {
            return REMOVED;
        }
        if chain.buffers.iter().any(BackBuffer::held) || !(*q).idle() {
            return INVALID;
        }
        let mut desc = chain.desc;
        if count != 0 {
            desc.count = count;
        }
        if format != 0 {
            desc.format = format;
        }
        desc.width = w;
        desc.height = h;
        desc.flags = flags;
        if nodes.is_null() != queues.is_null() || desc.count > 16 {
            return INVALID;
        }
        if !nodes.is_null() {
            for i in 0..count as usize {
                if nodes.add(i).read_unaligned() != 1 || queues.add(i).read_unaligned() != q.cast()
                {
                    return UNSUPPORTED;
                }
            }
        }
        // No visible change until every replacement buffer exists.
        let next = match buffers(d, chain.window, &mut desc) {
            Ok(v) => v,
            Err(hr) => return hr,
        };
        chain.buffers = next;
        chain.desc = desc;
        chain.index = 0;
        0
    }
}

pub(super) unsafe fn display(p: *mut Resource, window: Handle) -> i32 {
    let Some(size) = client(window) else {
        return INVALID;
    };
    if size.0 == 0 || size.1 == 0 {
        return OCCLUDED;
    }
    let back = unsafe { &mut *p };
    if back.base_state() != resource::COMMON {
        return INVALID;
    }
    let source = (back.desc.width as u32, back.desc.height);
    if size == source && back.show(window) {
        return 0;
    }
    if !back.resolve() {
        unsafe {
            fail((*p.cast::<Header>()).owner, FAIL);
        }
        return REMOVED;
    }
    present_pixels(window, size, source, back.desc.format, back.pixels())
}

unsafe extern "system" fn present(c: Swap, interval: u32, flags: u32) -> i32 {
    if interval > 4 {
        return INVALID;
    }
    if interval != 0 || flags & !(TEST | DO_NOT_WAIT) != 0 {
        return UNSUPPORTED;
    }
    let _guard = lock();
    unsafe {
        let chain = &mut *c;
        let q = chain.queue.0;
        if (*(*q).header.owner).failure != 0 {
            return REMOVED;
        }
        let Some((w, h)) = client(chain.window) else {
            return INVALID;
        };
        if w == 0 || h == 0 {
            return OCCLUDED;
        }
        if flags & TEST != 0 {
            return 0;
        }
        if flags & DO_NOT_WAIT != 0 && !(*q).idle() {
            return STILL_DRAWING;
        }
        let back = chain.buffers[chain.index as usize].0;
        let hr = commands::present(q, back, chain.window);
        if hr == 0 {
            chain.index = (chain.index + 1) % chain.desc.count;
            chain.presents = chain.presents.wrapping_add(1);
        }
        hr
    }
}
unsafe extern "system" fn present1(
    c: Swap,
    interval: u32,
    flags: u32,
    params: *const PresentParams,
) -> i32 {
    if params.is_null() {
        return INVALID;
    }
    unsafe {
        if (*params).count != 0 || !(*params).scroll.is_null() || !(*params).offset.is_null() {
            return UNSUPPORTED;
        }
        present(c, interval, flags)
    }
}

unsafe fn output<T>(out: *mut T, value: T) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write_unaligned(value);
    }
    0
}
unsafe extern "system" fn desc(c: Swap, out: *mut ChainDesc) -> i32 {
    let _guard = lock();
    unsafe {
        let d = (*c).desc;
        let f = (*c).full;
        output(
            out,
            ChainDesc {
                width: d.width,
                height: d.height,
                refresh: f.refresh,
                format: d.format,
                scan: f.scan,
                scaling: f.scaling,
                samples: d.samples,
                quality: d.quality,
                usage: d.usage,
                count: d.count,
                window: (*c).window,
                windowed: f.windowed,
                effect: d.effect,
                flags: d.flags,
            },
        )
    }
}
unsafe extern "system" fn desc1(c: Swap, out: *mut Desc1) -> i32 {
    let _guard = lock();
    unsafe { output(out, (*c).desc) }
}
unsafe extern "system" fn full_desc(c: Swap, out: *mut FullDesc) -> i32 {
    unsafe { output(out, (*c).full) }
}
unsafe extern "system" fn hwnd(c: Swap, out: *mut Handle) -> i32 {
    unsafe { output(out, (*c).window) }
}
unsafe extern "system" fn source_size(c: Swap, w: *mut u32, h: *mut u32) -> i32 {
    if w.is_null() || h.is_null() {
        return INVALID;
    }
    let _guard = lock();
    unsafe {
        w.write((*c).desc.width);
        h.write((*c).desc.height);
    }
    0
}
unsafe extern "system" fn current(c: Swap) -> u32 {
    let _guard = lock();
    unsafe { (*c).index }
}
unsafe extern "system" fn count(c: Swap, out: *mut u32) -> i32 {
    let _guard = lock();
    unsafe { output(out, (*c).presents) }
}
unsafe extern "system" fn rotation(_: Swap, out: *mut u32) -> i32 {
    unsafe { output(out, 1) }
}
unsafe extern "system" fn set_full(_: Swap, enabled: i32, target: This) -> i32 {
    if enabled != 0 || !target.is_null() {
        UNSUPPORTED
    } else {
        0
    }
}
unsafe extern "system" fn get_full(_: Swap, out: *mut i32, target: dxgi::Out) -> i32 {
    unsafe {
        if !target.is_null() {
            target.write(ptr::null_mut());
        }
        if !out.is_null() {
            out.write(0);
        }
    }
    0
}
unsafe extern "system" fn no_output(_: Swap, out: dxgi::Out) -> i32 {
    unsafe { dxgi::reject(out) }
}
unsafe extern "system" fn core_window(_: Swap, _: *const Guid, out: dxgi::Out) -> i32 {
    unsafe { dxgi::reject(out) }
}
unsafe extern "system" fn no_mono(_: Swap) -> i32 {
    0
}
unsafe extern "system" fn no_handle(_: Swap) -> Handle {
    0
}
unsafe extern "system" fn unsupported_ptr(_: Swap, _: *mut c_void) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn unsupported_value(_: Swap, _: u32) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn set_source(_: Swap, _: u32, _: u32) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn check_color(_: Swap, space: u32, out: *mut u32) -> i32 {
    unsafe { output(out, u32::from(space == 0)) }
}
unsafe extern "system" fn set_color(_: Swap, space: u32) -> i32 {
    if space == 0 { 0 } else { UNSUPPORTED }
}

// dxgi.h through dxgi1_4.h. Preserve the argument widths and stack
// cleanup of every inherited method on i386, including unsupported ones.
static TABLE: [Method; 40] = [
    Method(query_chain as _),
    Method(retain as _),
    Method(release_chain as _),
    Method(dxgi::set_data as _),
    Method(dxgi::set_interface as _),
    Method(dxgi::get_data as _),
    Method(factory as _),
    Method(device as _),
    Method(present as _),
    Method(buffer as _),
    Method(set_full as _),
    Method(get_full as _),
    Method(desc as _),
    Method(resize as _),
    Method(unsupported_ptr as _),
    Method(no_output as _),
    Method(unsupported_ptr as _),
    Method(count as _),
    Method(desc1 as _),
    Method(full_desc as _),
    Method(hwnd as _),
    Method(core_window as _),
    Method(present1 as _),
    Method(no_mono as _),
    Method(no_output as _),
    Method(unsupported_ptr as _),
    Method(unsupported_ptr as _),
    Method(unsupported_value as _),
    Method(rotation as _),
    Method(set_source as _),
    Method(source_size as _),
    Method(unsupported_value as _),
    Method(unsupported_ptr as _),
    Method(no_handle as _),
    Method(unsupported_ptr as _),
    Method(unsupported_ptr as _),
    Method(current as _),
    Method(check_color as _),
    Method(set_color as _),
    Method(resize1 as _),
];
