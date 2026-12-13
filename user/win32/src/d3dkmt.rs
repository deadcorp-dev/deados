//! Public GDI32 thunks. Native pointers are consumed here. The kernel
//! receives only captured scalar arguments and validates all ownership.
use core::{
    ffi::c_void,
    mem::{size_of, zeroed},
    ptr::null_mut,
};
use deados_abi::graphics as op;
use deados_bindings::{MemoryBasicInformation, Rect, d3dkmt as k};

type Result<T> = core::result::Result<T, i32>;
const INVALID: i32 = 0xc000000du32 as i32;
const UNSUPPORTED: i32 = 0xc00000bbu32 as i32;
const SMALL: i32 = 0xc0000023u32 as i32;

pub(crate) fn call(code: u64, words: &[u32]) -> Result<u32> {
    let v = crate::native(
        deados_abi::GRAPHICS,
        code,
        words.as_ptr() as u64,
        core::mem::size_of_val(words) as u64,
    );
    let status = (v >> 32) as i32;
    if status != 0 {
        Err(status)
    } else {
        Ok(v as u32)
    }
}

// Validate each virtual region before accessing even nested ABI arrays.
// The provider lives in the caller's address space. As for other Win32
// calls, the caller must keep these buffers valid until return.
fn check<T>(p: *const T, count: usize, write: bool) -> Result<()> {
    let mut at = p as usize;
    let end = at
        .checked_add(size_of::<T>().checked_mul(count).ok_or(INVALID)?)
        .ok_or(INVALID)?;
    if at == 0 {
        return Err(INVALID);
    }
    while at < end {
        let mut info: MemoryBasicInformation = unsafe { zeroed() };
        let mut returned = 0;
        let status = unsafe {
            crate::heap::NtQueryVirtualMemory(
                usize::MAX,
                at as *const _,
                0,
                (&raw mut info).cast(),
                size_of::<MemoryBasicInformation>(),
                &mut returned,
            )
        };
        if status < 0
            || info.state != 0x1000
            || info.protect & 0x100 != 0
            || !(matches!(info.protect & 255, 4 | 8 | 0x40 | 0x80)
                || (!write && matches!(info.protect & 255, 2 | 0x20)))
        {
            return Err(INVALID);
        }
        let next = (info.base_address as usize)
            .checked_add(info.region_size)
            .ok_or(INVALID)?;
        if next <= at {
            return Err(INVALID);
        }
        at = next;
    }
    Ok(())
}

// Nested outputs must not overwrite the header that describes them.
// Check before opening a handle so every successful open can be closed.
fn separate<T, U>(header: *const T, array: *const U, count: usize) -> Result<()> {
    let a = header as usize;
    let b = array as usize;
    let bytes = size_of::<U>().checked_mul(count).ok_or(INVALID)?;
    if count != 0
        && a < b.checked_add(bytes).ok_or(INVALID)?
        && b < a.checked_add(size_of::<T>()).ok_or(INVALID)?
    {
        return Err(INVALID);
    }
    Ok(())
}

unsafe fn capture<T: Copy>(p: *const T, write: bool) -> Result<T> {
    check(p, 1, write)?;
    Ok(unsafe { p.read_unaligned() })
}

macro_rules! thunk {
    ($name:ident,$arg:ident:$ty:ty,$body:block) => {
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $name($arg: $ty) -> i32 {
            let action = || -> Result<()> { unsafe { $body } };
            action().err().unwrap_or(0)
        }
    };
}

fn open(luid: k::Luid) -> Result<u32> {
    call(op::OPEN, &[luid.low, luid.high as u32])
}

unsafe fn enumerate(out: *mut k::AdapterInfo, capacity: u32) -> Result<u32> {
    let count = call(op::COUNT, &[])?;
    if capacity < count || count > 16 {
        return Err(SMALL);
    }
    check(out, count as usize, true)?;
    let mut list = [k::AdapterInfo::default(); 16];
    for i in 0..count {
        let read = |field| call(op::INFO, &[i, field]);
        let acquire = || {
            let luid = k::Luid {
                low: read(0)?,
                high: read(1)? as i32,
            };
            let sources = read(2)?;
            Ok(k::AdapterInfo {
                luid,
                sources,
                precise: sources as i32,
                adapter: open(luid)?,
            })
        };
        match acquire() {
            Ok(info) => list[i as usize] = info,
            Err(error) => {
                for info in &list[..i as usize] {
                    let _ = call(op::CLOSE, &[info.adapter]);
                }
                return Err(error);
            }
        }
    }
    for (i, &item) in list[..count as usize].iter().enumerate() {
        unsafe { out.add(i).write_unaligned(item) }
    }
    Ok(count)
}

thunk!(D3DKMTEnumAdapters, p: *const k::EnumAdapters, {
    check(p, 1, true)?;
    let dst = p.cast_mut();
    let count = enumerate((&raw mut (*dst).adapters).cast(), 16)?;
    (&raw mut (*dst).count).write_unaligned(count);
    Ok(())
});

thunk!(D3DKMTEnumAdapters2, p: *const k::EnumAdapters2, {
    let a = capture(p, true)?;
    let count = if a.adapters.is_null() {
        call(op::COUNT, &[1])?
    } else {
        separate(p, a.adapters, a.count as usize)?;
        enumerate(a.adapters, a.count)?
    };
    (&raw mut (*p.cast_mut()).count).write_unaligned(count);
    Ok(())
});

thunk!(D3DKMTOpenAdapterFromLuid, p: *const k::OpenAdapterFromLuid, {
    let a = capture(p, true)?;
    let h = open(a.luid)?;
    (&raw mut (*p.cast_mut()).adapter).write_unaligned(h);
    Ok(())
});

thunk!(D3DKMTCloseAdapter, p: *const k::CloseAdapter, {
    call(op::CLOSE, &[capture(p, false)?.adapter])?;
    Ok(())
});

thunk!(D3DKMTQueryAdapterInfo, p: *const k::QueryAdapterInfo, {
    let q = capture(p, false)?;
    if q.kind != 15 {
        return Err(UNSUPPORTED);
    }
    if q.size != 4 {
        return Err(INVALID);
    }
    let out = q.data.cast::<u32>();
    check(out, 1, true)?;
    out.write_unaligned(call(op::ADAPTER_TYPE, &[q.adapter])?);
    Ok(())
});

thunk!(D3DKMTCreateDevice, p: *mut k::CreateDevice, {
    let mut d = capture(p, true)?;
    if d.flags != 0 {
        return Err(UNSUPPORTED);
    }
    d.device = call(op::DEVICE, &[d.adapter.handle])?;
    // Only explicit contexts have command storage on this adapter.
    d.commands = null_mut();
    d.command_size = 0;
    d.allocations = null_mut();
    d.allocation_count = 0;
    d.patches = null_mut();
    d.patch_count = 0;
    p.write_unaligned(d);
    Ok(())
});

thunk!(D3DKMTDestroyDevice, p: *const k::DestroyDevice, {
    call(op::DESTROY_DEVICE, &[capture(p, false)?.device])?;
    Ok(())
});

// One user-mode fixed command slot per kernel context. The allocation is
// private to the process image. Never trust contents or an echoed pointer.
const WORDS: usize = 13;
const SIZE: u32 = (WORDS * 4) as u32;
static mut BUFFERS: [[u32; WORDS]; op::CONTEXT_SLOTS] = [[0; WORDS]; op::CONTEXT_SLOTS];
fn commands(context: u32) -> Result<*mut c_void> {
    let index = call(op::CONTEXT_INDEX, &[context])? as usize;
    if index >= op::CONTEXT_SLOTS {
        return Err(INVALID);
    }
    Ok((&raw mut BUFFERS)
        .cast::<[u32; WORDS]>()
        .wrapping_add(index)
        .cast())
}

thunk!(D3DKMTCreateContext, p: *mut k::CreateContext, {
    let mut c = capture(p, true)?;
    if c.node != 0 || c.affinity > 1 {
        return Err(INVALID);
    }
    if c.flags != 0 || c.private_size != 0 {
        return Err(UNSUPPORTED);
    }
    c.context = call(op::CONTEXT, &[c.device])?;
    c.commands = match commands(c.context) {
        Ok(ptr) => ptr,
        Err(e) => {
            let _ = call(op::DESTROY_CONTEXT, &[c.context]);
            return Err(e);
        }
    };
    c.commands.write_bytes(0, SIZE as usize);
    c.command_size = SIZE;
    c.allocations = null_mut();
    c.allocation_count = 0;
    c.patches = null_mut();
    c.patch_count = 0;
    c.gpu_address = 0;
    p.write_unaligned(c);
    Ok(())
});

thunk!(D3DKMTDestroyContext, p: *const k::DestroyContext, {
    call(op::DESTROY_CONTEXT, &[capture(p, false)?.context])?;
    Ok(())
});

thunk!(D3DKMTCreateAllocation, p: *mut k::CreateAllocation, {
    let a = capture(p, true)?;
    if a.count == 0 {
        return Err(INVALID);
    }
    if a.count != 1 || a.flags != 0 || a.resource != 0 || a.runtime_size != 0 || a.private_size != 0
    {
        return Err(UNSUPPORTED);
    }
    separate(p, a.info, 1)?;
    let info = capture(a.info, true)?;
    if info.flags != 0 || !info.system_memory.is_null() || info.private_size != 24 {
        return Err(UNSUPPORTED);
    }
    // BasicRender's private descriptor carries a tag, dimensions, byte
    // pitch, format and alignment. No SDK record contains private state.
    let [tag, w, h, pitch, format, alignment] = capture(info.private.cast::<[u32; 6]>(), false)?;
    if tag != u32::from_le_bytes(*b"BR01") {
        return Err(UNSUPPORTED);
    }
    let id = call(op::ALLOCATE, &[a.device, w, h, pitch, format, alignment])?;
    (&raw mut (*a.info).allocation).write_unaligned(id);
    (&raw mut (*p).global_share).write_unaligned(0);
    Ok(())
});

thunk!(D3DKMTDestroyAllocation, p: *const k::DestroyAllocation, {
    let a = capture(p, false)?;
    if a.resource != 0 || a.count > 1 {
        return Err(UNSUPPORTED);
    }
    if a.count != 1 {
        return Err(INVALID);
    }
    call(
        op::DESTROY_ALLOCATION,
        &[a.device, capture(a.allocations, false)?],
    )?;
    Ok(())
});

thunk!(D3DKMTCreateSynchronizationObject2, p: *mut k::CreateSynchronizationObject2, {
    let a = capture(p, true)?;
    if a.info.kind != 3 || a.info.flags != 0 {
        return Err(UNSUPPORTED);
    }
    let value = a.info.data[0];
    let id = call(op::FENCE, &[a.device, value as u32, (value >> 32) as u32])?;
    (&raw mut (*p).object).write_unaligned(id);
    Ok(())
});

thunk!(D3DKMTDestroySynchronizationObject, p: *const k::DestroySynchronizationObject, {
    call(op::DESTROY_FENCE, &[capture(p, false)?.object])?;
    Ok(())
});

fn sync(code: u64, context: u32, count: u32, object: u32, value: u64) -> Result<()> {
    if !(1..=32).contains(&count) {
        return Err(INVALID);
    }
    if count != 1 {
        return Err(UNSUPPORTED);
    }
    call(code, &[context, object, value as u32, (value >> 32) as u32])?;
    Ok(())
}

thunk!(D3DKMTSignalSynchronizationObject2, p: *const k::SignalSynchronizationObject2, {
    let a = capture(p, false)?;
    if a.broadcast_count != 0 || a.flags != 0 {
        return Err(UNSUPPORTED);
    }
    sync(op::SIGNAL, a.context, a.count, a.objects[0], a.data[0])
});

thunk!(D3DKMTWaitForSynchronizationObject2, p: *const k::WaitForSynchronizationObject2, {
    let a = capture(p, false)?;
    sync(op::WAIT, a.context, a.count, a.objects[0], a.data[0])
});

thunk!(D3DKMTRender, p: *mut k::Render, {
    let mut r = capture(p, true)?;
    if r.flags != 0
        || r.allocation_count != 0
        || r.patch_count != 0
        || r.private_size != 0
        || r.broadcast_count != 0
        || r.history != 0
    {
        return Err(UNSUPPORTED);
    }
    if r.offset != 0 || !matches!(r.length, 28 | 52) {
        return Err(INVALID);
    }
    r.commands = commands(r.context)?;
    let mut words = capture(r.commands.cast::<[u32; WORDS]>(), false)?;
    let code = match (words[0], r.length) {
        (1, 28) => op::FILL,
        (2, 52) => op::BLIT,
        _ => return Err(INVALID),
    };
    words[0] = r.context;
    call(code, &words[..r.length as usize / 4])?;
    r.command_size = SIZE;
    r.allocations = null_mut();
    r.new_allocation_count = 0;
    r.patches = null_mut();
    r.new_patch_count = 0;
    r.queued = call(op::QUEUED, &[r.context])?;
    r.gpu_address = 0;
    p.write_unaligned(r);
    Ok(())
});

fn area(r: Rect) -> [u32; 4] {
    [r.left as u32, r.top as u32, r.right as u32, r.bottom as u32]
}

thunk!(D3DKMTPresent, p: *mut k::Present, {
    let a = capture(p, true)?;
    // Windowed Blt with explicit source and destination rectangles.
    if a.flags != 0xc1
        || a.destination != 0
        || a.broadcast_count != 0
        || a.private_size != 0
        || a.interval != 0
        || a.sub_count > 1
        || !a.limit.is_null()
        || a.history[0] != 0
    {
        return Err(UNSUPPORTED);
    }
    if a.sub_count == 1 && capture(a.sub_rects, false)? != a.src {
        return Err(UNSUPPORTED);
    }
    let window = u32::try_from(a.window as usize).map_err(|_| INVALID)?;
    let mut words = [0; 11];
    words[..3].copy_from_slice(&[a.context, a.source, window]);
    words[3..7].copy_from_slice(&area(a.src));
    words[7..].copy_from_slice(&area(a.dst));
    call(op::PRESENT, &words)?;
    (&raw mut (*p).optimize).write_unaligned(0);
    Ok(())
});
