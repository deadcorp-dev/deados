//! Direct3D 9 vertex declarations and the equivalent FVF mappings.
//! The fixed-function path consumes only position, diffuse and the
//! selected coordinate set. Other supported elements still occupy space.
use super::child::{Child, Interface};
use super::*;

const END: VertexElement = VertexElement {
    stream: 0xff,
    offset: 0,
    kind: 17,
    method: 0,
    usage: 0,
    index: 0,
};
const MAX: usize = 64;
const POSITION: u8 = 0;
const WEIGHT: u8 = 1;
const INDICES: u8 = 2;
const NORMAL: u8 = 3;
const PSIZE: u8 = 4;
const TEXCOORD: u8 = 5;
const POSITIONT: u8 = 9;
const COLOR: u8 = 10;
const FLOAT1: u8 = 0;
const FLOAT3: u8 = 2;
const FLOAT4: u8 = 3;
const D3DCOLOR: u8 = 4;
const UBYTE4: u8 = 5;

#[derive(Clone, Copy, Default)]
pub(super) struct Attribute {
    pub(super) stream: usize,
    pub(super) offset: usize,
}

#[derive(Default)]
pub(super) struct Format {
    pub(super) position: Attribute,
    pub(super) pretransformed: bool,
    pub(super) w: bool,
    pub(super) normal: Option<Attribute>,
    pub(super) specular: Option<Attribute>,
    pub(super) diffuse: Option<Attribute>,
    pub(super) texture: [Option<(Attribute, usize)>; 8],
    pub(super) sizes: [usize; STREAMS],
}

pub(super) type Declaration = Child<LayoutData>;
pub(super) struct LayoutData {
    elements: [VertexElement; MAX + 1],
    count: usize,
    fvf: u32,
    pub(super) format: Format,
}

impl Interface for LayoutData {
    const IID: Guid = crate::guid(0xdd13c59c_36fa_4098_a8fb_c7ed39dc8546);
    fn methods() -> &'static [Method] {
        static TABLE: [Method; 5] = [
            Method(Declaration::query as _),
            Method(Declaration::add as _),
            Method(Declaration::release as _),
            Method(Declaration::get_device as _),
            Method(get_elements as _),
        ];
        &TABLE
    }
}

fn bytes(kind: u8) -> usize {
    match kind {
        FLOAT1..=FLOAT4 => (kind as usize + 1) * 4,
        D3DCOLOR | UBYTE4 => 4,
        _ => 0,
    }
}

// Build the SDK's packed element sequence. At most three position and
// blend elements, four attributes, eight texture sets and one sentinel.
fn packed(fvf: u32) -> Result<[VertexElement; MAX + 1], i32> {
    if fvf == 0 {
        return Ok([END; MAX + 1]);
    }
    let count = (fvf >> 8) & 15;
    let last = fvf & 0x9000;
    let position = fvf & 0x400e;
    if fvf & 0x2001 != 0
        || count > 8
        || last == 0x9000
        || (last != 0 && !(6..=14).contains(&position))
    {
        return Err(INVALID);
    }
    let mut elements = [END; MAX + 1];
    let mut n = 0;
    let mut offset = 0;
    let mut emit = |kind, usage, index| {
        elements[n] = VertexElement {
            stream: 0,
            offset,
            kind,
            method: 0,
            usage,
            index,
        };
        n += 1;
        offset += bytes(kind) as u16;
    };
    match position {
        2 => emit(FLOAT3, POSITION, 0),
        4 => emit(FLOAT4, POSITIONT, 0),
        0x4002 => emit(FLOAT4, POSITION, 0),
        6..=14 => {
            emit(FLOAT3, POSITION, 0);
            let weights = ((position - 4) / 2) as u8 - u8::from(last != 0);
            if weights > 0 {
                emit(weights.min(4) - 1, WEIGHT, 0);
            }
            if last != 0 || weights == 5 {
                emit(
                    match last {
                        0x1000 => UBYTE4,
                        0x8000 => D3DCOLOR,
                        _ => FLOAT1,
                    },
                    INDICES,
                    0,
                );
            }
        }
        _ => return Err(INVALID),
    }
    if fvf & 0x10 != 0 {
        emit(FLOAT3, NORMAL, 0);
    }
    if fvf & 0x20 != 0 {
        emit(FLOAT1, PSIZE, 0);
    }
    if fvf & 0x40 != 0 {
        emit(D3DCOLOR, COLOR, 0);
    }
    if fvf & 0x80 != 0 {
        emit(D3DCOLOR, COLOR, 1);
    }
    for i in 0..count {
        let kind = (((fvf >> (16 + 2 * i)) + 1) & 3) as u8;
        emit(kind, TEXCOORD, i as u8);
    }
    Ok(elements)
}

#[cfg(target_arch = "x86")]
pub(super) fn legacy_format(fvf: u32) -> Option<Format> {
    // D3DFVF_LVERTEX reserves one DWORD where the later FVF has PSIZE.
    // The fixed-function fetch skips that word. Weighted and XYZW
    // positions do not have a supported D3D7 transform here.
    if !matches!(fvf & 0xf00f, 2 | 4) {
        return None;
    }
    packed(fvf)
        .and_then(LayoutData::parse)
        .ok()
        .map(|d| d.format)
}

impl LayoutData {
    fn parse(elements: [VertexElement; MAX + 1]) -> Result<Self, i32> {
        let mut format = Format::default();
        let mut seen = [0u16; 11];
        let mut fvf = 0;
        let mut beta = 0;
        let mut textures = 0;
        for (i, e) in elements.iter().enumerate() {
            if *e == END {
                if i != 0 && seen[POSITION as usize] + seen[POSITIONT as usize] != 1 {
                    return Err(INVALID);
                }
                if beta > 0 {
                    fvf = (fvf & !0xe) | (4 + 2 * beta);
                }
                fvf |= textures << 8;
                // The Windows HAL recognizes an explicit declaration
                // only when its byte offsets and order are also packed.
                if packed(fvf).ok().as_ref() != Some(&elements) {
                    fvf = 0;
                }
                return Ok(Self {
                    elements,
                    count: i + 1,
                    fvf,
                    format,
                });
            }
            let start = e.offset as usize;
            let stream = e.stream as usize;
            if stream >= STREAMS
                || e.method != 0
                || e.index > 15
                || e.usage > COLOR
                || start % 4 != 0
                || start < format.sizes[stream]
                || bytes(e.kind) == 0
            {
                return Err(INVALID);
            }
            format.sizes[stream] = start + bytes(e.kind);
            let attribute = Attribute {
                stream,
                offset: start,
            };
            let used = &mut seen[e.usage as usize];
            if *used & (1 << e.index) != 0 {
                // Duplicate semantics returned E_FAIL on the Windows HAL.
                return Err(0x80004005u32 as i32);
            }
            if format.sizes[stream] > 255 {
                return Err(INVALID);
            }
            *used |= 1 << e.index;
            match (e.usage, e.index, e.kind) {
                (POSITION, 0, FLOAT3 | FLOAT4) | (POSITIONT, 0, FLOAT4) => {
                    format.position = attribute;
                    format.pretransformed = e.usage == POSITIONT;
                    format.w = e.kind == FLOAT4;
                    fvf |= if format.pretransformed {
                        4
                    } else if format.w {
                        0x4002
                    } else {
                        2
                    };
                }
                (WEIGHT, 0, FLOAT1..=FLOAT4) => beta += e.kind as u32 + 1,
                (INDICES, 0, FLOAT1 | D3DCOLOR | UBYTE4) => {
                    beta += 1;
                    fvf |= match e.kind {
                        UBYTE4 => 0x1000,
                        D3DCOLOR => 0x8000,
                        _ => 0,
                    };
                }
                (NORMAL, 0, FLOAT3) => {
                    format.normal = Some(attribute);
                    fvf |= 0x10;
                }
                (PSIZE, 0, FLOAT1) => fvf |= 0x20,
                (COLOR, 0, D3DCOLOR) => {
                    format.diffuse = Some(attribute);
                    fvf |= 0x40;
                }
                (COLOR, 1, D3DCOLOR) => {
                    format.specular = Some(attribute);
                    fvf |= 0x80;
                }
                (TEXCOORD, 0..=7, FLOAT1..=FLOAT4) => {
                    format.texture[e.index as usize] = Some((attribute, e.kind as usize + 1));
                    textures = textures.max(e.index as u32 + 1);
                    fvf |= ((e.kind as u32 + 3) & 3) << (16 + 2 * e.index);
                }
                _ => return Err(INVALID),
            }
        }
        Err(INVALID)
    }
}

unsafe extern "system" fn get_elements(
    this: *mut Declaration,
    out: *mut VertexElement,
    count: *mut u32,
) -> i32 {
    if count.is_null() {
        return INVALID;
    }
    unsafe {
        let data = &(*this).value;
        count.write_unaligned(data.count as u32);
        if !out.is_null() {
            ptr::copy_nonoverlapping(data.elements.as_ptr(), out, data.count);
        }
    }
    OK
}

pub(super) unsafe extern "system" fn create(
    device: *mut Device,
    input: *const VertexElement,
    out: *mut *mut Declaration,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if input.is_null() {
            return INVALID;
        }
        // The API requires a terminated array. Bound the walk even if
        // no element terminates the caller's maximum-length declaration.
        let mut elements = [END; MAX + 1];
        for (i, e) in elements.iter_mut().enumerate() {
            *e = input.add(i).read_unaligned();
            if e.stream == 0xff || e.kind == 17 {
                break;
            }
        }
        let data = match LayoutData::parse(elements) {
            Ok(d) => d,
            Err(e) => return e,
        };
        match Declaration::create(device, data, false) {
            Ok(decl) => {
                out.write(decl);
                OK
            }
            Err(e) => e,
        }
    }
}

pub(super) unsafe extern "system" fn set(device: *mut Device, decl: *mut Declaration) -> i32 {
    unsafe {
        let _guard = device::lock(device);
        Declaration::replace(device, &mut (*device).declaration, decl)
    }
}

pub(super) unsafe extern "system" fn get(device: *mut Device, out: *mut *mut Declaration) -> i32 {
    unsafe {
        let _guard = device::lock(device);
        Declaration::get((*device).declaration, out)
    }
}

pub(super) unsafe extern "system" fn set_fvf(device: *mut Device, fvf: u32) -> i32 {
    unsafe {
        let _guard = device::lock(device);
        if (*device)
            .declaration
            .as_ref()
            .is_some_and(|d| d.value.fvf == fvf && (fvf != 0 || d.value.count == 1))
        {
            return OK;
        }
        let mut data = match packed(fvf).and_then(LayoutData::parse) {
            Ok(data) => data,
            Err(e) => return e,
        };
        data.fvf = fvf;
        match Declaration::create(device, data, true) {
            Ok(decl) => Declaration::replace(device, &mut (*device).declaration, decl),
            Err(e) => e,
        }
    }
}

pub(super) unsafe extern "system" fn get_fvf(device: *mut Device, out: *mut u32) -> i32 {
    unsafe {
        let _guard = device::lock(device);
        write(
            out,
            (*device).declaration.as_ref().map_or(0, |d| d.value.fvf),
        )
    }
}
