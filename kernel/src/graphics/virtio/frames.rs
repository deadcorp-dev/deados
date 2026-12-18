//! Only the oldest presentation owns scanout through its flush.
//! A younger draw can finish first, including during a cursor update.
use super::{CHAINS, Region};
use crate::graphics::present::CursorMask;
const _: () = assert!(CHAINS == 2);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Drawing,
    Ready,
    Blitting,
    Flushing,
}

#[derive(Clone, Copy)]
pub struct Frame {
    pub count: usize,
    pub dst: Region,
    pub screen: Region,
    pub mask: Option<CursorMask>,
}

#[derive(Clone, Copy)]
pub enum Presentation {
    Client(Frame),
    Cursor { damage: Region, screen: Region },
}
use Presentation::{Client, Cursor};

pub enum Action {
    Wait,
    Blit(usize, Frame),
    Flush(usize, Presentation),
}

#[derive(Default)]
pub struct Frames {
    first: usize,
    slots: [Option<(Presentation, Stage)>; CHAINS],
}

impl Frames {
    pub fn len(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    pub fn is_empty(&self) -> bool {
        self.slots[self.first].is_none()
    }

    pub fn next_slot(&self) -> Option<usize> {
        if self.is_empty() {
            Some(0)
        } else if self.slots[self.first ^ 1].is_none() {
            Some(self.first ^ 1)
        } else {
            None
        }
    }

    pub fn cursor_slot(&self) -> Option<usize> {
        matches!(self.slots[self.first], Some((Cursor { .. }, _))).then_some(self.first)
    }

    /// The cursor reads the last published color. Keep its matching
    /// chain until flush completion so only the other color can be drawn.
    pub(super) fn submit_cursor(
        &mut self,
        front: usize,
        damage: Region,
        screen: Region,
        publish: impl FnOnce() -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        if !self.is_empty() || front >= CHAINS {
            return Err("cursor slot");
        }
        publish()?;
        self.first = front;
        self.slots[front] = Some((Cursor { damage, screen }, Stage::Blitting));
        Ok(())
    }

    /// The first packet can combine its draw and blit. While another
    /// frame owns scanout the packet must target a private surface only.
    pub fn push(&mut self, frame: Frame) -> Result<(), &'static str> {
        let slot = self.next_slot().ok_or("presentation queue full")?;
        let stage = if self.is_empty() {
            self.first = slot;
            Stage::Blitting
        } else {
            Stage::Drawing
        };
        self.slots[slot] = Some((Client(frame), stage));
        Ok(())
    }

    /// A returned presentation has finished its flush. A new stage may need
    /// submission even if the completion came from the other slot.
    pub fn complete(
        &mut self,
        slot: usize,
    ) -> Result<(Option<Presentation>, Action), &'static str> {
        let entry = self.slots.get_mut(slot).ok_or("frame slot")?;
        let (item, stage) = entry.as_mut().ok_or("unexpected frame")?;
        match *stage {
            Stage::Drawing => *stage = Stage::Ready,
            Stage::Blitting if slot == self.first => {
                *stage = Stage::Flushing;
                return Ok((None, Action::Flush(slot, *item)));
            }
            Stage::Flushing if slot == self.first => {
                let retired = *item;
                *entry = None;
                self.first ^= 1;
                return Ok((Some(retired), self.start_blit()));
            }
            _ => return Err("unexpected frame completion"),
        }
        Ok((None, self.start_blit()))
    }

    pub fn flushing(&self, slot: usize) -> bool {
        matches!(self.slots[slot], Some((_, Stage::Flushing)))
    }

    fn start_blit(&mut self) -> Action {
        if let Some((Client(frame), stage @ Stage::Ready)) = self.slots[self.first].as_mut() {
            *stage = Stage::Blitting;
            return Action::Blit(self.first, *frame);
        }
        Action::Wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(count: usize) -> Frame {
        Frame {
            count,
            dst: Region::full(8, 8),
            screen: Region::full(1024, 768),
            mask: None,
        }
    }

    #[test]
    fn younger_frame_never_blits_before_older_flush() {
        // Complete the private draw before, between or after the two
        // completions for the primary draw/blit and flush.
        for when in 0..3 {
            let mut q = Frames::default();
            q.push(frame(3)).unwrap();
            q.push(frame(6)).unwrap();
            assert!(q.push(frame(9)).is_err());
            if when == 0 {
                assert!(matches!(q.complete(1), Ok((None, Action::Wait))));
                assert!(q.complete(1).is_err());
            }
            assert!(matches!(q.complete(0), Ok((None, Action::Flush(0, _)))));
            if when == 1 {
                assert!(matches!(q.complete(1), Ok((None, Action::Wait))));
            }
            assert_eq!(q.next_slot(), None);
            let (done, mut action) = q.complete(0).unwrap();
            assert!(matches!(done, Some(Client(Frame { count: 3, .. }))));
            if when == 2 {
                assert!(matches!(action, Action::Wait));
                action = q.complete(1).unwrap().1;
            }
            assert!(matches!(action, Action::Blit(1, Frame { count: 6, .. })));
            assert_eq!(q.next_slot(), Some(0));
            q.push(frame(9)).unwrap();
            assert!(matches!(q.complete(0), Ok((None, Action::Wait))));
            assert!(matches!(q.complete(1), Ok((None, Action::Flush(1, _)))));
            assert!(matches!(
                q.complete(1),
                Ok((
                    Some(Client(Frame { count: 6, .. })),
                    Action::Blit(0, Frame { count: 9, .. })
                ))
            ));
            assert!(matches!(q.complete(0), Ok((None, Action::Flush(0, _)))));
            assert!(matches!(
                q.complete(0),
                Ok((Some(Client(Frame { count: 9, .. })), Action::Wait))
            ));
            assert!(q.is_empty());
            assert!(q.complete(0).is_err());
            assert!(q.complete(usize::MAX).is_err());
        }
    }

    #[test]
    fn cursor_owns_its_color_until_flush_in_every_completion_order() {
        let damage = Region::full(3, 5);
        let screen = Region::full(1024, 768);
        for front in 0..2 {
            let other = front ^ 1;
            // The private draw can finish before the cursor draw,
            // during its flush or after the flush retires.
            for when in 0..3 {
                let mut q = Frames::default();
                q.submit_cursor(front, damage, screen, || Ok(())).unwrap();
                assert_eq!(q.cursor_slot(), Some(front));
                assert_eq!(q.next_slot(), Some(other));
                assert!(q.submit_cursor(other, damage, screen, || panic!()).is_err());
                q.push(frame(6)).unwrap();
                assert_eq!(q.next_slot(), None);
                if when == 0 {
                    assert!(matches!(q.complete(other), Ok((None, Action::Wait))));
                    assert!(q.complete(other).is_err());
                }
                assert!(matches!(q.complete(front),
                    Ok((None, Action::Flush(i, Cursor {damage: d, screen: s})))
                        if i == front && d == damage && s == screen));
                if when == 1 {
                    assert!(matches!(q.complete(other), Ok((None, Action::Wait))));
                }
                assert!(q.flushing(front));
                assert_eq!(q.next_slot(), None);
                let (done, mut action) = q.complete(front).unwrap();
                assert!(matches!(done, Some(Cursor { .. })));
                assert_eq!(q.cursor_slot(), None);
                assert_eq!(q.next_slot(), Some(front));
                if when == 2 {
                    assert!(matches!(action, Action::Wait));
                    action = q.complete(other).unwrap().1;
                }
                assert!(matches!(action, Action::Blit(i, Frame {count:6,..}) if i == other));
                assert!(matches!(
                    q.complete(other),
                    Ok((None, Action::Flush(_, Client(_))))
                ));
                assert!(matches!(
                    q.complete(other),
                    Ok((Some(Client(_)), Action::Wait))
                ));
                assert!(q.is_empty());
            }
        }
    }

    #[test]
    fn masked_primary_and_overlapping_draw_keep_their_own_blits() {
        let mut q = Frames::default();
        for x in [2, 5] {
            let mut f = frame(3);
            f.mask = Some(CursorMask {
                x,
                ..Default::default()
            });
            q.push(f).unwrap();
        }
        assert!(matches!(q.complete(1), Ok((None, Action::Wait))));
        let (None, Action::Flush(0, Client(first))) = q.complete(0).unwrap() else {
            panic!()
        };
        assert_eq!(first.mask.unwrap().x, 2);
        let (Some(_), Action::Blit(1, second)) = q.complete(0).unwrap() else {
            panic!()
        };
        assert_eq!(second.mask.unwrap().x, 5);
        assert!(matches!(q.complete(1), Ok((None, Action::Flush(1, _)))));
        assert!(matches!(q.complete(1), Ok((Some(_), Action::Wait))));
        assert!(q.is_empty());
    }

    #[test]
    fn idle_queue_returns_to_combined_primary_draw_after_either_slot() {
        let mut q = Frames::default();
        for _ in 0..3 {
            q.push(frame(3)).unwrap();
            assert!(matches!(q.complete(0), Ok((None, Action::Flush(0, _)))));
            q.push(frame(6)).unwrap();
            assert!(matches!(q.complete(0), Ok((Some(_), Action::Wait))));
            assert!(matches!(q.complete(1), Ok((None, Action::Blit(1, _)))));
            assert!(matches!(q.complete(1), Ok((None, Action::Flush(1, _)))));
            assert!(matches!(q.complete(1), Ok((Some(_), Action::Wait))));
            assert_eq!(q.next_slot(), Some(0));
        }
    }
}
