//! D3D12 command signatures. Compile the fixed record layout once, but read
//! the count, root constants and action only as the queue reaches the command.
use super::constants::{Source, Words};
use super::*;
use crate::dxgi::d3d11::draw12::Arguments;

#[derive(Clone, Copy)]
enum Action {
    Draw,
    Indexed,
    Dispatch,
}

struct Patch {
    first: usize,
    count: usize,
}

#[repr(C)]
pub(super) struct Signature {
    header: Header,
    root: Option<Pin<Root>>,
    action: Action,
    stride: usize,
    patches: Vec<Patch>,
}

impl Signature {
    unsafe fn parse(
        d: *mut Device,
        desc: CommandSignatureDesc,
        root: *mut Root,
    ) -> Result<Self, i32> {
        // At most 64 inline DWORDs and one terminal action.
        if desc.node_mask > 1
            || !(1..=65).contains(&desc.count)
            || desc.arguments.is_null()
            || desc.stride % 4 != 0
        {
            return Err(ARG);
        }
        let last = desc.count as usize - 1;
        let (action, mut size) =
            match unsafe { (&raw const (*desc.arguments.add(last)).kind).read_unaligned() } {
                0 => (Action::Draw, 16),
                1 => (Action::Indexed, 20),
                2 => (Action::Dispatch, 12),
                9 | 10 => return Err(UNSUPPORTED),
                _ => return Err(ARG),
            };
        let mut patches = Vec::new();
        patches.try_reserve_exact(last).map_err(|_| MEMORY)?;
        if !root.is_null() && (last == 0 || !unsafe { belongs(root, &ROOT_TABLE, d) }) {
            return Err(ARG);
        }
        let mut ends = [0; 64];
        for i in 0..last {
            let item = unsafe { desc.arguments.add(i) };
            match unsafe { (&raw const (*item).kind).read_unaligned() } {
                5 => (),
                3 | 4 | 6..=8 => return Err(UNSUPPORTED),
                _ => return Err(ARG),
            }
            if root.is_null() {
                return Err(ARG);
            }
            let c = unsafe { (&raw const (*item).data.constant).read_unaligned() };
            let end = ends.get_mut(c.parameter as usize).ok_or(ARG)?;
            let bindings = unsafe { &(*root).key.constants };
            let Some(Source::Inline { first, words }) = bindings
                .iter()
                .find(|b| b.parameter == c.parameter)
                .map(|b| b.source)
            else {
                return Err(ARG);
            };
            if c.count == 0
                || c.offset < *end
                || c.offset.checked_add(c.count).is_none_or(|n| n > words)
            {
                return Err(ARG);
            }
            *end = c.offset + c.count;
            size += 4 * c.count;
            patches.push(Patch {
                first: first * 4 + c.offset as usize,
                count: c.count as usize,
            });
        }
        if desc.stride < size {
            return Err(ARG);
        }
        Ok(Self {
            header: Header::new(d, SIGNATURE, &SIGNATURE_TABLE),
            root: (!root.is_null()).then(|| unsafe { Pin::new(root) }),
            action,
            stride: desc.stride as usize,
            patches,
        })
    }

    pub(super) fn compute(&self) -> bool {
        matches!(self.action, Action::Dispatch)
    }

    // Only the root words named by this signature become zero after the
    // command, including when a GPU count turns out to be zero.
    pub(super) fn reset(&self, root: Option<&Pin<Root>>, words: &mut Words) -> Result<(), i32> {
        if let Some(expected) = &self.root {
            let actual = root.ok_or(ARG)?;
            if unsafe { (*expected.0).key != (*actual.0).key } {
                return Err(ARG);
            }
            for patch in &self.patches {
                for i in patch.first..patch.first + patch.count {
                    words.0[i / 4][i % 4] = 0.;
                }
            }
        }
        Ok(())
    }
}

pub(super) unsafe extern "system" fn create(
    d: *mut Device,
    desc: *const CommandSignatureDesc,
    root: *mut Root,
    iid: *const Guid,
    out: Out,
) -> i32 {
    if !out.is_null() {
        unsafe { out.write(ptr::null_mut()) };
    }
    if desc.is_null() {
        return ARG;
    }
    let _guard = lock();
    unsafe {
        let value = match Signature::parse(d, desc.read_unaligned(), root) {
            Ok(value) => value,
            Err(hr) => return hr,
        };
        let hr = validate(d, SIGNATURE, iid, out);
        if hr != 0 {
            return hr;
        }
        publish(value, out)
    }
}

struct Buffer {
    resource: Pin<Resource>,
    offset: usize,
    length: usize,
}

impl Buffer {
    unsafe fn new(d: *mut Device, p: *mut Resource, offset: u64, length: u64) -> Result<Self, i32> {
        unsafe {
            if !belongs(p, &RESOURCE_TABLE, d)
                || !(*p).readable_buffer()
                || offset % 4 != 0
                || offset
                    .checked_add(length)
                    .is_none_or(|n| n > (*p).desc.width)
            {
                return Err(ARG);
            }
            Ok(Self {
                resource: Pin::new(p),
                offset: offset as usize,
                length: length as usize,
            })
        }
    }

    fn bytes(&self) -> &[u8] {
        // The entire range was checked on recording. Queue state validation
        // excludes concurrent UAV writes to a pinned argument or count buffer.
        unsafe { (*self.resource.0).buffer_slice(self.offset, self.length) }
    }
}

pub(super) struct Records {
    signature: Pin<Signature>,
    args: Buffer,
    count: Option<Buffer>,
}

impl Records {
    pub(super) unsafe fn new(
        d: *mut Device,
        signature: *mut Signature,
        max: u32,
        args: *mut Resource,
        offset: u64,
        count: *mut Resource,
        count_offset: u64,
    ) -> Result<Self, i32> {
        unsafe {
            if !belongs(signature, &SIGNATURE_TABLE, d) {
                return Err(ARG);
            }
            let length = (*signature).stride as u64 * u64::from(max);
            Ok(Self {
                signature: Pin::new(signature),
                args: Buffer::new(d, args, offset, length)?,
                count: if count.is_null() {
                    None
                } else {
                    Some(Buffer::new(d, count, count_offset, 4)?)
                },
            })
        }
    }
}

pub(super) enum Call<T> {
    Direct(T),
    Indirect(Records),
}

fn word(bytes: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap())
}

impl<T: Copy> Call<T> {
    pub(super) fn alive(&self) -> bool {
        match self {
            Self::Direct(_) => true,
            Self::Indirect(r) => unsafe { (*r.signature.0).header.refs != 0 },
        }
    }

    pub(super) fn visit(&self, f: &mut impl FnMut(*mut Resource, Mips, u32)) {
        if let Self::Indirect(r) = self {
            f(r.args.resource.0, Mips::BASE, resource::INDIRECT);
            if let Some(count) = &r.count {
                f(count.resource.0, Mips::BASE, resource::INDIRECT);
            }
        }
    }

    fn run(
        &self,
        defaults: &Words,
        decode: fn(Action, &[u8]) -> T,
        mut emit: impl FnMut(T, &Words) -> bool,
    ) -> bool {
        let records = match self {
            Self::Direct(args) => return emit(*args, defaults),
            Self::Indirect(r) => r,
        };
        let signature = unsafe { &*records.signature.0 };
        let count = records
            .count
            .as_ref()
            .map_or(usize::MAX, |b| word(b.bytes(), 0) as usize);
        // The slice is already limited by MaxCommandCount. Its stride may
        // include padding after the tightly packed arguments.
        let mut values = *defaults;
        for packet in records
            .args
            .bytes()
            .chunks_exact(signature.stride)
            .take(count)
        {
            let mut cursor = 0;
            for patch in &signature.patches {
                for i in patch.first..patch.first + patch.count {
                    values.0[i / 4][i % 4] = f32::from_bits(word(packet, cursor));
                    cursor += 1;
                }
            }
            if !emit(decode(signature.action, &packet[cursor * 4..]), &values) {
                return false;
            }
        }
        true
    }
}

impl Call<Arguments> {
    pub(super) fn indexed(&self) -> bool {
        match self {
            Self::Direct(a) => a.base.is_some(),
            Self::Indirect(r) => matches!(unsafe { (*r.signature.0).action }, Action::Indexed),
        }
    }

    pub(super) fn draws(&self, words: &Words, emit: impl FnMut(Arguments, &Words) -> bool) -> bool {
        self.run(
            words,
            |action, b| {
                let indexed = matches!(action, Action::Indexed);
                Arguments {
                    count: word(b, 0),
                    instances: word(b, 1),
                    start: word(b, 2),
                    base: indexed.then(|| word(b, 3) as i32),
                    first_instance: word(b, if indexed { 4 } else { 3 }),
                }
            },
            emit,
        )
    }
}

impl Call<[u32; 3]> {
    pub(super) fn dispatches(
        &self,
        words: &Words,
        emit: impl FnMut([u32; 3], &Words) -> bool,
    ) -> bool {
        self.run(words, |_, b| [word(b, 0), word(b, 1), word(b, 2)], emit)
    }
}
