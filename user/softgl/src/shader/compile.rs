//! Single-pass compiler. Function bodies use separate register ranges.
//! Only calls to completed definitions are allowed, ruling out recursion.
use super::vm::Builtin;
use super::*;
use alloc::format;
mod integer;
mod matrices;
mod uniform;
type Mask = [u8; 4];

struct Symbol<'a> {
    name: &'a str,
    val: Value,
    global: Option<usize>,
    readonly: bool,
}
struct Function<'a> {
    name: &'a str,
    start: usize,
    params: Vec<Value>,
    out: Value,
}
struct Parser<'a> {
    words: Vec<&'a str>,
    pos: usize,
    depth: u32,
    fragment: bool,
    version: u16,
    draw_instanced: bool,
    draw_parameters: bool,
    texture_multisample: bool,
    explicit_locations: bool,
    uniform_locations: bool,
    binding_layout: bool,
    main: bool,
    code: Code,
    vars: Vec<Symbol<'a>>,
    funcs: Vec<Function<'a>>,
    result: Option<Value>,
}
fn ty(name: &str, version: u16) -> Option<u32> {
    Some(match name {
        "float" => FLOAT,
        "bool" => BOOL,
        "int" => INT,
        "void" => 0,
        "vec2" => VEC2,
        "ivec2" => IVEC2,
        "ivec3" => IVEC3,
        "uint" if version >= 130 => UINT,
        "uvec2" if version >= 130 => UVEC2,
        "uvec3" if version >= 130 => UVEC3,
        "vec3" => VEC3,
        "vec4" => VEC4,
        "mat2x2" if version >= 120 => MAT2,
        "mat2x3" if version >= 120 => MAT2X3,
        "mat2x4" if version >= 120 => MAT2X4,
        "mat3x2" if version >= 120 => MAT3X2,
        "mat3x3" if version >= 120 => MAT3,
        "mat3x4" if version >= 120 => MAT3X4,
        "mat4x2" if version >= 120 => MAT4X2,
        "mat4x3" if version >= 120 => MAT4X3,
        "mat4x4" if version >= 120 => MAT4,
        "mat2" => MAT2,
        "mat3" => MAT3,
        "mat4" => MAT4,
        "samplerBuffer" if version >= 140 => TEX_BUFFER,
        "isamplerBuffer" if version >= 140 => ITEX_BUFFER,
        "usamplerBuffer" if version >= 140 => UTEX_BUFFER,
        "ivec4" => IVEC4,
        "uvec4" if version >= 130 => UVEC4,
        "sampler2DRect" => TEX_RECT,
        "sampler1D" => TEX_1D,
        "sampler2D" => TEX,
        "sampler2DMS" => TEX_MS,
        "sampler2DShadow" => SHADOW,
        _ => return None,
    })
}
fn swizzle(word: &str, size: usize) -> Result<Mask> {
    if word.is_empty() || word.len() > 4 {
        return Err("invalid swizzle");
    }
    for set in ["xyzw", "rgba", "stpq"] {
        let mut mask = [0; 4];
        if word.bytes().enumerate().all(|(i, b)| {
            if let Some(k) = set.as_bytes()[..size].iter().position(|&x| x == b) {
                mask[i] = k as u8;
                true
            } else {
                false
            }
        }) {
            if word.len() == 1 {
                mask = [mask[0]; 4]
            }
            return Ok(mask);
        }
    }
    Err("invalid vector field")
}
pub(super) fn compile(source: &str, fragment: bool) -> core::result::Result<Code, String> {
    let source = preprocess::tokens(source)?;
    let mut p = Parser {
        words: source.words,
        version: source.version,
        draw_instanced: source.draw_instanced,
        draw_parameters: source.draw_parameters,
        texture_multisample: source.version >= 150 || source.texture_multisample,
        explicit_locations: source.version >= 330 || source.explicit_locations,
        uniform_locations: source.version >= 430 || source.uniform_locations,
        binding_layout: source.version >= 420 || (source.version >= 130 && source.binding_layout),
        pos: 0,
        depth: 0,
        fragment,
        main: false,
        code: Code::default(),
        vars: Vec::new(),
        funcs: Vec::new(),
        result: None,
    };
    if let Err(e) = p.parse() {
        let left = p.pos.saturating_sub(3);
        return Err(format!(
            "{e} near {:?}",
            &p.words[left..(p.pos + 2).min(p.words.len())]
        ));
    }
    Ok(p.code)
}
impl<'a> Parser<'a> {
    fn peek(&self) -> &'a str {
        self.words.get(self.pos).copied().unwrap_or("")
    }
    fn take(&mut self) -> Result<&'a str> {
        let w = self.peek();
        if w.is_empty() {
            return Err("unexpected end of source");
        }
        self.pos += 1;
        Ok(w)
    }
    fn eat(&mut self, w: &str) -> bool {
        if self.peek() != w {
            return false;
        }
        self.pos += 1;
        true
    }
    fn need(&mut self, w: &'static str) -> Result<()> {
        if self.eat(w) { Ok(()) } else { Err(w) }
    }
    fn name(&mut self) -> Result<&'a str> {
        let w = self.take()?;
        if w.len() > 255 || !(w.starts_with('_') || w.as_bytes()[0].is_ascii_alphabetic()) {
            return Err("expected identifier");
        }
        Ok(w)
    }
    fn array(&mut self) -> Result<usize> {
        if !self.eat("[") {
            return Ok(0);
        }
        let n = self.take()?.parse().map_err(|_| "expected array length")?;
        self.need("]")?;
        if !(1..=1024).contains(&n) {
            return Err("invalid array length");
        }
        Ok(n)
    }
    fn alloc(&mut self, ty: u32, array: usize) -> Result<Value> {
        if ty == TEX_RECT && self.version < 140 {
            return Err("sampler2DRect requires GLSL 1.40");
        }
        if ty == TEX_MS && !self.texture_multisample {
            return Err("sampler2DMS requires GLSL 1.50 or ARB_texture_multisample");
        }
        let initial = &mut self.code.initial;
        let v = Value {
            at: initial.len(),
            ty,
            array,
        };
        if v.at + v.size() > 16384 {
            return Err("register limit");
        }
        initial
            .try_reserve(v.size())
            .map_err(|_| "register storage")?;
        initial.resize(v.at + v.size(), [0.; 4]);
        Ok(v)
    }
    fn emit(&mut self, op: Op) -> Result<usize> {
        let ops = &mut self.code.ops;
        if ops.len() >= 65536 {
            return Err("instruction limit");
        }
        ops.try_reserve(1).map_err(|_| "instruction storage")?;
        ops.push(op);
        Ok(ops.len() - 1)
    }
    fn patch(&mut self, i: usize) {
        let end = self.code.ops.len();
        match &mut self.code.ops[i] {
            Op::Jump(k) | Op::False(_, k) => *k = end,
            _ => unreachable!(),
        }
    }
    fn literal(&mut self, t: u32, x: f32) -> Result<Value> {
        let v = self.alloc(t, 0)?;
        self.code.initial[v.at] = [x; 4];
        if self.fragment && t == FLOAT {
            self.code
                .float_literals
                .try_reserve(1)
                .map_err(|_| "literal storage")?;
            self.code.float_literals.push(v.at);
        }
        Ok(v)
    }
    fn copy(&mut self, d: Value, a: Value) -> Result<()> {
        if d.size() != a.size()
            || d.width() != a.width()
            || d.array != a.array
            || a.ty == 0
            || d.ty == 0
        {
            return Err("incompatible assignment");
        }
        let a = self.convert(a, d.ty)?;
        for j in 0..d.size() {
            self.emit(Op::Mov(d.at + j, a.at + j))?;
        }
        Ok(())
    }
    fn declare(
        &mut self,
        name: &'a str,
        t: u32,
        array: usize,
        kind: Storage,
        constant: bool,
    ) -> Result<Value> {
        if t == 0 || self.vars.len() >= 2048 {
            return Err("invalid declaration or too many variables");
        }
        if sign(t).is_some() {
            if kind == Storage::Attribute && self.version < 130 {
                return Err("integer vertex inputs require GLSL 1.30");
            }
            // GLSL 1.30 and 1.40 also require flat on integer vertex
            // outputs. Later versions match qualifiers at link time.
            if kind == Storage::Varying && (self.fragment || self.version < 150) {
                return Err("integer varying requires flat");
            }
        }
        if buffer_sampler(t) && kind != Storage::Uniform && kind != Storage::Local {
            return Err("invalid buffer sampler storage");
        }
        let val = self.alloc(t, array)?;
        let global = if kind != Storage::Local {
            if self.code.globals.iter().any(|g| g.base_name() == name)
                || self
                    .code
                    .blocks
                    .iter()
                    .any(|b| b.name == name || b.instance.as_deref() == Some(name))
            {
                return Err("duplicate global");
            }
            let mut reflected = String::from(name);
            if kind == Storage::Attribute && array > 0 {
                reflected.push_str("[0]");
            }
            self.code.globals.push(Global {
                field: None,
                sampler_binding: None,
                location: None,
                name: reflected,
                kind,
                val,
                used: false,
            });
            Some(self.code.globals.len() - 1)
        } else {
            None
        };
        let readonly = constant
            || matches!(kind, Storage::Uniform | Storage::Attribute)
            || self.fragment && kind.varying();
        self.vars.push(Symbol {
            name,
            val,
            global,
            readonly,
        });
        Ok(val)
    }
    fn lookup(&mut self, name: &str, write: bool) -> Result<Value> {
        let name = if name == "gl_InstanceIDARB" && self.draw_instanced && self.version >= 140 {
            "gl_InstanceID"
        } else {
            name
        };
        let Some(sym) = self.vars.iter().rev().find(|s| s.name == name) else {
            if !write
                && let Some(i) = self
                    .code
                    .blocks
                    .iter()
                    .position(|b| b.instance.as_deref() == Some(name))
            {
                return self.block_member(i);
            }
            return Err("undeclared variable");
        };
        if write && sym.readonly {
            return Err("read-only variable");
        }
        if let Some(i) = sym.global {
            let global = &mut self.code.globals[i];
            if write && global.kind == Storage::Builtin && name == "gl_FragDepth" {
                self.code.frag_depth = Some(sym.val.at);
            }
            if write || global.kind != Storage::Output {
                global.used = true;
            }
        }
        Ok(sym.val)
    }
    fn parse(&mut self) -> Result<()> {
        if self.fragment {
            self.declare("gl_FragColor", VEC4, 0, Storage::Builtin, false)?;
            self.declare("gl_FragCoord", VEC4, 0, Storage::Builtin, true)?;
            self.declare("gl_FrontFacing", BOOL, 0, Storage::Builtin, true)?;
            self.declare(
                "gl_FragData",
                VEC4,
                crate::DRAW_BUFFERS,
                Storage::Builtin,
                false,
            )?;
            self.declare("gl_FragDepth", FLOAT, 0, Storage::Builtin, false)?;
        } else {
            self.declare("gl_Position", VEC4, 0, Storage::Builtin, false)?;
            if self.version >= 130 {
                self.code.vertex_id = Some(
                    self.declare("gl_VertexID", INT, 0, Storage::Builtin, true)?
                        .at,
                );
            }
            if self.draw_parameters {
                self.code.draw_parameters = Some([
                    self.declare("gl_BaseVertexARB", INT, 0, Storage::Builtin, true)?
                        .at,
                    self.declare("gl_BaseInstanceARB", INT, 0, Storage::Builtin, true)?
                        .at,
                    self.declare("gl_DrawIDARB", INT, 0, Storage::Builtin, true)?
                        .at,
                ]);
            }
            if self.version >= 140 || self.draw_instanced {
                let name = if self.version >= 140 {
                    "gl_InstanceID"
                } else {
                    "gl_InstanceIDARB"
                };
                self.code.instance_id =
                    Some(self.declare(name, INT, 0, Storage::Builtin, true)?.at);
            }
        }
        let mut default_layout = (false, false);
        while !self.peek().is_empty() {
            if self.eat(";") {
                continue;
            }
            if self.starts_uniform() {
                self.uniform_declaration(&mut default_layout)?;
                continue;
            }
            let location = if self.peek() == "layout" {
                Some(self.interface_location()?)
            } else {
                None
            };
            if self.version >= 130 && self.fragment && self.eat("out") {
                self.fragment_outputs(location)?;
                continue;
            }
            let flat = self.version >= 130 && self.eat("flat");
            if flat && !matches!((self.fragment, self.peek()), (true, "in") | (false, "out")) {
                return Err("flat requires a vertex output or fragment input");
            }
            let kind = match self.peek() {
                "in" if self.version >= 130 && !self.fragment => Storage::Attribute,
                "in" if self.version >= 130 => Storage::Varying,
                "out" if self.version >= 130 => Storage::Varying,
                "varying" => Storage::Varying,
                "attribute" if !self.fragment => Storage::Attribute,
                _ => Storage::Local,
            };
            if location.is_some() && kind != Storage::Attribute {
                return Err("location requires a vertex input or fragment output");
            }
            if kind != Storage::Local {
                self.pos += 1
            }
            let constant = self.eat("const");
            if constant && kind != Storage::Local {
                return Err("invalid const qualifier");
            }
            let t = ty(self.take()?, self.version).ok_or("unknown type")?;
            let kind = if flat {
                if sign(t).is_none() && !matches!(t, FLOAT | VEC2 | VEC3 | VEC4) {
                    return Err("unsupported flat declaration");
                }
                Storage::Flat
            } else {
                kind
            };
            let name = self.name()?;
            if self.eat("(") {
                if kind != Storage::Local {
                    return Err("invalid function qualifier");
                }
                self.function(name, t)?
            } else {
                self.declaration(name, t, kind, constant, location)?;
                self.need(";")?
            }
        }
        if self.fragment {
            let outputs = &self.code.globals;
            if outputs[3].used {
                if outputs[0].used || outputs[0].kind == Storage::Output {
                    return Err("cannot combine gl_FragData with another fragment output");
                }
                self.code.frag_data = Some(outputs[3].val.at);
            }
        }
        if !self.main {
            return Err("missing main function");
        }
        Ok(())
    }
    fn interface_location(&mut self) -> Result<usize> {
        if !self.explicit_locations {
            return Err("location requires GLSL 3.30 or ARB_explicit_attrib_location");
        }
        self.need("layout")?;
        self.need("(")?;
        let mut location = None;
        let mut indexed = false;
        loop {
            let key = self.take()?;
            self.need("=")?;
            let number = preprocess::integer(self.take()?)?;
            if number > i32::MAX as u32 {
                return Err("location exceeds signed integer range");
            }
            match key {
                "location" if location.is_none() => location = Some(number as usize),
                "index" if self.fragment && self.version >= 330 && !indexed => {
                    if number != 0 {
                        return Err("dual-source blending unsupported");
                    }
                    indexed = true;
                }
                _ => return Err("invalid or duplicate location qualifier"),
            }
            if !self.eat(",") {
                break;
            }
        }
        self.need(")")?;
        location.ok_or("missing location")
    }

    fn fragment_outputs(&mut self, location: Option<usize>) -> Result<()> {
        self.need("vec4")?;
        loop {
            let name = self.name()?;
            let array = self.array()?;
            if name.starts_with("gl_") || self.vars.iter().any(|sym| sym.name == name) {
                return Err("invalid fragment output");
            }
            if self.vars[0].name == "gl_FragColor" {
                if self.code.globals[0].used {
                    return Err("mixed fragment outputs");
                }
                // A single color can reuse register zero on the packet and
                // device paths. An array needs a separate contiguous range
                // so that it cannot overwrite FragCoord or FrontFacing.
                let val = if array == 0 {
                    self.vars[0].val
                } else {
                    self.alloc(VEC4, array)?
                };
                self.vars[0].name = name;
                self.vars[0].val = val;
                let output = &mut self.code.globals[0];
                output.name = name.into();
                output.val = val;
                output.kind = Storage::Output;
                output.location = location;
            } else {
                self.declare(name, VEC4, array, Storage::Output, false)?;
                self.code.globals.last_mut().unwrap().location = location;
            }
            if !self.eat(",") {
                return self.need(";");
            }
        }
    }

    fn declaration(
        &mut self,
        mut name: &'a str,
        t: u32,
        kind: Storage,
        constant: bool,
        location: Option<usize>,
    ) -> Result<()> {
        loop {
            let array = self.array()?;
            if kind == Storage::Attribute {
                if array != 0 && self.version < 150 {
                    return Err("vertex input arrays require GLSL 1.50");
                }
                if name.starts_with("gl_") || t == BOOL || is_sampler(t) {
                    return Err("invalid vertex input");
                }
            }
            let d = self.declare(name, t, array, kind, constant)?;
            if matches!(kind, Storage::Attribute | Storage::Uniform) {
                self.code.globals.last_mut().unwrap().location = location;
            }
            if self.eat("=") {
                if kind != Storage::Local {
                    return Err("invalid initializer");
                }
                let a = self.expr(0)?;
                self.copy(d, a)?;
            }
            if !self.eat(",") {
                break;
            }
            name = self.name()?;
        }
        Ok(())
    }
    fn function(&mut self, name: &'a str, t: u32) -> Result<()> {
        let scope = self.vars.len();
        let mut params = Vec::new();
        self.eat("void");
        if !self.eat(")") {
            loop {
                let constant = self.eat("const");
                self.eat("in");
                let t = ty(self.take()?, self.version).ok_or("unknown parameter type")?;
                let key = self.name()?;
                let array = self.array()?;
                params.push(self.declare(key, t, array, Storage::Local, constant)?);
                if self.eat(")") {
                    break;
                }
                self.need(",")?;
            }
        }
        let main = name == "main";
        if main && (self.main || t != 0 || !params.is_empty()) {
            return Err("invalid main");
        }
        let out = self.alloc(t, 0)?;
        self.result = (t != 0).then_some(out);
        let skip = self.emit(Op::Jump(0))?;
        let start = skip + 1;
        self.need("{")?;
        self.block()?;
        self.emit(Op::Ret)?;
        self.vars.truncate(scope);
        if main {
            self.main = true;
            self.code.ops[skip] = Op::Jump(start);
        } else {
            self.patch(skip);
            self.funcs.push(Function {
                name,
                start,
                params,
                out,
            })
        }
        Ok(())
    }
    fn block(&mut self) -> Result<()> {
        let base = self.vars.len();
        while !self.eat("}") {
            self.statement()?
        }
        self.vars.truncate(base);
        Ok(())
    }
    fn statement(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > 48 {
            return Err("statement nesting limit");
        }
        if self.eat("{") {
            self.block()?
        } else if self.eat("if") {
            self.need("(")?;
            let cond = self.expr(0)?;
            self.need(")")?;
            let test = self.emit(Op::False(cond.at, 0))?;
            self.statement()?;
            if self.eat("else") {
                let skip = self.emit(Op::Jump(0))?;
                self.patch(test);
                self.statement()?;
                self.patch(skip)
            } else {
                self.patch(test)
            }
        } else if self.eat("for") {
            let base = self.vars.len();
            self.need("(")?;
            self.simple()?;
            self.need(";")?;
            let test = self.code.ops.len();
            let cond = self.expr(0)?;
            self.need(";")?;
            let end = self.emit(Op::False(cond.at, 0))?;
            let body = self.emit(Op::Jump(0))?;
            let step = self.code.ops.len();
            self.simple()?;
            self.need(")")?;
            self.emit(Op::Jump(test))?;
            self.patch(body);
            self.statement()?;
            self.emit(Op::Jump(step))?;
            self.patch(end);
            self.vars.truncate(base)
        } else if !self.eat(";") {
            if self.eat("return") {
                if let Some(out) = self.result {
                    let a = self.expr(0)?;
                    self.copy(out, a)?
                }
                self.emit(Op::Ret)?;
            } else if self.fragment && self.eat("discard") {
                self.emit(Op::Kill)?;
            } else {
                self.simple()?
            }
            self.need(";")?;
        }
        self.depth -= 1;
        Ok(())
    }
    fn simple(&mut self) -> Result<()> {
        let constant = self.eat("const");
        if let Some(t) = ty(self.peek(), self.version) {
            self.pos += 1;
            let name = self.name()?;
            return self.declaration(name, t, Storage::Local, constant, None);
        }
        let prefix = matches!(self.peek(), "++" | "--")
            .then(|| self.take())
            .transpose()?;
        let name = self.name()?;
        if self.peek() == "(" {
            self.call(name)?;
            return Ok(());
        }
        let mut d = self.lookup(name, true)?;
        let mut field = None;
        while self.eat("[") {
            let k = self
                .take()?
                .parse::<usize>()
                .map_err(|_| "constant write index required")?;
            self.need("]")?;
            if d.array > 0 && k < d.array {
                d.at += k * cols(d.ty);
                d.array = 0
            } else if d.array == 0 && cols(d.ty) > 1 && k < cols(d.ty) {
                d.at += k;
                d.ty = vector(d.width())
            } else if d.array == 0 && cols(d.ty) == 1 && k < d.width() {
                field = Some(([k as u8; 4], 1));
                break;
            } else {
                return Err("index out of range");
            }
        }
        if field.is_none() && self.eat(".") {
            if d.size() != 1 {
                return Err("expected vector");
            }
            let f = self.name()?;
            field = Some((swizzle(f, d.width())?, f.len()));
        }
        let op = if let Some(op) = prefix {
            op
        } else {
            self.take()?
        };
        let mut a = match op {
            "++" | "--" => self.number(if sign(d.ty) == Some(Sign::Unsigned) {
                "1u"
            } else {
                "1"
            })?,
            "=" | "+=" | "-=" | "*=" | "/=" => self.expr(0)?,
            _ => return Err("expected assignment"),
        };
        if op != "=" {
            let b = if let Some((mask, n)) = field {
                self.shuffle(d, mask, n)?
            } else {
                d
            };
            a = self.binary(&op[..1], b, a)?;
        }
        if let Some((mask, n)) = field {
            if n != a.width() || a.size() != 1 {
                return Err("swizzle width mismatch");
            }
            for i in 1..n {
                if mask[..i].contains(&mask[i]) {
                    return Err("repeated component");
                }
            }
            let a = self.convert(a, d.ty)?;
            self.emit(Op::Insert(d.at, a.at, mask, n))?;
        } else {
            self.copy(d, a)?
        }
        Ok(())
    }
    fn shuffle(&mut self, a: Value, mask: Mask, n: usize) -> Result<Value> {
        let ty = if let Some(kind) = sign(a.ty) {
            kind.vector(n)
        } else {
            vector(n)
        };
        let v = self.alloc(ty, 0)?;
        self.emit(Op::Shuffle(v.at, a.at, mask))?;
        Ok(v)
    }
    fn expr(&mut self, min: u8) -> Result<Value> {
        self.depth += 1;
        if self.depth > 60 {
            return Err("expression nesting limit");
        }
        let word = self.take()?;
        let mut a = match word {
            "(" => {
                let v = self.expr(0)?;
                self.need(")")?;
                v
            }
            "-" | "!" | "+" | "~" => {
                let v = self.expr(11)?;
                if word == "+" {
                    v
                } else if let Some(kind) = sign(v.ty) {
                    let op = match word {
                        "-" => Word::Neg,
                        "~" if self.version >= 130 => Word::Invert,
                        _ => return Err("invalid integer unary operator"),
                    };
                    self.word(op, kind, v.ty, &[v])?
                } else if word == "~" {
                    return Err("integer operand required");
                } else {
                    let out = self.alloc(v.ty, 0)?;
                    for i in 0..cols(v.ty) {
                        self.emit(Op::Math(
                            if word == "-" {
                                Builtin::Neg
                            } else {
                                Builtin::Not
                            },
                            out.at + i,
                            [v.at + i, 0, 0],
                            v.width(),
                        ))?;
                    }
                    out
                }
            }
            "true" | "false" => self.literal(BOOL, if word == "true" { 1. } else { 0. })?,
            _ if word.starts_with('.') || word.as_bytes()[0].is_ascii_digit() => {
                self.number(word)?
            }
            _ if self.peek() == "(" || ty(word, self.version).is_some() => self.call(word)?,
            _ => self.lookup(word, false)?,
        };
        loop {
            if self.eat(".") {
                if a.size() != 1 {
                    return Err("expected vector");
                }
                let f = self.name()?;
                a = self.shuffle(a, swizzle(f, a.width())?, f.len())?;
                continue;
            }
            if self.eat("[") {
                let i = self.expr(0)?;
                self.need("]")?;
                let i = self.convert(i, FLOAT)?;
                if a.array > 0 || cols(a.ty) > 1 {
                    let (t, count) = if a.array > 0 {
                        (a.ty, a.array)
                    } else {
                        (vector(a.width()), cols(a.ty))
                    };
                    let out = self.alloc(t, 0)?;
                    self.emit(Op::Index(out.at, a.at, i.at, count, cols(t)))?;
                    a = out
                } else {
                    let out = self.alloc(
                        if let Some(kind) = sign(a.ty) {
                            kind.vector(1)
                        } else {
                            FLOAT
                        },
                        0,
                    )?;
                    self.emit(Op::Lane(out.at, a.at, i.at, a.width()))?;
                    a = out
                }
                continue;
            }
            let mut op = self.peek();
            // The common lexer leaves shifts as two tokens.
            let shift = matches!(op, "<" | ">") && self.words.get(self.pos + 1) == Some(&op);
            if shift {
                op = if op == "<" { "<<" } else { ">>" }
            }
            let prec = match op {
                "||" => 1,
                "&&" => 2,
                "|" => 3,
                "^" => 4,
                "&" => 5,
                "==" | "!=" => 6,
                "<" | ">" | "<=" | ">=" => 7,
                "<<" | ">>" => 8,
                "+" | "-" => 9,
                "*" | "/" | "%" => 10,
                _ => break,
            };
            if prec < min {
                break;
            }
            self.pos += 1 + usize::from(shift);
            let b = self.expr(prec + 1)?;
            a = self.binary(op, a, b)?;
        }
        if min == 0 && self.eat("?") {
            let no = self.emit(Op::False(a.at, 0))?;
            let yes = self.expr(0)?;
            self.need(":")?;
            let out = self.alloc(yes.ty, yes.array)?;
            self.copy(out, yes)?;
            let end = self.emit(Op::Jump(0))?;
            self.patch(no);
            let other = self.expr(0)?;
            self.copy(out, other)?;
            self.patch(end);
            a = out
        }
        self.depth -= 1;
        Ok(a)
    }
    fn binary(&mut self, op: &str, a: Value, b: Value) -> Result<Value> {
        use self::Builtin::*;
        if self.version < 130 && matches!(op, "%" | "&" | "|" | "^" | "<<" | ">>") {
            return Err("integer operator requires GLSL 1.30");
        }
        if let (Some(kind), Some(rhs)) = (sign(a.ty), sign(b.ty)) {
            return self.integer_binary(op, a, b, kind, rhs);
        }
        let a = self.convert(a, FLOAT)?;
        let b = self.convert(b, FLOAT)?;
        let f = match op {
            "+" => Add,
            "-" => Sub,
            "*" => Mul,
            "/" => Div,
            "&&" => And,
            "||" => Or,
            "==" => Eq,
            "!=" => Ne,
            "<" => Lt,
            ">" => Gt,
            "<=" => Le,
            ">=" => Ge,
            _ => return Err("unknown operator"),
        };
        if a.array + b.array != 0 {
            return Err("operand dimensions");
        }
        if cols(a.ty) > 1 || cols(b.ty) > 1 {
            return self.matrix_binary(f, a, b);
        }
        let n = a.width().max(b.width());
        if a.width() != b.width() && a.width().min(b.width()) > 1 {
            return Err("operand dimensions");
        }
        let t = if !matches!(f, Add | Sub | Mul | Div) {
            BOOL
        } else {
            vector(n)
        };
        let out = self.alloc(t, 0)?;
        self.emit(Op::Math(f, out.at, [a.at, b.at, 0], n))?;
        Ok(out)
    }
    fn call(&mut self, name: &str) -> Result<Value> {
        let array = self.array()?;
        self.need("(")?;
        let mut args = Vec::new();
        if !self.eat(")") {
            loop {
                if args.len() >= 64 {
                    return Err("argument limit");
                }
                args.push(self.expr(0)?);
                if self.eat(")") {
                    break;
                }
                self.need(",")?;
            }
        }
        if let Some(t) = ty(name, self.version) {
            return self.construct(t, array, &args);
        }
        if let Some(index) = self.funcs.iter().position(|f| {
            f.name == name
                && f.params.len() == args.len()
                && f.params
                    .iter()
                    .zip(&args)
                    .all(|(p, a)| p.ty == a.ty && p.array == a.array)
        }) {
            let func = &self.funcs[index];
            let (start, out) = (func.start, func.out);
            for (j, a) in args.into_iter().enumerate() {
                self.copy(self.funcs[index].params[j], a)?
            }
            self.emit(Op::Call(start))?;
            if out.ty == 0 {
                return Ok(out);
            }
            let val = self.alloc(out.ty, 0)?;
            self.copy(val, out)?;
            return Ok(val);
        }
        self.builtin(name, &args)
    }
    fn construct(&mut self, t: u32, array: usize, args: &[Value]) -> Result<Value> {
        let a = *args.first().ok_or("empty constructor")?;
        if t == 0 || is_sampler(t) {
            return Err("invalid constructor");
        }
        if array > 0 {
            if array != args.len() {
                return Err("array initializer size");
            }
            let v = self.alloc(t, array)?;
            for (j, &arg) in args.iter().enumerate() {
                self.copy(
                    Value {
                        at: v.at + j * cols(t),
                        ty: t,
                        array: 0,
                    },
                    arg,
                )?
            }
            return Ok(v);
        }
        let n = width(t);
        if n == 1 {
            if args.len() != 1 {
                return Err("scalar constructor");
            }
            let src = if a.width() > 1 {
                self.shuffle(a, [0; 4], 1)?
            } else {
                a
            };
            if t == BOOL {
                let zero = self.literal(FLOAT, 0.)?;
                return self.binary("!=", src, zero);
            }
            let src = self.convert(src, t)?;
            return Ok(Value { ty: t, ..src });
        }
        let d = self.alloc(t, 0)?;
        if args.len() == 1 && a.width() == 1 {
            let a = self.convert(a, t)?;
            if cols(t) == 1 {
                self.emit(Op::Mov(d.at, a.at))?;
            } else {
                for j in 0..n.min(cols(t)) {
                    self.emit(Op::Insert(d.at + j, a.at, [j as u8; 4], 1))?;
                }
            }
            return Ok(d);
        }
        if args.len() == 1 && cols(a.ty) > 1 && cols(t) > 1 {
            for j in 0..cols(t) {
                if j < n && (j >= a.width() || j >= cols(a.ty)) {
                    self.code.initial[d.at + j][j] = 1.;
                }
                if j < cols(a.ty) {
                    self.emit(Op::Insert(
                        d.at + j,
                        a.at + j,
                        [0, 1, 2, 3],
                        n.min(a.width()),
                    ))?;
                }
            }
            return Ok(d);
        }
        let mut at = 0;
        for &arg in args {
            if at >= n * cols(t) || arg.size() != 1 {
                return Err("invalid vector or matrix arguments");
            }
            let arg = self.convert(arg, t)?;
            let mut j = 0;
            while j < arg.width() && at < n * cols(t) {
                let k = at % n;
                let len = (arg.width() - j).min(n - k);
                let src = if j == 0 {
                    arg
                } else {
                    self.shuffle(arg, core::array::from_fn(|i| (i + j).min(3) as u8), len)?
                };
                self.emit(Op::Insert(
                    d.at + at / n,
                    src.at,
                    core::array::from_fn(|i| (i + k) as u8),
                    len,
                ))?;
                j += len;
                at += len;
            }
        }
        if at != n * cols(t) {
            return Err("too few constructor components");
        }
        Ok(d)
    }
    fn builtin(&mut self, name: &str, args: &[Value]) -> Result<Value> {
        use self::Builtin::*;
        if matches!(name, "transpose" | "matrixCompMult" | "outerProduct")
            || args.iter().any(|a| cols(a.ty) > 1)
        {
            return self.matrix_builtin(name, args);
        }
        let f = match name {
            "dot" => Dot,
            "cross" => Cross,
            "reflect" => Reflect,
            "length" => Length,
            "normalize" => Normalize,
            "abs" => Abs,
            "sign" => Sign,
            "sin" => Sin,
            "cos" => Cos,
            "sqrt" => Sqrt,
            "inversesqrt" => Rsqrt,
            "min" => Min,
            "max" => Max,
            "clamp" => Clamp,
            "mix" => Mix,
            "step" => Step,
            "mod" => Mod,
            "fract" => Fract,
            "floor" => Floor,
            "log2" => Log2,
            "exp2" => Exp2,
            "pow" => Pow,
            "all" => All,
            "any" => Any,
            "lessThan" => Less,
            "greaterThan" => Greater,
            "texelFetch" | "textureSize" if self.version >= 130 => {
                if args.iter().any(|a| a.array != 0) {
                    return Err("texture operands must not be arrays");
                }
                match (name, args) {
                    // Buffer coordinates and sizes are integer words. Keep
                    // the texel in its declared type until a GLSL conversion.
                    ("texelFetch", [s, x]) if buffer_sampler(s.ty) && x.ty == INT => {
                        let (ty, component) = match s.ty {
                            ITEX_BUFFER => (IVEC4, INT),
                            UTEX_BUFFER => (UVEC4, UINT),
                            _ => (VEC4, FLOAT),
                        };
                        let dst = self.alloc(ty, 0)?;
                        self.emit(Op::FetchBuffer(dst.at, s.at, x.at, component))?;
                        return Ok(dst);
                    }
                    ("textureSize", [s]) if buffer_sampler(s.ty) => {
                        let dst = self.alloc(INT, 0)?;
                        self.emit(Op::SizeBuffer(dst.at, s.at))?;
                        return Ok(dst);
                    }
                    ("texelFetch", [s, xy]) if s.ty == TEX_RECT && xy.ty == IVEC2 => FetchRect,
                    ("textureSize", [s]) if s.ty == TEX_RECT => SizeRect,
                    ("texelFetch", [s, x, i]) if s.ty == TEX_1D && x.ty == INT && i.ty == INT => {
                        Fetch1D
                    }
                    ("textureSize", [s, i]) if s.ty == TEX_1D && i.ty == INT => Size1D,
                    ("texelFetch", [s, xy, i])
                        if matches!(s.ty, TEX | TEX_MS) && xy.ty == IVEC2 && i.ty == INT =>
                    {
                        Fetch { ms: s.ty == TEX_MS }
                    }
                    ("textureSize", [s]) if s.ty == TEX_MS => Size { ms: true },
                    ("textureSize", [s, i]) if matches!(s.ty, TEX | SHADOW) && i.ty == INT => {
                        Size { ms: false }
                    }
                    _ => return Err("invalid texture size or fetch operands"),
                }
            }
            "texture" | "textureProj"
                if self.version >= 130 && args.first().is_some_and(|s| s.ty == SHADOW) =>
            {
                Shadow {
                    projected: name == "textureProj",
                    scalar: true,
                }
            }
            "texture" if self.version >= 140 && args.first().is_some_and(|s| s.ty == TEX_RECT) => {
                TexRect
            }
            "texture" if self.version >= 130 && args.first().is_some_and(|s| s.ty == TEX_1D) => {
                Tex1D
            }
            "texture1D" => Tex1D,
            "texture" if self.version >= 130 => Tex,
            "texture2D" => Tex,
            "shadow2D" | "shadow2DProj" => Shadow {
                projected: name == "shadow2DProj",
                scalar: false,
            },
            "dFdx" => Dx,
            "dFdy" => Dy,
            _ => return Err("unknown function or signature"),
        };
        let count = match f {
            Clamp | Mix | Fetch1D | Fetch { .. } => 3,
            Size1D | Size { ms: false } | TexRect | FetchRect => 2,
            Dot
            | Cross
            | Reflect
            | Min
            | Max
            | Step
            | Mod
            | Pow
            | Less
            | Greater
            | Tex
            | Tex1D
            | Shadow { .. } => 2,
            _ => 1,
        };
        if args.len() != count {
            return Err("wrong number of arguments");
        }
        let sampler = match f {
            TexRect => Some((TEX_RECT, VEC2)),
            Tex1D => Some((TEX_1D, FLOAT)),
            Tex => Some((TEX, VEC2)),
            Shadow { projected, .. } => Some((SHADOW, if projected { VEC4 } else { VEC3 })),
            _ => None,
        };
        if let Some(signature) = sampler
            && (args[0].ty, args[1].ty) != signature
        {
            return Err("invalid sampler operands");
        }
        if f == Cross && args.iter().any(|a| a.ty != VEC3) {
            return Err("cross requires vec3 arguments");
        }
        if matches!(f, Dot | Reflect) && args[0].width() != args[1].width() {
            return Err("operand dimensions");
        }
        if matches!(f, Dx | Dy) && !self.fragment {
            return Err("fragment derivatives require a fragment stage");
        }
        if let Some(kind) = sign(args[0].ty) {
            return self.integer_builtin(f, args, kind);
        }
        let n = args[0].width();
        let t = match f {
            Shadow { scalar: true, .. } => FLOAT,
            Tex | Tex1D | TexRect | FetchRect | Shadow { .. } | Fetch1D | Fetch { .. } => VEC4,
            Size1D => INT,
            SizeRect | Size { .. } => IVEC2,
            Dot | Length => FLOAT,
            Any | All => BOOL,
            Step => args[1].ty,
            _ => args[0].ty,
        };
        // Texture and floating-point builtins consume numeric lanes.
        let mut inputs = [0; 3];
        for (reg, &arg) in inputs.iter_mut().zip(args) {
            *reg = self.convert(arg, FLOAT)?.at;
        }
        let dst = self.alloc(t, 0)?;
        self.emit(Op::Math(f, dst.at, inputs, n))?;
        if sign(t).is_some() {
            return self.convert(
                Value {
                    ty: vector(dst.width()),
                    ..dst
                },
                t,
            );
        }
        Ok(dst)
    }
}
