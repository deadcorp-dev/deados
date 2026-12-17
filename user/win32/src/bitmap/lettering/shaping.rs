//! Basic left-to-right runs. Complex scripts require shaping and bidi support.
use super::glyphs::GetGlyphIndicesW;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Analysis {
    flags: u16,
    state: u16,
}
#[repr(C)]
pub struct Item {
    start: i32,
    analysis: Analysis,
}
const _: () = {
    assert!(size_of::<Item>() == 8 && core::mem::offset_of!(Item, analysis) == 4);
    assert!(size_of::<Analysis>() == 4);
};
const INVALID: u32 = 0x80070057;
const MEMORY: u32 = 0x8007000e;
const UNSUPPORTED: u32 = 0x80004001;
unsafe fn basic(text: *const u16, n: i32) -> bool {
    (0..n as usize).all(|i| matches!(unsafe { text.add(i).read() }, 32..=126))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ScriptItemize(
    text: *const u16,
    n: i32,
    cap: i32,
    control: *const u32,
    state: *const u16,
    items: *mut Item,
    count: *mut i32,
) -> u32 {
    if text.is_null() || n <= 0 || cap < 2 || items.is_null() {
        return INVALID;
    }
    unsafe {
        if control.as_ref().is_some_and(|&v| v != 0)
            || state.as_ref().is_some_and(|&v| v != 0)
            || !basic(text, n)
        {
            return UNSUPPORTED;
        }
        items.write(Item {
            start: 0,
            analysis: Analysis::default(),
        });
        items.add(1).write(Item {
            start: n,
            analysis: Analysis::default(),
        });
        if !count.is_null() {
            count.write(1)
        }
    }
    0
}
// A cache holds the realized glyphs of printable ASCII for one selected font.
// A null DC can reuse the same cache until ScriptFreeCache.
const NO_GLYPH_INDEX: u16 = 0x8000;
pub struct Cache {
    indices: [u16; 95],
    character_codes: bool,
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ScriptShape(
    dc: usize,
    cache: *mut *mut Cache,
    text: *const u16,
    n: i32,
    capacity: i32,
    analysis: *mut Analysis,
    glyphs: *mut u16,
    clusters: *mut u16,
    attrs: *mut u16,
    count: *mut i32,
) -> u32 {
    if cache.is_null()
        || text.is_null()
        || !(1..=65535).contains(&n)
        || analysis.is_null()
        || glyphs.is_null()
        || clusters.is_null()
        || attrs.is_null()
        || count.is_null()
    {
        return INVALID;
    }
    if capacity < n {
        return MEMORY;
    }
    unsafe {
        if (*analysis).flags & !NO_GLYPH_INDEX != 0 || (*analysis).state != 0 || !basic(text, n) {
            return UNSUPPORTED;
        }
        if (*cache).is_null() {
            if dc == 0 {
                return 0x8000000a;
            }
            let chars: [u16; 95] = core::array::from_fn(|i| 32 + i as u16);
            let mut indices = [0u16; 95];
            let Some(font) = super::details(dc, 0) else {
                return 0x80004005;
            };
            let character_codes = font.bitmap != 0;
            if !character_codes
                && GetGlyphIndicesW(dc, chars.as_ptr(), 95, indices.as_mut_ptr(), 0) != 95
            {
                return 0x80004005;
            }
            *cache = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(Cache {
                indices,
                character_codes,
            }));
        }
        let font = &**cache;
        if font.character_codes {
            (*analysis).flags |= NO_GLYPH_INDEX;
        }
        let plain = (*analysis).flags & NO_GLYPH_INDEX != 0;
        for i in 0..n as usize {
            let c = text.add(i).read();
            glyphs.add(i).write(if plain {
                c
            } else {
                font.indices[c as usize - 32]
            });
            clusters.add(i).write(i as u16);
            attrs.add(i).write(0x10 | if c == 32 { 4 } else { 2 });
        }
        count.write(n)
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ScriptFreeCache(cache: *mut *mut Cache) -> u32 {
    if cache.is_null() {
        return INVALID;
    }
    let old = unsafe { cache.replace(core::ptr::null_mut()) };
    if !old.is_null() {
        unsafe { drop(alloc::boxed::Box::from_raw(old)) }
    }
    0
}
