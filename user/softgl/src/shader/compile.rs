//! Single-pass compiler. Function bodies use separate register ranges.
//! Only calls to completed definitions are allowed, ruling out recursion.
use super::vm::Builtin;
use super::*;
use alloc::format;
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
    main: bool,
    code: Code,
    vars: Vec<Symbol<'a>>,
    funcs: Vec<Function<'a>>,
    result: Option<Value>,
}
fn ty(name: &str) -> Option<u32> {
    Some(match name {
        "float" => FLOAT,
        "bool" => BOOL,
        "int" => INT,
        "void" => 0,
        "vec2" => VEC2,
        "vec3" => VEC3,
        "vec4" => VEC4,
        "mat2" => MAT2,
        "mat3" => MAT3,
        "mat4" => MAT4,
        "sampler2D" => TEX,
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
        let val = self.alloc(t, array)?;
        let global = if kind != Storage::Local {
            if self.code.globals.iter().any(|g| g.name == name) {
                return Err("duplicate global");
            }
            self.code.globals.push(Global {
                field: None,
                name: name.into(),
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
            || self.fragment && kind == Storage::Varying;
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
        let sym = self
            .vars
            .iter()
            .rev()
            .find(|s| s.name == name)
            .ok_or("undeclared variable")?;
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
            if self.version >= 140
                && (self.peek() == "layout"
                    || self.peek() == "uniform" && self.words.get(self.pos + 2) == Some(&"{"))
            {
                let layout = self.block_layout(default_layout, false)?;
                self.need("uniform")?;
                if self.eat(";") {
                    default_layout = layout;
                } else {
                    self.uniform_block(layout)?;
                }
                continue;
            }
            if self.eat(";") {
                continue;
            }
            if self.version >= 130 && self.fragment && self.eat("out") {
                self.need("vec4")?;
                let name = self.name()?;
                self.need(";")?;
                if name.starts_with("gl_") || self.vars.iter().any(|sym| sym.name == name) {
                    return Err("invalid fragment output");
                }
                // The packet path reads register zero. Reuse that register
                // for a single named output linked to location zero.
                if self.vars[0].name == "gl_FragColor" {
                    if self.code.globals[0].used {
                        return Err("mixed fragment outputs");
                    }
                    self.vars[0].name = name;
                    self.code.globals[0].name = name.into();
                    self.code.globals[0].kind = Storage::Output;
                } else {
                    self.declare(name, VEC4, 0, Storage::Output, false)?;
                }
                continue;
            }
            let kind = match self.peek() {
                "in" if self.version >= 130 && !self.fragment => Storage::Attribute,
                "in" if self.version >= 130 => Storage::Varying,
                "out" if self.version >= 130 => Storage::Varying,
                "varying" => Storage::Varying,
                "uniform" => Storage::Uniform,
                "attribute" if !self.fragment => Storage::Attribute,
                _ => Storage::Local,
            };
            if kind != Storage::Local {
                self.pos += 1
            }
            let constant = self.eat("const");
            let t = ty(self.take()?).ok_or("unknown type")?;
            let name = self.name()?;
            if self.eat("(") {
                self.function(name, t)?
            } else {
                self.declaration(name, t, kind, constant)?;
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
    // The pair is (std140, row_major). Shared layouts also use std140
    // packing here, but qualifiers must still agree between stages.
    fn block_layout(&mut self, mut layout: (bool, bool), member: bool) -> Result<(bool, bool)> {
        while self.eat("layout") {
            self.need("(")?;
            loop {
                match self.take()? {
                    "row_major" => layout.1 = true,
                    "column_major" => layout.1 = false,
                    "std140" if !member => layout.0 = true,
                    "shared" if !member => layout.0 = false,
                    _ => return Err("unsupported uniform layout"),
                }
                if !self.eat(",") {
                    break;
                }
            }
            self.need(")")?;
        }
        Ok(layout)
    }

    fn uniform_block(&mut self, layout: (bool, bool)) -> Result<()> {
        let name = self.name()?;
        if self.code.blocks.len() >= STAGE_BLOCKS
            || name.starts_with("gl_")
            || self.code.blocks.iter().any(|b| b.name == name)
        {
            return Err("invalid or duplicate uniform block");
        }
        self.need("{")?;
        let first = self.code.globals.len();
        let mut size = 0;
        while !self.eat("}") {
            let (_, row) = self.block_layout(layout, true)?;
            let t = ty(self.take()?).ok_or("unsupported block member")?;
            if matches!(t, TEX | SHADOW | 0) {
                return Err("invalid block member");
            }
            loop {
                let key = self.name()?;
                if key.starts_with("gl_") {
                    return Err("reserved uniform name");
                }
                let array = self.array()?;
                let v = self.declare(key, t, array, Storage::Uniform, true)?;
                self.code.globals.last_mut().unwrap().field =
                    Some(Field::place(v, row, &mut size)?);
                if !self.eat(",") {
                    break;
                }
            }
            self.need(";")?;
        }
        self.need(";")?;
        let end = self.code.globals.len();
        if first == end {
            return Err("empty uniform block");
        }
        self.code.blocks.push(Declaration {
            name: name.into(),
            layout,
            bytes: size.next_multiple_of(16),
            globals: first..end,
        });
        Ok(())
    }

    fn declaration(
        &mut self,
        mut name: &'a str,
        t: u32,
        kind: Storage,
        constant: bool,
    ) -> Result<()> {
        loop {
            let array = self.array()?;
            let d = self.declare(name, t, array, kind, constant)?;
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
                let t = ty(self.take()?).ok_or("unknown parameter type")?;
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
        if let Some(t) = ty(self.peek()) {
            self.pos += 1;
            let name = self.name()?;
            return self.declaration(name, t, Storage::Local, constant);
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
            } else if d.array == 0 && k < d.width() {
                if cols(d.ty) > 1 {
                    d.at += k;
                    d.ty = vector(d.width())
                } else {
                    field = Some(([k as u8; 4], 1));
                    break;
                }
            } else {
                return Err("index out of range");
            }
        }
        if field.is_none() && self.eat(".") {
            let f = self.name()?;
            field = Some((swizzle(f, d.width())?, f.len()));
        }
        let op = if let Some(op) = prefix {
            op
        } else {
            self.take()?
        };
        let mut a = match op {
            "++" | "--" => self.literal(INT, 1.)?,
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
            self.emit(Op::Insert(d.at, a.at, mask, n))?;
        } else {
            self.copy(d, a)?
        }
        Ok(())
    }
    fn shuffle(&mut self, a: Value, mask: Mask, n: usize) -> Result<Value> {
        let v = self.alloc(vector(n), 0)?;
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
            "-" | "!" | "+" => {
                let v = self.expr(7)?;
                if word == "+" {
                    v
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
                let n = word
                    .trim_end_matches(['f', 'F'])
                    .parse::<f32>()
                    .map_err(|_| "invalid number")?;
                self.literal(
                    if word.contains(['.', 'e', 'E']) {
                        FLOAT
                    } else {
                        INT
                    },
                    n,
                )?
            }
            _ if self.peek() == "(" || ty(word).is_some() => self.call(word)?,
            _ => self.lookup(word, false)?,
        };
        loop {
            if self.eat(".") {
                let f = self.name()?;
                a = self.shuffle(a, swizzle(f, a.width())?, f.len())?;
                continue;
            }
            if self.eat("[") {
                let i = self.expr(0)?;
                self.need("]")?;
                if a.array > 0 || cols(a.ty) > 1 {
                    let (t, count) = if a.array > 0 {
                        (a.ty, a.array)
                    } else {
                        (vector(a.width()), a.width())
                    };
                    let out = self.alloc(t, 0)?;
                    self.emit(Op::Index(out.at, a.at, i.at, count, cols(t)))?;
                    a = out
                } else {
                    let out = self.alloc(FLOAT, 0)?;
                    self.emit(Op::Lane(out.at, a.at, i.at, a.width()))?;
                    a = out
                }
                continue;
            }
            let op = self.peek();
            let prec = match op {
                "||" => 1,
                "&&" => 2,
                "==" | "!=" => 3,
                "<" | ">" | "<=" | ">=" => 4,
                "+" | "-" => 5,
                "*" | "/" => 6,
                _ => break,
            };
            if prec < min {
                break;
            }
            self.pos += 1;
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
        let n = a.width().max(b.width());
        if a.array + b.array != 0 || a.width() != b.width() && a.width().min(b.width()) > 1 {
            return Err("operand dimensions");
        }
        let (m, k) = (cols(a.ty), cols(b.ty));
        if f == Mul && m.max(k) > 1 && a.width().min(b.width()) > 1 {
            let out = self.alloc(if m.min(k) > 1 { a.ty } else { vector(n) }, 0)?;
            if m == 1 {
                self.emit(Op::Mat(out.at, b.at, a.at, n, true))?;
            } else {
                for i in 0..k {
                    self.emit(Op::Mat(out.at + i, a.at, b.at + i, n, false))?;
                }
            }
            return Ok(out);
        }
        let t = if !matches!(f, Add | Sub | Mul | Div) {
            BOOL
        } else if m > 1 {
            a.ty
        } else if k > 1 {
            b.ty
        } else if a.ty == INT && b.ty == INT {
            INT
        } else {
            vector(n)
        };
        let out = self.alloc(t, 0)?;
        for j in 0..cols(t) {
            self.emit(Op::Math(f, out.at + j, [a.at + j % m, b.at + j % k, 0], n))?;
        }
        if t == INT && f == Div {
            self.emit(Op::Math(Int, out.at, [out.at, 0, 0], 1))?;
        }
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
        if let Some(t) = ty(name) {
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
        if matches!(t, 0 | TEX | SHADOW) {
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
            if t == INT {
                let out = self.alloc(INT, 0)?;
                self.emit(Op::Math(Builtin::Int, out.at, [src.at, 0, 0], 1))?;
                return Ok(out);
            }
            return Ok(Value { ty: t, ..src });
        }
        let d = self.alloc(t, 0)?;
        if args.len() == 1 && a.width() == 1 {
            if cols(t) == 1 {
                self.emit(Op::Mov(d.at, a.at))?;
            } else {
                for j in 0..n {
                    self.emit(Op::Insert(d.at + j, a.at, [j as u8; 4], 1))?;
                }
            }
            return Ok(d);
        }
        if args.len() == 1 && cols(a.ty) > 1 && cols(t) > 1 {
            for j in 0..n {
                if j >= a.width() {
                    self.code.initial[d.at + j][j] = 1.
                } else {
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
        if name == "transpose" && self.version >= 120 {
            let [m] = args else {
                return Err("wrong number of arguments");
            };
            if !(MAT2..=MAT4).contains(&m.ty) {
                return Err("transpose requires a square matrix");
            }
            let n = cols(m.ty);
            let d = self.alloc(m.ty, 0)?;
            for i in 0..n {
                let column = Value {
                    at: m.at + i,
                    ty: vector(n),
                    array: 0,
                };
                for j in 0..n {
                    let lane = self.shuffle(column, [j as u8; 4], 1)?;
                    self.emit(Op::Insert(d.at + j, lane.at, [i as u8, 0, 0, 0], 1))?;
                }
            }
            return Ok(d);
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
            "texture" | "textureProj"
                if self.version >= 130 && args.first().is_some_and(|s| s.ty == SHADOW) =>
            {
                Shadow {
                    projected: name == "textureProj",
                    scalar: true,
                }
            }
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
            Clamp | Mix => 3,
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
            | Shadow { .. } => 2,
            _ => 1,
        };
        if args.len() != count {
            return Err("wrong number of arguments");
        }
        let sampler = match f {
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
        let n = args[0].width();
        let t = match f {
            Shadow { scalar: true, .. } => FLOAT,
            Tex | Shadow { .. } => VEC4,
            Dot | Length => FLOAT,
            Any | All => BOOL,
            Step => args[1].ty,
            _ => args[0].ty,
        };
        let dst = self.alloc(t, 0)?;
        self.emit(Op::Math(
            f,
            dst.at,
            core::array::from_fn(|i| args.get(i).map_or(0, |v| v.at)),
            n,
        ))?;
        Ok(dst)
    }
}
