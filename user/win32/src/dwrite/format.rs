//! Rendering parameters, typography and text format state.
use super::*;
use core::cell::UnsafeCell;
use deados_bindings::SrwLock;

pub(super) struct Locked<T> {
    lock: UnsafeCell<SrwLock>,
    data: UnsafeCell<T>,
}
impl<T> Locked<T> {
    pub(super) fn new(v: T) -> Self {
        Self {
            lock: UnsafeCell::new(SrwLock { ptr: 0 }),
            data: UnsafeCell::new(v),
        }
    }
    pub(super) fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        unsafe {
            crate::AcquireSRWLockExclusive(self.lock.get());
            let r = f(&mut *self.data.get());
            crate::ReleaseSRWLockExclusive(self.lock.get());
            r
        }
    }
}
const PARAMS: Guid = guid(0x2f0da53a_2add_47cd_82ee_d9ec34688e75);
struct Rendering {
    gamma: f32,
    contrast: f32,
    level: f32,
    geometry: u32,
    mode: u32,
}
macro_rules! getter {
    ($name:ident,$object:ty,$field:ident,$ty:ty) => {
        unsafe extern "system" fn $name(this: This) -> $ty {
            unsafe { value::<$object>(this).$field }
        }
    };
}
getter!(gamma, Rendering, gamma, f32);
getter!(contrast, Rendering, contrast, f32);
getter!(level, Rendering, level, f32);
getter!(geometry, Rendering, geometry, u32);
getter!(mode, Rendering, mode, u32);
table!(RENDER, 8, gamma, contrast, level, geometry, mode);
pub(super) unsafe extern "system" fn custom(
    _: This,
    gamma: f32,
    contrast: f32,
    level: f32,
    geometry: u32,
    mode: u32,
    out: Out,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if !(gamma > 0.0 && gamma <= 256.0)
        || !contrast.is_finite()
        || contrast < 0.0
        || !(0.0..=1.0).contains(&level)
        || geometry > 2
        || mode > 6
    {
        return INVALID;
    }
    unsafe {
        create(
            out,
            &RENDER,
            PARAMS,
            Rendering {
                gamma,
                contrast,
                level,
                geometry,
                mode,
            },
        )
    }
}
pub(super) unsafe extern "system" fn rendering(this: This, out: Out) -> i32 {
    // Single display with grayscale coverage.
    unsafe { custom(this, 2.2, 0.0, 0.0, 0, 0, out) }
}
pub(super) unsafe extern "system" fn monitor(this: This, _: Ptr, out: Out) -> i32 {
    unsafe { rendering(this, out) }
}

const TYPOGRAPHY: Guid = guid(0x55f1112b_1dc2_4b3c_9541_f46894ed85b6);
#[repr(C)]
#[derive(Clone, Copy)]
struct Feature {
    tag: u32,
    parameter: u32,
}
const _: () = assert!(size_of::<Feature>() == 8);
type Features = Locked<Vec<Feature>>;
unsafe extern "system" fn insert(this: This, v: Feature) -> i32 {
    unsafe { value::<Features>(this) }.with(|list| {
        if list.try_reserve(1).is_err() {
            return MEMORY;
        }
        list.push(v);
        0
    })
}
unsafe extern "system" fn count(this: This) -> u32 {
    unsafe { value::<Features>(this) }.with(|list| list.len() as u32)
}
unsafe extern "system" fn feature(this: This, index: u32, out: *mut Feature) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { value::<Features>(this) }.with(|list| {
        let Some(&v) = list.get(index as usize) else {
            return INVALID;
        };
        unsafe { out.write(v) };
        0
    })
}
table!(FEATURES, 6, insert, count, feature);
pub(super) unsafe extern "system" fn typography(_: This, out: Out) -> i32 {
    unsafe { create(out, &FEATURES, TYPOGRAPHY, Features::new(Vec::new())) }
}
const FORMAT: Guid = guid(0x9c906818_31d7_4fd3_a151_7c5e225db55a);
struct Format {
    family: Vec<u16>,
    locale: Vec<u16>,
    collection: This,
    weight: u32,
    style: u32,
    stretch: u32,
    size: f32,
    options: [AtomicU32; 6],
    trimming: Locked<[u32; 3]>,
    spacing: Locked<(u32, f32, f32)>,
}
impl Drop for Format {
    fn drop(&mut self) {
        unsafe { release(self.collection) };
    }
}
macro_rules! setting {
    ($set:ident,$get:ident,$index:expr,$max:expr) => {
        unsafe extern "system" fn $set(this: This, v: u32) -> i32 {
            if v > $max {
                return INVALID;
            }
            unsafe { value::<Format>(this) }.options[$index].store(v, Ordering::Release);
            0
        }
        unsafe extern "system" fn $get(this: This) -> u32 {
            unsafe { value::<Format>(this) }.options[$index].load(Ordering::Acquire)
        }
    };
}
setting!(set_align, align, 0, 3);
setting!(set_paragraph, paragraph, 1, 2);
setting!(set_wrap, wrap, 2, 4);
setting!(set_reading, reading, 3, 3);
setting!(set_flow, flow, 4, 3);
unsafe extern "system" fn set_tab(this: This, v: f32) -> i32 {
    if !v.is_finite() || v <= 0.0 {
        return INVALID;
    }
    unsafe { value::<Format>(this) }.options[5].store(v.to_bits(), Ordering::Release);
    0
}
unsafe extern "system" fn tab(this: This) -> f32 {
    f32::from_bits(unsafe { value::<Format>(this) }.options[5].load(Ordering::Acquire))
}
unsafe extern "system" fn set_trim(this: This, v: *const [u32; 3], sign: This) -> i32 {
    if v.is_null() || unsafe { (*v)[0] } > 2 {
        return INVALID;
    }
    if !sign.is_null() {
        return UNSUPPORTED;
    }
    let v = unsafe { v.read() };
    unsafe { value::<Format>(this) }.trimming.with(|t| *t = v);
    0
}
unsafe extern "system" fn trim(this: This, v: *mut [u32; 3], sign: Out) -> i32 {
    if v.is_null() || sign.is_null() {
        return POINTER;
    }
    unsafe {
        sign.write(ptr::null_mut());
        v.write(value::<Format>(this).trimming.with(|t| *t))
    }
    0
}
unsafe extern "system" fn set_spacing(this: This, method: u32, line: f32, base: f32) -> i32 {
    if method > 2 || !line.is_finite() || !base.is_finite() || line < 0.0 {
        return INVALID;
    }
    unsafe { value::<Format>(this) }
        .spacing
        .with(|v| *v = (method, line, base));
    0
}
unsafe extern "system" fn spacing(this: This, m: *mut u32, line: *mut f32, base: *mut f32) -> i32 {
    if m.is_null() || line.is_null() || base.is_null() {
        return POINTER;
    }
    let v = unsafe { value::<Format>(this) }.spacing.with(|v| *v);
    unsafe {
        m.write(v.0);
        line.write(v.1);
        base.write(v.2)
    }
    0
}
unsafe extern "system" fn collection(this: This, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        let c = value::<Format>(this).collection;
        add(c);
        out.write(c)
    }
    0
}
unsafe extern "system" fn family_len(this: This) -> u32 {
    unsafe { value::<Format>(this).family.len() as u32 }
}
unsafe extern "system" fn family(this: This, out: *mut u16, n: u32) -> i32 {
    unsafe { copy(&value::<Format>(this).family, out, n) }
}
unsafe extern "system" fn locale_len(this: This) -> u32 {
    unsafe { value::<Format>(this).locale.len() as u32 }
}
unsafe extern "system" fn locale(this: This, out: *mut u16, n: u32) -> i32 {
    unsafe { copy(&value::<Format>(this).locale, out, n) }
}
getter!(weight, Format, weight, u32);
getter!(style, Format, style, u32);
getter!(stretch, Format, stretch, u32);
getter!(size, Format, size, f32);
table!(
    FORMATTING,
    28,
    set_align,
    set_paragraph,
    set_wrap,
    set_reading,
    set_flow,
    set_tab,
    set_trim,
    set_spacing,
    align,
    paragraph,
    wrap,
    reading,
    flow,
    tab,
    trim,
    spacing,
    collection,
    family_len,
    family,
    weight,
    style,
    stretch,
    size,
    locale_len,
    locale
);
pub(super) unsafe extern "system" fn text(
    this: This,
    name: *const u16,
    mut fonts: This,
    weight: u32,
    style: u32,
    stretch: u32,
    size: f32,
    language: *const u16,
    out: Out,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if weight > 999 || style > 2 || stretch > 9 || size <= 0.0 || !size.is_finite() {
        return INVALID;
    }
    let owned = |s: *const u16| {
        let src = unsafe { string(s, 4095) }?;
        let mut v = Vec::new();
        v.try_reserve_exact(src.len()).map_err(|_| MEMORY)?;
        v.extend_from_slice(src);
        Ok::<_, i32>(v)
    };
    let family = match owned(name) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let locale = match owned(language) {
        Ok(v) => v,
        Err(e) => return e,
    };
    if fonts.is_null() {
        let result = unsafe { fonts::collection(this, &mut fonts, 0) };
        if result < 0 {
            return result;
        }
    } else {
        if !fonts::is_collection(unsafe { *(fonts.cast::<*const Method>()) }) {
            return UNSUPPORTED;
        }
        unsafe { add(fonts) };
    }
    let v = Format {
        family,
        locale,
        weight,
        style,
        stretch,
        size,
        collection: fonts,
        options: [0, 0, 0, 0, 0, (size * 4.0).to_bits()].map(AtomicU32::new),
        trimming: Locked::new([0; 3]),
        spacing: Locked::new((0, 0.0, 0.0)),
    };
    unsafe { create(out, &FORMATTING, FORMAT, v) }
}
