//! Parse a single std430 array assignment with optional scalar temporaries
//! and an early return. Reject unsupported statements at compile time.
use super::super::BOOL;
use super::*;
use crate::{
    arrays::STORAGE_SLOTS,
    shader::preprocess::{integer, tokens},
};

struct Block<'s> {
    binding: usize,
    ty: u32,
    instance: Option<&'s str>,
    member: &'s str,
    access: Option<&'s str>,
}

#[derive(Clone, Copy)]
struct Value {
    at: usize,
    ty: u32,
}

struct Parser<'s> {
    words: &'s [&'s str],
    kernel: Kernel,
    blocks: Vec<Block<'s>>,
    names: Vec<&'s str>,
    locals: Vec<(&'s str, Value)>,
}

pub(in crate::shader) fn compile(src: &str) -> Result<Kernel> {
    let s = tokens(src)?;
    if s.version < 430 {
        return Err("compute shaders require GLSL 4.30");
    }
    let mut p = Parser {
        words: &s.words,
        kernel: Kernel::default(),
        blocks: Vec::new(),
        names: Vec::new(),
        locals: Vec::new(),
    };
    while p.take("layout") || p.peek() == Some("uniform") {
        if p.take("uniform") {
            let ty = p.scalar()?;
            let name = p.declare()?;
            p.expect(";")?;
            let location = p.kernel.uniforms.len();
            p.kernel.uniforms.push(Uniform {
                field: None,
                name: name.into(),
                ty,
                count: 1,
                location,
                regs: [None; 2],
            });
        } else {
            p.layout()?;
        }
    }
    p.expect("void")?;
    p.expect("main")?;
    p.expect("(")?;
    p.take("void");
    p.expect(")")?;
    p.expect("{")?;
    loop {
        if p.take("if") {
            if p.kernel.guard.is_some() {
                return Err("multiple compute guards unsupported");
            }
            p.expect("(")?;
            let condition = p.expression(0, 0)?;
            if condition.ty != BOOL {
                return Err("expected unsigned comparison");
            }
            // The final mask is the guard itself. Keep its operands
            // available to the existing bounds proof and CPU evaluator.
            let Some(Node::Binary(Binary::Mask(test), lhs, rhs)) = p.kernel.nodes.pop() else {
                return Err("expected unsigned comparison");
            };
            p.expect(")")?;
            let braces = p.take("{");
            p.expect("return")?;
            p.expect(";")?;
            if braces {
                p.expect("}")?;
            }
            p.kernel.guard = Some(Guard {
                end: p.kernel.nodes.len(),
                lhs,
                test,
                rhs,
            });
        } else if matches!(p.peek(), Some("float" | "uint")) {
            let ty = p.scalar()?;
            let name = p.declare()?;
            p.expect("=")?;
            let value = p.expression(0, 0)?;
            if value.ty != ty {
                return Err("compute temporary type mismatch");
            }
            p.expect(";")?;
            p.locals.push((name, value));
        } else {
            break;
        }
    }
    let name = p.next()?;
    let (binding, index, ty) = p.array(name, true, 0)?;
    p.expect("=")?;
    let value = p.expression(0, 0)?;
    if ty != value.ty {
        return Err("compute store type mismatch");
    }
    p.expect(";")?;
    p.expect("}")?;
    if !p.words.is_empty() {
        return Err("unexpected tokens after main");
    }
    let mut k = p.kernel;
    k.destination = binding;
    k.index = index;
    k.value = value.at;
    k.floating = ty == FLOAT;
    // Unused declarations have neither locations nor storage.
    let mut used = [false; NODES];
    for n in &k.nodes {
        if let Node::Uniform(i) = *n {
            used[i] = true;
        }
    }
    let mut slots = [0; NODES];
    let mut next = 0;
    k.uniforms.retain_mut(|u| {
        if !used[u.location] {
            return false;
        }
        slots[u.location] = next;
        u.location = next;
        next += 1;
        true
    });
    for n in &mut k.nodes {
        if let Node::Uniform(i) = n {
            *i = slots[*i];
        }
    }
    Ok(k)
}

impl<'s> Parser<'s> {
    fn peek(&self) -> Option<&'s str> {
        self.words.first().copied()
    }
    fn next(&mut self) -> Result<&'s str> {
        let (&s, rest) = self
            .words
            .split_first()
            .ok_or("incomplete compute shader")?;
        self.words = rest;
        Ok(s)
    }
    fn take(&mut self, s: &str) -> bool {
        if self.peek() != Some(s) {
            return false;
        }
        self.words = &self.words[1..];
        true
    }
    fn expect(&mut self, s: &str) -> Result<()> {
        if self.take(s) {
            Ok(())
        } else {
            Err("unexpected compute shader token")
        }
    }
    fn name(&mut self) -> Result<&'s str> {
        let s = self.next()?;
        if !s.as_bytes()[0].is_ascii_alphabetic() && !s.starts_with('_')
            || s.starts_with("gl_")
            || matches!(
                s,
                "void"
                    | "main"
                    | "if"
                    | "else"
                    | "uint"
                    | "float"
                    | "int"
                    | "return"
                    | "layout"
                    | "buffer"
                    | "uniform"
                    | "in"
                    | "out"
                    | "for"
                    | "while"
                    | "readonly"
                    | "writeonly"
            )
        {
            return Err("invalid compute identifier");
        }
        Ok(s)
    }
    fn declare(&mut self) -> Result<&'s str> {
        let s = self.name()?;
        if self.names.len() >= NODES || self.names.contains(&s) {
            return Err("too many or duplicate compute names");
        }
        self.names.push(s);
        Ok(s)
    }
    fn scalar(&mut self) -> Result<u32> {
        match self.next()? {
            "uint" => Ok(UINT),
            "float" => Ok(FLOAT),
            _ => Err("unsupported compute type"),
        }
    }
    fn layout(&mut self) -> Result<()> {
        self.expect("(")?;
        let mut size = [None; 3];
        let mut binding = None;
        let mut std430 = false;
        loop {
            let key = self.next()?;
            if key == "std430" && !std430 {
                std430 = true;
            } else {
                self.expect("=")?;
                let n = integer(self.next()?.trim_end_matches(['u', 'U']))?;
                let slot = match key {
                    "local_size_x" => &mut size[0],
                    "local_size_y" => &mut size[1],
                    "local_size_z" => &mut size[2],
                    "binding" => &mut binding,
                    _ => return Err("unsupported compute layout"),
                };
                if slot.replace(n).is_some() {
                    return Err("duplicate layout key");
                }
            }
            if !self.take(",") {
                break;
            }
        }
        self.expect(")")?;
        if self.take("in") {
            if self.kernel.local.is_some() || binding.is_some() || std430 || size == [None; 3] {
                return Err("invalid local size declaration");
            }
            let local = size.map(|v| v.unwrap_or(1));
            if local
                .into_iter()
                .zip(MAX_SIZE)
                .any(|(n, max)| n == 0 || n > max)
                || local.iter().product::<u32>() > MAX_INVOCATIONS
            {
                return Err("compute local size exceeds limits");
            }
            self.kernel.local = Some(local);
        } else {
            let binding = binding.unwrap_or(0) as usize;
            if !std430
                || size != [None; 3]
                || self.blocks.len() >= STORAGE_SLOTS
                || binding >= STORAGE_SLOTS
            {
                return Err("unsupported shader storage layout");
            }
            let access = if matches!(self.peek(), Some("readonly" | "writeonly")) {
                Some(self.next()?)
            } else {
                None
            };
            self.expect("buffer")?;
            self.declare()?;
            self.expect("{")?;
            let ty = self.scalar()?;
            let member = self.name()?;
            self.expect("[")?;
            self.expect("]")?;
            self.expect(";")?;
            self.expect("}")?;
            let instance = if self.peek() == Some(";") {
                if self.names.contains(&member) {
                    return Err("duplicate array name");
                }
                self.names.push(member);
                None
            } else {
                Some(self.declare()?)
            };
            self.blocks.push(Block {
                binding,
                ty,
                member,
                instance,
                access,
            });
        }
        self.expect(";")
    }
    fn array(&mut self, name: &str, write: bool, depth: u8) -> Result<(usize, usize, u32)> {
        let b = self
            .blocks
            .iter()
            .find(|b| b.instance.unwrap_or(b.member) == name)
            .ok_or("unknown shader storage array")?;
        if b.access == Some(if write { "readonly" } else { "writeonly" }) {
            return Err("invalid shader storage access");
        }
        let (binding, ty, member, qualified) = (b.binding, b.ty, b.member, b.instance.is_some());
        if qualified {
            self.expect(".")?;
            self.expect(member)?;
        }
        self.expect("[")?;
        let i = self.index(depth + 1)?;
        self.expect("]")?;
        Ok((binding, i, ty))
    }
    fn index(&mut self, depth: u8) -> Result<usize> {
        let v = self.expression(0, depth)?;
        if v.ty != UINT {
            return Err("expected unsigned scalar");
        }
        Ok(v.at)
    }
    fn push(&mut self, ty: u32, node: Node) -> Result<Value> {
        let at = self.kernel.nodes.len();
        if at >= NODES {
            return Err("compute expression too long");
        }
        self.kernel.nodes.push(node);
        Ok(Value { at, ty })
    }
    fn atom(&mut self, depth: u8) -> Result<Value> {
        let s = self.next()?;
        if s == "(" {
            let v = self.expression(0, depth + 1)?;
            self.expect(")")?;
            return Ok(v);
        }
        if matches!(s, "~" | "-" | "+") {
            // Bind above multiplication. Keep the recursion limit even
            // for a long sequence of operators with no parentheses.
            let operand = self.expression(9, depth + 1)?;
            if operand.ty != UINT {
                return Err("expected unsigned unary operand");
            }
            if s == "+" {
                return Ok(operand);
            }
            let mask = self.push(UINT, Node::Constant(u32::MAX))?;
            let op = if s == "~" { Binary::Xor } else { Binary::Mul };
            return self.push(UINT, Node::Binary(op, operand.at, mask.at));
        }
        if let Some(&(_, v)) = self.locals.iter().find(|(name, _)| *name == s) {
            return Ok(v);
        }
        if let Some(u) = self.kernel.uniforms.iter().find(|u| u.name == s) {
            return self.push(u.ty, Node::Uniform(u.location));
        }
        if s == "uint" && self.take("(") {
            let mask = self.expression(0, depth + 1)?;
            self.expect(")")?;
            if mask.ty != BOOL {
                return Err("expected unsigned comparison");
            }
            // Only a conversion to uint narrows the predicate to zero
            // or one. Conditional selection uses the full mask.
            let one = self.push(UINT, Node::Constant(1))?;
            return self.push(UINT, Node::Binary(Binary::And, mask.at, one.at));
        }
        if matches!(s, "min" | "max") && self.peek() == Some("(") {
            self.expect("(")?;
            let a = self.index(depth + 1)?;
            self.expect(",")?;
            let b = self.index(depth + 1)?;
            self.expect(")")?;
            let op = if s == "min" { Binary::Min } else { Binary::Max };
            return self.push(UINT, Node::Binary(op, a, b));
        }
        if s.starts_with("gl_") {
            let input = match s {
                "gl_GlobalInvocationID" => Input::Global,
                "gl_LocalInvocationID" => Input::Local,
                "gl_WorkGroupID" => Input::Group,
                "gl_WorkGroupSize" => Input::Size,
                "gl_NumWorkGroups" => Input::Groups,
                "gl_LocalInvocationIndex" => Input::Index,
                _ => return Err("unsupported compute input"),
            };
            let axis = if matches!(input, Input::Index) {
                0
            } else {
                self.expect(".")?;
                match self.next()? {
                    "x" => 0,
                    "y" => 1,
                    "z" => 2,
                    _ => return Err("invalid compute axis"),
                }
            };
            return self.push(UINT, Node::Input(input, axis));
        }
        if s.starts_with('.') || s.as_bytes()[0].is_ascii_digit() {
            if !s.starts_with("0x") && !s.starts_with("0X") && s.contains(['.', 'e', 'E']) {
                let n = s
                    .trim_end_matches(['f', 'F'])
                    .parse::<f32>()
                    .map_err(|_| "invalid compute float")?;
                return self.push(FLOAT, Node::Constant(n.to_bits()));
            }
            let n = integer(s.trim_end_matches(['u', 'U']))?;
            return self.push(UINT, Node::Constant(n));
        }
        let (binding, i, ty) = self.array(s, false, depth)?;
        self.push(ty, Node::Load(binding, i))
    }
    fn expression(&mut self, min: u8, depth: u8) -> Result<Value> {
        if depth >= 24 {
            return Err("compute expression too deep");
        }
        let mut lhs = self.atom(depth)?;
        loop {
            let (prec, op, width) = match self.words {
                ["|", ..] => (1, Binary::Or, 1),
                ["^", ..] => (2, Binary::Xor, 1),
                ["&", ..] => (3, Binary::And, 1),
                ["==", ..] => (4, Binary::Mask(Comparison::Eq), 1),
                ["!=", ..] => (4, Binary::Mask(Comparison::Ne), 1),
                ["<", "<", ..] => (6, Binary::Shl, 2),
                [">", ">", ..] => (6, Binary::Shr, 2),
                ["<", ..] => (5, Binary::Mask(Comparison::Lt), 1),
                ["<=", ..] => (5, Binary::Mask(Comparison::Le), 1),
                [">", ..] => (5, Binary::Mask(Comparison::Gt), 1),
                [">=", ..] => (5, Binary::Mask(Comparison::Ge), 1),
                ["+", ..] => (7, Binary::Add, 1),
                ["-", ..] => (7, Binary::Sub, 1),
                ["*", ..] => (8, Binary::Mul, 1),
                _ => break,
            };
            if prec < min {
                break;
            }
            self.words = &self.words[width..];
            let rhs = self.expression(prec + 1, depth + 1)?;
            if lhs.ty != rhs.ty || lhs.ty == BOOL {
                return Err("compute operand type mismatch");
            }
            if let Binary::Mask(test) = op {
                if lhs.ty != UINT {
                    return Err("expected unsigned comparison operands");
                }
                let (test, a, b) = match test {
                    Comparison::Gt => (Comparison::Lt, rhs.at, lhs.at),
                    Comparison::Le => (Comparison::Ge, rhs.at, lhs.at),
                    _ => (test, lhs.at, rhs.at),
                };
                lhs = self.push(BOOL, Node::Binary(Binary::Mask(test), a, b))?;
                continue;
            }
            let op = if lhs.ty == FLOAT {
                match op {
                    Binary::Add => Binary::FloatAdd,
                    Binary::Sub => Binary::FloatSub,
                    Binary::Mul => Binary::FloatMul,
                    _ => return Err("integer operation on float"),
                }
            } else {
                op
            };
            lhs = self.push(lhs.ty, Node::Binary(op, lhs.at, rhs.at))?;
        }
        if min == 0 && self.take("?") {
            if lhs.ty != BOOL {
                return Err("expected a conditional predicate");
            }
            let begin = self.kernel.nodes.len();
            let yes = self.index(depth + 1)?;
            self.expect(":")?;
            let no = self.index(depth + 1)?;
            // GLSL evaluates only the selected branch. Pure word arithmetic
            // can be predicated, but neither a load nor its bounds check may
            // execute speculatively. Locals evaluated before the test are safe.
            if self.kernel.nodes[begin..]
                .iter()
                .any(|n| matches!(n, Node::Load(..)))
            {
                return Err("conditional storage load unsupported");
            }
            // Keep the repeated operand constant where possible. With
            // mask = 0 or ~0, (mask & (x ^ k)) ^ k selects x on true.
            // OR with k = ~yes instead selects x on false.
            let simple =
                |i: usize| matches!(self.kernel.nodes[i], Node::Constant(_) | Node::Uniform(_));
            let (op, x, k) = if simple(yes) && !simple(no) {
                let ones = self.push(UINT, Node::Constant(u32::MAX))?;
                let key = self.push(UINT, Node::Binary(Binary::Xor, yes, ones.at))?;
                (Binary::Or, no, key.at)
            } else {
                (Binary::And, yes, no)
            };
            let delta = self.push(UINT, Node::Binary(Binary::Xor, x, k))?;
            let selected = self.push(UINT, Node::Binary(op, lhs.at, delta.at))?;
            return self.push(UINT, Node::Binary(Binary::Xor, selected.at, k));
        }
        Ok(lhs)
    }
}
