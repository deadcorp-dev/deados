//! D3DINSTRUCTION streams. Validate the entire taken path, including
//! processed vertex destinations and triangle references, before drawing.
use super::*;
use crate::d3d9::legacy::{VertexLayout, multiply_matrices};
use alloc::vec::Vec;
use core::ops::Range;
use deados_bindings::ddraw::ExecuteData;

const FAILED: i32 = dd(716);
const STRIDE: usize = 32; // D3DVERTEX, D3DLVERTEX and D3DTLVERTEX
const TRIANGLE: u8 = 3;
const MATRIX_LOAD: u8 = 4;
const MATRIX_MULTIPLY: u8 = 5;
const TRANSFORM: u8 = 6;
const LIGHT: u8 = 7;
const RENDER: u8 = 8;
const PROCESS: u8 = 9;
const EXIT: u8 = 11;
const BRANCH: u8 = 12;
const STATUS: u8 = 14;

pub(super) fn ranges(d: &ExecuteData, bytes: usize) -> Result<(usize, Range<usize>), i32> {
    if d.vertex_offset != 0 || d.homogeneous_offset != 0 || d.vertex_count > 65536 {
        return Err(UNSUPPORTED);
    }
    let vertices = d.vertex_count as usize * STRIDE;
    let start = d.instruction_offset as usize;
    let end = start
        .checked_add(d.instruction_length as usize)
        .ok_or(INVALID)?;
    if vertices > bytes || end > bytes {
        return Err(INVALID);
    }
    Ok((vertices, start..end))
}

// Only used with complete headers and fixed-size records from checked
// slices. The stream need not be DWORD aligned.
fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}
fn dword(bytes: &[u8], at: usize) -> u32 {
    u32::from(word(bytes, at)) | u32::from(word(bytes, at + 2)) << 16
}

#[derive(PartialEq, Eq)]
enum Process {
    TransformLight,
    Transform,
    Copy,
}

enum Operation {
    Material(usize),
    State(u32, u32),
    Load {
        dest: usize,
        source: usize,
    },
    Multiply {
        dest: usize,
        left: usize,
        right: usize,
    },
    Transform {
        slot: usize,
        matrix: usize,
    },
    Process {
        source: usize,
        dest: usize,
        count: usize,
        mode: Process,
    },
    Triangles(Range<usize>),
}

#[derive(Default)]
struct Plan {
    ops: Vec<Operation>,
    indices: Vec<u16>,
    materials: Vec<Material>,
    status: u32,
}
impl Plan {
    fn push(&mut self, op: Operation) -> Result<(), i32> {
        self.ops.try_reserve(1).map_err(|_| MEMORY)?;
        self.ops.push(op);
        Ok(())
    }
    fn decode(
        mut code: &[u8],
        vertices: usize,
        status: u32,
        matrices: &Matrices,
        material: impl Fn(u32) -> Option<Material>,
    ) -> Result<Self, i32> {
        let mut plan = Plan {
            status,
            ..Self::default()
        };
        let mut ready = Vec::new();
        ready.try_reserve_exact(vertices).map_err(|_| MEMORY)?;
        ready.resize(vertices, false);
        loop {
            let header = code.get(..4).ok_or(FAILED)?;
            let opcode = header[0];
            let count = word(header, 2) as usize;
            let size = header[1] as usize;
            let expected = match opcode {
                TRIANGLE | MATRIX_LOAD | TRANSFORM | LIGHT | RENDER => 8,
                MATRIX_MULTIPLY => 12,
                PROCESS | BRANCH => 16,
                STATUS => 24,
                EXIT if size == 0 && count == 0 => return Ok(plan),
                EXIT => return Err(FAILED),
                _ => return Err(UNSUPPORTED),
            };
            if size != expected {
                return Err(FAILED);
            }
            // BYTE size and WORD count cannot overflow usize on x86.
            let mut next = 4 + size * count;
            let records = code.get(4..next).ok_or(FAILED)?;
            if opcode == TRIANGLE && count != 0 {
                let start = plan.indices.len();
                plan.indices.try_reserve(3 * count).map_err(|_| MEMORY)?;
                for face in records.chunks_exact(8) {
                    // Independent solid triangles, optional edge enables.
                    if word(face, 6) & !0x700 != 0 {
                        return Err(UNSUPPORTED);
                    }
                    for i in [word(face, 0), word(face, 2), word(face, 4)] {
                        if ready.get(i as usize) != Some(&true) {
                            return Err(FAILED);
                        }
                        plan.indices.push(i);
                    }
                }
                plan.push(Operation::Triangles(start..plan.indices.len()))?;
            } else {
                for record in records.chunks_exact(size) {
                    match opcode {
                        MATRIX_LOAD => {
                            if count != 1 {
                                return Err(UNSUPPORTED);
                            }
                            plan.push(Operation::Load {
                                dest: matrices.index(dword(record, 0))?,
                                source: matrices.index(dword(record, 4))?,
                            })?;
                        }
                        MATRIX_MULTIPLY => {
                            plan.push(Operation::Multiply {
                                dest: matrices.index(dword(record, 0))?,
                                left: matrices.index(dword(record, 4))?,
                                right: matrices.index(dword(record, 8))?,
                            })?;
                        }
                        TRANSFORM => {
                            let kind = dword(record, 0);
                            if !(1..=3).contains(&kind) {
                                return Err(UNSUPPORTED);
                            }
                            plan.push(Operation::Transform {
                                slot: (kind - 1) as usize,
                                matrix: matrices.index(dword(record, 4))?,
                            })?;
                        }
                        LIGHT => {
                            let value = dword(record, 4);
                            match dword(record, 0) {
                                1 => {
                                    let color = material(value).ok_or(FAILED)?;
                                    plan.materials.try_reserve(1).map_err(|_| MEMORY)?;
                                    plan.push(Operation::Material(plan.materials.len()))?;
                                    plan.materials.push(color);
                                }
                                2 => plan.push(Operation::State(139, value))?,
                                _ => return Err(UNSUPPORTED),
                            }
                        }
                        RENDER => {
                            let kind = dword(record, 0);
                            let value = dword(record, 4);
                            if !render_state(kind) || kind == 8 && value != 3 {
                                return Err(UNSUPPORTED);
                            }
                            plan.push(Operation::State(kind, value))?;
                        }
                        PROCESS => {
                            let mode = match dword(record, 0) {
                                0 => Process::TransformLight,
                                1 => Process::Transform,
                                2 => Process::Copy,
                                _ => return Err(UNSUPPORTED),
                            };
                            let source = word(record, 4) as usize;
                            let dest = word(record, 6) as usize;
                            let n = dword(record, 8) as usize;
                            if dword(record, 12) != 0
                                || n > vertices
                                || source + n > vertices
                                || dest + n > vertices
                            {
                                return Err(FAILED);
                            }
                            ready[dest..dest + n].fill(true);
                            plan.push(Operation::Process {
                                source,
                                dest,
                                count: n,
                                mode,
                            })?;
                        }
                        STATUS => {
                            if dword(record, 0) != 1 {
                                // D3DSETSTATUS_STATUS
                                return Err(UNSUPPORTED);
                            }
                            plan.status = dword(record, 4);
                        }
                        BRANCH => {
                            let equal = plan.status & dword(record, 0) == dword(record, 4);
                            if equal != (dword(record, 8) != 0) {
                                let offset = dword(record, 12) as usize;
                                if offset == 0 {
                                    return Ok(plan);
                                }
                                // Offset is relative to the instruction header.
                                // A taken branch must skip its entire payload.
                                if offset < next || offset >= code.len() {
                                    return Err(FAILED);
                                }
                                next = offset;
                                break;
                            }
                        }
                        _ => return Err(UNSUPPORTED),
                    }
                }
            }
            code = &code[next..];
        }
    }
}

fn check(hr: i32) -> Result<(), i32> {
    if hr == 0 { Ok(()) } else { Err(hr) }
}

pub(super) fn run(
    r: &mut Renderer,
    matrices: &mut Matrices,
    material: impl Fn(u32) -> Option<Material>,
    viewport: &Viewport,
    bytes: &[u8],
    data: &mut ExecuteData,
) -> Result<(), i32> {
    let (size, instructions) = ranges(data, bytes.len())?;
    let plan = Plan::decode(
        &bytes[instructions],
        data.vertex_count as usize,
        data.status,
        matrices,
        material,
    )?;
    let normals = VertexLayout::new(0x112).ok_or(UNSUPPORTED)?;
    let lit = VertexLayout::new(0x1e2).ok_or(UNSUPPORTED)?;
    let transformed = VertexLayout::new(0x1c4).ok_or(UNSUPPORTED)?;
    if normals.stride() != STRIDE || lit.stride() != STRIDE || transformed.stride() != STRIDE {
        return Err(UNSUPPORTED);
    }
    let mut local = Vec::<u8>::new();
    local.try_reserve_exact(size).map_err(|_| MEMORY)?;
    local.resize(size, 0);
    // All reads are from the immutable, unmapped buffer. Each destination
    // and index was checked against the same vertex count by decode.
    unsafe { check(r.set_viewport(viewport))? };
    for op in plan.ops {
        match op {
            Operation::Material(i) => unsafe { check(r.set_material(&plan.materials[i]))? },
            Operation::State(kind, value) => check(apply_state(r, kind, value))?,
            Operation::Load { dest, source } => {
                // The Windows 10.0.26300 HAL copies the record but returns
                // E_FAIL, including for a standalone MATRIXLOAD and EXIT.
                matrices.replace(dest, matrices.value(source));
                return Err(0x80004005u32 as i32);
            }
            Operation::Multiply { dest, left, right } => {
                // Read both sources before overwriting either alias.
                let value = multiply_matrices(&matrices.value(left), &matrices.value(right));
                matrices.replace(dest, value);
            }
            Operation::Transform { slot, matrix } => matrices.select(slot, matrix),
            Operation::Process {
                source,
                dest,
                count,
                mode,
            } => {
                let src = &bytes[source * STRIDE..(source + count) * STRIDE];
                let dst = &mut local[dest * STRIDE..(dest + count) * STRIDE];
                if mode == Process::Copy {
                    dst.copy_from_slice(src);
                } else {
                    matrices.apply(r)?;
                    let light = mode == Process::TransformLight;
                    let layout = if light { &normals } else { &lit };
                    unsafe {
                        check(r.process(
                            layout.packed(src.as_ptr(), count as u32),
                            &transformed,
                            dst.as_mut_ptr(),
                            light,
                            true,
                        ))?;
                    }
                }
            }
            Operation::Triangles(range) => {
                let indices = &plan.indices[range];
                unsafe {
                    check(r.draw_input(
                        4,
                        transformed.packed(local.as_ptr(), data.vertex_count),
                        indices.as_ptr(),
                        indices.len() as u32,
                        0x10,
                    ))?;
                }
            }
        }
    }
    data.status = plan.status;
    Ok(())
}
