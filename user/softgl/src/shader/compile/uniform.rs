//! Shader bindings are initial values for each new executable. The
//! application can change them independently after the link.
use super::*;

#[derive(Default)]
struct Layout {
    // Shared blocks also use std140 packing here. Retain the qualifier
    // and matrix order so the linker can compare declarations.
    packing: (bool, bool),
    block_only: bool,
    binding: Option<usize>,
    location: Option<usize>,
}

impl Parser<'_> {
    // A location can precede a vertex input, a fragment output or a
    // uniform. Look past the layout lists before choosing a parser.
    pub(super) fn starts_uniform(&self) -> bool {
        let mut words = &self.words[self.pos..];
        while words.first() == Some(&"layout") {
            let Some(end) = words.iter().position(|&w| w == ")") else {
                return false;
            };
            words = &words[end + 1..];
        }
        words.first() == Some(&"uniform")
    }

    fn uniform_layout(&mut self, layout: &mut Layout, member: bool) -> Result<()> {
        while self.eat("layout") {
            self.need("(")?;
            loop {
                let key = self.take()?;
                if key == "binding" && self.binding_layout && !member {
                    self.need("=")?;
                    layout.binding = Some(preprocess::integer(self.take()?)? as usize);
                } else if key == "location" && self.uniform_locations && !member {
                    if layout.location.is_some() && !self.binding_layout {
                        return Err("duplicate uniform location");
                    }
                    self.need("=")?;
                    layout.location = Some(preprocess::integer(self.take()?)? as usize);
                } else {
                    layout.block_only = true;
                    match key {
                        "row_major" => layout.packing.1 = true,
                        "column_major" => layout.packing.1 = false,
                        "std140" if !member => layout.packing.0 = true,
                        "shared" if !member => layout.packing.0 = false,
                        _ => return Err("unsupported uniform layout"),
                    }
                }
                if !self.eat(",") {
                    break;
                }
            }
            self.need(")")?;
        }
        Ok(())
    }

    pub(super) fn uniform_declaration(&mut self, default: &mut (bool, bool)) -> Result<()> {
        let mut layout = Layout {
            packing: *default,
            ..Layout::default()
        };
        self.uniform_layout(&mut layout, false)?;
        self.need("uniform")?;
        if self.binding_layout {
            self.uniform_layout(&mut layout, false)?;
        }
        if self.version >= 140 {
            if self.eat(";") {
                if !layout.block_only || layout.binding.is_some() || layout.location.is_some() {
                    return Err("invalid uniform block default");
                }
                *default = layout.packing;
                return Ok(());
            }
            if self.words.get(self.pos + 1) == Some(&"{") {
                if layout.location.is_some() {
                    return Err("uniform blocks have no location");
                }
                return self.uniform_block(layout);
            }
        }
        let t = ty(self.take()?, self.version).ok_or("unknown uniform type")?;
        if layout.block_only || layout.binding.is_some() && !is_sampler(t) {
            return Err("invalid layout for uniform type");
        }
        let first = self.code.globals.len();
        let name = self.name()?;
        self.declaration(name, t, Storage::Uniform, true, layout.location)?;
        self.need(";")?;
        for g in &mut self.code.globals[first..] {
            let count = g.val.array.max(1);
            if let Some(loc) = g.location
                && (loc >= UNIFORM_LOCATIONS || count > UNIFORM_LOCATIONS - loc)
            {
                return Err("uniform location out of range");
            }
            if let Some(unit) = layout.binding {
                if unit >= TEXTURE_UNITS || count > TEXTURE_UNITS - unit {
                    return Err("sampler binding range exceeds texture units");
                }
                g.sampler_binding = Some(unit);
            }
        }
        Ok(())
    }

    fn uniform_block(&mut self, layout: Layout) -> Result<()> {
        let name = self.name()?;
        if name.starts_with("gl_")
            || self.vars.iter().any(|s| s.name == name)
            || self
                .code
                .blocks
                .iter()
                .any(|b| b.name == name || b.instance.as_deref() == Some(name))
        {
            return Err("invalid or duplicate uniform block");
        }
        self.need("{")?;
        // The instance name follows the closing brace. Delay publishing
        // symbols until we know which namespace owns the members.
        let mut members = Vec::new();
        let mut bytes = 0;
        let start = self.code.initial.len();
        while !self.eat("}") {
            let mut field = Layout {
                packing: layout.packing,
                ..Layout::default()
            };
            self.uniform_layout(&mut field, true)?;
            let t = ty(self.take()?, self.version).ok_or("unsupported block member")?;
            if is_sampler(t) || t == 0 {
                return Err("invalid block member");
            }
            loop {
                let key = self.name()?;
                if key.starts_with("gl_") || members.iter().any(|&(n, _, _)| n == key) {
                    return Err("invalid or duplicate uniform name");
                }
                let array = self.array()?;
                let val = self.alloc(t, array)?;
                let place = Field::place(val, field.packing.1, &mut bytes)?;
                members.push((key, val, place));
                if !self.eat(",") {
                    break;
                }
            }
            self.need(";")?;
        }
        if members.is_empty() {
            return Err("empty uniform block");
        }
        let (instance, array) = if self.peek() == ";" {
            (None, 0)
        } else {
            if self.version < 150 {
                return Err("uniform block instance requires GLSL 1.50");
            }
            let key = self.name()?;
            if key.starts_with("gl_")
                || key == name
                || self.vars.iter().any(|s| s.name == key)
                || self
                    .code
                    .blocks
                    .iter()
                    .any(|b| b.name == key || b.instance.as_deref() == Some(key))
            {
                return Err("invalid uniform block instance");
            }
            (Some(String::from(key)), self.array()?)
        };
        self.need(";")?;
        let count = array.max(1);
        let used: usize = self.code.blocks.iter().map(|b| b.array.max(1)).sum();
        if count + used > STAGE_BLOCKS {
            return Err("uniform block count exceeds stage limit");
        }
        if let Some(base) = layout.binding
            && (base >= crate::arrays::UNIFORM_SLOTS || count > crate::arrays::UNIFORM_SLOTS - base)
        {
            return Err("uniform block binding range exceeds buffer slots");
        }
        // Array instances have distinct registers, but reflection exposes
        // just one set of qualified member names for the entire array.
        let stride = self.code.initial.len() - start;
        if count > 1 {
            self.alloc(VEC4, stride * (count - 1))?;
        }
        let first = self.code.globals.len();
        for (key, val, field) in members {
            let reflected = if instance.is_some() {
                format!("{name}.{key}")
            } else {
                if key == name
                    || self.vars.iter().any(|s| s.name == key)
                    || self
                        .code
                        .blocks
                        .iter()
                        .any(|b| b.name == key || b.instance.as_deref() == Some(key))
                {
                    return Err("duplicate uniform name");
                }
                self.vars.push(Symbol {
                    name: key,
                    val,
                    global: Some(self.code.globals.len()),
                    readonly: true,
                });
                String::from(key)
            };
            self.code.globals.push(Global {
                sampler_binding: None,
                field: Some(field),
                location: None,
                name: reflected,
                kind: Storage::Uniform,
                val,
                used: false,
            });
        }
        self.code.blocks.push(Declaration {
            name: name.into(),
            instance,
            array,
            stride,
            binding: layout.binding,
            layout: layout.packing,
            bytes: bytes.next_multiple_of(16),
            globals: first..self.code.globals.len(),
        });
        Ok(())
    }

    pub(super) fn block_member(&mut self, block: usize) -> Result<Value> {
        let decl = &self.code.blocks[block];
        let (array, stride) = (decl.array, decl.stride);
        let fields = decl.globals.clone();
        let start = self.code.globals[fields.start].val.at;
        let base = if array == 0 {
            start
        } else {
            self.need("[")?;
            let at = if self.words.get(self.pos + 1) == Some(&"]")
                && let Ok(i) = preprocess::integer(self.peek())
            {
                self.pos += 1;
                if i as usize >= array {
                    return Err("uniform block array index out of bounds");
                }
                start + i as usize * stride
            } else {
                if self.version < 400 {
                    return Err("constant uniform block index required");
                }
                let i = self.expr(0)?;
                if i.ty != INT || i.array != 0 {
                    return Err("integer block index required");
                }
                let i = self.convert(i, FLOAT)?;
                let scratch = self.alloc(VEC4, stride)?;
                self.emit(Op::Index(scratch.at, start, i.at, array, stride))?;
                scratch.at
            };
            self.need("]")?;
            at
        };
        self.need(".")?;
        let name = self.name()?;
        let g = self.code.globals[fields]
            .iter_mut()
            .find(|g| g.name.split_once('.').is_some_and(|(_, key)| key == name))
            .ok_or("unknown uniform block member")?;
        g.used = true;
        Ok(Value {
            at: base + (g.val.at - start),
            ..g.val
        })
    }
}
