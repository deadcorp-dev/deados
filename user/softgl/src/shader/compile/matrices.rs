//! GLSL matrix operators. Values are column vectors in consecutive registers.
use super::*;

impl Parser<'_> {
    pub(super) fn matrix_binary(&mut self, f: Builtin, a: Value, b: Value) -> Result<Value> {
        use Builtin::*;
        let (m, k) = (cols(a.ty), cols(b.ty));
        let (rows, terms) = (a.width(), b.width());
        if f == Mul && rows.min(terms) > 1 {
            if m == 1 {
                if rows != terms || a.ty != vector(rows) {
                    return Err("vector times matrix dimensions");
                }
                let out = self.alloc(vector(k), 0)?;
                self.emit(Op::Mat(out.at, b.at, a.at, [k, rows], true))?;
                return Ok(out);
            }
            if m != terms || k == 1 && b.ty != vector(terms) {
                return Err("matrix product dimensions");
            }
            let t = if k == 1 {
                vector(rows)
            } else {
                matrix(k, rows)
            };
            let out = self.alloc(t, 0)?;
            for i in 0..k {
                self.emit(Op::Mat(out.at + i, a.at, b.at + i, [rows, terms], false))?;
            }
            return Ok(out);
        }
        if matches!(f, Eq | Ne) && a.ty == b.ty {
            let out = self.alloc(BOOL, 0)?;
            let one = self.alloc(BOOL, 0)?;
            for i in 0..m {
                let dst = if i == 0 { out.at } else { one.at };
                self.emit(Op::Math(f, dst, [a.at + i, b.at + i, 0], rows))?;
                if i > 0 {
                    self.emit(Op::Math(
                        if f == Eq { And } else { Or },
                        out.at,
                        [out.at, one.at, 0],
                        1,
                    ))?;
                }
            }
            return Ok(out);
        }
        if !matches!(f, Add | Sub | Mul | Div) || (a.ty != b.ty && rows.min(terms) > 1) {
            return Err("incompatible matrix operands");
        }
        let out = self.alloc(if m > 1 { a.ty } else { b.ty }, 0)?;
        for j in 0..m.max(k) {
            self.emit(Op::Math(
                f,
                out.at + j,
                [a.at + j % m, b.at + j % k, 0],
                rows.max(terms),
            ))?;
        }
        Ok(out)
    }

    pub(super) fn matrix_builtin(&mut self, name: &str, args: &[Value]) -> Result<Value> {
        if args.iter().any(|a| a.array != 0) {
            return Err("expected matrix or vector");
        }
        match (name, args) {
            ("transpose", [m]) if self.version >= 120 && cols(m.ty) > 1 => {
                let d = self.alloc(matrix(m.width(), cols(m.ty)), 0)?;
                for i in 0..cols(m.ty) {
                    let column = Value {
                        at: m.at + i,
                        ty: vector(m.width()),
                        array: 0,
                    };
                    for j in 0..m.width() {
                        let lane = self.shuffle(column, [j as u8; 4], 1)?;
                        self.emit(Op::Insert(d.at + j, lane.at, [i as u8, 0, 0, 0], 1))?;
                    }
                }
                Ok(d)
            }
            ("outerProduct", [c, r])
                if self.version >= 120
                    && matches!(c.ty, VEC2 | VEC3 | VEC4)
                    && matches!(r.ty, VEC2 | VEC3 | VEC4) =>
            {
                let d = self.alloc(matrix(r.width(), c.width()), 0)?;
                for j in 0..r.width() {
                    let scalar = self.shuffle(*r, [j as u8; 4], 1)?;
                    self.emit(Op::Math(
                        Builtin::Mul,
                        d.at + j,
                        [c.at, scalar.at, 0],
                        c.width(),
                    ))?;
                }
                Ok(d)
            }
            ("matrixCompMult", [a, b]) if cols(a.ty) > 1 && a.ty == b.ty => {
                let d = self.alloc(a.ty, 0)?;
                for j in 0..cols(a.ty) {
                    self.emit(Op::Math(
                        Builtin::Mul,
                        d.at + j,
                        [a.at + j, b.at + j, 0],
                        a.width(),
                    ))?;
                }
                Ok(d)
            }
            _ => Err("invalid matrix built-in or arguments"),
        }
    }
}
