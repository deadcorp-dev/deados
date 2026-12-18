//! Keep just the next cursor destination here. The shared presentation
//! queue owns every submitted draw and flush.
use super::{CursorMask, CursorMove, Region};
use crate::graphics::virtio::frames::{Frame, Frames};

struct Pending {
    client: Region,
    screen: Region,
    old: Option<CursorMask>,
    new: Option<CursorMask>,
}

#[derive(Default)]
pub struct CursorQueue {
    pending: Option<Pending>,
}

impl CursorQueue {
    pub fn is_empty(&self) -> bool {
        self.pending.is_none()
    }

    /// A complete redraw of this exact client already includes the
    /// requested glyph. Leave a submitted cursor's fences untouched.
    pub fn covered_by(&self, frame: &Frame) -> bool {
        self.pending.as_ref().is_some_and(|p| {
            p.client == frame.dst && p.screen == frame.screen && p.new == frame.mask
        })
    }

    pub fn published(&mut self, frame: &Frame) -> bool {
        if self.covered_by(frame) {
            self.pending = None;
            return true;
        }
        false
    }

    /// Keep the first underlay and the last destination. A round trip
    /// before submission cancels only the pending work.
    pub fn enqueue(
        &mut self,
        client: Region,
        screen: Region,
        old: Option<&CursorMask>,
        new: Option<&CursorMask>,
    ) -> Result<(), &'static str> {
        CursorMove::new(client, screen, old, new).ok_or("cursor bounds")?;
        if let Some(next) = &mut self.pending {
            if next.client != client || next.screen != screen || next.new.as_ref() != old {
                return Err("discontinuous cursor move");
            }
            if next.old.as_ref() == new {
                self.pending = None;
            } else {
                next.new = new.copied();
            }
        } else if old != new {
            self.pending = Some(Pending {
                client,
                screen,
                old: old.copied(),
                new: new.copied(),
            });
        }
        Ok(())
    }

    /// Borrow the saved masks just long enough to encode a private packet.
    /// No state transition takes place if publication fails.
    pub fn submit(
        &mut self,
        frames: &mut Frames,
        front: usize,
        publish: impl FnOnce(CursorMove<'_>) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        if !frames.is_empty() {
            return Ok(());
        }
        let Some(next) = &self.pending else {
            return Ok(());
        };
        let motion = CursorMove::new(
            next.client,
            next.screen,
            next.old.as_ref(),
            next.new.as_ref(),
        )
        .ok_or("cursor endpoints")?;
        frames.submit_cursor(front, motion.damage(), next.screen, || publish(motion))?;
        self.pending = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::virtio::frames::{Action, Presentation::Cursor};

    const CLIENT: Region = Region {
        x: 10,
        y: 20,
        width: 40,
        height: 30,
    };
    const SCREEN: Region = Region {
        x: 0,
        y: 0,
        width: 128,
        height: 96,
    };

    fn ink(x: u32) -> CursorMask {
        let mut mask = CursorMask {
            x,
            ..Default::default()
        };
        mask.rows[0] = 1;
        mask
    }

    #[test]
    fn only_a_retired_flush_releases_the_next_move() {
        let mut q = CursorQueue::default();
        let mut frames = Frames::default();
        let (a, b, c, d) = (ink(1), ink(3), ink(35), ink(7));
        q.enqueue(CLIENT, SCREEN, Some(&a), Some(&b)).unwrap();
        q.submit(&mut frames, 0, |_| Ok(())).unwrap();
        q.enqueue(CLIENT, SCREEN, Some(&b), Some(&c)).unwrap();
        assert!(!q.is_empty() && frames.cursor_slot() == Some(0));
        q.submit(&mut frames, 0, |_| panic!()).unwrap();
        assert!(frames.complete(1).is_err());
        let first = Region {
            x: 11,
            y: 20,
            width: 3,
            height: 1,
        };
        assert!(
            matches!(frames.complete(0), Ok((None, Action::Flush(0, Cursor {damage, screen: SCREEN}))) if damage == first)
        );
        q.enqueue(CLIENT, SCREEN, Some(&c), Some(&d)).unwrap();
        q.submit(&mut frames, 0, |_| panic!()).unwrap();
        assert!(matches!(
            frames.complete(0),
            Ok((Some(Cursor { .. }), Action::Wait))
        ));
        assert!(!q.is_empty() && frames.is_empty());
        // C was never visible. Including it in damage would span 33 columns.
        let second = Region {
            x: 13,
            y: 20,
            width: 5,
            height: 1,
        };
        q.submit(&mut frames, 0, |motion| {
            assert_eq!(motion.damage(), second);
            assert_eq!(motion.erased_pixels(), 1);
            Ok(())
        })
        .unwrap();
        assert!(
            matches!(frames.complete(0), Ok((None, Action::Flush(0, Cursor {damage, screen: SCREEN}))) if damage == second)
        );
        assert!(matches!(
            frames.complete(0),
            Ok((Some(Cursor { .. }), Action::Wait))
        ));
        assert!(q.is_empty());
        assert!(frames.complete(0).is_err());
    }

    #[test]
    fn cursor_waits_for_both_frame_slots_and_cancels_pending_round_trips() {
        let mut q = CursorQueue::default();
        let mut frames = Frames::default();
        let frame = Frame {
            count: 3,
            dst: CLIENT,
            screen: SCREEN,
            mask: None,
        };
        frames.push(frame).unwrap();
        frames.push(frame).unwrap();
        let a = ink(2);
        q.enqueue(CLIENT, SCREEN, None, Some(&a)).unwrap();
        for slot in [1, 0, 0, 1, 1] {
            q.submit(&mut frames, 0, |_| panic!()).unwrap();
            frames.complete(slot).unwrap();
        }
        assert!(frames.is_empty());
        q.enqueue(CLIENT, SCREEN, Some(&a), None).unwrap();
        assert!(q.is_empty());
        q.enqueue(CLIENT, SCREEN, None, Some(&a)).unwrap();
        q.submit(&mut frames, 0, |_| Ok(())).unwrap();
        q.enqueue(CLIENT, SCREEN, Some(&a), None).unwrap();
        q.enqueue(CLIENT, SCREEN, None, Some(&a)).unwrap();
        assert!(q.is_empty() && frames.cursor_slot() == Some(0));
        assert!(matches!(
            frames.complete(0),
            Ok((None, Action::Flush(0, Cursor { .. })))
        ));
        assert!(matches!(
            frames.complete(0),
            Ok((Some(Cursor { .. }), Action::Wait))
        ));
        assert!(q.is_empty());
    }

    #[test]
    fn only_a_matching_full_frame_supersedes_a_pending_destination() {
        let mut q = CursorQueue::default();
        let mut frames = Frames::default();
        let (a, b) = (ink(1), ink(7));
        q.enqueue(CLIENT, SCREEN, None, Some(&a)).unwrap();
        assert!(q.submit(&mut frames, 2, |_| panic!()).is_err());
        assert!(frames.is_empty());
        q.submit(&mut frames, 1, |_| Ok(())).unwrap();
        q.enqueue(CLIENT, SCREEN, Some(&a), Some(&b)).unwrap();
        let frame = Frame {
            count: 3,
            dst: CLIENT,
            screen: SCREEN,
            mask: Some(b),
        };
        assert!(!q.published(&Frame {
            mask: Some(a),
            ..frame
        }));
        assert!(!q.published(&Frame {
            dst: Region { x: 11, ..CLIENT },
            ..frame
        }));
        assert!(!q.published(&Frame {
            screen: Region::full(128, 100),
            ..frame
        }));
        assert!(q.covered_by(&frame));
        frames.push(frame).unwrap();
        assert!(q.published(&frame));
        assert!(q.is_empty());
        assert_eq!(frames.cursor_slot(), Some(1));
        assert!(matches!(frames.complete(0), Ok((None, Action::Wait))));
        assert!(matches!(
            frames.complete(1),
            Ok((None, Action::Flush(1, Cursor { .. })))
        ));
        assert!(
            matches!(frames.complete(1), Ok((Some(Cursor {..}), Action::Blit(0, f))) if f.mask == Some(b))
        );
        // Later input starts at the destination carried by the frame.
        q.enqueue(CLIENT, SCREEN, Some(&b), None).unwrap();
        q.submit(&mut frames, 1, |_| panic!()).unwrap();
        frames.complete(0).unwrap();
        frames.complete(0).unwrap();
        q.submit(&mut frames, 0, |motion| {
            assert_eq!(motion.damage().x, CLIENT.x + b.x);
            Ok(())
        })
        .unwrap();
        assert_eq!(frames.cursor_slot(), Some(0));
    }

    #[test]
    fn invalid_or_failed_publication_preserves_the_pending_erase() {
        let mut q = CursorQueue::default();
        let a = ink(1);
        let b = ink(3);
        q.enqueue(CLIENT, SCREEN, Some(&a), Some(&b)).unwrap();
        assert!(q.enqueue(CLIENT, SCREEN, Some(&a), None).is_err());
        assert!(q.enqueue(CLIENT, SCREEN, Some(&b), Some(&ink(40))).is_err());
        assert!(
            q.enqueue(CLIENT, Region::full(120, 80), Some(&b), None)
                .is_err()
        );
        let mut frames = Frames::default();
        assert_eq!(q.submit(&mut frames, 0, |_| Err("offline")), Err("offline"));
        assert!(frames.complete(0).is_err());
        q.enqueue(CLIENT, SCREEN, Some(&b), None).unwrap();
        q.submit(&mut frames, 0, |motion| {
            assert_eq!(
                motion.damage(),
                Region {
                    x: 11,
                    y: 20,
                    width: 1,
                    height: 1
                }
            );
            Ok(())
        })
        .unwrap();
        assert!(matches!(
            frames.complete(0),
            Ok((None, Action::Flush(0, Cursor { .. })))
        ));
        assert!(matches!(
            frames.complete(0),
            Ok((Some(Cursor { .. }), Action::Wait))
        ));
        assert!(q.is_empty());
    }
}
