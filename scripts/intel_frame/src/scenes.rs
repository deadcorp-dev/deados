//! Fixed-function scenes drawn twice through SoftGL: on the CPU, and with
//! the drawable promoted to the Gen6 device. The pixels are compared.
use crate::{API, png};
use deados_softgl::{
    Command, Command::*, Context, Fixed, SamplerValue, Surface, flush_device, frame_stats,
};
use std::time::Instant;

const TEXTURE_2D: u32 = 0x0de1;
const DEPTH_TEST: u32 = 0x0b71;
const BLEND: u32 = 0x0be2;
const ALPHA_TEST: u32 = 0x0bc0;
const SCISSOR_TEST: u32 = 0x0c11;
const OFFSET_FILL: u32 = 0x8037;
const COLOR_BIT: u32 = 0x4000;
const DEPTH_BIT: u32 = 0x100;

struct Gl<'a> {
    c: &'a mut Context,
    s: &'a mut Surface,
}

impl Gl<'_> {
    fn run(&mut self, cmd: Command) {
        self.c.submit(self.s, cmd);
    }
    fn fixed(&mut self, f: Fixed) {
        self.run(Fixed(f));
    }
    fn enable(&mut self, cap: u32, on: bool) {
        self.run(Enable(cap, on));
    }
    fn perspective(&mut self) {
        self.run(Mode(0x1701));
        self.run(Identity);
        self.run(Frustum([-1., 1., -0.75, 0.75, 1., 50.]));
        self.run(Mode(0x1700));
        self.run(Identity);
    }
    fn ortho(&mut self) {
        self.run(Mode(0x1701));
        self.run(Identity);
        self.run(Ortho([0., 1., 0., 1., -1., 1.]));
        self.run(Mode(0x1700));
        self.run(Identity);
    }
    /// Two triangles; uv per corner, counter-clockwise from bottom left.
    fn quad(&mut self, p: [[f32; 3]; 4], uv: [[f32; 2]; 4], rgba: [f32; 4]) {
        self.run(Rgba(rgba));
        self.run(Begin(4));
        for i in [0, 1, 2, 0, 2, 3] {
            self.run(Tex([uv[i][0], uv[i][1], 0., 1.]));
            self.run(Vertex(p[i]));
        }
        self.run(End);
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, z: f32, rgba: [f32; 4]) {
        let p = [[x, y, z], [x + w, y, z], [x + w, y + h, z], [x, y + h, z]];
        self.quad(p, [[0., 0.], [1., 0.], [1., 1.], [0., 1.]], rgba);
    }
    /// A texture with one solid-color checker per level so that level
    /// selection shows. `alpha` varies alpha across the image.
    fn texture(&mut self, size: usize, levels: usize, alpha: bool, format: i32) -> u32 {
        let mut id = 0;
        self.c.gen_textures(1, |_, n| id = n);
        self.fixed(Fixed::Bind(TEXTURE_2D, id));
        let tints = [
            [255, 64, 64],
            [64, 255, 64],
            [64, 64, 255],
            [255, 255, 64],
            [64, 255, 255],
            [255, 64, 255],
            [200, 200, 200],
            [128, 128, 128],
            [32, 32, 32],
        ];
        for level in 0..levels {
            let n = (size >> level).max(1);
            let tint = tints[level % tints.len()];
            let cell = (n / 8).max(1);
            self.c.image(
                TEXTURE_2D,
                level as i32,
                format,
                [n as i32, n as i32],
                0,
                |x, y| {
                    let on = (x / cell + y / cell) % 2 == 0;
                    let a = if alpha {
                        (x * 255 / n.max(2).saturating_sub(1).max(1)) as u8
                    } else {
                        255
                    };
                    if on {
                        [tint[0], tint[1], tint[2], a]
                    } else {
                        [tint[0] / 4, tint[1] / 4, tint[2] / 4, a]
                    }
                },
            );
        }
        id
    }
    fn parameters(&mut self, min: u32, mag: u32, wrap: u32) {
        self.fixed(Fixed::Parameter(TEXTURE_2D, 0x2801, min));
        self.fixed(Fixed::Parameter(TEXTURE_2D, 0x2800, mag));
        self.fixed(Fixed::Parameter(TEXTURE_2D, 0x2802, wrap));
        self.fixed(Fixed::Parameter(TEXTURE_2D, 0x2803, wrap));
    }
    fn env(&mut self, mode: u32) {
        self.fixed(Fixed::Environment(
            0x2300,
            0x2200,
            SamplerValue::Integer(mode as i32),
        ));
    }
}

fn clear(gl: &mut Gl<'_>, rgb: [f32; 3]) {
    gl.run(ClearColor(rgb));
    gl.run(Clear(COLOR_BIT | DEPTH_BIT));
}

fn depth(gl: &mut Gl<'_>) {
    gl.perspective();
    clear(gl, [0.05, 0.05, 0.2]);
    gl.enable(DEPTH_TEST, true);
    gl.fixed(Fixed::DepthFunc(0x201));
    for i in 0..24 {
        let k = i as f32;
        let z = -2. - (k * 0.37) % 6.;
        let x = ((k * 1.7) % 4.) - 2.;
        let y = ((k * 2.3) % 3.) - 1.5;
        gl.run(Begin(4));
        gl.run(Color([1., k / 24., 0.2]));
        gl.run(Vertex([x, y, z]));
        gl.run(Color([0.2, 1., k / 24.]));
        gl.run(Vertex([x + 2.5, y + 0.4, z - 1.5]));
        gl.run(Color([k / 24., 0.3, 1.]));
        gl.run(Vertex([x + 0.6, y + 2., z + 1.]));
        gl.run(End);
    }
}

fn textured(gl: &mut Gl<'_>) {
    gl.perspective();
    clear(gl, [0.3, 0.3, 0.3]);
    gl.enable(DEPTH_TEST, true);
    gl.enable(TEXTURE_2D, true);
    gl.texture(64, 7, false, 4);
    gl.parameters(0x2703, 0x2601, 0x2901);
    gl.env(0x2100);
    // A floor receding to the horizon.
    gl.quad(
        [
            [-6., -1., -1.5],
            [6., -1., -1.5],
            [6., -1., -40.],
            [-6., -1., -40.],
        ],
        [[0., 0.], [8., 0.], [8., 30.], [0., 30.]],
        [1., 1., 1., 1.],
    );
    // One small quad per environment, with an alpha ramp texture.
    gl.texture(32, 1, true, 4);
    gl.parameters(0x2600, 0x2600, 0x812f);
    for (i, mode) in [0x2100, 0x1e01, 0x2101, 0x0be2].into_iter().enumerate() {
        gl.env(mode);
        let x = -1.9 + i as f32;
        gl.rect(x, 0.1, 0.8, 0.8, -3., [0.9, 0.5, 0.2, 0.6]);
    }
}

fn blending(gl: &mut Gl<'_>) {
    gl.ortho();
    clear(gl, [0.1, 0.2, 0.1]);
    gl.rect(0.05, 0.05, 0.9, 0.9, 0., [0.8, 0.8, 0.8, 1.]);
    gl.enable(BLEND, true);
    let funcs = [(0x302, 0x303), (1, 1), (0x306, 0), (0, 0x300), (0x302, 1)];
    for (i, (src, dst)) in funcs.into_iter().enumerate() {
        gl.fixed(Fixed::Blend(src, dst));
        let x = 0.08 + i as f32 * 0.17;
        gl.rect(x, 0.1, 0.2, 0.5, 0., [0.9, 0.3 + 0.1 * i as f32, 0.1, 0.5]);
    }
    gl.enable(BLEND, false);
    // Alpha-tested ramp texture.
    gl.enable(TEXTURE_2D, true);
    gl.texture(32, 1, true, 4);
    gl.parameters(0x2601, 0x2601, 0x812f);
    gl.env(0x1e01);
    gl.enable(ALPHA_TEST, true);
    gl.fixed(Fixed::Alpha(0x204, 0.5));
    gl.rect(0.1, 0.65, 0.8, 0.3, 0., [1., 1., 1., 1.]);
    gl.enable(ALPHA_TEST, false);
}

fn states(gl: &mut Gl<'_>) {
    gl.perspective();
    clear(gl, [0.2, 0.1, 0.1]);
    gl.enable(DEPTH_TEST, true);
    gl.enable(TEXTURE_2D, true);
    gl.texture(16, 1, false, 3);
    // Magnified nearest texels with GL_CLAMP borders.
    gl.parameters(0x2600, 0x2600, 0x2900);
    gl.env(0x2100);
    gl.quad(
        [
            [-2., -1., -4.],
            [0., -1., -4.],
            [0., 1., -4.],
            [-2., 1., -4.],
        ],
        [[-0.25, -0.25], [1.25, -0.25], [1.25, 1.25], [-0.25, 1.25]],
        [1., 1., 1., 1.],
    );
    // A decal pulled forward with polygon offset over an equal-depth base.
    gl.enable(TEXTURE_2D, false);
    gl.rect(0.2, -1., 1.6, 2., -4., [0.2, 0.6, 0.9, 1.]);
    gl.fixed(Fixed::DepthFunc(0x203));
    gl.enable(OFFSET_FILL, true);
    gl.fixed(Fixed::Offset(-1., -2.));
    gl.rect(0.5, -0.5, 1., 1., -4., [0.9, 0.9, 0.1, 1.]);
    gl.enable(OFFSET_FILL, false);
    gl.fixed(Fixed::DepthFunc(0x201));
    // Scissored and color-masked draws in front.
    gl.enable(SCISSOR_TEST, true);
    gl.fixed(Fixed::Scissor([40, 30, 100, 60]));
    gl.rect(-2., -1.5, 4., 3., -2.5, [0.1, 0.9, 0.1, 1.]);
    gl.enable(SCISSOR_TEST, false);
    gl.fixed(Fixed::ColorMask([true, false, false, true]));
    gl.rect(-0.5, 0.5, 1.5, 0.8, -2.2, [1., 1., 1., 1.]);
    gl.fixed(Fixed::ColorMask([true; 4]));
}

type Draw = fn(&mut Gl<'_>);
/// Name, scene and the per-pixel difference still counted as equal. The
/// trilinear floor allows GL's LOD approximation: the GPU computes LOD per
/// 2x2 subspan.
const SCENES: [(&str, Draw, u8); 4] = [
    ("depth", depth, 3),
    ("textured", textured, 32),
    ("blending", blending, 3),
    ("states", states, 3),
];
const W: usize = 256;
const H: usize = 192;

fn render(draw: Draw, device: bool) -> Vec<u32> {
    let mut s = Surface::default();
    assert!(s.resize(W, H));
    let mut c = Context::new(W, H);
    if device {
        s.enable_device(&API);
    }
    draw(&mut Gl {
        c: &mut c,
        s: &mut s,
    });
    s.present_device(0);
    flush_device();
    s.pixels().to_vec()
}

fn rgb(p: u32) -> [u8; 3] {
    [(p >> 16) as u8, (p >> 8) as u8, p as u8]
}

pub fn run(dir: &str) -> bool {
    std::fs::create_dir_all(dir).unwrap();
    let mut ok = true;
    for (name, draw, tolerance) in SCENES {
        let before = frame_stats();
        let cpu = render(draw, false);
        let gpu = render(draw, true);
        let after = frame_stats();
        let mut worst = 0;
        let mut off = 0;
        let diff: Vec<[u8; 3]> = cpu
            .iter()
            .zip(&gpu)
            .map(|(&a, &b)| {
                let d = rgb(a)
                    .iter()
                    .zip(rgb(b))
                    .map(|(&x, y)| x.abs_diff(y))
                    .max()
                    .unwrap();
                worst = worst.max(d);
                if d > tolerance {
                    off += 1;
                }
                [d.saturating_mul(8); 3]
            })
            .collect();
        let pct = off as f64 * 100. / cpu.len() as f64;
        println!(
            "{name}: {off} pixels differ by more than {tolerance} ({pct:.2}%), worst {worst}; submits {} triangles {} demotions {} failed {}",
            after.submits - before.submits,
            after.triangles - before.triangles,
            after.demotions - before.demotions,
            after.failed
        );
        png::write(
            &format!("{dir}/{name}-cpu.png"),
            W,
            H,
            &cpu.iter().map(|&p| rgb(p)).collect::<Vec<_>>(),
        );
        png::write(
            &format!("{dir}/{name}-gpu.png"),
            W,
            H,
            &gpu.iter().map(|&p| rgb(p)).collect::<Vec<_>>(),
        );
        png::write(&format!("{dir}/{name}-diff.png"), W, H, &diff);
        ok &= after.submits > before.submits && pct < 2. && !after.failed;
    }
    ok
}

/// Many overlapping textured, blended triangles at 1024x768.
pub fn bench(frames: u32) -> bool {
    let (w, h) = (1024, 768);
    let mut s = Surface::default();
    assert!(s.resize(w, h));
    let mut c = Context::new(w, h);
    s.enable_device(&API);
    let mut gl = Gl {
        c: &mut c,
        s: &mut s,
    };
    gl.perspective();
    gl.enable(DEPTH_TEST, true);
    gl.enable(TEXTURE_2D, true);
    gl.texture(128, 8, false, 4);
    gl.parameters(0x2703, 0x2601, 0x2901);
    gl.env(0x2100);
    let start = Instant::now();
    for frame in 0..frames {
        clear(&mut gl, [0.1, 0.1, 0.1]);
        let t = frame as f32 * 0.02;
        for layer in 0..2 {
            gl.enable(BLEND, layer == 1);
            gl.fixed(Fixed::Blend(0x306, 0));
            for i in 0..1000 {
                let k = i as f32;
                let x = ((k * 0.37 + t) % 8.) - 4.;
                let y = ((k * 0.61) % 6.) - 3.;
                let z = -3. - (k * 0.13) % 20.;
                gl.rect(x, y, 0.8, 0.8, z, [1., 1., 1., 1.]);
            }
        }
        gl.s.present_device(0);
    }
    let elapsed = start.elapsed();
    println!(
        "{frames} frames in {:.2?}: {:.1} fps, {:.2} ms/frame",
        elapsed,
        frames as f64 / elapsed.as_secs_f64(),
        elapsed.as_secs_f64() * 1000. / frames as f64
    );
    println!("{:?}", frame_stats());
    true
}
