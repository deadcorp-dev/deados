//! Immutable object streams belong to the drawable. Keep plain and
//! textured variants independent so changing the sampler or matrices
//! does not replace either allocation.
use alloc::vec::Vec;

type Create = fn(&[[u32; 8]], &[[u32; 2]]) -> Option<u32>;

pub(super) struct Buffer {
    pub keys: [u64; 8],
    pub vertices: Vec<[u32; 8]>,
    pub uv: Vec<[u32; 2]>,
    pub id: u32,
    release: fn(u32),
}

impl Drop for Buffer {
    fn drop(&mut self) {
        (self.release)(self.id);
    }
}

pub(super) struct Cache {
    create: Create,
    release: fn(u32),
    slots: [Option<Buffer>; 2],
}

impl Cache {
    pub(super) fn new(create: Create, release: fn(u32)) -> Self {
        Self {
            create,
            release,
            slots: [None, None],
        }
    }

    pub(super) fn resident(&self, textured: bool) -> Option<&Buffer> {
        self.slots[usize::from(textured)].as_ref()
    }

    pub(super) fn get(
        &mut self,
        vertices: &[[u32; 8]],
        uv: &[[u32; 2]],
        keys: [u64; 8],
    ) -> Option<u32> {
        let slot = &mut self.slots[usize::from(!uv.is_empty())];
        if let Some(b) = slot
            && b.vertices == vertices
            && b.uv == uv
        {
            b.keys = keys;
            return Some(b.id);
        }
        // Compare and register the same snapshot. Allocate both copies
        // before taking a kernel handle, then free the previous quota.
        let mut data = Vec::new();
        let mut coords = Vec::new();
        data.try_reserve_exact(vertices.len()).ok()?;
        coords.try_reserve_exact(uv.len()).ok()?;
        data.extend_from_slice(vertices);
        coords.extend_from_slice(uv);
        *slot = None;
        let id = (self.create)(&data, &coords)?;
        *slot = Some(Buffer {
            keys,
            vertices: data,
            uv: coords,
            id,
            release: self.release,
        });
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

    #[test]
    fn exact_streams_replace_independently_and_release_on_failure_and_drop() {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        static FREED: AtomicU32 = AtomicU32::new(0);
        let mut cache = Cache::new(
            |v, _| (v[0][0] != 9).then(|| NEXT.fetch_add(1, Relaxed)),
            |id| {
                assert_eq!(FREED.fetch_or(1 << id, Relaxed) & (1 << id), 0);
            },
        );
        let mut v = [[0; 8]; 3];
        let mut uv = [[0; 2]; 3];
        assert_eq!(cache.get(&v, &[], [0; 8]), Some(1));
        assert_eq!(cache.get(&v, &uv, [0; 8]), Some(2));
        assert_eq!(cache.get(&v, &[], [0; 8]), Some(1));
        uv[2][1] = 1;
        assert_eq!(cache.get(&v, &uv, [0; 8]), Some(3));
        assert_eq!(FREED.load(Relaxed), 4);
        v[0][0] = 9;
        assert_eq!(cache.get(&v, &[], [0; 8]), None);
        assert_eq!(FREED.load(Relaxed), 6);
        v[0][0] = 1;
        assert_eq!(cache.get(&v, &[], [0; 8]), Some(4));
        drop(cache);
        assert_eq!(FREED.load(Relaxed), 30);
    }
}
