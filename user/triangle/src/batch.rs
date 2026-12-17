//! Compare the same 128 poses, then repeat using the selected GPU path.
use super::{DeadosLabRead, coverage, mesh};
use alloc::{format, vec, vec::Vec};
use deados_abi::{
    LAB_BATCH_SCENE, LAB_BATCH_TAG, LAB_CANVAS_SCENE, LAB_CANVAS_TAG, LAB_RENDER_SCENE,
    LabRenderScene,
};
use deados_softgl::{Context, Surface};
use deados_triangle::visibility;
use win32::{OutputDebugStringA, QueryPerformanceCounter, QueryPerformanceFrequency};

const WARM: usize = 8;
const SAMPLES: usize = 128 - WARM;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    All,
    Front,
    Visible,
    Canvas,
}

impl Mode {
    fn uses_masks(self) -> bool {
        matches!(self, Self::Visible | Self::Canvas)
    }
}

pub struct Comparison {
    pub mode: Mode,
    pixels: Vec<u32>,
    seen: u128,
    times: [[i64; SAMPLES]; 2],
    driver_ticks: [u64; SAMPLES],
    driver_hz: u64,
    medians: Option<[u64; 3]>,
    sequence: u32,
}

fn stamp() -> Option<i64> {
    let mut t = 0;
    // SAFETY: the synchronous query writes one live integer.
    (unsafe { QueryPerformanceCounter(&mut t) } != 0).then_some(t)
}

impl Comparison {
    pub fn new(surface: &mut Surface, mode: Mode) -> Self {
        // Both visibility modes compare with an independent software draw.
        // Neither mode makes the 20 extra coverage requests.
        if !mode.uses_masks() {
            surface.set_coverage_source(Some(coverage));
        }
        Self {
            mode,
            pixels: vec![0x0a1425; mesh::SIDE * mesh::SIDE],
            seen: 0,
            times: [[0; SAMPLES]; 2],
            driver_ticks: [0; SAMPLES],
            driver_hz: 0,
            medians: None,
            sequence: 0,
        }
    }

    pub fn name(&self) -> &'static str {
        match self.mode {
            Mode::All => "batch",
            Mode::Front => "culled",
            Mode::Visible => "visible",
            Mode::Canvas => "canvas",
        }
    }

    fn tiles(&mut self, step: usize) -> Option<u64> {
        let mut all = mesh::batch(step);
        let batch = if self.mode == Mode::Front {
            mesh::cull(&mut all)
        } else {
            &mut all[..]
        };
        let masks = if self.mode.uses_masks() {
            visibility::masks(batch)?
        } else {
            [(1u32 << batch.len()) - 1; 4]
        };
        if self.mode == Mode::Canvas {
            let union = masks.into_iter().fold(0, |bits, mask| bits | mask);
            return self.submit::<12288>(step, batch, union, 0);
        }
        let mut ticks = 0u64;
        for (tile, mask) in masks.into_iter().enumerate() {
            ticks = ticks.checked_add(self.submit::<3072>(step, batch, mask, tile)?)?;
        }
        Some(ticks)
    }

    fn submit<const N: usize>(
        &mut self,
        step: usize,
        batch: &[[u16; 8]],
        mut mask: u32,
        tile: usize,
    ) -> Option<u64> {
        let count = mask.count_ones();
        if !(1..=20).contains(&count) {
            return None;
        }
        let (tag, scene, side) = match N {
            3072 => (LAB_BATCH_TAG | (tile as u64) << 8, LAB_BATCH_SCENE, 32),
            12288 if tile == 0 => (LAB_CANVAS_TAG, LAB_CANVAS_SCENE, 64),
            _ => return None,
        };
        let mut frame = LabRenderScene {
            frequency: 0,
            ticks: 0,
            sequence: 0,
            scene: 0,
            rgb: [0; N],
        };
        // Write the selected faces directly into the request in input
        // order. Equal-depth winners depend on retaining that order.
        for record in frame.rgb.chunks_exact_mut(16).take(count as usize) {
            let face = batch.get(mask.trailing_zeros() as usize)?;
            mask &= mask - 1;
            for (dst, word) in record.chunks_exact_mut(2).zip(face) {
                dst.copy_from_slice(&word.to_le_bytes());
            }
        }
        let cursor = tag | u64::from(count);
        let bytes = size_of::<LabRenderScene<N>>();
        // SAFETY: frame owns the complete in/out record for this call.
        let n = unsafe {
            DeadosLabRead(
                LAB_RENDER_SCENE as u32,
                cursor,
                (&raw mut frame).cast(),
                bytes as u32,
            )
        };
        if n != bytes as u64
            || frame.scene != scene
            || frame.sequence <= self.sequence
            || frame.sequence >= 1 << 28
            || frame.ticks == 0
            || frame.frequency == 0
            || (self.driver_hz != 0 && frame.frequency != self.driver_hz)
        {
            let msg = format!(
                "{} rejected step={step} tile={tile} result={n}\0",
                self.name()
            );
            unsafe { OutputDebugStringA(msg.as_ptr()) };
            return None;
        }
        self.sequence = frame.sequence;
        self.driver_hz = frame.frequency;
        let base = (12 + (tile >> 1) * 32) * mesh::SIDE + 12 + (tile & 1) * 32;
        for (p, rgb) in frame.rgb.chunks_exact(3).enumerate() {
            let color = u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]);
            // This mesh's palette excludes the lab clear color.
            self.pixels[base + (p / side) * mesh::SIDE + p % side] =
                if color == 0x112233 { 0x0a1425 } else { color };
        }
        Some(frame.ticks)
    }

    pub fn render(
        &mut self,
        ctx: &mut Context,
        surface: &mut Surface,
        step: usize,
    ) -> Option<(&[u32], u32)> {
        let bit = 1u128 << step;
        if self.seen & bit != 0 {
            self.tiles(step)?;
            return Some((&self.pixels, self.sequence));
        }
        let index = self.seen.count_ones() as usize;
        // Alternate order. Exclude comparison, enlargement, GDI and timer waits.
        for path in [index & 1, 1 - (index & 1)] {
            let start = stamp()?;
            if path == 0 {
                let before = surface.coverage_stats().0;
                if !mesh::draw(ctx, surface, step) {
                    return None;
                }
                let (tiles, seq) = surface.coverage_stats();
                if self.mode.uses_masks() {
                    if tiles != before {
                        return None;
                    }
                } else {
                    if tiles - before != mesh::TRIANGLES || seq <= self.sequence {
                        return None;
                    }
                    self.sequence = seq;
                }
            } else {
                let ticks = self.tiles(step)?;
                if index >= WARM {
                    self.driver_ticks[index - WARM] = ticks;
                }
            }
            let elapsed = stamp()?.checked_sub(start)?;
            if elapsed < 0 {
                return None;
            }
            if index >= WARM {
                self.times[path][index - WARM] = elapsed;
            }
        }
        if let Some(i) = surface
            .pixels()
            .iter()
            .zip(&self.pixels)
            .position(|(a, b)| a != b)
        {
            let msg = format!(
                "{} mismatch step={step} pixel={i} expected={:06x} actual={:06x}\0",
                self.name(),
                surface.pixels()[i],
                self.pixels[i]
            );
            unsafe { OutputDebugStringA(msg.as_ptr()) };
            return None;
        }
        self.seen |= bit;
        if self.seen == u128::MAX {
            let mut hz = 0;
            if unsafe { QueryPerformanceFrequency(&mut hz) } == 0 || hz <= 0 {
                return None;
            }
            let [old, new] = self.times.each_mut().map(|t| {
                t.sort_unstable();
                ((t[SAMPLES / 2 - 1] as u128 + t[SAMPLES / 2] as u128) * 500_000 / hz as u128)
                    as u64
            });
            let baseline = if self.mode.uses_masks() {
                "softgl"
            } else {
                "coverage"
            };
            // These counters have independent clocks. Sum the driver
            // intervals per pose before taking the median across poses.
            self.driver_ticks.sort_unstable();
            let driver = (u128::from(self.driver_ticks[SAMPLES / 2 - 1])
                + u128::from(self.driver_ticks[SAMPLES / 2]))
                * 500_000
                / u128::from(self.driver_hz);
            self.medians = Some([old, new, driver as u64]);
            let msg = format!(
                "{} matched=128 samples={SAMPLES} median_us {baseline}={old} batch={new} driver={driver}\0",
                self.name()
            );
            unsafe { OutputDebugStringA(msg.as_ptr()) };
        }
        Some((&self.pixels, self.sequence))
    }
}

/// Run the window's exact comparison paths without a window or message loop.
/// Alternate the first GPU path within pairs of poses so that each path
/// goes first equally often for both CPU/GPU measurement orders.
pub fn compare() -> Option<alloc::string::String> {
    let mut surface = Surface::default();
    let mut ctx = Context::new(mesh::SIDE, mesh::SIDE);
    let mut canvas = Comparison::new(&mut surface, Mode::Canvas);
    let mut visible = Comparison::new(&mut surface, Mode::Visible);
    let mut first = 0;
    let mut last = 0;
    for step in 0..128 {
        let pair = if step & 2 == 0 {
            [&mut canvas, &mut visible]
        } else {
            [&mut visible, &mut canvas]
        };
        for path in pair {
            let count = if path.mode == Mode::Canvas { 1 } else { 4 };
            let (_, seq) = path.render(&mut ctx, &mut surface, step)?;
            if last == 0 {
                first = seq;
            } else if seq != last + count {
                // A second renderer invalidates the paired timing.
                return None;
            }
            last = seq;
        }
    }
    if canvas.driver_hz != visible.driver_hz {
        return None;
    }
    let [a, b, c] = canvas.medians?;
    let [d, e, f] = visible.medians?;
    Some(format!(
        "gen6-compare-v1 128 {SAMPLES} {first} {last} {} {a} {b} {c} {d} {e} {f}\r\n",
        canvas.driver_hz
    ))
}
