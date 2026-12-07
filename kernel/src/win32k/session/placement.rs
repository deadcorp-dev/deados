//! Transactionally admit a new window surface, preserving the overlapping
//! rectangle even when the arena allocation and row pitch both change.
use super::*;
impl Session<'_> {
    pub fn track_popup(&mut self, owner: u32, id: u32, anchor: u32) -> Result<(), Error> {
        let popup = self.windows[self.index(owner, id)?].unwrap();
        if anchor == 0 {
            if self.popup.is_some_and(|(current, _)| current == id) {
                self.popup = None;
            }
            return Ok(());
        }
        self.index(owner, anchor)?;
        if popup.child || popup.parent != anchor || !popup.no_activate {
            return Err(Error::Geometry);
        }
        self.popup = Some((id, anchor));
        Ok(())
    }
    pub fn move_window(
        &mut self,
        owner: u32,
        id: u32,
        placement: deados_abi::MoveWindow,
    ) -> Result<(), Error> {
        let index = self.index(owner, id)?;
        let old = self.windows[index].unwrap();
        let (left, top, right, bottom) = old.insets();
        let (width, height) = (placement.width, placement.height);
        if placement.repaint > 1
            || placement.x.unsigned_abs() > 8192
            || placement.y.unsigned_abs() > 8192
            || width < if old.child { 1 } else { 32 }
            || height < 1
            || width > 8192
            || height > 8192
            || width as usize <= left + right
            || height as usize <= top + bottom
        {
            return Err(Error::Geometry);
        }
        let (width, height) = (width as usize, height as usize);
        let bytes = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .ok_or(Error::Geometry)?;
        let mut offset = 0usize;
        loop {
            let end = offset
                .checked_add(bytes)
                .filter(|n| *n <= self.arena.len())
                .ok_or(Error::Capacity)?;
            match self
                .windows
                .iter()
                .flatten()
                .filter(|w| w.id != id && offset < w.offset + w.bytes && w.offset < end)
                .map(|w| w.offset + w.bytes)
                .max()
            {
                Some(next) => offset = next,
                None => break,
            }
        }
        // Pack the retained rows in the old allocation before relocating.
        // The packed rectangle fits both allocations; memmove handles overlap.
        let columns = width.min(old.width as usize);
        let rows = height.min(old.height as usize);
        let packed_pitch = columns * 4;
        for row in 0..rows {
            let source = old.offset + row * old.width as usize * 4;
            self.arena.copy_within(
                source..source + packed_pitch,
                old.offset + row * packed_pitch,
            );
        }
        self.arena
            .copy_within(old.offset..old.offset + rows * packed_pitch, offset);
        for row in (0..rows).rev() {
            let source = offset + row * packed_pitch;
            self.arena
                .copy_within(source..source + packed_pitch, offset + row * width * 4);
        }
        let mut window = old;
        window.x = placement.x;
        window.y = placement.y;
        window.width = width as u32;
        window.height = height as u32;
        window.offset = offset;
        window.bytes = bytes;
        let mut surface = Surface::new(
            &mut self.arena[offset..offset + bytes],
            width as u32,
            height as u32,
            width * 4,
        )
        .expect("admitted window surface");
        fill_rect(
            &mut surface,
            DrawRect {
                left: columns as i32,
                top: 0,
                right: width as i32,
                bottom: rows as i32,
            },
            old.surface_color,
        );
        fill_rect(
            &mut surface,
            DrawRect {
                left: 0,
                top: rows as i32,
                right: width as i32,
                bottom: height as i32,
            },
            old.surface_color,
        );
        self.windows[index] = Some(window);
        if placement.repaint != 0 {
            self.repaint_frame(window)?;
        }
        Ok(())
    }
}
