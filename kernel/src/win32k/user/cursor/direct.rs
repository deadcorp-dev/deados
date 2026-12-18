//! During direct presentation the GPU owns the client underlay. Keep
//! immediate desktop writes, including their bounding boxes, outside it.
use super::{Cursor, CursorMask, Error, Pixels};
use crate::graphics::virtio::Region;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Above,
    Below,
    Left,
    Right,
}

struct Outside<'a, P> {
    surface: &'a mut P,
    client: Region,
    pending: Option<Side>,
}

impl<P> Outside<'_, P> {
    fn side(&self, x: u32, y: u32) -> Option<Side> {
        let r = self.client;
        if y < r.y {
            Some(Side::Above)
        } else if y - r.y >= r.height {
            Some(Side::Below)
        } else if x < r.x {
            Some(Side::Left)
        } else if x - r.x >= r.width {
            Some(Side::Right)
        } else {
            None
        }
    }
}

impl<P: Pixels> Pixels for Outside<'_, P> {
    fn dimensions(&self) -> (u32, u32) {
        self.surface.dimensions()
    }

    fn read(&self, x: u32, y: u32) -> Option<u32> {
        if self.side(x, y).is_some() {
            self.surface.read(x, y)
        } else {
            // Mark this ink as visible for mask(). The color is unused
            // until restore_client refreshes it with composite_row.
            Some(0)
        }
    }

    fn write(&mut self, x: u32, y: u32, pixel: u32) {
        let Some(side) = self.side(x, y) else { return };
        // At a corner the union of two exterior spans can intersect
        // the client and transfer stale CPU pixels to the scanout.
        if self.pending.is_some_and(|s| s != side) {
            self.flush_writes();
        }
        self.pending = Some(side);
        self.surface.write(x, y, pixel);
    }

    fn flush_writes(&mut self) {
        if self.pending.take().is_some() {
            self.surface.flush_writes();
        }
    }
}

impl Cursor {
    /// Move over a published GPU client. Apply both masks on the GPU
    /// and restore its color before any ordinary CPU cursor operation.
    pub fn move_direct(
        &mut self,
        surface: &mut impl Pixels,
        client: Region,
        dx: i32,
        dy: i32,
    ) -> Result<(Option<CursorMask>, Option<CursorMask>), Error> {
        let mask = |cursor: &Cursor| cursor.mask(client.x, client.y, client.width, client.height);
        let old = mask(self);
        self.move_relative(
            &mut Outside {
                surface,
                client,
                pending: None,
            },
            dx,
            dy,
        )?;
        Ok((old, mask(self)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Desktop {
        pixels: [[u32; 64]; 64],
        pending: Option<Region>,
        direct: bool,
    }

    fn inside(x: u32, y: u32) -> bool {
        (16..48).contains(&x) && (16..48).contains(&y)
    }

    impl Pixels for Desktop {
        fn dimensions(&self) -> (u32, u32) {
            (64, 64)
        }
        fn read(&self, x: u32, y: u32) -> Option<u32> {
            assert!(!self.direct || !inside(x, y));
            Some(self.pixels[y as usize][x as usize])
        }
        fn write(&mut self, x: u32, y: u32, pixel: u32) {
            self.pixels[y as usize][x as usize] = pixel;
            let point = Region {
                x,
                y,
                width: 1,
                height: 1,
            };
            self.pending = Some(self.pending.map_or(point, |r| r.include(point)));
        }
        fn flush_writes(&mut self) {
            if let Some(r) = self.pending.take() {
                for y in r.y..r.y + r.height {
                    for x in r.x..r.x + r.width {
                        assert!(!self.direct || !inside(x, y));
                    }
                }
            }
        }
    }

    #[test]
    fn corner_transfers_exclude_the_client_and_restore_refreshes_the_underlay() {
        let mut desktop = Desktop {
            pixels: [[123; 64]; 64],
            pending: None,
            direct: false,
        };
        let mut cursor = Cursor::new(64, 64).unwrap();
        cursor.show(&mut desktop).unwrap();
        let client = Region {
            x: 16,
            y: 16,
            width: 32,
            height: 32,
        };
        desktop.direct = true;
        let mut previous = cursor.mask(16, 16, 32, 32);
        for (x, y) in [(0, 0), (13, 12), (43, 11), (43, 40), (13, 40), (23, 24)] {
            let (left, top) = cursor.position();
            let (old, new) = cursor
                .move_direct(&mut desktop, client, x - left as i32, y - top as i32)
                .unwrap();
            assert!(desktop.pending.is_none());
            assert_eq!(old, previous);
            assert_eq!(new.is_some(), x != 0);
            previous = new;
        }
        desktop.direct = false;
        for y in 16..48 {
            let row = &mut desktop.pixels[y][16..48];
            row.fill(456);
            cursor.composite_row(y as u32, 16, row);
        }
        cursor.hide(&mut desktop).unwrap();
        for (y, row) in desktop.pixels.iter().enumerate() {
            for (x, &pixel) in row.iter().enumerate() {
                assert_eq!(pixel, if inside(x as u32, y as u32) { 456 } else { 123 });
            }
        }
    }
}
