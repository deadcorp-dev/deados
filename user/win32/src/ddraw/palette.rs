//! IDirectDrawPalette. PALETTEENTRY is four bytes in red, green, blue, flags order.
use super::*;
use core::sync::atomic::AtomicPtr;
const IID: [u8; 16] = guid(0x6c14db84_a733_11ce_a521_0020af0be560);
static METHODS: [Method; 7] = table!(
    query_palette,
    retain,
    drop_palette,
    caps,
    get,
    initialize,
    set
);

// Only protects primary links and final surface release. Never draw or
// invoke a callback with this held.
static BUSY: AtomicBool = AtomicBool::new(false);
pub(super) struct Guard;
pub(super) fn guard() -> Guard {
    while BUSY
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop()
    }
    Guard
}
impl Drop for Guard {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release)
    }
}

#[repr(C)]
pub(super) struct Palette {
    methods: *const Method,
    refs: AtomicU32,
    pub(super) device: *mut Device,
    pub(super) primary: AtomicPtr<surface::Surface>,
    flags: u32,
    entries: [AtomicU32; 256],
}
impl Palette {
    pub(super) fn colors(&self) -> [u32; 256] {
        core::array::from_fn(|i| {
            let [r, g, b, _] = self.entries[i].load(Ordering::Acquire).to_le_bytes();
            u32::from_le_bytes([b, g, r, 255])
        })
    }
}
impl Drop for Palette {
    fn drop(&mut self) {
        unsafe {
            release(self.device);
        }
    }
}
pub(super) unsafe extern "system" fn create_palette(
    device: *mut Device,
    flags: u32,
    input: *const [u8; 4],
    out: *mut *mut Palette,
    outer: Handle,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) }
    if outer != 0 || flags & !0x44 != 0 || flags & 4 == 0 {
        return UNSUPPORTED;
    }
    if input.is_null() {
        return INVALID;
    }
    unsafe {
        add(device);
        object(
            Palette {
                methods: METHODS.as_ptr(),
                refs: AtomicU32::new(1),
                device,
                primary: AtomicPtr::new(ptr::null_mut()),
                flags,
                entries: core::array::from_fn(|i| {
                    AtomicU32::new(u32::from_le_bytes(input.add(i).read()))
                }),
            },
            out,
        )
    }
}
unsafe extern "system" fn query_palette(
    p: *mut Palette,
    iid: *const [u8; 16],
    out: *mut *mut Palette,
) -> i32 {
    if iid.is_null() || out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if !matches!(iid.read_unaligned(), IUNKNOWN | IID) {
            return NO_INTERFACE;
        }
        retain(p);
        out.write(p)
    }
    0
}
pub(super) unsafe extern "system" fn retain(p: *mut Palette) -> u32 {
    unsafe { (*p).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
pub(super) unsafe extern "system" fn drop_palette(p: *mut Palette) -> u32 {
    let n = unsafe { (*p).refs.fetch_sub(1, Ordering::AcqRel) } - 1;
    if n == 0 {
        unsafe { destroy(p) }
    }
    n
}
unsafe extern "system" fn initialize(_: Handle, _: Handle, _: u32, _: Handle) -> i32 {
    dd(5)
}
unsafe extern "system" fn caps(p: *mut Palette, out: *mut u32) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    let pal = unsafe { &*p };
    unsafe {
        out.write(
            pal.flags
                | if pal.primary.load(Ordering::Acquire).is_null() {
                    0
                } else {
                    16
                },
        )
    }
    0
}
unsafe extern "system" fn get(
    p: *mut Palette,
    flags: u32,
    start: u32,
    count: u32,
    out: *mut [u8; 4],
) -> i32 {
    if flags != 0 || out.is_null() || start.saturating_add(count) > 256 {
        return INVALID;
    }
    let pal = unsafe { &*p };
    for i in 0..count {
        unsafe {
            out.add(i as usize).write(
                pal.entries[(start + i) as usize]
                    .load(Ordering::Acquire)
                    .to_le_bytes(),
            )
        }
    }
    0
}
unsafe extern "system" fn set(
    p: *mut Palette,
    flags: u32,
    start: u32,
    count: u32,
    input: *const [u8; 4],
) -> i32 {
    if flags != 0 || input.is_null() || start.saturating_add(count) > 256 {
        return INVALID;
    }
    let pal = unsafe { &*p };
    for i in 0..count {
        pal.entries[(start + i) as usize].store(
            u32::from_le_bytes(unsafe { input.add(i as usize).read() }),
            Ordering::Release,
        );
    }
    unsafe { surface::refresh(pal) }
}
