//! D3D12 dispatches snapshot root arguments at recording time, resolve
//! shader-visible descriptors at submission, and read buffers in queue order.
use super::*;
use crate::dxgi::d3d11::draw12::{COMPUTE_INPUTS, CONSTANT_SLOTS, Kernel};
use core::ops::Range;

#[derive(Clone)]
pub(in super::super) enum ComputeBinding {
    Constant(Buffer),
    Input(usize, Pin<Resource>, Range<usize>),
    Output(Pin<Resource>, Range<usize>),
}

pub(in super::super) struct Work {
    pipeline: Pin<Pipeline>,
    root: Pin<Root>,
    tables: Tables,
    groups: Call<[u32; 3]>,
    words: Words,
    roots: Vec<ComputeBinding>,
}
pub(in super::super) type Dispatch = Shared<Work>;

impl Tables {
    unsafe fn entry(&self, parameter: u32, offset: u32) -> Result<views::Entry, i32> {
        let start = self.offsets[parameter as usize].ok_or(ARG)?;
        let heap = self.heaps[0].as_ref().ok_or(ARG)?;
        unsafe { (*heap.0).entry(start.checked_add(offset).ok_or(ARG)?) }
    }
}

// Use the same slot selection for root and heap descriptors. Resolve
// direct addresses only once, even when a closed list is replayed.
unsafe fn bindings(
    key: &pipeline::LayoutKey,
    kernel: &Kernel,
    roots: Option<(*mut Device, &Addresses)>,
    tables: &Tables,
) -> Result<Vec<ComputeBinding>, i32> {
    let mut result = Vec::new();
    let mut push = |binding| {
        result.try_reserve(1).map_err(|_| MEMORY)?;
        result.push(binding);
        Ok::<(), i32>(())
    };
    for (index, b) in key.constants.iter().enumerate() {
        if b.visibility != 0 || kernel.constants()[b.register as usize] == 0 {
            continue;
        }
        let view = match (roots, b.source) {
            (Some((d, a)), Source::Root { .. }) => unsafe {
                constants::View::resolve(d, a.0[b.parameter as usize], None)?
            },
            (None, Source::Table { offset, .. }) => {
                match unsafe { tables.entry(b.parameter, offset)? } {
                    views::Entry::Constant(Some(v)) => v,
                    views::Entry::Constant(None) => continue,
                    _ => return Err(ARG),
                }
            }
            _ => continue,
        };
        push(ComputeBinding::Constant(unsafe { view.pin(index)? }))?;
    }
    for r in &key.ranges {
        if r.visibility != 0 || r.heap != 0 || r.root != roots.is_some() {
            continue;
        }
        for i in 0..r.count {
            let slot = (r.first + i) as usize;
            let stride = if r.writable {
                if slot != 0 {
                    continue;
                }
                kernel.output()
            } else {
                let Some(stride) = kernel.inputs()[slot] else {
                    continue;
                };
                stride
            };
            let (p, range) = if let Some((d, a)) = roots {
                let address = a.0[r.parameter as usize];
                let width = usize::from(stride.max(1)) * 4;
                let (p, start, available) =
                    unsafe { resource::buffer_range(d, address, width as u32)? };
                if stride == 0 && start % 16 != 0
                    || r.writable && !unsafe { (*p).writable_buffer() }
                {
                    return Err(ARG);
                }
                // Root descriptors have no count. Never expose a partial
                // record or cross the end of the committed allocation.
                (p, start / 4..(start + available / width * width) / 4)
            } else {
                let (p, view) = match unsafe { tables.entry(r.parameter, r.offset + i)? } {
                    views::Entry::Buffer(p, v) if !r.writable => (p, v),
                    views::Entry::Unordered(p, v) if r.writable => (p, v),
                    _ => return Err(ARG),
                };
                let range = view.words(stride)?;
                if p.is_null() {
                    // Empty slices give zero reads and discarded stores.
                    continue;
                }
                if unsafe { (*p.cast::<Header>()).refs } == 0 {
                    return Err(ARG);
                }
                (p, range)
            };
            let pin = unsafe { Pin::new(p) };
            push(if r.writable {
                ComputeBinding::Output(pin, range)
            } else {
                ComputeBinding::Input(slot, pin, range)
            })?;
        }
    }
    Ok(result)
}

impl Shared<Work> {
    pub(in super::super) unsafe fn record(
        d: *mut Device,
        state: &Bindings,
        groups: Call<[u32; 3]>,
    ) -> Result<Self, i32> {
        let pipeline = state.pipeline.as_ref().ok_or(ARG)?;
        let args = &state.compute;
        let root = args.root.as_ref().ok_or(ARG)?;
        let p = unsafe { &*pipeline.0 };
        let key = unsafe { &(*root.0).key };
        let kernel = p.compute()?;
        if unsafe { &(*p.root.0).key } != key
            || matches!(&groups, Call::Direct(g) if !kernel.valid_grid(*g))
        {
            return Err(ARG);
        }
        let roots = unsafe { bindings(key, kernel, Some((d, &args.addresses)), &args.tables)? };
        Self::new(Work {
            pipeline: pipeline.clone(),
            root: root.clone(),
            tables: args.tables.clone(),
            groups,
            words: args.constants,
            roots,
        })
    }

    pub(in super::super) fn alive(&self) -> bool {
        let w = self.get();
        w.groups.alive()
            && unsafe { (*w.pipeline.0).header.refs != 0 && (*w.root.0).header.refs != 0 }
    }

    pub(in super::super) fn bind(&self) -> Result<Vec<ComputeBinding>, i32> {
        let w = self.get();
        let bound = unsafe {
            bindings(
                &(*w.root.0).key,
                (*w.pipeline.0).compute()?,
                None,
                &w.tables,
            )?
        };
        // A buffer is a single subresource. A UAV may not alias a read
        // binding, even if the two views name disjoint byte ranges.
        let all = || w.roots.iter().chain(&bound);
        if let Some(dst) = all().find_map(|b| match b {
            ComputeBinding::Output(p, _) => Some(p.0),
            _ => None,
        }) && all().any(|b| match b {
            ComputeBinding::Input(_, p, _) => p.0 == dst,
            ComputeBinding::Constant(b) => b.pin.0 == dst,
            _ => false,
        }) {
            return Err(ARG);
        }
        Ok(bound)
    }

    pub(in super::super) fn visit(
        &self,
        bound: &[ComputeBinding],
        mut f: impl FnMut(*mut Resource, Mips, u32),
    ) {
        self.get().groups.visit(&mut f);
        for b in self.get().roots.iter().chain(bound) {
            let (p, state) = match b {
                ComputeBinding::Constant(c) => (c.pin.0, resource::VERTEX_CONSTANT),
                ComputeBinding::Input(_, p, _) => (p.0, resource::NON_PIXEL),
                ComputeBinding::Output(p, _) => (p.0, resource::UNORDERED),
            };
            f(p, Mips::BASE, state);
        }
    }

    pub(in super::super) fn execute(&self, bound: &[ComputeBinding]) -> bool {
        let w = self.get();
        w.groups.dispatches(&w.words, |groups, words| {
            if groups.iter().any(|&v| v > 65535) {
                return false;
            }
            if groups.contains(&0) {
                return true;
            }
            self.dispatch_one(bound, groups, words)
        })
    }

    fn dispatch_one(&self, bound: &[ComputeBinding], groups: [u32; 3], values: &Words) -> bool {
        let w = self.get();
        let mut constants = [&[][..]; CONSTANT_SLOTS];
        let mut inputs = [&[][..]; COMPUTE_INPUTS];
        let mut output = &mut [][..];
        // Binding and state validation completed for the whole queue
        // batch. All resources are pinned and only u0 is writable.
        unsafe {
            let key = &(*w.root.0).key;
            for b in &key.constants {
                if b.visibility == 0
                    && let Source::Inline { first, words } = b.source
                {
                    let data = &values.0[first..first + words.div_ceil(4) as usize];
                    constants[b.register as usize] =
                        core::slice::from_raw_parts(data.as_ptr().cast::<u32>(), words as usize);
                }
            }
            for b in w.roots.iter().chain(bound) {
                match b {
                    ComputeBinding::Constant(c) => {
                        let (slot, data) = c.words(&key.constants);
                        constants[slot] = data;
                    }
                    ComputeBinding::Input(slot, p, range) => {
                        let bytes = (*p.0).buffer_slice(range.start * 4, range.len() * 4);
                        inputs[*slot] =
                            core::slice::from_raw_parts(bytes.as_ptr().cast::<u32>(), range.len());
                    }
                    ComputeBinding::Output(p, range) => {
                        let Some(words) = (*p.0)
                            .unordered_words()
                            .and_then(|words| words.get_mut(range.clone()))
                        else {
                            return false;
                        };
                        output = words;
                    }
                }
            }
            (*w.pipeline.0)
                .compute()
                .unwrap()
                .run(groups, &constants, inputs, output)
        }
    }
}
