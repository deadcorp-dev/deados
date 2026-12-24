//! Original Direct3D device matrix handles. The parent surface guard
//! protects the name allocator, the device table and execute-buffer draws.
use super::*;
use alloc::vec::Vec;

#[derive(Default)]
pub(in crate::ddraw::seven::three) struct Matrices {
    // Names increase monotonically. Indices remain stable while a
    // validated instruction stream runs under the same guard.
    entries: Vec<(u32, Matrix)>,
    // SetMatrix updates every selected transform. Deletion leaves its
    // last value installed, independently of the storage for that name.
    selected: [Option<(u32, Matrix)>; 3],
}

impl Matrices {
    pub(super) fn index(&self, name: u32) -> Result<usize, i32> {
        self.entries
            .binary_search_by_key(&name, |e| e.0)
            .map_err(|_| INVALID)
    }
    pub(super) fn value(&self, index: usize) -> Matrix {
        self.entries[index].1
    }
    pub(super) fn replace(&mut self, index: usize, value: Matrix) {
        let entry = &mut self.entries[index];
        entry.1 = value;
        for (name, current) in self.selected.iter_mut().flatten() {
            if *name == entry.0 {
                *current = value;
            }
        }
    }
    pub(super) fn select(&mut self, slot: usize, index: usize) {
        self.selected[slot] = Some(self.entries[index]);
    }
    pub(super) fn apply(&self, r: &mut Renderer) -> Result<(), i32> {
        // WORLD, VIEW and PROJECTION use the same row-vector transforms as
        // the immediate-mode devices. COPY vertices bypass these matrices.
        for (kind, selected) in [256, 2, 3].into_iter().zip(&self.selected) {
            if let Some((_, matrix)) = selected {
                // SAFETY: set_transform copies the value during this call.
                let hr = unsafe { r.set_transform(kind, matrix) };
                if hr != 0 {
                    return Err(hr);
                }
            }
        }
        Ok(())
    }
}

pub(super) unsafe extern "system" fn create(p: *mut HalDevice, out: *mut u32) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        let target = &*(*p).target;
        let _guard = target.guard();
        let matrices = &mut (*p).matrices;
        if matrices.entries.try_reserve(1).is_err() {
            return MEMORY;
        }
        let name = match (*(*target.owner).handles.get()).next_name() {
            Ok(name) => name,
            Err(hr) => return hr,
        };
        matrices.entries.push((name, Matrix::IDENTITY));
        out.write_unaligned(name);
    }
    0
}

pub(super) unsafe extern "system" fn set(
    p: *mut HalDevice,
    name: u32,
    input: *const Matrix,
) -> i32 {
    if input.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = (*(*p).target).guard();
        let matrices = &mut (*p).matrices;
        let Ok(index) = matrices.index(name) else {
            return INVALID;
        };
        matrices.replace(index, input.read_unaligned());
    }
    0
}

pub(super) unsafe extern "system" fn get(p: *mut HalDevice, name: u32, out: *mut Matrix) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = (*(*p).target).guard();
        let matrices = &(*p).matrices;
        let Ok(index) = matrices.index(name) else {
            return INVALID;
        };
        out.write_unaligned(matrices.value(index));
    }
    0
}

pub(super) unsafe extern "system" fn delete(p: *mut HalDevice, name: u32) -> i32 {
    unsafe {
        let _guard = (*(*p).target).guard();
        let matrices = &mut (*p).matrices;
        let Ok(index) = matrices.index(name) else {
            return INVALID;
        };
        matrices.entries.remove(index);
        for (binding, _) in matrices.selected.iter_mut().flatten() {
            if *binding == name {
                *binding = 0;
            }
        }
    }
    0
}
