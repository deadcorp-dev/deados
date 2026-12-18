//! Context-owned registrations. The serial follows the texture object
//! across binds and name reuse. Each handle covers one set of mip levels.
use crate::ListTexture;
use core::cell::RefCell;

struct Image {
    serial: u64,
    levels: usize,
    id: u32,
    release: fn(u32),
}

impl Drop for Image {
    fn drop(&mut self) {
        (self.release)(self.id);
    }
}

#[derive(Default)]
pub(crate) struct Cache(RefCell<[Option<Image>; 2]>);

impl Cache {
    pub(super) fn invalidate(&mut self, serial: u64) {
        for entry in self.0.get_mut() {
            if entry.as_ref().is_some_and(|image| image.serial == serial) {
                *entry = None;
            }
        }
    }
}

impl ListTexture<'_> {
    /// Called only on submission. Eligibility checks must never allocate
    /// device resources or disturb a pending paint.
    pub fn retain_image(
        &self,
        create: impl FnOnce() -> Option<u32>,
        release: fn(u32),
    ) -> Option<u32> {
        let mut entries = self.cache.0.borrow_mut();
        let levels = self
            .levels
            .iter()
            .take_while(|pixels| !pixels.is_empty())
            .count();
        if let Some(i) = entries.iter().position(|e| {
            e.as_ref()
                .is_some_and(|image| image.serial == self.serial && image.levels == levels)
        }) {
            entries.swap(0, i);
            return entries[0].as_ref().map(|image| image.id);
        }
        // Keep the most recent binding and release quota before replacement.
        if entries[0].is_none() {
            entries.swap(0, 1);
        }
        entries[1] = None;
        let id = create().filter(|&id| id != 0)?;
        entries.swap(0, 1);
        entries[0] = Some(Image {
            serial: self.serial,
            levels,
            id,
            release,
        });
        Some(id)
    }
}
