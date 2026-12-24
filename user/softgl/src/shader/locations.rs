//! Link stage inputs and outputs, and the shared default uniform block.
use super::*;

impl Global {
    pub(super) fn base_name(&self) -> &str {
        self.name.strip_suffix("[0]").unwrap_or(&self.name)
    }

    fn binding(&self, bindings: &[(String, usize)]) -> Option<usize> {
        // The API bindings stay with the program for subsequent links.
        // A qualifier on this particular shader takes precedence.
        self.location.or_else(|| {
            bindings
                .iter()
                .find(|b| b.0 == self.base_name())
                .map(|b| b.1)
        })
    }

    pub(super) fn element(&self, name: &str) -> Option<usize> {
        let suffix = name.strip_prefix(self.base_name())?;
        if suffix.is_empty() {
            return Some(0);
        }
        let digits = suffix.strip_prefix('[')?.strip_suffix(']')?;
        if !digits.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let index = digits.parse::<usize>().ok()?;
        // The Windows Intel ICD accepts numeric subscripts on non-array
        // variables without changing their location. Arrays check bounds.
        if self.val.array == 0 {
            return Some(0);
        }
        (index < self.val.array).then_some(index)
    }
}

pub(super) fn assign<const N: usize>(
    code: &Code,
    kind: Storage,
    bindings: &[(String, usize)],
    mut add: impl FnMut(usize, usize),
) -> Result<()> {
    let mut taken = [false; N];
    let mut pending = [(0, 0); N];
    let mut n = 0;
    for (j, g) in code.globals.iter().enumerate() {
        if g.kind != kind || !g.used {
            continue;
        }
        let count = g.val.size();
        if let Some(slot) = g.binding(bindings) {
            let slots = taken
                .get_mut(slot..)
                .and_then(|r| r.get_mut(..count))
                .ok_or("shader location out of range")?;
            if slots.contains(&true) {
                return Err("shader location collision");
            }
            slots.fill(true);
            add(j, slot);
        } else {
            if n == N || count > N {
                return Err("too many shader locations");
            }
            pending[n] = (j, count);
            n += 1;
        }
    }
    // Reserve fixed ranges before assigning automatic ones. Place large
    // ranges first so a scalar will not split the only space for a matrix.
    pending[..n].sort_unstable_by_key(|&(j, count)| (N - count, j));
    for &(j, count) in &pending[..n] {
        let slot = taken
            .windows(count)
            .position(|s| !s.contains(&true))
            .ok_or("no contiguous shader locations")?;
        taken[slot..slot + count].fill(true);
        add(j, slot);
    }
    Ok(())
}

// Uniform locations span both stages. Merge declarations before deciding
// whether a variable is active. Even an unused declaration may supply a
// sampler binding or reserve locations for later API writes.
struct Pending<'a> {
    global: &'a Global,
    regs: [Option<usize>; 2],
    location: Option<usize>,
    binding: Option<usize>,
}

impl Pending<'_> {
    fn count(&self) -> usize {
        self.global.val.array.max(1)
    }

    fn merge(&mut self, g: &Global) -> Result<()> {
        if self.global.val.ty != g.val.ty || self.global.val.array != g.val.array {
            return Err("uniform types disagree");
        }
        if let Some(loc) = g.location {
            if self.location.is_some_and(|n| n != loc) {
                return Err("uniform locations disagree");
            }
            self.location = Some(loc);
        }
        if let Some(unit) = g.sampler_binding {
            if self.binding.is_some_and(|n| n != unit) {
                return Err("sampler bindings disagree");
            }
            self.binding = Some(unit);
        }
        Ok(())
    }
}

pub(super) fn uniforms(
    stages: &[Stage; 2],
    inactive: &mut Vec<core::ops::Range<usize>>,
) -> Result<Vec<Uniform>> {
    let mut pending: Vec<Pending> = Vec::new();
    for (i, stage) in stages.iter().enumerate() {
        for g in stage
            .code
            .globals
            .iter()
            .filter(|g| g.kind == Storage::Uniform && g.field.is_none())
        {
            let item = if let Some(item) = pending.iter_mut().find(|p| p.global.name == g.name) {
                item.merge(g)?;
                item
            } else {
                pending.try_reserve(1).map_err(|_| "uniform storage")?;
                pending.push(Pending {
                    global: g,
                    regs: [None; 2],
                    location: g.location,
                    binding: g.sampler_binding,
                });
                pending.last_mut().unwrap()
            };
            if g.used {
                item.regs[i] = Some(g.val.at);
            }
        }
    }

    // A matrix consumes one uniform location, regardless of its columns.
    let mut taken = [false; UNIFORM_LOCATIONS];
    for item in &pending {
        if let Some(loc) = item.location {
            let range = loc..loc + item.count();
            let slots = taken
                .get_mut(range.clone())
                .ok_or("uniform location out of range")?;
            if slots.contains(&true) {
                return Err("uniform location collision");
            }
            slots.fill(true);
            if item.regs == [None; 2] {
                inactive.try_reserve(1).map_err(|_| "uniform storage")?;
                inactive.push(range);
            }
        }
    }
    pending.retain(|p| p.regs != [None; 2]);
    // Place long arrays first in a fragmented location space. Preserve
    // declaration order in reflection, independent of placement order.
    let mut automatic = Vec::new();
    automatic
        .try_reserve(pending.len())
        .map_err(|_| "uniform storage")?;
    for (i, item) in pending.iter().enumerate() {
        if item.location.is_none() {
            automatic.push((i, item.count()));
        }
    }
    if taken.contains(&true) {
        automatic.sort_unstable_by_key(|&(i, n)| (core::cmp::Reverse(n), i));
    }
    let mut cursor = 0;
    for (i, count) in automatic {
        // Skip the occupied prefix and jump over conflicts within a run.
        while cursor < taken.len() && taken[cursor] {
            cursor += 1;
        }
        let mut start = cursor;
        loop {
            let slots = taken
                .get_mut(start..start + count)
                .ok_or("no contiguous uniform locations")?;
            if let Some(last) = slots.iter().rposition(|&used| used) {
                start += last + 1;
            } else {
                slots.fill(true);
                pending[i].location = Some(start);
                break;
            }
        }
    }

    let mut uniforms = Vec::new();
    uniforms
        .try_reserve(pending.len())
        .map_err(|_| "uniform storage")?;
    for item in pending {
        let g = item.global;
        let mut name = g.name.clone();
        if g.val.array != 0 {
            name.push_str("[0]");
        }
        // Initialize this executable's registers. Compiled shader objects
        // can be shared by programs with different initial bindings.
        if let Some(base) = item.binding {
            for (&reg, stage) in item.regs.iter().zip(stages) {
                if let Some(reg) = reg {
                    let mut state = stage.state.borrow_mut();
                    for i in 0..item.count() {
                        state.r[reg + i] = [(base + i) as f32; 4];
                    }
                }
            }
        }
        uniforms.push(Uniform {
            field: None,
            name,
            ty: g.val.ty,
            count: item.count(),
            location: item.location.ok_or("unassigned uniform")?,
            regs: item.regs,
        });
    }
    Ok(uniforms)
}
