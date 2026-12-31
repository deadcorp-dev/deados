//! The installed outline catalog is immutable for a desktop session.
//! Families preserve catalog order. Matching ranks the available regular
//! and bold outlines by weight and does not synthesize missing faces.
use super::*;
mod details;
pub(super) mod fallback;
mod reference;
use deados_abi as abi;
use deados_truetype::Face;
pub(super) use reference::create_reference;
pub(super) const COLLECTION1: Guid = guid(0x53585141_d9f8_4095_8321_d73cf6bd116c);
pub(super) const FAMILY1: Guid = guid(0xda20d8ef_812a_4c43_9802_62ec4abd7adf);
pub(super) const COLLECTION: Guid = guid(0xa84cee02_3eea_4eee_a827_87c1a02a0fcc);
pub(super) const FAMILY: Guid = guid(0xda20d8ef_812a_4c43_9802_62ec4abd7add);
pub(super) const LIST: Guid = guid(0x1a0d8438_1d97_4ec1_aef9_a2fb86ed6acb);
const STRINGS: Guid = guid(0x08256209_099a_4b34_b86d_c22b110e7771);
const FONT: Guid = guid(0xacd16696_8c14_4f5d_877e_fe3fc1d32737);
pub(super) const FACE: Guid = guid(0x5f49804d_7024_4d43_bfa9_d25984f53849);
pub(super) const FACE1: Guid = guid(0xa71efdb4_9fdb_4838_ad90_cfc3be8c3daf);
pub(super) const FACE2: Guid = guid(0xd8b768ff_64bc_4e66_982b_ec8e87f693f7);
pub(super) const FACE3: Guid = guid(0xd37d7598_09be_4222_a236_2081341cc1f2);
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
    sources: Vec<custom::Source>,
    // At most seven installed outlines and one generic system family.
    families: [Family; 8],
    len: usize,
}
// A family retains its originating collection. Custom files can therefore
// outlive the caller's collection, enumerator and loader registrations.
struct Group {
    owner: custom::Ref,
    family: Family,
}
impl Catalog {
    fn insert(&mut self, name: [u16; 32], entry: Entry) {
        let at = self.families[..self.len]
            .iter()
            .position(|f| f.name == name)
            .unwrap_or(self.len);
        if at == self.len {
            self.len += 1;
        }
        let f = &mut self.families[at];
        f.name = name;
        f.entries[f.len] = entry;
        f.len += 1;
    }
}
pub(super) unsafe fn custom_collection(sources: Vec<custom::Source>, out: Out) -> i32 {
    let mut catalog = Catalog::default();
    for (index, source) in sources.iter().enumerate() {
        let face = Face::parse(&source.bytes).expect("validated custom outline");
        let Some(family) = face.family_name() else {
            return UNSUPPORTED;
        };
        let mut name = [0u16; 32];
        for (i, c) in family.units().enumerate() {
            let Some(unit) = name.get_mut(i) else {
                return UNSUPPORTED;
            };
            *unit = c;
        }
        catalog.insert(
            name,
            Entry {
                index: index as u32,
                weight: face.metrics().weight as u32,
            },
        );
    }
    catalog.sources = sources;
    unsafe { create(out, &COLLECTION_TABLE, COLLECTION, catalog) }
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
        catalog.insert(
            info.name,
            Entry {
                index: index as u32,
                weight: info.weight as u32,
            },
        );
    }
    if catalog.len == 0 {
        return FAIL;
    }
    // Expose an enumerable sans-serif family backed by the same installed
    // outlines. Keep file keys and the fonts' own OpenType names intact.
    if let Some(mut sans) = catalog.families[..catalog.len]
        .iter()
        .find(|f| name(&f.name) == crate::wide::<7>("Selawik"))
        .copied()
    {
        sans.name = [0; 32];
        sans.name[..4].copy_from_slice(&crate::wide::<4>("Sans"));
        catalog.families[catalog.len] = sans;
        catalog.len += 1;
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
    unsafe {
        create(
            out,
            &FAMILY_TABLE,
            FAMILY,
            Group {
                owner: custom::Ref::retain(this),
                family: cat.families[index as usize],
            },
        )
    }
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
unsafe extern "system" fn from_face(this: This, face: This, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(ptr::null_mut());
        if face.is_null() || *face.cast::<*const Method>() != FACE_TABLE.as_ptr() {
            return INVALID;
        }
        let FontFace::Catalog(reference) = value::<FontFace>(face) else {
            return INVALID;
        };
        let font = reference.ptr();
        let owner = value::<Group>(value::<Font>(font).family.ptr()).owner.ptr();
        if owner != this
            && (!value::<Catalog>(owner).sources.is_empty()
                || !value::<Catalog>(this).sources.is_empty())
        {
            return INVALID;
        }
        add(font);
        out.write(font)
    }
    0
}
pub(super) unsafe extern "system" fn collection1(this: This, _: i32, out: Out, check: i32) -> i32 {
    // All installed faces are local. There is no downloadable font catalog.
    unsafe { collection(this, out, check) }
}
pub(super) unsafe extern "system" fn font_set(_: This, out: Out) -> i32 {
    if !out.is_null() {
        unsafe { out.write(ptr::null_mut()) };
    }
    UNSUPPORTED
}
table!(
    COLLECTION_TABLE,
    9,
    count,
    family,
    find,
    from_face,
    font_set,
    family
);
pub(super) fn is_collection(methods: *const Method) -> bool {
    methods == COLLECTION_TABLE.as_ptr()
}

unsafe extern "system" fn parent(this: This, out: Out) -> i32 {
    unsafe { value::<Group>(this).owner.copy_to(out) }
}
unsafe extern "system" fn fonts(this: This) -> u32 {
    unsafe { value::<Group>(this).family.len as u32 }
}
unsafe extern "system" fn font(this: This, index: u32, out: Out) -> i32 {
    unsafe { load(this, index as usize, out) }
}
unsafe extern "system" fn names(this: This, out: Out) -> i32 {
    unsafe { localized(out, name(&value::<Group>(this).family.name).iter().copied()) }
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
    let group = unsafe { value::<Group>(this) };
    let mut f = group.family;
    f.entries[..f.len].sort_unstable_by_key(|e| e.weight.abs_diff(weight));
    if FIRST {
        let index = group.family.entries[..f.len]
            .iter()
            .position(|e| e.index == f.entries[0].index)
            .unwrap();
        unsafe { load(this, index, out) }
    } else {
        unsafe {
            create(
                out,
                &FAMILY_TABLE,
                FAMILY,
                Group {
                    owner: custom::Ref::retain(group.owner.ptr()),
                    family: f,
                },
            )
        }
    }
}
unsafe extern "system" fn locality(this: This, index: u32) -> u32 {
    if index < unsafe { fonts(this) } { 2 } else { 0 }
}
unavailable!(font3, u32);
unavailable!(face_reference, u32);
table!(
    FAMILY_TABLE,
    12,
    parent,
    fonts,
    font,
    names,
    matching::<true>,
    matching::<false>,
    locality,
    font3,
    face_reference,
);

struct Font {
    family: custom::Ref,
    entry: Entry,
    bytes: Vec<u8>,
}
impl Font {
    fn custom(&self) -> Option<&custom::Source> {
        let group = unsafe { value::<Group>(self.family.ptr()) };
        let catalog = unsafe { value::<Catalog>(group.owner.ptr()) };
        catalog.sources.get(self.entry.index as usize)
    }
    fn face(&self) -> Face<'_> {
        let bytes = self.custom().map_or(&self.bytes, |src| &src.bytes);
        Face::parse(bytes).expect("validated immutable outline")
    }
}
pub(crate) fn outline_bytes(index: u32) -> Result<Vec<u8>, i32> {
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
unsafe fn load(this: This, index: usize, out: Out) -> i32 {
    let group = unsafe { value::<Group>(this) };
    let f = &group.family;
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if index >= f.len {
        return INVALID;
    }
    let entry = f.entries[index];
    let bytes = if unsafe { value::<Catalog>(group.owner.ptr()) }
        .sources
        .is_empty()
    {
        match outline_bytes(entry.index) {
            Ok(bytes) => bytes,
            Err(hr) => return hr,
        }
    } else {
        Vec::new()
    };
    unsafe {
        create(
            out,
            &FONT_TABLE,
            FONT,
            Font {
                family: custom::Ref::retain(this),
                entry,
                bytes,
            },
        )
    }
}
unsafe extern "system" fn font_family(this: This, out: Out) -> i32 {
    unsafe { value::<Font>(this).family.copy_to(out) }
}
unsafe extern "system" fn weight(this: This) -> u32 {
    unsafe { value::<Font>(this).entry.weight }
}
unsafe extern "system" fn style(this: This) -> u32 {
    details::slope(unsafe { value::<Font>(this) }.face())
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
    unsafe { details::informational(value::<Font>(this).face(), id, out, exists) }
}
unsafe extern "system" fn has(this: This, ch: u32, out: *mut i32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    let glyph = unsafe { value::<Font>(this) }.face().glyph_index(ch);
    unsafe { out.write(i32::from(glyph != 0)) }
    0
}
enum FontFace {
    Catalog(custom::Ref),
    File(custom::Source),
}

// A file may come from an application loader. Use the public file and
// stream interfaces, retaining the file for GetFiles and snapshotting
// the validated outline before the loader releases its fragment.
pub(super) unsafe extern "system" fn file_face(
    _: This,
    kind: u32,
    count: u32,
    files: *const This,
    index: u32,
    simulations: u32,
    out: Out,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) };
    if count != 1 || files.is_null() || index != 0 || simulations & !3 != 0 {
        return INVALID;
    }
    if kind != 1 || simulations != 0 {
        return UNSUPPORTED;
    }
    let file = unsafe { files.read() };
    if file.is_null() {
        return INVALID;
    }
    unsafe { open(file, out) }
}
unsafe fn open(file: This, out: Out) -> i32 {
    let file = unsafe { custom::Ref::retain(file) };
    let bytes = match unsafe { custom::read(file.ptr()) } {
        Ok(bytes) => bytes,
        Err(hr) => return hr,
    };
    let face = FontFace::File(custom::Source { file, bytes });
    unsafe { create(out, &FACE_TABLE, FACE, face) }
}
unsafe extern "system" fn create_face(this: This, out: Out) -> i32 {
    unsafe {
        let face = FontFace::Catalog(custom::Ref::retain(this));
        create(out, &FACE_TABLE, FACE, face)
    }
}
table!(
    FONT_TABLE,
    14,
    font_family,
    weight,
    stretch,
    style,
    zero,
    face_names,
    info,
    zero,
    metrics::<false>,
    has,
    create_face
);

unsafe fn source<'a>(this: This) -> Face<'a> {
    match unsafe { value::<FontFace>(this) } {
        FontFace::Catalog(font) => unsafe { value::<Font>(font.ptr()).face() },
        FontFace::File(source) => Face::parse(&source.bytes).expect("validated file outline"),
    }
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
// fsSelection USE_TYPO_METRICS replaces the clipping height with the
// typographic one.
fn uses_typographic(face: Face<'_>) -> bool {
    face.metrics().selection & 0x80 != 0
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
    let [ascent, descent, gap] = if uses_typographic(face) {
        let [ascent, descent] = details::typographic(face).map(|v| v.max(0) as u16);
        [ascent, descent, details::typographic_gap(face)]
    } else {
        let gap = i32::from(m.ascender) - i32::from(m.descender) + i32::from(m.line_gap)
            - i32::from(m.win_ascent)
            - i32::from(m.win_descent);
        [m.win_ascent, m.win_descent, gap.clamp(0, 32767) as u16]
    };
    [
        m.units_per_em,
        ascent,
        descent,
        gap,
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
    unsafe {
        n.write(1);
        let font = match value::<FontFace>(this) {
            FontFace::File(source) => return source.file.copy_to(items),
            FontFace::Catalog(font) => value::<Font>(font.ptr()),
        };
        if let Some(source) = font.custom() {
            source.file.copy_to(items)
        } else {
            files::reference(items, font.entry.index)
        }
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
    // The vertical origin lies on the typographic ascent.
    let [up, down] = details::typographic(face);
    for i in 0..n as usize {
        let id = unsafe { ids.add(i).read() };
        let Ok(bounds) = face.design_bounds(id) else {
            return INVALID;
        };
        let [xmin, ymin, xmax, ymax] = bounds.map(i32::from);
        let width = i32::from(face.advance(id));
        let left = i32::from(face.left_bearing(id));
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

pub(super) fn nearest(n: f32) -> i32 {
    (n + if n < 0.0 { -0.5 } else { 0.5 }) as i32
}

// The em size in device pixels, and whether the text stays upright.
// Translation has no effect.
unsafe fn device(em: f32, dpi: f32, transform: *const [f32; 6]) -> Result<(f32, bool), i32> {
    if em < 0.0 || dpi <= 0.0 || !(em * dpi).is_finite() {
        return Err(INVALID);
    }
    let mut px = em * dpi;
    let mut upright = true;
    if !transform.is_null() {
        let [xx, xy, yx, yy, dx, dy] = unsafe { *transform };
        if ![xx, xy, yx, yy, dx, dy].into_iter().all(f32::is_finite) {
            return Err(INVALID);
        }
        if xy != 0.0 || xx != yy || xx <= 0.0 || yx.abs() > xx {
            return Err(UNSUPPORTED);
        }
        px *= xx;
        upright = yx == 0.0;
    }
    Ok((px, upright))
}

// GDI rounds metrics in device pixels. Return the pixels per design unit so
// the caller can apply its own em scale.
unsafe fn scale(em: f32, dpi: f32, transform: *const [f32; 6], units: u16) -> Result<f32, i32> {
    let (px, _) = unsafe { device(em, dpi, transform) }?;
    if em == 0.0 {
        return Err(INVALID);
    }
    if !(0.5..=1024.0).contains(&px) {
        return Err(UNSUPPORTED);
    }
    Ok(px / f32::from(units))
}
// GDI selects upright glyphs at a whole pixel size. The result can be zero.
unsafe fn glyph_scale(
    em: f32,
    dpi: f32,
    transform: *const [f32; 6],
    units: u16,
) -> Result<f32, i32> {
    let (px, upright) = unsafe { device(em, dpi, transform) }?;
    let px = if upright { nearest(px) as f32 } else { px };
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
    snap_metrics(&mut m, factor);
    unsafe { out.write(m) }
    0
}
// DWRITE_FONT_METRICS after its leading design units per em.
fn snap_metrics(m: &mut [u16], factor: f32) {
    for (i, v) in m.iter_mut().enumerate().skip(1) {
        if matches!(i, 3 | 6 | 8) {
            *v = snap(i32::from(*v as i16), factor).clamp(-32768, 32767) as u16;
        } else {
            *v = snap(i32::from(*v), factor).clamp(0, 65535) as u16;
        }
    }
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
    let factor = match unsafe {
        scale(em, dpi, transform, units).and_then(|_| glyph_scale(em, dpi, transform, units))
    } {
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
    49,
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
    details::recommended,
    compatible,
    compatible_glyphs,
    // IDWriteFontFace1
    details::metrics,
    details::compatible,
    details::caret,
    details::ranges,
    details::monospaced,
    details::design_advances,
    details::compatible_advances,
    details::kerning,
    details::has_kerning,
    details::recommended1,
    details::vertical,
    details::has_vertical,
    // IDWriteFontFace2
    details::is_color,
    details::palette::<4>,
    details::palette::<2>,
    details::palette_entries,
    details::recommended2,
    // IDWriteFontFace3
    reference::of_face,
    details::panose,
    details::weight,
    details::stretch,
    details::style,
    details::names::<16, 1>,
    details::names::<17, 2>,
    details::strings,
    details::has_character,
    details::recommended2,
    details::has_character, // IsCharacterLocal
    details::glyph_local,
    details::characters_local,
    details::glyphs_local,
);
