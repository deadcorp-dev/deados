//! WGL_ARB_pixel_format over the same main plane as DescribePixelFormat.
//! The optional device path accelerates individual draws. The window
//! format remains a generic format without an installable client driver.
use super::{FORMATS, Handle, fail, format_descriptor, window};

// The Windows ICD reports these as NTSTATUS_FROM_WIN32.
const INVALID_DATA: u32 = 0xc007000d;
const INVALID_HANDLE: u32 = 0xc0070006;

enum Match {
    Ignore,
    Boolean,
    Minimum,
    Exact(i32, i32),
}

fn attribute(format: i32, key: i32) -> Option<(i32, Match)> {
    use Match::*;
    let p = format_descriptor(format);
    Some(match key {
        0x2000 => (FORMATS, Ignore),              // number of formats
        0x2001 | 0x2010 | 0x2011 => (1, Boolean), // window, GL, double buffered
        0x2002 | 0x2004..=0x2006 | 0x200f | 0x2012 => (0, Boolean),
        0x2003 => (0x2025, Exact(0x2025, 0x2027)), // NO_ACCELERATION
        0x2007 => (0x2029, Exact(0x2028, 0x202a)), // SWAP_COPY
        0x2008 | 0x2009 => (0, Minimum),
        0x200a | 0x2037..=0x203b => (0, Ignore), // no transparency
        // The main plane always shares with itself. No overlays or
        // underlays constrain the chooser's sharing criteria.
        0x200c..=0x200e => (1, Ignore),
        0x2013 => (0x202b, Exact(0x202b, 0x202c)), // TYPE_RGBA
        0x2014 => (p.color_bits.into(), Minimum),
        0x2015 => (p.red_bits.into(), Minimum),
        0x2016 => (p.red_shift.into(), Ignore),
        0x2017 => (p.green_bits.into(), Minimum),
        0x2018 => (p.green_shift.into(), Ignore),
        0x2019 => (p.blue_bits.into(), Minimum),
        0x201a => (p.blue_shift.into(), Ignore),
        0x201b => (p.alpha_bits.into(), Minimum),
        0x201c => (p.alpha_shift.into(), Ignore),
        0x201d => (p.accum_bits.into(), Minimum),
        0x201e => (p.accum_red.into(), Minimum),
        0x201f => (p.accum_green.into(), Minimum),
        0x2020 => (p.accum_blue.into(), Minimum),
        0x2021 => (p.accum_alpha.into(), Minimum),
        0x2022 => (p.depth_bits.into(), Minimum),
        0x2023 => (p.stencil_bits.into(), Minimum),
        0x2024 => (p.aux_buffers.into(), Minimum),
        _ => return None,
    })
}

unsafe fn query<T>(
    dc: Handle,
    format: i32,
    layer: i32,
    count: u32,
    keys: *const i32,
    out: *mut T,
    convert: impl Fn(i32) -> T,
) -> i32 {
    if window(dc) == 0 {
        return fail(INVALID_HANDLE);
    }
    if count != 0 && (keys.is_null() || out.is_null()) {
        return fail(INVALID_DATA);
    }
    for i in 0..count as usize {
        // SAFETY: the two WGL arrays each contain count elements.
        let key = unsafe { keys.add(i).read_unaligned() };
        let Some((value, _)) = attribute(format, key) else {
            return fail(INVALID_DATA);
        };
        // The count query ignores both indices. Device-wide attributes
        // also ignore the plane index.
        if key != 0x2000 && !(1..=FORMATS).contains(&format)
            || layer != 0 && !matches!(key, 0x2000..=0x2002 | 0x2004..=0x2009)
        {
            return fail(INVALID_DATA);
        }
        unsafe { out.add(i).write_unaligned(convert(value)) };
    }
    1
}

unsafe extern "system" fn integers(
    dc: Handle,
    format: i32,
    layer: i32,
    count: u32,
    keys: *const i32,
    out: *mut i32,
) -> i32 {
    unsafe { query(dc, format, layer, count, keys, out, |v| v) }
}

unsafe extern "system" fn floats(
    dc: Handle,
    format: i32,
    layer: i32,
    count: u32,
    keys: *const i32,
    out: *mut f32,
) -> i32 {
    unsafe { query(dc, format, layer, count, keys, out, |v| v as f32) }
}

unsafe fn filter<T: Copy + Into<f64>>(
    format: i32,
    mut attrs: *const T,
    missed: &mut u64,
) -> Result<(), u32> {
    if attrs.is_null() {
        return Ok(());
    }
    loop {
        // SAFETY: each list consists of key/value pairs and one zero key.
        let token = unsafe { attrs.read_unaligned() }.into();
        if token == 0. {
            return Ok(());
        }
        let key = token as i32;
        if f64::from(key) != token {
            return Err(INVALID_DATA);
        }
        let (actual, rule) = attribute(format, key).ok_or(INVALID_DATA)?;
        let value = unsafe { attrs.add(1).read_unaligned() }.into();
        let matched = match rule {
            Match::Ignore => true,
            Match::Boolean => (actual != 0) == (value != 0.),
            Match::Minimum => value >= 0. && value <= f64::from(actual),
            Match::Exact(low, high) => {
                if !(low..=high).contains(&(value as i32)) || value != f64::from(value as i32) {
                    return Err(INVALID_DATA);
                }
                value == f64::from(actual)
            }
        };
        // All supported keys lie in 0x2000..=0x203b. The last occurrence
        // wins, including repeats across the integer and floating lists.
        let bit = 1u64 << (key - 0x2000);
        if matched {
            *missed &= !bit;
        } else {
            *missed |= bit;
        }
        attrs = unsafe { attrs.add(2) };
    }
}

unsafe extern "system" fn choose(
    dc: Handle,
    int_attrs: *const i32,
    float_attrs: *const f32,
    capacity: u32,
    formats: *mut i32,
    count: *mut u32,
) -> i32 {
    if window(dc) == 0 {
        return fail(INVALID_HANDLE);
    }
    if count.is_null() || (capacity != 0 && formats.is_null()) {
        return fail(INVALID_DATA);
    }
    let mut found = 0u32;
    for format in 1..=FORMATS {
        let mut missed = 0;
        if let Err(e) = unsafe { filter(format, int_attrs, &mut missed) }
            .and_then(|_| unsafe { filter(format, float_attrs, &mut missed) })
        {
            return fail(e);
        }
        if missed == 0 && found < capacity {
            // SAFETY: the caller provides capacity output slots.
            unsafe { formats.add(found as usize).write_unaligned(format) };
            found += 1;
        }
    }
    unsafe { count.write_unaligned(found) };
    1
}

pub(super) fn address(key: &[u8]) -> Option<usize> {
    Some(match key {
        b"wglGetPixelFormatAttribivARB" => integers as *const () as usize,
        b"wglGetPixelFormatAttribfvARB" => floats as *const () as usize,
        b"wglChoosePixelFormatARB" => choose as *const () as usize,
        _ => return None,
    })
}
