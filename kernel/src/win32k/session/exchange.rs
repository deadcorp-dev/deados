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
    split: bool,
    protected: Option<crate::graphics::virtio::Region>,
    leases: [Option<(u32, u32)>; WINDOWS],
    fence: u64,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            full: false,
            damage: Damage::default(),
            split: false,
            protected: None,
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
        .rposition(|layer| layer.as_ref().is_some_and(|layer| layer.covers(damage)))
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

    /// Keep disjoint desktop updates on either side of a direct front.
    /// The display collapses one frame into one transfer box, so submit
    /// separate rectangles when the combined box would overwrite it.
    pub fn protect(&mut self, region: crate::graphics::virtio::Region) -> bool {
        self.frame.protect(region)
    }

    pub fn frame(&self) -> &Frame {
        &self.frame
    }
}

impl Frame {
    pub fn fence(&self) -> u64 {
        self.fence
    }

    /// Only the exact retained rectangle checked before scene export
    /// can be replaced while this publication is outstanding.
    pub fn protects(&self, region: crate::graphics::virtio::Region) -> bool {
        self.protected == Some(region)
    }

    fn protect(&mut self, region: crate::graphics::virtio::Region) -> bool {
        self.protected = None;
        let outside = |r: Rect| {
            i64::from(r.right) <= i64::from(region.x)
                || i64::from(r.bottom) <= i64::from(region.y)
                || i64::from(r.left) >= i64::from(region.x) + i64::from(region.width)
                || i64::from(r.top) >= i64::from(region.y) + i64::from(region.height)
        };
        let rects = self.damage.rectangles();
        if self.full || !rects.iter().copied().all(outside) {
            return false;
        }
        self.protected = Some(region);
        self.split = rects
            .iter()
            .copied()
            .reduce(|a, b| Rect {
                left: a.left.min(b.left),
                top: a.top.min(b.top),
                right: a.right.max(b.right),
                bottom: a.bottom.max(b.bottom),
            })
            .is_some_and(|r| !outside(r));
        true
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
    fn disjoint_composition_checks_the_combined_transfer_extent() {
        let client = crate::graphics::virtio::Region {
            x: 20,
            y: 30,
            width: 40,
            height: 20,
        };
        let mut frame = Frame::default();
        assert!(frame.protect(client));
        let left = Rect {
            left: 0,
            top: 35,
            right: 20,
            bottom: 40,
        };
        frame.damage.add(left);
        assert!(frame.protect(client));
        assert!(!frame.split);
        frame.damage.add(Rect {
            left: 60,
            right: 70,
            ..left
        });
        assert!(frame.protect(client));
        assert!(frame.split);
        assert!(frame.protects(client));
        let shifted = crate::graphics::virtio::Region { x: 21, ..client };
        assert!(!frame.protects(shifted));
        assert!(!frame.protect(shifted));
        assert!(!frame.protects(client));
        let mut frame = Frame::default();
        frame.damage.add(Rect { right: 21, ..left });
        assert!(!frame.protect(client));
        assert!(
            !Frame {
                full: true,
                ..Frame::default()
            }
            .protect(client)
        );
    }

    #[test]
    fn pending_swap_preserves_damage_and_requires_unchanged_footprints() {
        session(|gui| {
            let client = window(gui, 1, 20);
            let other = window(gui, 2, 155);
            gui.show(1, client, 5).unwrap();
            gui.show(2, other, 5).unwrap();
            let mut cursor = Cursor::new(320, 240).unwrap();
            gui.present(&mut Screen, &mut cursor);
            let retained = gui.swap_client(1, client, &cursor).unwrap();
            let neighbor = gui.swap_client(2, other, &cursor).unwrap();
            let dc = gui.acquire_dc(2, other).unwrap();
            let patch = Rect {
                left: 0,
                top: 0,
                right: 12,
                bottom: 12,
            };
            gui.fill(2, dc, patch, 0x80000005).unwrap();
            assert!(gui.pending_swap(&Screen, &cursor, retained));
            assert!(!gui.pending_swap(&Screen, &cursor, neighbor));
            assert!(!gui.clean_frame());
            let mut scene = Scene::default();
            gui.prepare_scene(&Screen, &cursor, &mut scene);
            assert!(scene.protect(retained.region));
            assert!(scene.frame().output_words() > 0);
            assert!(!scene.protect(neighbor.region));
            gui.release_dc(2, dc).unwrap();

            // Even a disjoint visibility change invalidates this early proof.
            gui.show(2, other, 0).unwrap();
            assert!(gui.swap_client(1, client, &cursor) == Ok(retained));
            assert!(!gui.pending_swap(&Screen, &cursor, retained));
            gui.present(&mut Screen, &mut cursor);
            assert!(gui.pending_swap(&Screen, &cursor, retained));
            gui.invalidate_frame();
            assert!(!gui.pending_swap(&Screen, &cursor, retained));
        });
    }

    #[test]
    fn only_a_live_protected_publication_permits_a_concurrent_swap() {
        let client = crate::graphics::virtio::Region::full(32, 32);
        let mut channel = crate::graphics::compositor::Channel::default();
        channel.bind(7, 0);
        assert!(!channel.protects(client));
        let mut frame = Frame::default();
        frame.damage.add(Rect {
            left: 32,
            top: 1,
            right: 48,
            bottom: 8,
        });
        assert!(frame.protect(client));
        frame.fence = channel.begin().unwrap();
        channel.publish(1, frame);
        assert!(channel.protects(client));
        assert!(channel.request(2));
        assert!(channel.protects(client));
        channel.retire(true);
        assert!(channel.ready());
        assert!(!channel.protects(client));
        let frame = Frame {
            fence: channel.begin().unwrap(),
            full: true,
            ..Frame::default()
        };
        channel.publish(3, frame);
        assert!(!channel.protects(client));
        channel.retire(false);
        assert!(channel.idle());
    }

    #[test]
    fn rounded_corner_damage_keeps_the_lower_layer_in_scanout_and_export() {
        session(|gui| {
            gui.appearance = deados_abi::Appearance::Light;
            let below = gui
                .create(
                    1,
                    Create {
                        x: 0,
                        y: 0,
                        width: 90,
                        height: 90,
                        style: 0x80000000,
                        background: 0x345634,
                        ..Default::default()
                    },
                    &[],
                )
                .unwrap();
            let above = window(gui, 2, 10);
            gui.show(1, below, 5).unwrap();
            gui.show(2, above, 5).unwrap();
            let mut cursor = Cursor::new(320, 240).unwrap();
            extern crate std;
            let mut pixels = std::vec![0; 320 * 240 * 4];
            let mut display = Surface::new(&mut pixels, 320, 240, 1280).unwrap();
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(10, 20), Some(0x345634));
            assert_ne!(display.read(15, 20), Some(0x345634));
            assert_eq!(gui.window_at_point((10, 20)), below);
            let patch = Rect {
                left: 10,
                top: 20,
                right: 16,
                bottom: 21,
            };
            gui.publication.pending.add(patch);
            let mut scene = Scene::default();
            gui.prepare_scene(&Screen, &cursor, &mut scene);
            let mut words = std::vec::Vec::new();
            let frame = gui
                .export_scene(&mut scene, 1, |fragment| {
                    match fragment {
                        Fragment::Words(w) => words.extend_from_slice(w),
                        Fragment::Pixels(p) => words.extend(
                            p.chunks_exact(4)
                                .map(|c| u32::from_le_bytes(c.try_into().unwrap())),
                        ),
                    }
                    Ok(())
                })
                .unwrap();
            assert_eq!(words.len(), HEADER + BOX_WORDS + 2 * (BOX_WORDS + 6));
            let row = &words[words.len() - 6..];
            assert_eq!(&row[..5], &[0x345634; 5]);
            assert_eq!(Some(row[5]), display.read(15, 20));
            gui.destroy(1, below).unwrap();
            assert!(!gui.frame_live(&frame));
        });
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
        for &damage in boxes {
            let count = contributors(&scene.layers[..scene.count], damage).count();
            put(Fragment::Words(&descriptor(damage, count as u32)))?;
            for (i, layer, v) in contributors(&scene.layers[..scene.count], damage) {
                scene.frame.leases[i] = Some((layer.owner, layer.id));
                put(Fragment::Words(&descriptor(v, layer.id)))?;
                let width = (v.right - v.left) as usize;
                if layer.paint_snapshot.is_some() || !layer.covers(v) {
                    self.export_snapshot_rows(layer, &scene.layers[..i], v, &mut put)?;
                } else if width == layer.width as usize {
                    let start = layer.offset(v.left, v.top);
                    put(Fragment::Pixels(&self.arena[start..start + pixels(v) * 4]))?;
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
        below: &[Option<SceneLayer>],
        v: Rect,
        put: &mut impl FnMut(Fragment<'_>) -> Result<(), ()>,
    ) -> Result<(), ()> {
        let mut row = [0; 8192];
        for y in v.top..v.bottom {
            // The DWM stream is opaque BGRX. Resolve only the cut-out
            // corners against the same published layers as direct scanout.
            let inset = if layer.rounded {
                corner_inset(layer.bounds, y)
            } else {
                0
            };
            if inset != 0 {
                for gap in [
                    Rect {
                        right: v.right.min(layer.bounds.left + inset),
                        ..v
                    },
                    Rect {
                        left: v.left.max(layer.bounds.right - inset),
                        ..v
                    },
                ] {
                    if gap.left < gap.right {
                        row[gap.left as usize..gap.right as usize].fill(0x3a6ea5);
                        for lower in below.iter().flatten() {
                            lower.composite(self.arena, y, gap, &mut row);
                        }
                    }
                }
            }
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
        let rects = frame.damage.rectangles();
        let max_span = rects
            .iter()
            .map(|r| (r.right - r.left) as usize)
            .max()
            .unwrap_or(0);
        // Keep the cursor composite and the publication fence common
        // to every transfer. Consume each source row exactly once.
        let chunk = if frame.split { 1 } else { rects.len().max(1) };
        for group in rects.chunks(chunk) {
            display.begin_frame();
            if max_span <= 256 {
                present_frame_rows::<256>(group, display, cursor, &mut read)?;
            } else {
                present_frame_rows::<8192>(group, display, cursor, &mut read)?;
            }
            display.finish_frame();
        }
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
