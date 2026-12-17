//! Round-trip a system outline through application-defined DirectWrite loaders.
use super::{DWriteCreateFactory, FACTORY, H, UNKNOWN, record, release};
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering::SeqCst};

const INVALID: i32 = 0x80070057u32 as i32;
const DUPLICATE: i32 = 0x88985006u32 as i32;
const KEY: u32 = 0x23456789;
#[repr(transparent)]
struct Table([*const (); 5]);
// Static function pointers from dwrite.h. The two loaders have four slots.
unsafe impl Sync for Table {}
#[repr(C)]
struct Callback {
    table: &'static Table,
    iid: [u32; 4],
    refs: AtomicU32,
    item: AtomicUsize,
}
impl Callback {
    const fn new(table: &'static Table, iid: [u32; 4]) -> Self {
        Self {
            table,
            iid,
            refs: AtomicU32::new(1),
            item: AtomicUsize::new(0),
        }
    }
    fn ptr(&self) -> H {
        core::ptr::from_ref(self) as H
    }
}
static LOADER: Callback = Callback::new(&FILE, [0x727cad4e, 0x4c9ed6af, 0x95d6088a, 0x49aa1cb1]);
static COLLECTION: Callback = Callback::new(&SET, [0xcca920e4, 0x492b52f0, 0xc729a8bf, 0x68a4e02e]);
static ENUM: Callback = Callback::new(&ITER, [0x72755049, 0x435d5ff7, 0xe94b4883, 0x7c6cfa7c]);
static ADVANCED: AtomicU32 = AtomicU32::new(0);
unsafe extern "system" fn query(this: &Callback, iid: *const [u32; 4], out: *mut H) -> i32 {
    unsafe { out.write(0) }
    let iid = unsafe { *iid };
    if iid != UNKNOWN && iid != this.iid {
        return 0x80004002u32 as i32;
    }
    add(this);
    unsafe { out.write(this.ptr()) }
    0
}
extern "system" fn add(this: &Callback) -> u32 {
    this.refs.fetch_add(1, SeqCst) + 1
}
extern "system" fn drop_ref(this: &Callback) -> u32 {
    this.refs.fetch_sub(1, SeqCst) - 1
}
unsafe fn give(this: &Callback, out: *mut H) -> i32 {
    let item = this.item.load(SeqCst);
    unsafe { out.write(item) }
    if item == 0 {
        return INVALID;
    }
    unsafe {
        com!(item, 1, u32);
    }
    0
}
unsafe extern "system" fn stream(this: &Callback, key: *const u32, n: u32, out: *mut H) -> i32 {
    if n != 4 || key.is_null() || unsafe { key.read_unaligned() } != KEY {
        unsafe { out.write(0) }
        return INVALID;
    }
    unsafe { give(this, out) }
}
unsafe extern "system" fn enumerate(_: H, _: H, _: H, _: u32, out: *mut H) -> i32 {
    ADVANCED.store(0, SeqCst);
    add(&ENUM);
    unsafe { out.write(ENUM.ptr()) }
    0
}
unsafe extern "system" fn advance(_: H, more: *mut i32) -> i32 {
    unsafe { more.write((ADVANCED.fetch_add(1, SeqCst) == 0) as i32) }
    0
}
unsafe extern "system" fn current(this: &Callback, out: *mut H) -> i32 {
    unsafe { give(this, out) }
}
static FILE: Table = Table([
    query as _,
    add as _,
    drop_ref as _,
    stream as _,
    core::ptr::null(),
]);
static SET: Table = Table([
    query as _,
    add as _,
    drop_ref as _,
    enumerate as _,
    core::ptr::null(),
]);
static ITER: Table = Table([
    query as _,
    add as _,
    drop_ref as _,
    advance as _,
    current as _,
]);

pub(super) unsafe fn test(stream: H) -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:literal,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let mut f = 0;
        if DWriteCreateFactory(1, FACTORY.as_ptr(), &mut f) != 0 || f == 0 {
            return 1;
        }
        LOADER.item.store(stream, SeqCst);
        let mut key = KEY;
        let mut file = 0;
        let loader = LOADER.ptr();
        let collection = COLLECTION.ptr();
        check!(
            "dw-custom-unregistered",
            com!(f,8,i32,*const u32=>&key,u32=>4,H=>loader,*mut H=>&mut file) == INVALID
                && file == 0
        );
        check!(
            "dw-custom-register",
            com!(f,13,i32,H=>loader) == 0 && com!(f,5,i32,H=>collection) == 0
        );
        check!(
            "dw-custom-duplicate",
            com!(f,13,i32,H=>loader) == DUPLICATE && com!(f,5,i32,H=>collection) == DUPLICATE
        );
        check!(
            "dw-custom-reference",
            com!(f,8,i32,*const u32=>&key,u32=>4,H=>loader,*mut H=>&mut file) == 0 && file != 0
        );
        key = 0;
        core::hint::black_box(&key);
        ENUM.item.store(file, SeqCst);
        let (mut catalog, mut family, mut font, mut face) = (0, 0, 0, 0);
        check!(
            "dw-custom-collection",
            com!(f,4,i32,H=>collection,H=>0,u32=>0,*mut H=>&mut catalog) == 0
                && catalog != 0
                && com!(catalog, 3, u32) == 1
        );
        check!(
            "dw-custom-face",
            catalog != 0
                && com!(catalog,4,i32,u32=>0,*mut H=>&mut family) == 0
                && family != 0
                && com!(family,5,i32,u32=>0,*mut H=>&mut font) == 0
                && font != 0
                && com!(font,13,i32,*mut H=>&mut face) == 0
                && face != 0
        );
        release(font);
        release(family);
        release(catalog);
        ENUM.item.store(0, SeqCst);
        release(file);
        let mut n = 1;
        let mut source = 0;
        let mut k = core::ptr::null::<u32>();
        let mut len = 0;
        check!(
            "dw-custom-retain",
            face != 0
                && com!(face, 9, u16) > 0
                && com!(face,4,i32,*mut u32=>&mut n,*mut H=>&mut source) == 0
                && source != 0
                && com!(source,3,i32,*mut *const u32=>&mut k,*mut u32=>&mut len) == 0
                && len == 4
                && !k.is_null()
                && k.read_unaligned() == KEY
        );
        release(source);
        release(face);
        check!(
            "dw-custom-unregister",
            com!(f,6,i32,H=>collection) == 0 && com!(f,14,i32,H=>loader) == 0
        );
        check!(
            "dw-custom-twice",
            com!(f,6,i32,H=>collection) == INVALID && com!(f,14,i32,H=>loader) == INVALID
        );
        release(f);
        LOADER.item.store(0, SeqCst);
        check!(
            "dw-custom-released",
            LOADER.refs.load(SeqCst) == 1
                && COLLECTION.refs.load(SeqCst) == 1
                && ENUM.refs.load(SeqCst) == 1
        );
    }
    failures
}
