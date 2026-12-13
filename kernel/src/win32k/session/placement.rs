//! Transactionally admit a new window surface, preserving the overlapping
//! rectangle even when the arena allocation and row pitch both change.
use super::*;
use deados_abi::{MOVE_CLIENT_ONLY, MOVE_DISCARD, MOVE_REPAINT};
impl Session<'_> {
    /// Reserve enough notification slots before changing physical scanout.
    pub fn can_change_display(&self) -> bool {
        let roots = self.windows.iter().flatten().filter(|w| !w.child).count();
        self.queued + roots * 4 <= self.queue.len()
    }
    /// Publish the new screen geometry and notify genuine top-level windows.
    /// A normal window retains its client pixels and is kept reachable.
    pub fn change_display(&mut self, width: u32, height: u32) -> Result<(), Error> {
        if !(32..=8192).contains(&width) || !(48..=8192).contains(&height) {
            return Err(Error::Geometry);
        }
        if !self.can_change_display() {
            return Err(Error::Queue);
        }
        self.publication = Default::default();
        self.width = width;
        self.height = height;
        self.pointer.0 = self.pointer.0.clamp(0, width as i32 - 1);
        self.pointer.1 = self.pointer.1.clamp(0, height as i32 - 1);
        let work_height = (height as i32 - deados_abi::TASKBAR_HEIGHT).max(48);
        for i in 0..WINDOWS {
            let Some(mut old) = self.windows[i].filter(|w| !w.child) else {
                continue;
            };
            if old.caption {
                if let Some(restore) = old.restore {
                    // Keep the saved normal placement reachable after Restore,
                    // preserving its size even if it exceeds the new work area.
                    let (w, h) = (restore.right - restore.left, restore.bottom - restore.top);
                    let x = restore.left.clamp(0, (width as i32 - w).max(0));
                    let y = restore.top.clamp(0, (work_height - h).max(0));
                    old.restore = Some(Rect {
                        left: x,
                        top: y,
                        right: x + w,
                        bottom: y + h,
                    });
                    self.windows[i] = Some(old);
                }
                if old.maximized {
                    // This operation preserves the retained overlap. If the
                    // larger surface cannot fit, keep the old surface instead.
                    if self
                        .move_window(
                            old.owner,
                            old.id,
                            deados_abi::MoveWindow {
                                x: 0,
                                y: 0,
                                width: width as i32,
                                height: work_height,
                                repaint: 0,
                            },
                        )
                        .is_ok()
                    {
                        let window = self.windows[i].unwrap();
                        self.repaint_frame(window)?;
                        let client = self.client_rect(window.owner, window.id)?;
                        self.send(
                            window,
                            5,
                            2,
                            i64::from(
                                (client.right as u32 & 0xffff)
                                    | ((client.bottom as u32 & 0xffff) << 16),
                            ),
                            0,
                        )?;
                    }
                } else {
                    let mut window = old;
                    window.x = old.x.clamp(0, (width as i32 - old.width as i32).max(0));
                    window.y = old.y.clamp(0, (work_height - old.height as i32).max(0));
                    if (window.x, window.y) != (old.x, old.y) {
                        self.windows[i] = Some(window);
                        self.send(
                            window,
                            3,
                            0,
                            i64::from(
                                (window.x as u32 & 0xffff) | ((window.y as u32 & 0xffff) << 16),
                            ),
                            0,
                        )?;
                    }
                }
            }
            let window = self.windows[i].unwrap();
            self.send(window, 0x7e, 32, i64::from(width | (height << 16)), 0)?;
        }
        Ok(())
    }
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
    /// Preflight each placement against earlier reservations. Only the two
    /// fields read by surface_space are borrowed for the simulation. Restore
    /// them on every return path, before touching any retained pixels.
    pub fn move_windows(
        &mut self,
        owner: u32,
        moves: &[deados_abi::Placement],
    ) -> Result<(), Error> {
        if moves.len() > deados_abi::MAX_MOVES {
            return Err(Error::Capacity);
        }
        let mut saved = [(0usize, 0usize, 0usize); deados_abi::MAX_MOVES];
        let mut used = 0;
        let mut parent = None;
        let check = (|| {
            for item in moves {
                let (index, offset, bytes) = self.admit_move(owner, item.window, item.position)?;
                let window = self.windows[index].as_mut().unwrap();
                let group = if window.child { window.parent } else { 0 };
                if parent.is_some_and(|id| id != group)
                    || saved[..used].iter().any(|entry| entry.0 == index)
                {
                    return Err(Error::Geometry);
                }
                parent = Some(group);
                saved[used] = (index, window.offset, window.bytes);
                used += 1;
                window.offset = offset;
                window.bytes = bytes;
            }
            Ok(())
        })();
        for &(index, offset, bytes) in &saved[..used] {
            let window = self.windows[index].as_mut().unwrap();
            window.offset = offset;
            window.bytes = bytes;
        }
        check?;
        // No callback, allocation or present can intervene between this
        // preflight and the identical sequence of arena reservations.
        for item in moves {
            self.move_window(owner, item.window, item.position)?;
        }
        Ok(())
    }

    fn admit_move(
        &self,
        owner: u32,
        id: u32,
        placement: deados_abi::MoveWindow,
    ) -> Result<(usize, usize, usize), Error> {
        let index = self.index(owner, id)?;
        let old = self.windows[index].unwrap();
        let (left, top, right, bottom) = old.insets();
        let (width, height) = (placement.width, placement.height);
        let borderless = (old.child || old.popup) && old.border == 0;
        if placement.repaint & !(MOVE_REPAINT | MOVE_DISCARD | MOVE_CLIENT_ONLY) != 0
            || placement.repaint & MOVE_CLIENT_ONLY != 0
                && (old.child || old.menu_bar || old.client_edge || old.maximized)
            || placement.x.unsigned_abs() > 8192
            || placement.y.unsigned_abs() > 8192
            || width < if old.child || borderless { 0 } else { 32 }
            || height < 0
            || width > 8192
            || height > 8192
            || !borderless
                && (width as usize <= left + right || height as usize <= top + bottom)
        {
            return Err(Error::Geometry);
        }
        let (width, height) = (width as usize, height as usize);
        let bytes = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .ok_or(Error::Geometry)?;
        let offset = if old.width as usize == width && old.height as usize == height {
            old.offset
        } else {
            self.surface_space(bytes, Some(id))?
        };
        Ok((index, offset, bytes))
    }

    pub fn move_window(
        &mut self,
        owner: u32,
        id: u32,
        placement: deados_abi::MoveWindow,
    ) -> Result<(), Error> {
        let (index, offset, bytes) = self.admit_move(owner, id, placement)?;
        let old = self.windows[index].unwrap();
        // Resizing or discard can replace pixels even if a later move
        // restores the original bounds before the next presentation.
        if placement.width != old.width as i32
            || placement.height != old.height as i32
            || placement.repaint & (MOVE_DISCARD | MOVE_CLIENT_ONLY) != 0
        {
            self.damage_window(old);
        }
        let (width, height) = (placement.width as usize, placement.height as usize);
        if placement.repaint & (MOVE_DISCARD | MOVE_CLIENT_ONLY) != 0 {
            let mut window = old;
            window.x = placement.x;
            window.y = placement.y;
            window.width = width as u32;
            window.height = height as u32;
            window.offset = offset;
            window.bytes = bytes;
            if placement.repaint & MOVE_CLIENT_ONLY != 0 {
                window.caption = false;
                window.border = 0;
                window.resizable = false;
            }
            // No old nonclient pixels may show through a newly exposed client.
            for pixel in self.arena[offset..offset + bytes].chunks_exact_mut(4) {
                pixel.copy_from_slice(&window.surface_color.to_le_bytes());
            }
            self.windows[index] = Some(window);
            if placement.repaint & MOVE_REPAINT != 0 && bytes != 0 {
                self.repaint_frame(window)?;
            }
            return Ok(());
        }
        // Moving without resizing does not touch a single retained pixel.
        // A paint snapshot remains valid in the window's client coordinates.
        if old.width as usize == width && old.height as usize == height {
            let mut window = old;
            window.x = placement.x;
            window.y = placement.y;
            self.windows[index] = Some(window);
            if placement.repaint != 0 {
                self.repaint_frame(window)?;
            }
            return Ok(());
        }
        // Pack the retained rows in the old allocation before relocating.
        // The packed rectangle fits both allocations; memmove handles overlap.
        // The old trailing edges are nonclient pixels. When the client
        // grows, fill the newly exposed area instead of copying the frame.
        let (_, _, right, bottom) = old.insets();
        let columns = width.min(old.width as usize - right);
        let rows = height.min(old.height as usize - bottom);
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
        if bytes == 0 {
            self.windows[index] = Some(window);
            return Ok(());
        }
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
