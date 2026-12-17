//! Only the damage, publication identities and fence survive a round trip.
//! No arena offsets or addresses are ever part of the compositor stream.
use super::*;
use crate::graphics::present::Damage;
use deados_abi::compositor::*;

/// The arena only promises byte alignment. Keep its packed data separate
/// from the word-aligned descriptors and paint-snapshot scratch row.
pub enum Fragment<'a> {
    Pixels(&'a [u8]),
    Words(&'a [u32]),
}

pub struct Scene {
    pub(super) count: usize,
    pub(super) layers: [Option<SceneLayer>; WINDOWS],
    pub(super) frame: Frame,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            count: 0,
            layers: [None; WINDOWS],
            frame: Frame::default(),
        }
    }
}

pub struct Frame {
    pub(super) full: bool,
    pub(super) damage: Damage,
    leases: [Option<(u32, u32)>; WINDOWS],
    fence: u64,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            full: false,
            damage: Damage::default(),
            leases: [None; WINDOWS],
            fence: 0,
        }
    }
}

fn pixels(area: Rect) -> usize {
    (area.right - area.left) as usize * (area.bottom - area.top) as usize
}

fn descriptor(r: Rect, tag: u32) -> [u32; BOX_WORDS] {
    [
        r.left as _,
        r.top as _,
        (r.right - r.left) as _,
        (r.bottom - r.top) as _,
        tag,
    ]
}

fn clipped(layer: &SceneLayer, damage: Rect) -> Option<Rect> {
    let v = intersect(layer.visible, damage);
    (v.left < v.right && v.top < v.bottom).then_some(v)
}

// Opaque BGRX layers fully beneath a covering window cannot affect this
// rectangle. Keep original indices so disjoint boxes share a single lease.
fn contributors(
    layers: &[Option<SceneLayer>],
    damage: Rect,
) -> impl Iterator<Item = (usize, &SceneLayer, Rect)> {
    let first = layers
        .iter()
        .rposition(|layer| {
            layer.as_ref().is_some_and(|layer| {
                let v = layer.visible;
                v.left <= damage.left
                    && v.top <= damage.top
                    && v.right >= damage.right
                    && v.bottom >= damage.bottom
            })
        })
        .unwrap_or(0);
    layers
        .iter()
        .enumerate()
        .skip(first)
        .filter_map(move |(i, layer)| {
            let layer = layer.as_ref()?;
            Some((i, layer, clipped(layer, damage)?))
        })
}

impl Scene {
    pub fn input_words(&self) -> usize {
        let mut words = HEADER;
        for &damage in self.frame.damage.rectangles() {
            words += BOX_WORDS;
            for (_, _, area) in contributors(&self.layers[..self.count], damage) {
                words += BOX_WORDS + pixels(area);
            }
        }
        words
    }

    pub fn frame(&self) -> &Frame {
        &self.frame
    }
}

impl Frame {
    pub fn fence(&self) -> u64 {
        self.fence
    }

    pub fn output_words(&self) -> usize {
        self.damage.rectangles().iter().copied().map(pixels).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32k::session::tests::{session, window};

    struct Screen;
    impl Pixels for Screen {
        fn retains_frame(&self) -> bool {
            true
        }
        fn dimensions(&self) -> (u32, u32) {
            (320, 240)
        }
        fn read(&self, _: u32, _: u32) -> Option<u32> {
            Some(0)
        }
        fn write(&mut self, _: u32, _: u32, _: u32) {}
    }

    #[test]
    fn sizing_preserves_damage_and_only_contributors_need_leases() {
        session(|gui| {
            let below = window(gui, 1, 0);
            let above = window(gui, 2, 0);
            gui.show(1, below, 5).unwrap();
            gui.show(2, above, 5).unwrap();
            let mut cursor = Cursor::new(320, 240).unwrap();
            let mut screen = Screen;
            let mut scene = Scene::default();
            gui.prepare_scene(&screen, &cursor, &mut scene);
            gui.retry_scene(&scene);
            gui.prepare_scene(&screen, &cursor, &mut scene);
            assert!(scene.frame.full);
            assert_eq!(scene.frame.output_words(), 320 * 240);
            gui.invalidate_frame();
            gui.present(&mut screen, &mut cursor);

            let first = Rect {
                left: 5,
                top: 30,
                right: 15,
                bottom: 40,
            };
            gui.publication.pending.add(first);
            gui.prepare_scene(&screen, &cursor, &mut scene);
            assert_eq!(scene.input_words(), HEADER + 2 * BOX_WORDS + 100);
            gui.retry_scene(&scene);
            gui.publication.pending.add(Rect {
                left: 50,
                right: 60,
                ..first
            });
            gui.prepare_scene(&screen, &cursor, &mut scene);
            assert_eq!(scene.frame.output_words(), 200);
            let mut words = 0;
            let expected = scene.input_words();
            let frame = gui
                .export_scene(&mut scene, 1, |fragment| {
                    words += match fragment {
                        Fragment::Words(w) => w.len(),
                        Fragment::Pixels(p) => p.len() / 4,
                    };
                    Ok(())
                })
                .unwrap();
            assert_eq!(expected, HEADER + 4 * BOX_WORDS + 200);
            assert_eq!(words, expected);
            gui.destroy(1, below).unwrap();
            assert!(gui.frame_live(&frame));
            gui.destroy(2, above).unwrap();
            assert!(!gui.frame_live(&frame));
            gui.prepare_scene(&screen, &cursor, &mut scene);
            assert_eq!(scene.input_words(), HEADER + BOX_WORDS);
        });
    }
}

impl Session<'_> {
    /// Sizing consumed the old footprints. Preserve those exact changes
    /// alongside damage that arrives while the consumer grows its buffer.
    pub fn retry_scene(&mut self, scene: &Scene) {
        if scene.frame.full {
            self.invalidate_frame();
        } else {
            for &rect in scene.frame.damage.rectangles() {
                self.publication.pending.add(rect);
            }
        }
    }

    /// Copy only published pixels. Never copy a working client and overwrite
    /// it later, even on a failed transfer. Each damaged pixel of a layer is
    /// sent at most once, so the arena size bounds aggregate source data.
    pub fn export_scene(
        &self,
        scene: &mut Scene,
        fence: u64,
        mut put: impl FnMut(Fragment<'_>) -> Result<(), ()>,
    ) -> Result<Frame, ()> {
        let boxes = scene.frame.damage.rectangles();
        if boxes.is_empty() || matches!(fence, 0 | u64::MAX) {
            return Err(());
        }
        put(Fragment::Words(&[
            fence as u32,
            (fence >> 32) as u32,
            boxes.len() as u32,
        ]))?;
        let has_snapshot = scene.layers[..scene.count]
            .iter()
            .flatten()
            .any(|l| l.paint_snapshot.is_some());
        for &damage in boxes {
            let count = contributors(&scene.layers[..scene.count], damage).count();
            put(Fragment::Words(&descriptor(damage, count as u32)))?;
            for (i, layer, v) in contributors(&scene.layers[..scene.count], damage) {
                scene.frame.leases[i] = Some((layer.owner, layer.id));
                put(Fragment::Words(&descriptor(v, layer.id)))?;
                let width = (v.right - v.left) as usize;
                if layer.paint_snapshot.is_none() && width == layer.width as usize {
                    let start = layer.offset(v.left, v.top);
                    put(Fragment::Pixels(&self.arena[start..start + pixels(v) * 4]))?;
                } else if has_snapshot && layer.paint_snapshot.is_some() {
                    self.export_snapshot_rows(layer, v, &mut put)?;
                } else {
                    for y in v.top..v.bottom {
                        let start = layer.offset(v.left, y);
                        put(Fragment::Pixels(&self.arena[start..start + width * 4]))?;
                    }
                }
            }
        }
        scene.frame.fence = fence;
        Ok(core::mem::take(&mut scene.frame))
    }

    #[inline(never)]
    fn export_snapshot_rows(
        &self,
        layer: &SceneLayer,
        v: Rect,
        put: &mut impl FnMut(Fragment<'_>) -> Result<(), ()>,
    ) -> Result<(), ()> {
        let mut row = [0; 8192];
        for y in v.top..v.bottom {
            layer.composite(self.arena, y, v, &mut row);
            put(Fragment::Words(&row[v.left as usize..v.right as usize]))?;
        }
        Ok(())
    }

    pub fn frame_live(&self, frame: &Frame) -> bool {
        frame
            .leases
            .iter()
            .flatten()
            .all(|&(owner, id)| self.index(owner, id).is_ok())
    }

    /// The caller preflights the entire private return buffer. All writes
    /// stay in the display back buffer until the last row has arrived.
    pub fn present_frame(
        &self,
        frame: &Frame,
        display: &mut impl Pixels,
        cursor: &mut Cursor,
        mut read: impl FnMut(&mut [u32]) -> Result<(), ()>,
    ) -> Result<(), ()> {
        let shape = self.cursor_shape();
        if display.dimensions() != (self.width, self.height)
            || (!frame.full && (!display.retains_frame() || !cursor.retained_shape(shape)))
        {
            return Err(());
        }
        cursor
            .begin_composite(self.width, self.height, shape, frame.full)
            .map_err(|_| ())?;
        display.begin_frame();
        let rects = frame.damage.rectangles();
        let max_span = rects
            .iter()
            .map(|r| (r.right - r.left) as usize)
            .max()
            .unwrap_or(0);
        if max_span <= 256 {
            present_frame_rows::<256>(rects, display, cursor, &mut read)?;
        } else {
            present_frame_rows::<8192>(rects, display, cursor, &mut read)?;
        }
        display.finish_frame();
        Ok(())
    }
}

#[inline(never)]
fn present_frame_rows<const N: usize>(
    rects: &[Rect],
    display: &mut impl Pixels,
    cursor: &mut Cursor,
    read: &mut impl FnMut(&mut [u32]) -> Result<(), ()>,
) -> Result<(), ()> {
    let mut row = [0u32; N];
    for &r in rects {
        let span = &mut row[..(r.right - r.left) as usize];
        for y in r.top..r.bottom {
            read(span)?;
            cursor.composite_row(y as u32, r.left, span);
            display.write_row(r.left as u32, y as u32, span);
        }
    }
    Ok(())
}
