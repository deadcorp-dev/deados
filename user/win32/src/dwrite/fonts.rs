//! The installed outline catalog is immutable for a desktop session.
//! Families preserve catalog order. Matching ranks the available regular
//! and bold outlines by weight and does not synthesize missing faces.
use super::*;
use deados_abi as abi;
use deados_truetype::Face;
const COLLECTION: Guid = guid(0xa84cee02_3eea_4eee_a827_87c1a02a0fcc);
pub(super) const FAMILY: Guid = guid(0xda20d8ef_812a_4c43_9802_62ec4abd7add);
pub(super) const LIST: Guid = guid(0x1a0d8438_1d97_4ec1_aef9_a2fb86ed6acb);
const STRINGS: Guid = guid(0x08256209_099a_4b34_b86d_c22b110e7771);
const FONT: Guid = guid(0xacd16696_8c14_4f5d_877e_fe3fc1d32737);
const FACE: Guid = guid(0x5f49804d_7024_4d43_bfa9_d25984f53849);
const LOCALE: [u16; 5] = crate::wide("en-us");
fn equal(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(&x, &y)| {
            x == y || x < 128 && y < 128 && (x as u8).eq_ignore_ascii_case(&(y as u8))
        })
}
fn name(s: &[u16]) -> &[u16] {
    &s[..s.iter().position(|v| *v == 0).unwrap_or(s.len())]
}
unsafe fn found(index: *mut u32, exists: *mut i32, item: Option<usize>) -> i32 {
    if index.is_null() || exists.is_null() {
        return POINTER;
    }
    unsafe {
        index.write(item.map_or(u32::MAX, |i| i as u32));
        exists.write(item.is_some() as i32)
    }
    0
}
unsafe extern "system" fn one(_: This) -> u32 {
    1
}
unsafe extern "system" fn zero(_: This) -> u32 {
    0
}
unsafe extern "system" fn find_locale(
    _: This,
    locale: *const u16,
    index: *mut u32,
    exists: *mut i32,
) -> i32 {
    let Ok(s) = (unsafe { string(locale, 255) }) else {
        return INVALID;
    };
    unsafe { found(index, exists, equal(&LOCALE, s).then_some(0)) }
}
unsafe extern "system" fn length<const LANG: bool>(this: This, index: u32, out: *mut u32) -> i32 {
    if index != 0 || out.is_null() {
        return INVALID;
    }
    let s = if LANG {
        &LOCALE[..]
    } else {
        unsafe { value::<Vec<u16>>(this) }.as_slice()
    };
    unsafe { out.write(s.len() as u32) }
    0
}
unsafe extern "system" fn get<const LANG: bool>(
    this: This,
    index: u32,
    out: *mut u16,
    n: u32,
) -> i32 {
    if index != 0 {
        return INVALID;
    }
    let s = if LANG {
        &LOCALE[..]
    } else {
        unsafe { value::<Vec<u16>>(this) }.as_slice()
    };
    unsafe { copy(s, out, n) }
}
table!(
    LOCAL,
    9,
    one,
    find_locale,
    length::<true>,
    get::<true>,
    length::<false>,
    get::<false>
);
unsafe fn localized(out: Out, text: impl Iterator<Item = u16>) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    let mut s = Vec::new();
    for unit in text {
        if s.try_reserve(1).is_err() {
            return MEMORY;
        }
        s.push(unit)
    }
    unsafe { create(out, &LOCAL, STRINGS, s) }
}

#[derive(Default, Clone, Copy)]
struct Entry {
    index: u32,
    weight: u32,
}
#[derive(Default, Clone, Copy)]
struct Family {
    name: [u16; 32],
    entries: [Entry; 7],
    len: usize,
}
#[derive(Default)]
struct Catalog {
    families: [Family; 7],
    len: usize,
}
pub(super) unsafe extern "system" fn collection(_: This, out: Out, _: i32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    let mut catalog = Catalog::default();
    for index in 0..7 {
        let mut info = abi::FontDetails::default();
        if crate::native(abi::FONT_DETAILS, 0, index + 1, (&raw mut info) as u64) != 1
            || info.bitmap != 0
        {
            continue;
        }
        let at = catalog.families[..catalog.len]
            .iter()
            .position(|f| f.name == info.name)
            .unwrap_or(catalog.len);
        if at == catalog.len {
            catalog.len += 1
        }
        let f = &mut catalog.families[at];
        f.name = info.name;
        f.entries[f.len] = Entry {
            index: index as u32,
            weight: info.weight as u32,
        };
        f.len += 1;
    }
    if catalog.len == 0 {
        return FAIL;
    }
    unsafe { create(out, &COLLECTION_TABLE, COLLECTION, catalog) }
}
unsafe extern "system" fn count(this: This) -> u32 {
    unsafe { value::<Catalog>(this).len as u32 }
}
unsafe extern "system" fn family(this: This, index: u32, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    let cat = unsafe { value::<Catalog>(this) };
    if index as usize >= cat.len {
        return INVALID;
    }
    unsafe { create(out, &FAMILY_TABLE, FAMILY, cat.families[index as usize]) }
}
unsafe extern "system" fn find(
    this: This,
    text: *const u16,
    index: *mut u32,
    exists: *mut i32,
) -> i32 {
    let Ok(s) = (unsafe { string(text, 4095) }) else {
        return INVALID;
    };
    let c = unsafe { value::<Catalog>(this) };
    let item = c.families[..c.len]
        .iter()
        .position(|f| equal(s, name(&f.name)));
    unsafe { found(index, exists, item) }
}
unsafe extern "system" fn from_face(_: This, face: This, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(ptr::null_mut());
        if face.is_null() || *face.cast::<*const Method>() != FACE_TABLE.as_ptr() {
            return INVALID;
        }
        let font = value::<FontFace>(face).0;
        add(font);
        out.write(font)
    }
    0
}
table!(COLLECTION_TABLE, 7, count, family, find, from_face);
pub(super) fn is_collection(methods: *const Method) -> bool {
    methods == COLLECTION_TABLE.as_ptr()
}

unsafe extern "system" fn parent(this: This, out: Out) -> i32 {
    unsafe { collection(this, out, 0) }
}
unsafe extern "system" fn fonts(this: This) -> u32 {
    unsafe { value::<Family>(this).len as u32 }
}
unsafe extern "system" fn font(this: This, index: u32, out: Out) -> i32 {
    let f = unsafe { value::<Family>(this) };
    unsafe { load(f, index as usize, out) }
}
unsafe extern "system" fn names(this: This, out: Out) -> i32 {
    unsafe { localized(out, name(&value::<Family>(this).name).iter().copied()) }
}
unsafe extern "system" fn matching<const FIRST: bool>(
    this: This,
    weight: u32,
    stretch: u32,
    style: u32,
    out: Out,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if weight > 999 || stretch > 9 || style > 2 {
        return INVALID;
    }
    let mut f = unsafe { *value::<Family>(this) };
    f.entries[..f.len].sort_unstable_by_key(|e| e.weight.abs_diff(weight));
    if FIRST {
        unsafe { load(&f, 0, out) }
    } else {
        unsafe { create(out, &FAMILY_TABLE, FAMILY, f) }
    }
}
table!(
    FAMILY_TABLE,
    9,
    parent,
    fonts,
    font,
    names,
    matching::<true>,
    matching::<false>
);

struct Font {
    family: Family,
    entry: Entry,
    bytes: Vec<u8>,
}
impl Font {
    fn face(&self) -> Face<'_> {
        Face::parse(&self.bytes).expect("validated immutable outline")
    }
}
pub(super) fn outline_bytes(index: u32) -> Result<Vec<u8>, i32> {
    if index >= 7 {
        return Err(INVALID);
    }
    let len = crate::native(abi::FONT_SOURCE, index.into(), 0, 0);
    if !(1..=16 * 1024 * 1024).contains(&len) {
        return Err(FAIL);
    }
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(len as usize).is_err() {
        return Err(MEMORY);
    }
    bytes.resize(len as usize, 0u8);
    if crate::native(
        abi::FONT_SOURCE,
        index.into(),
        bytes.as_mut_ptr() as u64,
        len,
    ) != len
        || Face::parse(&bytes).is_err()
    {
        return Err(FAIL);
    }
    Ok(bytes)
}
unsafe fn load(f: &Family, index: usize, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if index >= f.len {
        return INVALID;
    }
    let entry = f.entries[index];
    let bytes = match outline_bytes(entry.index) {
        Ok(bytes) => bytes,
        Err(hr) => return hr,
    };
    unsafe {
        create(
            out,
            &FONT_TABLE,
            FONT,
            Font {
                family: *f,
                entry,
                bytes,
            },
        )
    }
}
unsafe extern "system" fn font_family(this: This, out: Out) -> i32 {
    unsafe { create(out, &FAMILY_TABLE, FAMILY, value::<Font>(this).family) }
}
unsafe extern "system" fn weight(this: This) -> u32 {
    unsafe { value::<Font>(this).entry.weight }
}
unsafe extern "system" fn stretch(_: This) -> u32 {
    5
}
unsafe extern "system" fn face_names(this: This, out: Out) -> i32 {
    let f = unsafe { value::<Font>(this) }.face();
    match f.subfamily_name() {
        Some(s) => unsafe { localized(out, s.units()) },
        None => FAIL,
    }
}
unsafe extern "system" fn info(this: This, id: u32, out: Out, exists: *mut i32) -> i32 {
    if out.is_null() || exists.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(ptr::null_mut());
        exists.write(0)
    }
    let face = unsafe { value::<Font>(this) }.face();
    let item = match id {
        11 => face.family_name(),
        12 => face.subfamily_name(),
        _ => None,
    };
    if let Some(s) = item {
        let hr = unsafe { localized(out, s.units()) };
        if hr == 0 {
            unsafe { exists.write(1) }
        }
        hr
    } else {
        0
    }
}
unsafe extern "system" fn has(this: This, ch: u32, out: *mut i32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    let glyph = unsafe { value::<Font>(this) }.face().glyph_index(ch);
    unsafe { out.write(i32::from(glyph != 0)) }
    0
}
struct FontFace(This);
impl Drop for FontFace {
    fn drop(&mut self) {
        unsafe { release(self.0) };
    }
}
unsafe extern "system" fn create_face(this: This, out: Out) -> i32 {
    unsafe {
        add(this);
        create(out, &FACE_TABLE, FACE, FontFace(this))
    }
}
table!(
    FONT_TABLE,
    14,
    font_family,
    weight,
    stretch,
    zero,
    zero,
    face_names,
    info,
    zero,
    metrics::<false>,
    has,
    create_face
);

unsafe fn source<'a>(this: This) -> Face<'a> {
    unsafe { value::<Font>(value::<FontFace>(this).0).face() }
}
pub(super) unsafe fn installed<'a>(this: This) -> Result<Face<'a>, i32> {
    if this.is_null() {
        return Err(INVALID);
    }
    if unsafe { *this.cast::<*const Method>() } != FACE_TABLE.as_ptr() {
        return Err(UNSUPPORTED);
    }
    Ok(unsafe { source(this) })
}
fn dimensions(face: Face<'_>) -> [u16; 10] {
    let m = face.metrics();
    let os = face.table(b"OS/2").ok().flatten().unwrap_or(&[]);
    let height = |at: usize, ch: u32| {
        if os.len() >= at + 2 && u16::from_be_bytes([os[0], os[1]]) >= 2 {
            let n = i16::from_be_bytes([os[at], os[at + 1]]);
            if n > 0 {
                return n as u16;
            }
        }
        face.design_bounds(face.glyph_index(ch))
            .map_or(0, |b| b[3].max(0) as u16)
    };
    let gap = i32::from(m.ascender) - i32::from(m.descender) + i32::from(m.line_gap)
        - i32::from(m.win_ascent)
        - i32::from(m.win_descent);
    [
        m.units_per_em,
        m.win_ascent,
        m.win_descent,
        gap.clamp(0, 32767) as u16,
        height(88, 72),
        height(86, 120),
        m.underline_position as u16,
        m.underline_thickness.max(0) as u16,
        m.strikeout_position as u16,
        m.strikeout_size.max(0) as u16,
    ]
}
unsafe extern "system" fn metrics<const FROM_FACE: bool>(this: This, out: *mut [u16; 10]) {
    if !out.is_null() {
        let f = if FROM_FACE {
            unsafe { source(this) }
        } else {
            unsafe { value::<Font>(this) }.face()
        };
        unsafe { out.write(dimensions(f)) }
    }
}
unsafe extern "system" fn files(this: This, n: *mut u32, items: Out) -> i32 {
    if n.is_null() {
        return POINTER;
    }
    if items.is_null() {
        unsafe { n.write(1) }
        return 0;
    }
    if unsafe { n.read() } == 0 {
        return SHORT;
    }
    let font = unsafe { value::<Font>(value::<FontFace>(this).0) };
    unsafe {
        n.write(1);
        files::reference(items, font.entry.index)
    }
}
unsafe extern "system" fn glyph_count(this: This) -> u16 {
    unsafe { source(this) }.glyph_count()
}
unsafe extern "system" fn glyphs(this: This, chars: *const u32, n: u32, out: *mut u16) -> i32 {
    if n != 0 && (chars.is_null() || out.is_null()) {
        return INVALID;
    }
    let face = unsafe { source(this) };
    for i in 0..n as usize {
        unsafe { out.add(i).write(face.glyph_index(chars.add(i).read())) }
    }
    0
}
const _: () = {
    assert!(size_of::<[u16; 10]>() == 20);
    assert!(size_of::<[i32; 7]>() == 28);
};
unsafe extern "system" fn design(
    this: This,
    ids: *const u16,
    n: u32,
    out: *mut [i32; 7],
    sideways: i32,
) -> i32 {
    if sideways != 0 {
        return UNSUPPORTED;
    }
    if n != 0 && (ids.is_null() || out.is_null()) {
        return INVALID;
    }
    let face = unsafe { source(this) };
    let m = face.metrics();
    for i in 0..n as usize {
        let id = unsafe { ids.add(i).read() };
        let Ok(bounds) = face.design_bounds(id) else {
            return INVALID;
        };
        let [xmin, ymin, xmax, ymax] = bounds.map(i32::from);
        let width = i32::from(face.advance(id));
        let left = i32::from(face.left_bearing(id));
        let up = i32::from(m.win_ascent);
        let down = i32::from(m.win_descent);
        unsafe {
            out.add(i).write([
                left,
                width,
                width - left - (xmax - xmin),
                up - ymax,
                up + down,
                down + ymin,
                up,
            ])
        }
    }
    0
}
unsafe extern "system" fn font_table(
    this: This,
    tag: u32,
    data: *mut *const u8,
    size: *mut u32,
    context: Out,
    exists: *mut i32,
) -> i32 {
    if data.is_null() || size.is_null() || context.is_null() || exists.is_null() {
        return POINTER;
    }
    unsafe {
        data.write(ptr::null());
        size.write(0);
        context.write(ptr::null_mut());
        exists.write(0)
    }
    match unsafe { source(this) }.table(&tag.to_le_bytes()) {
        Ok(Some(bytes)) => unsafe {
            add(this);
            context.write(this);
            data.write(bytes.as_ptr());
            size.write(bytes.len() as u32);
            exists.write(1);
        },
        Ok(None) => {}
        Err(_) => return FAIL,
    }
    0
}
unsafe extern "system" fn release_table(this: This, context: This) {
    if this == context {
        unsafe { release(this) };
    }
}
unsafe extern "system" fn outline(
    _: This,
    _: f32,
    _: Ptr,
    _: Ptr,
    _: Ptr,
    _: u32,
    _: i32,
    _: i32,
    _: Ptr,
) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn recommended(
    _: This,
    em: f32,
    dpi: f32,
    measure: u32,
    params: This,
    out: *mut u32,
) -> i32 {
    if out.is_null()
        || params.is_null()
        || em <= 0.0
        || dpi <= 0.0
        || !(em * dpi).is_finite()
        || measure > 2
    {
        return INVALID;
    }
    let mode = {
        // IDWriteRenderingParams::GetRenderingMode, including caller implementations.
        let table = unsafe { params.cast::<*const Method>().read() };
        let get: unsafe extern "system" fn(This) -> u32 =
            unsafe { core::mem::transmute((*table.add(7)).0) };
        unsafe { get(params) }
    };
    let choice = if mode != 0 {
        mode
    } else {
        // Natural, GDI classic and GDI natural measuring, respectively.
        [4, 2, 3][measure as usize]
    };
    unsafe { out.write(choice) }
    0
}

pub(super) fn nearest(n: f32) -> i32 {
    (n + if n < 0.0 { -0.5 } else { 0.5 }) as i32
}

// GDI rounds advances in device pixels. Return the corresponding design
// units so the caller can apply its own em scale. Translation has no effect.
unsafe fn scale(em: f32, dpi: f32, transform: *const [f32; 6], units: u16) -> Result<f32, i32> {
    if em <= 0.0 || dpi <= 0.0 || !(em * dpi).is_finite() {
        return Err(INVALID);
    }
    let mut px = em * dpi;
    if !transform.is_null() {
        let [xx, xy, yx, yy, dx, dy] = unsafe { *transform };
        if ![xx, xy, yx, yy, dx, dy].into_iter().all(f32::is_finite) {
            return Err(INVALID);
        }
        if xy != 0.0 || yx != 0.0 || xx != yy || xx <= 0.0 {
            return Err(UNSUPPORTED);
        }
        px *= xx;
    }
    if !(0.5..=1024.0).contains(&px) {
        return Err(UNSUPPORTED);
    }
    Ok(px / f32::from(units))
}

fn snap(v: i32, factor: f32) -> i32 {
    nearest(nearest(v as f32 * factor) as f32 / factor)
}

unsafe extern "system" fn compatible(
    this: This,
    em: f32,
    dpi: f32,
    transform: *const [f32; 6],
    out: *mut [u16; 10],
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    let mut m = dimensions(unsafe { source(this) });
    let factor = match unsafe { scale(em, dpi, transform, m[0]) } {
        Ok(k) => k,
        Err(hr) => return hr,
    };
    for (i, v) in m.iter_mut().enumerate().skip(1) {
        if matches!(i, 3 | 6 | 8) {
            *v = snap(i32::from(*v as i16), factor).clamp(-32768, 32767) as u16;
        } else {
            *v = snap(i32::from(*v), factor).clamp(0, 65535) as u16;
        }
    }
    unsafe { out.write(m) }
    0
}
unsafe extern "system" fn compatible_glyphs(
    this: This,
    em: f32,
    dpi: f32,
    transform: *const [f32; 6],
    _natural: i32,
    ids: *const u16,
    n: u32,
    out: *mut [i32; 7],
    sideways: i32,
) -> i32 {
    let units = unsafe { source(this) }.metrics().units_per_em;
    let factor = match unsafe { scale(em, dpi, transform, units) } {
        Ok(k) => k,
        Err(hr) => return hr,
    };
    let hr = unsafe { design(this, ids, n, out, sideways) };
    if hr != 0 {
        return hr;
    }
    for i in 0..n as usize {
        let cell = unsafe { &mut *out.add(i) };
        *cell = cell.map(|v| snap(v, factor));
    }
    0
}
table!(
    FACE_TABLE,
    18,
    one,
    files,
    zero,
    zero,
    zero,
    metrics::<true>,
    glyph_count,
    design,
    glyphs,
    font_table,
    release_table,
    outline,
    recommended,
    compatible,
    compatible_glyphs
);
