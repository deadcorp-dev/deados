//! Private Sandy Bridge render-engine checkpoint and bounded triangle test.
//! No caller-provided shaders, command streams or display surfaces.
//! See Intel SNB PRM Vol 2 Part 1 (3D pipeline), Vol 4 Part 1 (RT writes).

mod batch;
pub use batch::Batch;
pub mod ring;

pub const SIDE: usize = 32;
pub const WORDS: usize = SIDE * SIDE;
pub type Page = [u32; WORDS];
pub const CLEAR: u32 = 0xff11_2233;
pub const ONE: u32 = 1.0f32.to_bits();
const NEAR: u32 = 0.25f32.to_bits();
const FAR: u32 = 0.75f32.to_bits();
const RED: u32 = 0xffff_0000;
const GREEN: u32 = 0xff00_ff00;

#[derive(Clone, Copy, Debug)]
pub enum Case<'a> {
    NearFirst,
    FarFirst,
    DepthDisabled,
    Moving(Triangle),
    Batch(Batch<'a>),
}

/// Three positive screen positions in eighths of a pixel. Both SF precision
/// modes represent this grid exactly (SNB PRM Vol 2 Part 1, sec 6.3.8).
#[derive(Clone, Copy, Debug)]
pub struct Triangle([[u8; 2]; 3]);

impl Triangle {
    pub fn new(points: [[u8; 2]; 3]) -> Option<Self> {
        let tri = Self(points);
        if points.iter().flatten().any(|&v| v == 0) || tri.edge(0, points[2].map(i32::from)) <= 0 {
            return None;
        }
        // All sample centers are (4,4) modulo eight. Reject any edge
        // whose line could contain one, keeping coverage unambiguous.
        (0..3).all(|i| tri.edge(i, [4, 4]) % 8 != 0).then_some(tri)
    }

    fn edge(self, i: usize, [x, y]: [i32; 2]) -> i32 {
        let [a, b] = self.0[i].map(i32::from);
        let [c, d] = self.0[(i + 1) % 3].map(i32::from);
        (c - a) * (y - b) - (d - b) * (x - a)
    }
}

impl Case<'_> {
    pub const ALL: [Self; 3] = [Self::NearFirst, Self::FarFirst, Self::DepthDisabled];

    pub fn side(self) -> usize {
        if let Self::Batch(b) = self {
            b.side()
        } else {
            SIDE
        }
    }

    fn depth(self) -> bool {
        !matches!(self, Self::DepthDisabled)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Object {
    Batch,
    State,
    Color,
    Depth,
    Sync,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Reloc {
    pub owner: Object,
    pub word: usize,
    pub target: Object,
    pub delta: u32,
}

/// Candidate GGTT byte offsets, with an additional guard page after each
/// writable object. This checks geometry only. Pinning, ownership and cache
/// management must still be established by the miniport before any submission.
#[derive(Clone, Copy)]
pub struct Placement {
    pub batch: u32,
    pub state: u32,
    pub color: u32,
    pub depth: u32,
    pub sync: u32,
}

impl Placement {
    fn valid(self, side: u32) -> bool {
        let target = side * side * 4 + 4096;
        // Same reserved low region and global limit as the 8460p BLT probe.
        let regions = [
            (self.batch, 4096),
            (self.state, 4096),
            (self.color, target),
            (self.depth, target),
            (self.sync, 8192),
        ];
        for (i, &(base, len)) in regions.iter().enumerate() {
            if base % 4096 != 0 || base < 32 << 20 || base > (512 << 20) - len {
                return false;
            }
            if regions[..i]
                .iter()
                .any(|&(other, size)| base < other + size && other < base + len)
            {
                return false;
            }
        }
        true
    }
}

// Byte offsets relative to the common surface, dynamic and instruction base.
const TABLE: u32 = 0x40;
const RT: u32 = 0x80;
const VIEWPORT: u32 = 0xc0;
const BLEND: u32 = 0x100;
const DEPTH_STENCIL: u32 = 0x140;
const CC: u32 = 0x180;
const VERTICES: u32 = 0x200;
const SHADERS: [u32; 2] = [0x400, 0x500];
const CS_STALL: u32 = 1 << 20;
const WRITE_IMMEDIATE: u32 = 1 << 14;
const DEPTH_STALL: u32 = 1 << 13;
const RT_FLUSH: u32 = 1 << 12;
const SCOREBOARD: u32 = 1 << 1;
const DEPTH_FLUSH: u32 = 1;
const END: u32 = 0x0500_0000;

const MARKER_COUNT: usize = 4;
const FINAL_SLOT: usize = MARKER_COUNT - 1;

impl Case<'_> {
    // The boot cases use generation zero. Runtime draws get a new generation
    // in both halves, so even a partial write from an earlier draw fails.
    fn marker_at(self, slot: usize, generation: u32) -> u64 {
        // Moving vertices use the near-first pipeline with a fresh runtime
        // generation for every draw.
        let pipeline = match self {
            Self::NearFirst | Self::Moving(_) | Self::Batch(_) => 0,
            Self::FarFirst => 1,
            Self::DepthDisabled => 2,
        };
        let id = (u64::from(generation) << 4) + pipeline * MARKER_COUNT as u64 + slot as u64 + 1;
        0x5243_5300_0000_0000 ^ (id << 32) ^ id
    }
}

pub struct Probe {
    side: u32,
    generation: u32,
    commands: Page,
    used: usize,
    state: Page,
    patches: [Reloc; 16],
    count: usize,
}

impl Probe {
    pub fn new(case: Case) -> Self {
        Self::for_draw(case, 0)
    }

    fn for_draw(case: Case, generation: u32) -> Self {
        let mut probe = Self {
            side: case.side() as u32,
            generation,
            commands: [0; WORDS],
            used: 0,
            state: [0; WORDS],
            patches: [Reloc {
                owner: Object::Batch,
                word: 0,
                target: Object::State,
                delta: 0,
            }; 16],
            count: 0,
        };
        probe.setup(case);
        probe.pipeline(case);
        probe
    }

    pub fn commands(&self) -> &[u32] {
        &self.commands[..self.used]
    }

    pub fn state(&self) -> &Page {
        &self.state
    }

    pub fn relocations(&self) -> &[Reloc] {
        &self.patches[..self.count]
    }

    /// Resolve into ordinary CPU staging pages, never a live mapping. On
    /// rejection the first instruction terminates even a reused command page.
    pub fn stage(&self, layout: Placement, batch: &mut Page, state: &mut Page) -> Option<usize> {
        batch[0] = END;
        if !layout.valid(self.side) {
            return None;
        }
        *state = self.state;
        batch[1..self.used].copy_from_slice(&self.commands[1..self.used]);
        for patch in self.relocations() {
            let base = match patch.target {
                Object::State => layout.state,
                Object::Color => layout.color,
                Object::Depth => layout.depth,
                Object::Sync => layout.sync,
                Object::Batch => return None,
            };
            if patch.delta >= 4096 {
                return None;
            }
            let value = base + patch.delta;
            match patch.owner {
                Object::Batch => batch[patch.word] = value,
                Object::State => state[patch.word] = value,
                _ => return None,
            }
        }
        batch[0] = self.commands[0];
        Some(self.used)
    }

    fn patch(&mut self, owner: Object, word: usize, target: Object, delta: u32) {
        self.patches[self.count] = Reloc {
            owner,
            word,
            target,
            delta,
        };
        self.count += 1;
        match owner {
            Object::Batch => self.commands[word] = delta,
            Object::State => self.state[word] = delta,
            _ => unreachable!(),
        }
    }

    fn data(&mut self, offset: u32, words: &[u32]) {
        let start = offset as usize / 4;
        self.state[start..start + words.len()].copy_from_slice(words);
    }

    fn dimensions(&self) -> u32 {
        ((self.side - 1) << 19) | ((self.side - 1) << 6)
    }

    fn setup(&mut self, case: Case) {
        self.data(TABLE, &[RT]);
        // Linear B8G8R8A8_UNORM, one surface, no blending, clamp to UNORM.
        self.data(
            RT,
            &[
                (1 << 29) | (0xc0 << 18),
                0,
                self.dimensions(),
                (self.side * 4 - 1) << 3,
                0,
                0,
            ],
        );
        self.patch(Object::State, RT as usize / 4 + 1, Object::Color, 0);
        self.data(VIEWPORT, &[0, ONE]);
        self.data(BLEND, &[0x31, 3]);
        // Enable depth test, LESS, enable depth writes. No stencil or HiZ.
        if case.depth() {
            self.data(DEPTH_STENCIL, &[0, 0, (1 << 31) | (2 << 27) | (1 << 26)]);
        }
        if let Case::Batch(batch) = case {
            batch.setup(self);
            return;
        }
        // XYZW in screen space. Only compile-time float encoding in the kernel.
        const POSITIONS: [(f32, f32); 6] = [
            (2., 3.),
            (26., 3.),
            (2., 23.),
            (8., 9.),
            (28., 9.),
            (8., 25.),
        ];
        const VERTEX_DATA: [u32; 24] = {
            let mut v = [0; 24];
            let mut i = 0;
            while i < 6 {
                v[4 * i] = POSITIONS[i].0.to_bits();
                v[4 * i + 1] = POSITIONS[i].1.to_bits();
                v[4 * i + 2] = if i < 3 { NEAR } else { FAR };
                v[4 * i + 3] = ONE;
                i += 1;
            }
            v
        };
        self.data(VERTICES, &VERTEX_DATA);
        if let Case::Moving(triangle) = case {
            // Encode the bounded positions without using kernel FP state.
            const COORD: [u32; 256] = {
                let mut table = [0; 256];
                let mut i = 0;
                while i < 256 {
                    table[i] = (i as f32 / 8.0).to_bits();
                    i += 1;
                }
                table
            };
            for (i, [x, y]) in triangle.0.into_iter().enumerate() {
                self.data(
                    VERTICES + i as u32 * 16,
                    &[COORD[x as usize], COORD[y as usize]],
                );
            }
        }
        self.shader(SHADERS[0], [ONE, 0, 0, ONE]);
        self.shader(SHADERS[1], [0, ONE, 0, ONE]);
    }

    fn shader(&mut self, start: u32, rgba: [u32; 4]) {
        // EU MOV(16) m{2,4,6,8}<1>F immF. Each channel occupies two MRFs.
        for (i, value) in rgba.into_iter().enumerate() {
            self.data(
                start + i as u32 * 16,
                &[0x0080_0001, 0x2040_03fe + ((i as u32) << 22), 0, value],
            );
        }
        // SEND(16) null m2, render cache, RT0 single source, no header,
        // eight registers, last RT, EOT (Vol 4 Part 1 section 3.9.9).
        self.data(start + 64, &[0x0580_0031, 0x2000_1cc8, 0x40, 0x9001_9000]);
        for i in 0..8 {
            self.data(start + 80 + i * 16, &[0x7e, 0, 0, 0]);
        }
    }

    fn emit(&mut self, words: &[u32]) -> usize {
        let at = self.used;
        self.used += words.len();
        self.commands[at..self.used].copy_from_slice(words);
        at
    }

    fn pipe(&mut self, flags: u32) {
        self.emit(&[0x7a00_0003, flags, 0, 0, 0]);
    }

    fn marker(&mut self, case: Case, slot: usize) {
        let value = case.marker_at(slot, self.generation);
        let at = self.emit(&[
            0x7a00_0003,
            WRITE_IMMEDIATE,
            0,
            value as u32,
            (value >> 32) as u32,
        ]);
        self.patch(Object::Batch, at + 2, Object::Sync, (slot as u32 * 64) | 4);
    }

    fn before_flush(&mut self, case: Case, slot: usize) {
        // SNB requires CS stall followed by nonzero post-sync before a
        // write-cache flush or non-pipelined state (Vol 2 Part 1, p. 63).
        self.pipe(CS_STALL | SCOREBOARD);
        self.marker(case, slot);
    }

    fn pipeline(&mut self, case: Case) {
        self.before_flush(case, 0);
        // Each scene reuses addresses after a CPU upload. Discard cached
        // instructions, vertex fetches and state before loading new pointers
        // (SNB PRM Vol 2 Part 1 pp. 68-69).
        const INVALIDATE: u32 = (1 << 11) | (1 << 4) | (1 << 2);
        // The texture window also reuses its GGTT address on every draw.
        let textured = matches!(case,Case::Batch(b) if b.textured());
        let texture_invalidate = if textured { 1 << 10 } else { 0 };
        self.pipe(CS_STALL | RT_FLUSH | DEPTH_FLUSH | INVALIDATE | texture_invalidate);
        self.emit(&[0x6904_0000]); // PIPELINE_SELECT 3D
        self.pipe(CS_STALL | DEPTH_FLUSH);
        self.emit(&[0x790d_0001, 0, 0]); // MULTISAMPLE, single center sample
        self.emit(&[0x7818_0000, 1]); // SAMPLE_MASK
        let base = self.emit(&[0x6101_0008, 0, 0, 0, 0, 0, 0, 1, 0, 1]);
        for field in [2, 3, 5] {
            self.patch(Object::Batch, base + field, Object::State, 1);
        }
        self.emit(&[0x6102_0000, 0]); // STATE_SIP
        self.emit(&[0x7805_0001, 24, 0]); // URB, passthrough VS
        self.emit(&[0x780d_1002, 0, 0, VIEWPORT]);
        for header in [0x7815_0003, 0x7816_0003, 0x7817_0003] {
            self.emit(&[header, 0, 0, 0, 0]); // CONSTANT_VS, GS, PS
        }
        self.emit(&[0x7810_0004, 0, 0, 0, 0, 0]); // VS
        self.emit(&[0x7811_0005, 0, 0, 0, 0, 0, 0]); // GS
        self.emit(&[0x7812_0002, 0, 0, 0]); // CLIP

        self.before_flush(case, 1);
        self.pipe(DEPTH_STALL);
        self.pipe(DEPTH_FLUSH);
        self.pipe(DEPTH_STALL);
        // One Y-major tile of D32_FLOAT, no separate stencil.
        let depth = self.emit(&[
            0x7905_0005,
            (1 << 29) | (1 << 27) | (1 << 26) | (1 << 18) | (self.side * 4 - 1),
            0,
            self.dimensions(),
            0,
            0,
            0,
        ]);
        self.patch(Object::Batch, depth + 2, Object::Depth, 0);
        self.emit(&[0x7910_0000, 0]); // CLEAR_PARAMS
        let offset = if let Case::Batch(b) = case {
            b.offset()
        } else {
            0
        };
        self.emit(&[
            0x7900_0002,
            0,
            ((self.side - 1) << 16) | (self.side - 1),
            offset,
        ]); // DRAWING_RECTANGLE
        self.emit(&[0x780e_0002, BLEND | 1, DEPTH_STENCIL | 1, CC | 1]);
        let sampler = if textured { batch::SAMPLER } else { 0 };
        self.emit(&[0x7802_1002, 0, 0, sampler]); // SAMPLER_STATE_POINTERS
        let mut sf = [0; 20];
        sf[..5].copy_from_slice(&[0x7813_0012, (1 << 11) | (1 << 4), 0, 1 << 29, 2 << 25]);
        self.emit(&sf); // screen space, no cull, no varyings
        // VE synthesizes the VUE header, then passes through XYZW.
        self.emit(&[0x7809_0003, 1 << 25, 0x2222_0000, 1 << 25, 0x1111_0000]);
        self.emit(&[0x7801_1002, 0, 0, TABLE]);
        if let Case::Batch(batch) = case {
            batch.emit(self);
        } else {
            self.buffer(VERTICES, 2);
            for i in if matches!(case, Case::FarFirst) {
                [1, 0]
            } else {
                [0, 1]
            } {
                self.draw(SHADERS[i], i as u32, false);
            }
        }
        self.before_flush(case, 2);
        self.pipe(CS_STALL | RT_FLUSH | DEPTH_FLUSH);
        self.marker(case, FINAL_SLOT);
        self.emit(&[END]);
        if self.used % 2 != 0 {
            self.emit(&[0]);
        }
    }

    fn buffer(&mut self, start: u32, faces: u32) {
        let vb = self.emit(&[0x7808_0003, 16, 0, 0, 0]);
        self.patch(Object::Batch, vb + 2, Object::State, start);
        self.patch(Object::Batch, vb + 3, Object::State, start + faces * 48 - 1);
        self.pipe(SCOREBOARD);
    }

    fn draw(&mut self, shader: u32, face: u32, textured: bool) {
        // WM SIMD16, 40 threads on GT2. Optional sampler 0 and BTI 1.
        let resources = if textured {
            (1 << 27) | (2 << 18)
        } else {
            1 << 18
        };
        self.emit(&[
            0x7814_0007,
            shader,
            resources,
            0,
            2 << 16,
            (39 << 25) | (1 << 19) | 2,
            0,
            0,
            0,
        ]);
        self.emit(&[0x7b00_1004, 3, face * 3, 1, 0, 0]); // TRILIST
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Mismatch {
    Size,
    SyncPadding {
        word: usize,
        actual: u32,
    },
    Color {
        pixel: usize,
        expected: u32,
        actual: u32,
    },
    Depth {
        word: usize,
        actual: u32,
    },
    Counts {
        expected: [usize; 3],
        actual: [usize; 3],
    },
    Marker {
        slot: usize,
        actual: u64,
    },
}

// Integer pixel-center reference, independent of the vertex and shader encodings.
// Both hypotenuses miss every pixel center, so there are no edge-rule ties.
fn for_each_reference<E>(
    case: Case,
    mut visit: impl FnMut(usize, u32, usize) -> Result<(), E>,
) -> Result<(), E> {
    if let Case::Batch(b) = case {
        return b.for_each_reference(visit);
    }
    let use_depth = case.depth();
    match case {
        Case::Moving(triangle) => {
            let mut row_e = [0i32; 3];
            let mut ex = [0i32; 3];
            let mut ey = [0i32; 3];
            for i in 0..3 {
                let [a, b] = triangle.0[i].map(i32::from);
                let [c, d] = triangle.0[(i + 1) % 3].map(i32::from);
                row_e[i] = (c - a) * (4 - b) - (d - b) * (4 - a);
                ex[i] = -(d - b) * 8;
                ey[i] = (c - a) * 8;
            }
            for y in 0..SIDE {
                let mut e = row_e;
                let base = y * SIDE;
                let dy_far = (y as i32 * 2 + 1) - 18;
                let far_y_ok = dy_far > 0;
                let far_y_term = dy_far * 20;
                for x in 0..SIDE {
                    let dx_far = (x as i32 * 2 + 1) - 16;
                    let far = far_y_ok && dx_far > 0 && dx_far * 16 + far_y_term < 640;
                    let near = e[0] > 0 && e[1] > 0 && e[2] > 0;
                    e[0] += ex[0];
                    e[1] += ex[1];
                    e[2] += ex[2];
                    let (rgba, idx) = if near && (use_depth || !far) {
                        (RED, 0)
                    } else if far {
                        (GREEN, 1)
                    } else {
                        (CLEAR, 2)
                    };
                    visit(base + x, rgba, idx)?;
                }
                row_e[0] += ey[0];
                row_e[1] += ey[1];
                row_e[2] += ey[2];
            }
        }
        _ => {
            for y in 0..SIDE {
                let base = y * SIDE;
                let py = y as i32 * 2 + 1;
                let dy_far = py - 18;
                let far_y_ok = dy_far > 0;
                let far_y_term = dy_far * 20;
                let dy_near = py - 6;
                let near_y_ok = dy_near > 0;
                let near_y_term = dy_near * 24;
                for x in 0..SIDE {
                    let px = x as i32 * 2 + 1;
                    let dx_far = px - 16;
                    let far = far_y_ok && dx_far > 0 && dx_far * 16 + far_y_term < 640;
                    let dx_near = px - 4;
                    let near = near_y_ok && dx_near > 0 && dx_near * 20 + near_y_term < 960;
                    let (rgba, idx) = if near && (use_depth || !far) {
                        (RED, 0)
                    } else if far {
                        (GREEN, 1)
                    } else {
                        (CLEAR, 2)
                    };
                    visit(base + x, rgba, idx)?;
                }
            }
        }
    }
    Ok(())
}

/// Check all pixels, including untouched background. Count depth values in the
/// raw Y tile independently of CPU-side address swizzling. Spatial occlusion
/// is checked through linear color in *both* draw orders.
pub fn verify(case: Case, color: &Page, depth: &Page, sync: &Page) -> Result<[usize; 3], Mismatch> {
    verify_draw(case, 0, color, depth, sync)
}

fn verify_draw(
    case: Case,
    generation: u32,
    color: &[u32],
    depth: &[u32],
    sync: &Page,
) -> Result<[usize; 3], Mismatch> {
    verify_draw_impl::<false>(case, generation, color, depth, sync).map(|(c, _)| c)
}

fn verify_draw_impl<const CHECK_Y_DEPTH: bool>(
    case: Case,
    generation: u32,
    color: &[u32],
    depth: &[u32],
    sync: &Page,
) -> Result<([usize; 3], bool), Mismatch> {
    let side = case.side();
    let pixels = side * side;
    if color.len() != pixels || depth.len() != pixels {
        return Err(Mismatch::Size);
    }
    for slot in 0..MARKER_COUNT {
        let expected = case.marker_at(slot, generation);
        let at = slot * 16;
        let actual = u64::from(sync[at]) | (u64::from(sync[at + 1]) << 32);
        if actual != expected {
            return Err(Mismatch::Marker { slot, actual });
        }
    }
    // Check padding words in marker slots 0..MARKER_COUNT and all trailing words 64..1024.
    for slot in 0..MARKER_COUNT {
        let base = slot * 16 + 2;
        for (i, &actual) in sync[base..base + 14].iter().enumerate() {
            if actual != 0 {
                return Err(Mismatch::SyncPadding {
                    word: base + i,
                    actual,
                });
            }
        }
    }
    let tail_start = MARKER_COUNT * 16;
    for (ci, chunk) in sync[tail_start..].chunks_exact(4).enumerate() {
        if (chunk[0] | chunk[1] | chunk[2] | chunk[3]) != 0 {
            for (k, &actual) in chunk.iter().enumerate() {
                if actual != 0 {
                    return Err(Mismatch::SyncPadding {
                        word: tail_start + ci * 4 + k,
                        actual,
                    });
                }
            }
        }
    }
    let mut colors = [0; 3];
    let mut actual = [0; 3];
    let use_depth = case.depth();
    let mut y_depth_ok = true;
    for_each_reference(case, |pixel, rgba, index| {
        if color[pixel] != rgba {
            return Err(Mismatch::Color {
                pixel,
                expected: rgba,
                actual: color[pixel],
            });
        }
        colors[index] += 1;
        let bucket = match depth[pixel] {
            NEAR => 0,
            FAR => 1,
            ONE => 2,
            other => {
                return Err(Mismatch::Depth {
                    word: pixel,
                    actual: other,
                });
            }
        };
        actual[bucket] += 1;
        if CHECK_Y_DEPTH && y_depth_ok {
            let expected_z = if use_depth {
                [NEAR, FAR, ONE][index]
            } else {
                ONE
            };
            if depth[ring::y_word_at(pixel, side)] != expected_z {
                y_depth_ok = false;
            }
        }
        Ok(())
    })?;
    let expected = if use_depth { colors } else { [0, 0, pixels] };
    if expected != actual {
        return Err(Mismatch::Counts { expected, actual });
    }
    Ok((colors, y_depth_ok))
}

#[cfg(test)]
mod tests;
