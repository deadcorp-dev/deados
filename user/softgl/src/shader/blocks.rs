//! GLSL 1.40 uniform blocks. The link owns layout and binding numbers.
//! Buffer objects and their current ranges belong to the context.
use super::*;
use core::ops::Range;

pub(super) struct Declaration {
    pub name: String,
    pub instance: Option<String>,
    pub array: usize,
    pub stride: usize,
    pub binding: Option<usize>,
    pub layout: (bool, bool),
    pub bytes: usize,
    pub globals: Range<usize>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Field {
    offset: usize,
    row: bool,
}

impl Field {
    fn stride(self, ty: u32) -> usize {
        16 * if self.row { width(ty) } else { cols(ty) }
    }

    pub(super) fn place(v: Value, row: bool, end: &mut usize) -> Result<Self> {
        // std140 arrays and each row/column of a matrix have a vec4
        // stride. A standalone vec3 can share its last word with a scalar.
        let padded = v.array != 0 || cols(v.ty) != 1;
        let alignment = if padded {
            16
        } else {
            4 * v.width().next_power_of_two()
        };
        let offset = end.next_multiple_of(alignment);
        let field = Self {
            offset,
            row: row && cols(v.ty) > 1,
        };
        *end = offset
            + if padded {
                field.stride(v.ty) * v.array.max(1)
            } else {
                4 * v.width()
            };
        if *end > BLOCK_BYTES {
            return Err("uniform block size limit");
        }
        Ok(field)
    }

    fn upload(self, u: &Uniform, bytes: &[u8], dst: &mut [V]) -> Option<()> {
        let n = width(u.ty);
        let columns = cols(u.ty);
        for (reg, out) in dst.iter_mut().enumerate() {
            let base = self.offset + (reg / columns) * self.stride(u.ty);
            let col = reg % columns;
            let mut value = [0.; 4];
            for (row, v) in value[..n].iter_mut().enumerate() {
                let at = base
                    + if self.row {
                        16 * row + 4 * col
                    } else {
                        16 * col + 4 * row
                    };
                let bits = u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?);
                *v = match u.ty {
                    BOOL => u32::from(bits != 0) as f32,
                    _ => f32::from_bits(bits),
                };
            }
            *out = if n == 1 { [value[0]; 4] } else { value };
        }
        Some(())
    }
}

pub(super) struct Block {
    pub name: String,
    layout: (bool, bool),
    bytes: usize,
    members: Range<usize>,
    referenced: [bool; 2],
    binding: usize,
    array: usize,
    instanced: bool,
    register_offset: usize,
}

impl Block {
    fn matches(&self, name: &str) -> bool {
        self.name == name || self.name.strip_suffix("[0]") == Some(name)
    }
}

pub(super) fn link(stages: [&Code; 2], uniforms: &mut Vec<Uniform>) -> Result<Vec<Block>> {
    let mut blocks: Vec<Block> = Vec::new();
    for (stage, code) in stages.into_iter().enumerate() {
        for decl in &code.blocks {
            let fields = &code.globals[decl.globals.clone()];
            let used = fields.iter().any(|g| g.used);
            let count = decl.array.max(1);
            if let Some(i) = blocks.iter().position(|b| b.matches(&decl.name)) {
                let b = &blocks[i];
                if b.layout != decl.layout
                    || b.instanced != decl.instance.is_some()
                    || b.array != decl.array
                    || blocks[i..i + count]
                        .iter()
                        .enumerate()
                        .any(|(j, b)| b.binding != decl.binding.map_or(0, |base| base + j))
                    || b.bytes != decl.bytes
                    || b.members.len() != fields.len()
                {
                    return Err("uniform block layouts disagree");
                }
                for (u, g) in uniforms[b.members.clone()].iter_mut().zip(fields) {
                    if u.name.trim_end_matches("[0]") != g.name
                        || u.ty != g.val.ty
                        || u.count != g.val.array.max(1)
                        || u.name.ends_with("[0]") != (g.val.array != 0)
                        || u.field.map(|(_, f)| f) != g.field
                    {
                        return Err("uniform block members disagree");
                    }
                    u.regs[stage] = Some(g.val.at);
                }
                for b in &mut blocks[i..i + count] {
                    b.referenced[stage] = used;
                }
                continue;
            }
            let start = uniforms.len();
            for g in fields {
                if uniforms
                    .iter()
                    .any(|u| u.name.trim_end_matches("[0]") == g.name)
                {
                    return Err("conflicting uniform names");
                }
                let mut name = g.name.clone();
                if g.val.array != 0 {
                    name.push_str("[0]");
                }
                let mut regs = [None; 2];
                regs[stage] = Some(g.val.at);
                uniforms.push(Uniform {
                    name,
                    regs,
                    ty: g.val.ty,
                    count: g.val.array.max(1),
                    location: 0,
                    field: Some((blocks.len(), g.field.ok_or("missing uniform layout")?)),
                });
            }
            let mut referenced = [false; 2];
            referenced[stage] = used;
            // The first instance owns the reflected member indices. Each
            // array element has its own mutable buffer binding and storage.
            for i in 0..count {
                let name = if decl.array == 0 {
                    decl.name.clone()
                } else {
                    alloc::format!("{}[{i}]", decl.name)
                };
                blocks.push(Block {
                    name,
                    layout: decl.layout,
                    bytes: decl.bytes,
                    members: start..uniforms.len(),
                    referenced,
                    binding: decl.binding.map_or(0, |base| base + i),
                    array: decl.array,
                    instanced: decl.instance.is_some(),
                    register_offset: decl.stride * i,
                });
            }
        }
    }
    Ok(blocks)
}

impl Executable {
    pub(crate) fn load_blocks(&self, buffers: &crate::arrays::Buffers) -> Option<()> {
        for block in &self.blocks {
            if !block.referenced.contains(&true) {
                continue;
            }
            let bytes = buffers.uniform_bytes(block.binding, block.bytes)?;
            for u in &self.uniforms[block.members.clone()] {
                let (_, field) = u.field?;
                for (&at, stage) in u.regs.iter().zip(&self.stages) {
                    if let Some(at) = at {
                        let mut machine = stage.state.borrow_mut();
                        let at = at + block.register_offset;
                        let dst = machine.r.get_mut(at..at + u.count * cols(u.ty))?;
                        field.upload(u, bytes, dst)?;
                    }
                }
            }
        }
        Some(())
    }
}

impl Programs {
    pub fn block_index(&mut self, id: u32, name: &str) -> Gl<u32> {
        let p = self.program(id)?;
        if p.linked && p.compute.is_some() {
            return Ok(u32::MAX);
        }
        Ok(self
            .executable(id)?
            .blocks
            .iter()
            .position(|b| b.matches(name))
            .map_or(u32::MAX, |i| i as u32))
    }
    pub fn bind_block(&mut self, id: u32, index: u32, binding: u32) -> Gl<()> {
        let p = self.program(id)?;
        let e = p
            .exe
            .as_mut()
            .filter(|_| p.linked)
            .ok_or(INVALID_OPERATION)?;
        let b = e.blocks.get_mut(index as usize).ok_or(INVALID_VALUE)?;
        if binding as usize >= crate::arrays::UNIFORM_SLOTS {
            return Err(INVALID_VALUE);
        }
        b.binding = binding as usize;
        Ok(())
    }
    pub fn block_name(&mut self, id: u32, index: u32) -> Gl<&str> {
        Ok(&self
            .executable(id)?
            .blocks
            .get(index as usize)
            .ok_or(INVALID_VALUE)?
            .name)
    }
    pub fn block_info(
        &mut self,
        id: u32,
        index: u32,
        key: u32,
        mut out: impl FnMut(usize, i32),
    ) -> Gl<()> {
        let b = self
            .executable(id)?
            .blocks
            .get(index as usize)
            .ok_or(INVALID_VALUE)?;
        let value = match key {
            0x8a3f => b.binding,
            0x8a40 => b.bytes,
            0x8a41 => b.name.len() + 1,
            0x8a42 => b.members.len(),
            0x8a43 => {
                for (i, k) in b.members.clone().enumerate() {
                    out(i, k as i32);
                }
                return Ok(());
            }
            0x8a44 => b.referenced[0] as usize,
            0x8a46 => b.referenced[1] as usize,
            _ => return Err(INVALID_ENUM),
        };
        out(0, value as i32);
        Ok(())
    }

    pub fn uniform_index(&mut self, id: u32, name: &str) -> Gl<u32> {
        let uniforms = self.program(id)?.uniforms()?;
        Ok(uniforms
            .iter()
            .position(|u| u.name == name || u.name.strip_suffix("[0]") == Some(name))
            .map_or(u32::MAX, |i| i as u32))
    }

    pub fn uniform_info(&mut self, id: u32, index: u32, key: u32) -> Gl<i32> {
        let u = self
            .program(id)?
            .uniforms()?
            .get(index as usize)
            .ok_or(INVALID_VALUE)?;
        Ok(match key {
            0x8a37 => u.ty as i32,
            0x8a38 => u.count as i32,
            0x8a39 => u.name.len() as i32 + 1,
            0x8a3a => u.field.map_or(-1, |(i, _)| i as i32),
            0x8a3b => u.field.map_or(-1, |(_, f)| f.offset as i32),
            0x8a3c => u.field.map_or(-1, |(_, f)| {
                if u.name.ends_with("[0]") {
                    f.stride(u.ty) as i32
                } else {
                    0
                }
            }),
            0x8a3d => u.field.map_or(-1, |_| if cols(u.ty) > 1 { 16 } else { 0 }),
            0x8a3e => u.field.is_some_and(|(_, f)| f.row) as i32,
            _ => return Err(INVALID_ENUM),
        })
    }
}
