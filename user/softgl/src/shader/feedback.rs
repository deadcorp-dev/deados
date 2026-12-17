//! A varying list belongs to the program. Only a successful link replaces
//! the register layout used by a running vertex stage.
use super::*;

pub(crate) const STREAMS: usize = 4;
pub(crate) const COMPONENTS: usize = 64;
const SEPARATE_COMPONENTS: usize = 4;
const INTERLEAVED: u32 = 0x8c8c;
const SEPARATE: u32 = 0x8c8d;

#[derive(Default)]
pub(super) struct Selection {
    names: Vec<String>,
    separate: bool,
}

struct Field {
    name: String,
    value: Value,
}

pub(super) struct Layout {
    fields: Vec<Field>,
    separate: bool,
    pub strides: [usize; STREAMS],
}

impl Selection {
    pub fn link(&self, v: &Code) -> Result<Layout> {
        let mut fields = Vec::new();
        let mut strides = [0; STREAMS];
        let mut total = 0;
        for (i, key) in self.names.iter().enumerate() {
            if self.names[..i].contains(key) {
                return Err("duplicate transform feedback varying");
            }
            let (name, index) = if let Some((base, index)) = key.split_once('[') {
                let element = index
                    .strip_suffix(']')
                    .and_then(|n| n.parse::<usize>().ok())
                    .ok_or("invalid transform feedback subscript")?;
                (base, Some(element))
            } else {
                (key.as_str(), None)
            };
            let mut value = v
                .globals
                .iter()
                .find(|g| {
                    g.name == name
                        && (g.kind == Storage::Varying
                            || name == "gl_Position" && g.kind == Storage::Builtin)
                })
                .ok_or("missing vertex output")?
                .val;
            if let Some(element) = index {
                if element >= value.array {
                    return Err("transform feedback subscript out of range");
                }
                value.at += element * cols(value.ty);
                value.array = 0;
            }
            if fields.iter().any(|f: &Field| {
                f.value.at < value.at + value.size() && value.at < f.value.at + f.value.size()
            }) {
                return Err("overlapping transform feedback outputs");
            }
            let words = value.size() * value.width();
            total += words;
            let stream = if self.separate { i } else { 0 };
            if total > COMPONENTS || self.separate && words > SEPARATE_COMPONENTS {
                return Err("transform feedback component limit");
            }
            strides[stream] += words;
            fields.push(Field {
                name: key.clone(),
                value,
            });
        }
        Ok(Layout {
            fields,
            strides,
            separate: self.separate,
        })
    }
}

impl Executable {
    pub(crate) fn feedback_vertex(&self, out: &mut [u32; COMPONENTS]) {
        let state = self.stages[0].state.borrow();
        let mut words = out.iter_mut();
        for field in &self.feedback.fields {
            let v = field.value;
            for r in &state.r[v.at..v.at + v.size()] {
                for &x in &r[..v.width()] {
                    // The linker checked the sum of all field widths.
                    *words.next().unwrap() = match v.ty {
                        INT => x as i32 as u32,
                        BOOL => u32::from(x != 0.),
                        _ => x.to_bits(),
                    }
                }
            }
        }
    }

    pub(crate) fn feedback_strides(&self) -> [usize; STREAMS] {
        self.feedback.strides
    }

    pub(super) fn feedback_query(&self, key: u32) -> i32 {
        match key {
            0x8c76 => self
                .feedback
                .fields
                .iter()
                .map(|f| f.name.len() + 1)
                .max()
                .unwrap_or(0) as i32,
            0x8c7f => {
                if self.feedback.separate {
                    SEPARATE as i32
                } else {
                    INTERLEAVED as i32
                }
            }
            _ => self.feedback.fields.len() as i32,
        }
    }
}

impl Programs {
    pub fn feedback_varyings<'a>(
        &mut self,
        id: u32,
        count: i32,
        mode: u32,
        mut get: impl FnMut(usize) -> Gl<&'a str>,
    ) -> Gl<()> {
        if !matches!(mode, INTERLEAVED | SEPARATE) {
            return Err(INVALID_ENUM);
        }
        if count < 0 || mode == SEPARATE && count as usize > STREAMS {
            return Err(INVALID_VALUE);
        }
        let p = self.program(id)?;
        let mut names = Vec::new();
        names
            .try_reserve_exact(count as usize)
            .map_err(|_| OUT_OF_MEMORY)?;
        for i in 0..count as usize {
            let src = get(i)?;
            let mut name = String::new();
            name.try_reserve_exact(src.len())
                .map_err(|_| OUT_OF_MEMORY)?;
            name.push_str(src);
            names.push(name);
        }
        p.selection = Selection {
            names,
            separate: mode == SEPARATE,
        };
        Ok(())
    }

    pub fn feedback_varying(&mut self, id: u32, index: u32) -> Gl<(&str, i32, u32)> {
        let f = self
            .executable(id)?
            .feedback
            .fields
            .get(index as usize)
            .ok_or(INVALID_VALUE)?;
        Ok((&f.name, f.value.array.max(1) as i32, f.value.ty))
    }
}
