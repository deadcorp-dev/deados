//! Capture a single offscreen request while the desktop is quiescent.
//! No application pointer survives the synchronous return.
use super::World;
use deados_abi as abi;

impl World {
    // Keep the 12 KiB output off the stack of unrelated operations.
    #[inline(never)]
    fn render_canvas(&mut self, slot: usize, cursor: u64, address: u64) -> Option<u64> {
        let size = size_of::<abi::LabRenderCanvas>() as u64;
        use deados_kernel::graphics::intel_3d::{Batch, Case};
        let input = address.checked_add(core::mem::offset_of!(abi::LabRenderCanvas, rgb) as u64)?;
        let (points, faces);
        let (batch, scene) = if cursor == abi::LAB_RASTER_TAG {
            points = self.read::<abi::LabRaster>(slot, input).ok()?;
            (Batch::raster(&points)?, abi::LAB_RASTER_SCENE)
        } else {
            faces = self.read::<abi::LabFaces>(slot, input).ok()?;
            (
                Batch::canvas(faces.get(..usize::from(cursor as u8))?)?,
                abi::LAB_CANVAS_SCENE,
            )
        };
        self.prepare_user_write(slot, address, size).ok()?;
        let mut frame = abi::LabRenderCanvas {
            frequency: self.clock.frequency(),
            ticks: 0,
            sequence: 0,
            scene,
            rgb: [0; 64 * 64 * 3],
        };
        self.display
            .render_offscreen(self.pids[slot], Case::Batch(batch), &mut frame)?;
        self.write(slot, address, &frame).ok()?;
        Some(size)
    }

    #[inline(never)]
    fn render_shade(&mut self, slot: usize, address: u64, cursor: u64) -> Option<u64> {
        use deados_kernel::graphics::intel_3d::{Batch, Case};
        let size = size_of::<abi::LabShadedCanvas>() as u64;
        let input = address.checked_add(core::mem::offset_of!(abi::LabShadedCanvas, rgb) as u64)?;
        let (params, texture, words, pair);
        let (batch, scene) = if cursor == abi::LAB_PAIR_TAG {
            pair = self.read::<abi::LabWordPair>(slot, input).ok()?;
            let first = &pair.first;
            (
                Batch::word_pair(first.base, &first.operations, &first.values, &pair.second)?,
                abi::LAB_PAIR_SCENE,
            )
        } else if cursor == abi::LAB_WORDS_TAG {
            words = self.read::<abi::LabWords>(slot, input).ok()?;
            (
                Batch::words(words.base, &words.operations, &words.values)?,
                abi::LAB_WORDS_SCENE,
            )
        } else if matches!(cursor, abi::LAB_TEXTURE_TAG | abi::LAB_LINEAR_TAG) {
            texture = self.read::<abi::LabTexture>(slot, input).ok()?;
            (
                Batch::texture(
                    &texture.shade.points,
                    &texture.shade.planes,
                    &texture.texels,
                    cursor == abi::LAB_LINEAR_TAG,
                )?,
                if cursor == abi::LAB_LINEAR_TAG {
                    abi::LAB_LINEAR_SCENE
                } else {
                    abi::LAB_TEXTURE_SCENE
                },
            )
        } else {
            params = self.read::<abi::LabShade>(slot, input).ok()?;
            (
                Batch::shade(&params.points, &params.planes)?,
                abi::LAB_SHADE_SCENE,
            )
        };
        self.prepare_user_write(slot, address, size).ok()?;
        let mut frame = abi::LabShadedCanvas {
            frequency: self.clock.frequency(),
            ticks: 0,
            sequence: 0,
            scene,
            rgb: [0; 64 * 64 * 4],
        };
        self.display
            .render_offscreen(self.pids[slot], Case::Batch(batch), &mut frame)?;
        self.write(slot, address, &frame).ok()?;
        Some(size)
    }

    #[inline(never)]
    pub(super) fn render_rgba(
        &mut self,
        slot: usize,
        address: u64,
        cursor: u64,
        window: Option<(u32, u64)>,
    ) -> Option<u64> {
        use deados_kernel::graphics::intel_3d::{Batch, Case};
        let size = size_of::<abi::LabRgbaCanvas>() as u64;
        let input = address.checked_add(core::mem::offset_of!(abi::LabRgbaCanvas, rgb) as u64)?;
        let captured;
        let shade = if window.is_some() {
            captured = None;
            self.read::<abi::LabShade>(slot, input).ok()?
        } else {
            let texture = self.read::<abi::LabTexture>(slot, input).ok()?;
            captured = Some(texture.texels);
            texture.shade
        };
        self.prepare_user_write(slot, address, size).ok()?;
        let texels = if let Some((id, ticket)) = window {
            use deados_kernel::graphics::memory::gpu::Kind;
            let (
                Kind::Texture {
                    width: 16,
                    height: 16,
                    levels: 1,
                },
                _,
                bytes,
            ) = self.gpu.view(self.pids[slot], id, ticket).ok()?
            else {
                return None;
            };
            // SAFETY: Pages starts at a page boundary. All bit patterns
            // are valid u32s, and this immutable borrow ends before retire.
            let bytes: &[u8; 1024] = bytes.try_into().ok()?;
            unsafe { &*bytes.as_ptr().cast::<[u32; 256]>() }
        } else {
            captured.as_ref()?
        };
        let linear = cursor == abi::LAB_RGBA_LINEAR_TAG;
        let batch = if matches!(
            cursor,
            abi::LAB_PROJECT_LINEAR_TAG | abi::LAB_PROJECT_TRUNC_TAG
        ) {
            Batch::projected_linear(
                &shade.points,
                &shade.planes,
                texels,
                cursor == abi::LAB_PROJECT_TRUNC_TAG,
            )
        } else if cursor == abi::LAB_PROJECT_TAG {
            Batch::projected(&shade.points, &shade.planes, texels)
        } else {
            Batch::rgba(&shade.points, &shade.planes, texels, linear)
        }?;
        let mut frame = abi::LabRgbaCanvas {
            frequency: self.clock.frequency(),
            ticks: 0,
            sequence: 0,
            scene: if cursor == abi::LAB_PROJECT_TRUNC_TAG {
                abi::LAB_PROJECT_TRUNC_SCENE
            } else if cursor == abi::LAB_PROJECT_LINEAR_TAG {
                abi::LAB_PROJECT_LINEAR_SCENE
            } else if cursor == abi::LAB_PROJECT_TAG {
                abi::LAB_PROJECT_SCENE
            } else if linear {
                abi::LAB_RGBA_LINEAR_SCENE
            } else {
                abi::LAB_RGBA_SCENE
            },
            rgb: [0; 4096 * 4 + 512],
        };
        self.display
            .render_offscreen(self.pids[slot], Case::Batch(batch), &mut frame)?;
        self.write(slot, address, &frame).ok()?;
        Some(size)
    }

    // The graphics service checks the allowed subset before calling.
    // Only the separately gated development service may request test
    // scenes or batches. Both use identical capture and driver checks.
    pub(super) fn render_scene(
        &mut self,
        slot: usize,
        cursor: u64,
        address: u64,
        size: u64,
    ) -> Option<u64> {
        match cursor {
            _ if matches!(
                cursor,
                abi::LAB_RGBA_TAG
                    | abi::LAB_RGBA_LINEAR_TAG
                    | abi::LAB_PROJECT_TAG
                    | abi::LAB_PROJECT_LINEAR_TAG
                    | abi::LAB_PROJECT_TRUNC_TAG
            ) && size == size_of::<abi::LabRgbaCanvas>() as u64 =>
            {
                self.render_rgba(slot, address, cursor, None)
            }
            _ if matches!(
                cursor,
                abi::LAB_SHADE_TAG
                    | abi::LAB_TEXTURE_TAG
                    | abi::LAB_LINEAR_TAG
                    | abi::LAB_WORDS_TAG
                    | abi::LAB_PAIR_TAG
            ) && size == size_of::<abi::LabShadedCanvas>() as u64 =>
            {
                self.render_shade(slot, address, cursor)
            }
            _ if size == size_of::<abi::LabRenderCanvas>() as u64
                && (cursor & !0xff == abi::LAB_CANVAS_TAG || cursor == abi::LAB_RASTER_TAG) =>
            {
                self.render_canvas(slot, cursor, address)
            }
            _ if size == size_of::<abi::LabRenderScene>() as u64 => {
                use deados_kernel::graphics::intel_3d::{Batch, Case, Triangle};
                let faces;
                let (scene, case) = if cursor & !0x3ff == abi::LAB_BATCH_TAG {
                    // Copy once before preparing any output or touching the device.
                    let input = address
                        .checked_add(core::mem::offset_of!(abi::LabRenderScene, rgb) as u64)?;
                    faces = self.read::<abi::LabFaces>(slot, input).ok()?;
                    let count = usize::from(cursor as u8);
                    let batch = Batch::new((cursor >> 8) as u8, faces.get(..count)?)?;
                    (abi::LAB_BATCH_SCENE, Case::Batch(batch))
                } else if cursor & 0xffff_0000_0000_0000 == abi::LAB_TRIANGLE_TAG {
                    let [x0, y0, x1, y1, x2, y2, _, _] = cursor.to_le_bytes();
                    let triangle = Triangle::new([[x0, y0], [x1, y1], [x2, y2]])?;
                    (abi::LAB_TRIANGLE_SCENE, Case::Moving(triangle))
                } else {
                    (cursor as u32, *Case::ALL.get(cursor as usize)?)
                };
                self.prepare_user_write(slot, address, size).ok()?;
                let mut frame = abi::LabRenderScene {
                    frequency: self.clock.frequency(),
                    ticks: 0,
                    sequence: 0,
                    scene,
                    rgb: [0; 32 * 32 * 3],
                };
                self.display
                    .render_offscreen(self.pids[slot], case, &mut frame)?;
                self.write(slot, address, &frame).ok()?;
                Some(size)
            }
            _ => None,
        }
    }
}
