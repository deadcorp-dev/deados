//! Both graphics stages use raw integer words until an explicit conversion.
use super::*;

impl Parser<'_> {
    pub(super) fn number(&mut self, word: &str) -> Result<Value> {
        let hex = word.starts_with("0x") || word.starts_with("0X");
        if !hex && word.contains(['.', 'e', 'E']) {
            return self.literal(
                FLOAT,
                word.trim_end_matches(['f', 'F'])
                    .parse()
                    .map_err(|_| "invalid number")?,
            );
        }
        let unsigned = word.ends_with(['u', 'U']);
        let t = if unsigned {
            if self.version < 130 {
                return Err("unsupported unsigned literal");
            }
            UINT
        } else {
            INT
        };
        let bits = preprocess::integer(if unsigned {
            &word[..word.len() - 1]
        } else {
            word
        })?;
        self.literal(t, f32::from_bits(bits))
    }

    // Conversions retain the source width. Constructors assemble the
    // requested components after converting each operand independently.
    pub(super) fn convert(&mut self, a: Value, t: u32) -> Result<Value> {
        let from = sign(a.ty);
        let to = sign(t);
        let (op, kind, ty) = match (from, to) {
            (Some(kind), None) => (Word::ToFloat, kind, vector(a.width())),
            (None, Some(kind)) => (Word::FromFloat, kind, kind.vector(a.width())),
            _ => return Ok(a),
        };
        if a.size() != 1 {
            return Err("invalid integer conversion");
        }
        self.word(op, kind, ty, &[a])
    }
    pub(super) fn word(&mut self, op: Word, kind: Sign, t: u32, args: &[Value]) -> Result<Value> {
        let out = self.alloc(t, 0)?;
        let regs = core::array::from_fn(|i| args.get(i).map_or(0, |v| v.at));
        // Equality reduces a vector to one bool. Scalar-vector arithmetic
        // broadcasts the first operand across the result width.
        let lanes = args[0].width().max(out.width());
        self.emit(Op::Integer(op, kind, out.at, regs, lanes))?;
        Ok(out)
    }
    pub(super) fn integer_binary(
        &mut self,
        op: &str,
        a: Value,
        b: Value,
        kind: Sign,
        rhs: Sign,
    ) -> Result<Value> {
        use Word::*;
        if a.array != 0 || b.array != 0 || a.width() != b.width() && a.width().min(b.width()) > 1 {
            return Err("integer operand dimensions");
        }
        let n = a.width().max(b.width());
        let shift = matches!(op, "<<" | ">>");
        if shift && a.width() != n || !shift && kind != rhs {
            return Err("incompatible integer operands");
        }
        let f = match op {
            "+" => Add,
            "-" => Sub,
            "*" => Mul,
            "/" => Div,
            "%" => Rem,
            "&" => And,
            "|" => Or,
            "^" => Xor,
            "<<" => Left,
            ">>" => Right,
            "==" => Eq,
            "!=" => Ne,
            "<" => Lt,
            ">" => Gt,
            "<=" => Le,
            ">=" => Ge,
            _ => return Err("integer operator"),
        };
        let t = match f {
            Eq | Ne if a.width() != b.width() => return Err("integer comparison dimensions"),
            Lt | Le | Gt | Ge if n != 1 => return Err("expected scalar comparison"),
            Eq | Ne | Lt | Le | Gt | Ge => BOOL,
            _ => kind.vector(n),
        };
        self.word(f, kind, t, &[a, b])
    }
    pub(super) fn integer_builtin(
        &mut self,
        f: Builtin,
        args: &[Value],
        kind: Sign,
    ) -> Result<Value> {
        let a = args[0];
        let op = match f {
            Builtin::Abs if kind == Sign::Signed => Word::Abs,
            Builtin::Sign if kind == Sign::Signed => Word::Sign,
            Builtin::Min => Word::Min,
            Builtin::Max => Word::Max,
            Builtin::Clamp => Word::Clamp,
            Builtin::Less => Word::Less,
            Builtin::Greater => Word::Greater,
            _ => return Err("unsupported integer builtin"),
        };
        let compare = matches!(op, Word::Less | Word::Greater);
        if args.iter().any(|b| {
            b.array != 0
                || sign(b.ty) != Some(kind)
                || b.width() != a.width() && (compare || b.width() != 1)
        }) {
            return Err("integer builtin arguments");
        }
        self.word(
            op,
            kind,
            if compare { vector(a.width()) } else { a.ty },
            args,
        )
    }
}
