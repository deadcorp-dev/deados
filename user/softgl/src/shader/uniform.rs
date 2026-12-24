//! Default-block uniform values use the same representation as shader
//! registers. Signed and unsigned integer inputs keep all 32 bits.
use super::*;

fn numeric(ty: u32, v: f32) -> f32 {
    match sign(ty) {
        Some(Sign::Signed) => f32::from_bits(v as i32 as u32),
        Some(Sign::Unsigned) => f32::from_bits(v as u32),
        None => v,
    }
}

impl Programs {
    /// Read one default-block element in column-major order, even when
    /// the program is unbound or the last setter used transposed input.
    fn read_lanes(
        &mut self,
        id: u32,
        location: i32,
        capacity: Option<i32>,
        mut write: impl FnMut(usize, Option<Sign>, f32),
    ) -> Gl<()> {
        if capacity.is_some_and(|size| size < 0) {
            return Err(INVALID_VALUE);
        }
        if let Some((ty, bits)) = self.compute_uniform(id, location, capacity)? {
            write(0, sign(ty), f32::from_bits(bits));
            return Ok(());
        }
        let e = self.executable(id)?;
        let loc = location as usize;
        let u = e
            .uniforms
            .iter()
            .find(|u| u.field.is_none() && (u.location..u.location + u.count).contains(&loc))
            .ok_or(INVALID_OPERATION)?;
        let (columns, rows) = (cols(u.ty), width(u.ty));
        if capacity.is_some_and(|size| (size as usize) < columns * rows * 4) {
            return Err(INVALID_OPERATION);
        }
        let (base, stage) = u
            .regs
            .iter()
            .zip(&e.stages)
            .find_map(|(&at, stage)| at.map(|at| (at, stage)))
            .ok_or(INVALID_OPERATION)?;
        let at = base + (loc - u.location) * columns;
        let state = stage.state.borrow();
        for col in 0..columns {
            for row in 0..rows {
                write(col * rows + row, sign(u.ty), state.r[at + col][row]);
            }
        }
        Ok(())
    }

    pub fn read_uniform(
        &mut self,
        id: u32,
        loc: i32,
        capacity: Option<i32>,
        mut write: impl FnMut(usize, f32),
    ) -> Gl<()> {
        self.read_lanes(id, loc, capacity, |i, ty, x| {
            write(
                i,
                match ty {
                    Some(Sign::Signed) => x.to_bits() as i32 as f32,
                    Some(Sign::Unsigned) => x.to_bits() as f32,
                    None => x,
                },
            )
        })
    }

    pub fn read_uniform_int(
        &mut self,
        id: u32,
        loc: i32,
        capacity: Option<i32>,
        mut write: impl FnMut(usize, i32),
    ) -> Gl<()> {
        self.read_lanes(id, loc, capacity, |i, ty, x| {
            if ty.is_some() {
                return write(i, x.to_bits() as i32);
            }
            let n = x as i32;
            let fraction = (x - n as f32).abs();
            let up = fraction > 0.5 || fraction == 0.5 && n & 1 != 0;
            write(
                i,
                if up {
                    n.saturating_add(if x < 0. { -1 } else { 1 })
                } else {
                    n
                },
            );
        })
    }

    pub fn read_uniform_uint(
        &mut self,
        id: u32,
        loc: i32,
        capacity: Option<i32>,
        mut write: impl FnMut(usize, u32),
    ) -> Gl<()> {
        self.read_lanes(id, loc, capacity, |i, ty, x| {
            write(
                i,
                match ty {
                    Some(Sign::Unsigned) => x.to_bits(),
                    Some(Sign::Signed) => (x.to_bits() as i32).max(0) as u32,
                    None => {
                        let n = x as u32;
                        let fraction = x - n as f32;
                        let up = fraction > 0.5 || fraction == 0.5 && n & 1 != 0;
                        n.saturating_add(u32::from(up))
                    }
                },
            )
        })
    }

    pub fn uniform(
        &self,
        loc: i32,
        count: i32,
        ty: u32,
        transpose: bool,
        mut get: impl FnMut(usize) -> f32,
    ) -> Gl<()> {
        if count < 0 {
            return Err(INVALID_VALUE);
        }
        let p = &self.programs[self.current.ok_or(INVALID_OPERATION)?];
        p.set_uniform(loc, count, ty, transpose, |i| numeric(ty, get(i)))
    }

    fn destination(&mut self, program: Option<u32>, count: i32) -> Gl<&Program> {
        if count < 0 {
            return Err(INVALID_VALUE);
        }
        // A failed relink retains the current executable. Named writes
        // require the program's most recent link to have succeeded.
        if let Some(id) = program {
            let p = self.program(id)?;
            return p.linked.then_some(&*p).ok_or(INVALID_OPERATION);
        }
        Ok(&self.programs[self.current.ok_or(INVALID_OPERATION)?])
    }

    pub fn program_uniform(
        &mut self,
        program: u32,
        loc: i32,
        count: i32,
        ty: u32,
        transpose: bool,
        mut get: impl FnMut(usize) -> f32,
    ) -> Gl<()> {
        self.destination(Some(program), count)?
            .set_uniform(loc, count, ty, transpose, |i| numeric(ty, get(i)))
    }

    pub fn uniform_integer(
        &mut self,
        program: Option<u32>,
        loc: i32,
        count: i32,
        ty: u32,
        mut get: impl FnMut(usize) -> u32,
    ) -> Gl<()> {
        if sign(ty).is_none() {
            return Err(INVALID_OPERATION);
        }
        self.destination(program, count)?
            .set_uniform(loc, count, ty, false, |i| f32::from_bits(get(i)))
    }
}

impl Program {
    fn set_uniform(
        &self,
        loc: i32,
        count: i32,
        ty: u32,
        transpose: bool,
        get: impl FnMut(usize) -> f32,
    ) -> Gl<()> {
        if let Some(c) = &self.compute {
            return c.set(loc, count, ty, get);
        }
        self.exe
            .as_ref()
            .ok_or(INVALID_OPERATION)?
            .set_uniform(loc, count, ty, transpose, get)
    }
}

impl Executable {
    fn set_uniform(
        &self,
        location: i32,
        count: i32,
        ty: u32,
        transpose: bool,
        mut get: impl FnMut(usize) -> f32,
    ) -> Gl<()> {
        // An explicitly assigned inactive uniform is reserved but has
        // no storage. Only setters ignore these locations.
        if location == -1
            || self
                .inactive_locations
                .iter()
                .any(|r| r.contains(&(location as usize)))
        {
            return Ok(());
        }
        let loc = location as usize;
        let u = self
            .uniforms
            .iter()
            .find(|u| u.field.is_none() && (u.location..u.location + u.count).contains(&loc))
            .ok_or(INVALID_OPERATION)?;
        let compatible = u.ty == ty
            || is_sampler(u.ty) && ty == INT
            || u.ty == BOOL && matches!(ty, INT | UINT | FLOAT);
        if !compatible || count > 1 && !u.name.ends_with("[0]") {
            return Err(INVALID_OPERATION);
        }
        let offset = loc - u.location;
        let n = width(u.ty);
        let stride = cols(u.ty);
        let count = (count as usize).min(u.count - offset);
        // A bad unit anywhere in an array must leave all elements and
        // both stages unchanged. Validate the entire update first.
        if is_sampler(u.ty) {
            let mut inline = [0.; TEXTURE_UNITS];
            let mut storage = Vec::new();
            let units = if count <= inline.len() {
                &mut inline[..count]
            } else {
                storage
                    .try_reserve_exact(count)
                    .map_err(|_| OUT_OF_MEMORY)?;
                storage.resize(count, 0.);
                &mut storage[..]
            };
            for (i, dst) in units.iter_mut().enumerate() {
                let value = get(i).to_bits() as i32 as f32;
                if !(0.0..TEXTURE_UNITS as f32).contains(&value) {
                    return Err(INVALID_VALUE);
                }
                *dst = value;
            }
            for (&at, stage) in u.regs.iter().zip(&self.stages) {
                if let Some(at) = at {
                    let mut state = stage.state.borrow_mut();
                    for (i, &unit) in units.iter().enumerate() {
                        state.r[at + offset + i] = [unit; 4];
                    }
                }
            }
            return Ok(());
        }
        for j in 0..count {
            for k in 0..stride {
                let base = j * stride * n;
                let mut v = [0.; 4];
                if n == 1 {
                    let val = get(base);
                    v = [if u.ty == BOOL {
                        u32::from(if ty == FLOAT {
                            val != 0.
                        } else {
                            val.to_bits() != 0
                        }) as f32
                    } else {
                        val
                    }; 4]
                } else {
                    for i in 0..n {
                        v[i] = get(base
                            + if transpose && stride > 1 {
                                i * stride + k
                            } else {
                                k * n + i
                            })
                    }
                }
                for (&at, stage) in u.regs.iter().zip(&self.stages) {
                    if let Some(at) = at {
                        stage.state.borrow_mut().r[at + (offset + j) * stride + k] = v;
                    }
                }
            }
        }
        Ok(())
    }
}
