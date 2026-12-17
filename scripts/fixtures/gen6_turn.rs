//! Host fixture for the reloadable Gen6 worker. Only geometry goes to the guest.
#![allow(dead_code)]

#[path = "../../user/triangle/src/geometry.rs"]
mod geometry;
#[path = "../../user/triangle/src/mesh.rs"]
mod mesh;

use deados_softgl::{Context, Surface};
use std::io::{self, Write};

fn main() -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    out.write_all(b"GEN6TRN1")?;
    for step in 0..128 {
        for word in mesh::batch(step).into_iter().flatten() {
            out.write_all(&word.to_le_bytes())?;
        }
    }

    let mut ctx = Context::new(mesh::SIDE, mesh::SIDE);
    let mut surface = Surface::default();
    for step in 0..128 {
        assert!(mesh::draw(&mut ctx, &mut surface, step));
        for tile in 0..4 {
            for y in 0..32 {
                for x in 0..32 {
                    let row = 12 + y + (tile >> 1) * 32;
                    let col = 12 + x + (tile & 1) * 32;
                    // SoftGL and the offscreen RCS test clear to different colors.
                    let rgb = match surface.pixels()[row * mesh::SIDE + col] {
                        0x0a1425 => 0x112233,
                        color => color,
                    };
                    out.write_all(&rgb.to_be_bytes()[1..])?;
                }
            }
        }
    }
    out.flush()
}
