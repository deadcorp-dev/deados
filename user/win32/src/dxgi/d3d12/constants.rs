//! Graphics constant buffers. Inline data and root addresses belong to
//! a recorded draw. Volatile table descriptors are selected at submission.
//! Both forms of buffer view read their storage only at execution.
use super::*;
use crate::dxgi::d3d11::draw12::{CONSTANT_SLOTS, Inputs, Shaders};

pub(super) const SLOTS: u32 = CONSTANT_SLOTS as u32;
const MAX_BINDINGS: usize = CONSTANT_SLOTS * 2;
pub(super) const ALIGNMENT: u64 = 256;
const MAX_BYTES: usize = 4096 * 16;

// Root parameters cost at most 64 DWORDs in total. Pad each inline block
// to a complete shader vector without exposing words from its neighbor.
const VECTORS: usize = (64 + 3 * MAX_BINDINGS) / 4;
#[derive(Clone, Copy)]
pub(super) struct Words(pub [[f32; 4]; VECTORS]);

impl Default for Words {
    fn default() -> Self {
        Self([[0.; 4]; VECTORS])
    }
}

#[derive(PartialEq, Clone, Copy)]
pub(super) enum Source {
    Inline { first: usize, words: u32 },
    Root { flags: u32 },
    Table { offset: u32, flags: u32 },
}

#[derive(PartialEq)]
pub(super) struct Binding {
    pub parameter: u32,
    pub register: u32,
    pub visibility: u32,
    pub source: Source,
}

impl Binding {
    fn visible(&self, stage: u32) -> bool {
        self.visibility == 0 || self.visibility == stage
    }

    pub(super) fn used(&self, shaders: &Shaders) -> bool {
        [1, 5].into_iter().any(|stage| {
            self.visible(stage) && shaders.constant_vectors(stage)[self.register as usize] != 0
        })
    }

    pub(super) fn add(self, bindings: &mut Vec<Self>) -> Result<(), i32> {
        if self.register >= SLOTS {
            return Err(UNSUPPORTED);
        }
        // VS and PS may use the same b register for disjoint bindings.
        if bindings.iter().any(|other| {
            other.register == self.register
                && (self.visibility == 0 || other.visible(self.visibility))
        }) {
            return Err(ARG);
        }
        bindings.try_reserve(1).map_err(|_| MEMORY)?;
        bindings.push(self);
        Ok(())
    }

    pub(super) fn install<'a>(&self, inputs: &mut Inputs<'a>, data: &'a [[f32; 4]]) {
        let i = self.register as usize;
        if self.visible(1) {
            inputs.vertex_constants[i] = data;
        }
        if self.visible(5) {
            inputs.pixel_constants[i] = data;
        }
    }
}

pub(super) fn validate(bindings: &[Binding], shaders: &Shaders, stage: u32) -> Result<(), i32> {
    for (i, &vectors) in shaders.constant_vectors(stage).iter().enumerate() {
        if vectors == 0 {
            continue;
        }
        let b = bindings
            .iter()
            .find(|b| b.register as usize == i && b.visible(stage))
            .ok_or(ARG)?;
        if let Source::Inline { words, .. } = b.source
            && u32::from(vectors) > words.div_ceil(4)
        {
            return Err(ARG);
        }
    }
    Ok(())
}

// Weak descriptor. The device removes all references before freeing the
// resource. The lock protects lookup, descriptor copies and pinning.
#[derive(Clone, Copy)]
pub(super) struct View {
    pub resource: *mut Resource,
    offset: u32,
    size: u32,
}

impl View {
    pub(super) unsafe fn resolve(
        d: *mut Device,
        address: u64,
        size: Option<u32>,
    ) -> Result<Self, i32> {
        if address == 0
            || address % ALIGNMENT != 0
            || size
                .is_some_and(|n| n == 0 || n as usize > MAX_BYTES || u64::from(n) % ALIGNMENT != 0)
        {
            return Err(ARG);
        }
        let (resource, offset, available) =
            unsafe { resource::buffer_range(d, address, size.unwrap_or(16))? };
        // A root descriptor carries no size. Never expose more than the
        // remaining allocation, even for an indirectly indexed read.
        let bytes = size.map_or(available.min(MAX_BYTES), |n| n as usize);
        if bytes < 16 || bytes > available {
            return Err(ARG);
        }
        Ok(Self {
            resource,
            offset: offset as u32,
            size: bytes as u32,
        })
    }

    pub(super) unsafe fn pin(self, index: usize) -> Result<Buffer, i32> {
        if unsafe { (*self.resource.cast::<Header>()).refs } == 0 {
            return Err(ARG);
        }
        Ok(Buffer {
            pin: unsafe { Pin::new(self.resource) },
            index,
            offset: self.offset as usize,
            size: self.size as usize,
        })
    }
}

#[derive(Clone)]
pub(super) struct Buffer {
    pub pin: Pin<Resource>,
    index: usize,
    offset: usize,
    size: usize,
}

impl Buffer {
    pub(super) fn words<'a>(&'a self, bindings: &[Binding]) -> (usize, &'a [u32]) {
        // resolve validated the byte range and 256-byte alignment.
        let words = unsafe {
            let bytes = (*self.pin.0).buffer_slice(self.offset, self.size);
            core::slice::from_raw_parts(bytes.as_ptr().cast(), bytes.len() / 4)
        };
        (bindings[self.index].register as usize, words)
    }

    pub(super) fn install<'a>(&'a self, bindings: &[Binding], inputs: &mut Inputs<'a>) {
        // SAFETY: the pin keeps the aligned committed buffer alive.
        // resolve checked the offset and length. Every word is a valid
        // floating-point bit pattern. Ignore an incomplete trailing vector.
        let data = unsafe {
            let bytes = (*self.pin.0).buffer_slice(self.offset, self.size);
            core::slice::from_raw_parts(bytes.as_ptr().cast::<[f32; 4]>(), bytes.len() / 16)
        };
        bindings[self.index].install(inputs, data);
    }
}
