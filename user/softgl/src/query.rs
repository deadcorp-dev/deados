//! Synchronous occlusion, primitive and transform feedback overflow queries.
//! Each context has its own names. Active queries outlive name deletion.
use crate::{Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, OUT_OF_MEMORY};
use alloc::vec::Vec;
use core::cell::Cell;

const SAMPLES_PASSED: u32 = 0x8914;
const ANY_SAMPLES: u32 = 0x8c2f;
const CONSERVATIVE: u32 = 0x8d6a;
const GENERATED: u32 = 0x8c87;
const WRITTEN: u32 = 0x8c88;
const OVERFLOW: u32 = 0x82ec;
const STREAM_OVERFLOW: u32 = 0x82ed;
pub(crate) const VERTEX_STREAMS: u32 = 4;

// All occlusion targets share one slot. Each indexed target has one
// slot per stream even though vertex shaders emit only to stream zero.
const OCCLUSION: usize = 0;
const ANY_OVERFLOW: usize = 1;
const GENERATED_BASE: usize = 2;
const WRITTEN_BASE: usize = GENERATED_BASE + VERTEX_STREAMS as usize;
const OVERFLOW_BASE: usize = WRITTEN_BASE + VERTEX_STREAMS as usize;
const SLOTS: usize = OVERFLOW_BASE + VERTEX_STREAMS as usize;

fn channel(target: u32, index: u32) -> Result<usize, u32> {
    let (base, limit) = match target {
        SAMPLES_PASSED | ANY_SAMPLES | CONSERVATIVE => (OCCLUSION, 1),
        OVERFLOW => (ANY_OVERFLOW, 1),
        GENERATED => (GENERATED_BASE, VERTEX_STREAMS),
        WRITTEN => (WRITTEN_BASE, VERTEX_STREAMS),
        STREAM_OVERFLOW => (OVERFLOW_BASE, VERTEX_STREAMS),
        _ => return Err(INVALID_ENUM),
    };
    if index >= limit {
        return Err(INVALID_VALUE);
    }
    Ok(base + index as usize)
}

fn compatible(a: u32, b: u32) -> bool {
    a == b || matches!(a, ANY_SAMPLES | CONSERVATIVE) && matches!(b, ANY_SAMPLES | CONSERVATIVE)
}

struct Query {
    // None reserves a name for GenQueries without creating an object.
    target: Option<u32>,
    id: u32,
    result: u32,
}

#[derive(Clone, Copy)]
struct Active {
    id: u32,
    target: u32,
    deleted: bool,
}

#[derive(Default)]
pub(super) struct Queries {
    names: Vec<Query>,
    conditional: Option<bool>,
    active: [Option<Active>; SLOTS],
    counts: [Cell<u32>; SLOTS],
}

impl Queries {
    pub fn discard_render(&self) -> bool {
        self.conditional == Some(false)
    }

    pub fn begin_conditional(&mut self, id: u32, mode: u32) -> Result<(), u32> {
        if self.conditional.is_some() {
            return Err(INVALID_OPERATION);
        }
        let inverted = match mode {
            0x8e13..=0x8e16 => false,
            0x8e17..=0x8e1a => true,
            _ => return Err(INVALID_ENUM),
        };
        let query = &self.names[self.find(id).map_err(|_| INVALID_VALUE)?];
        let target = query.target.ok_or(INVALID_VALUE)?;
        if self.in_use(id)
            || !matches!(
                target,
                SAMPLES_PASSED | ANY_SAMPLES | CONSERVATIVE | OVERFLOW | STREAM_OVERFLOW
            )
        {
            return Err(INVALID_OPERATION);
        }
        // Every completed query is available. The regional modes permit
        // using the whole result. Keep the decision across name reuse.
        self.conditional = Some((query.result != 0) ^ inverted);
        Ok(())
    }

    pub fn end_conditional(&mut self) -> Result<(), u32> {
        self.conditional.take().map(|_| ()).ok_or(INVALID_OPERATION)
    }

    // Called after coverage, alpha/discard and depth tests, independently
    // of the color and depth write masks.
    #[inline]
    pub fn samples_active(&self) -> bool {
        self.active[OCCLUSION].is_some()
    }
    #[inline]
    pub fn pass(&self) {
        self.add(OCCLUSION, 1)
    }
    fn add(&self, index: usize, n: u32) {
        if self.active[index].is_some() {
            let v = &self.counts[index];
            v.set(v.get().saturating_add(n));
        }
    }
    pub fn generated(&self, count: u32) {
        self.add(GENERATED_BASE, count)
    }
    pub fn captured(&self, written: bool) {
        if written {
            self.add(WRITTEN_BASE, 1);
        } else {
            // Overflow is sticky for the query interval. It is independent
            // of the lifetime of the currently bound feedback object.
            self.counts[ANY_OVERFLOW].set(1);
            self.counts[OVERFLOW_BASE].set(1);
        }
    }
    fn find(&self, id: u32) -> Result<usize, usize> {
        self.names.binary_search_by_key(&id, |q| q.id)
    }
    fn in_use(&self, id: u32) -> bool {
        self.active
            .iter()
            .flatten()
            .any(|a| !a.deleted && a.id == id)
    }
}

impl Context {
    fn query_names(&mut self, n: i32) -> bool {
        if !self.outside() {
            return false;
        }
        if n < 0 {
            self.error(INVALID_VALUE);
            return false;
        }
        true
    }

    pub fn gen_queries(&mut self, n: i32, out: impl FnMut(usize, u32)) {
        self.allocate_queries(None, n, out)
    }

    pub fn create_queries(&mut self, target: u32, n: i32, out: impl FnMut(usize, u32)) {
        self.allocate_queries(Some(target), n, out)
    }

    fn allocate_queries(&mut self, target: Option<u32>, n: i32, mut out: impl FnMut(usize, u32)) {
        if !self.query_names(n) {
            return;
        }
        if let Some(t) = target
            && let Err(e) = channel(t, 0)
        {
            return self.error(e);
        }
        let names = &mut self.queries.names;
        if names.len() > u32::MAX as usize - n as usize || names.try_reserve(n as usize).is_err() {
            return self.error(OUT_OF_MEMORY);
        }
        let mut i = 0;
        for j in 0..n as usize {
            while names.get(i).is_some_and(|q| q.id as usize == i + 1) {
                i += 1
            }
            let id = i as u32 + 1;
            names.insert(
                i,
                Query {
                    id,
                    target,
                    result: 0,
                },
            );
            out(j, id);
            i += 1;
        }
    }

    pub fn delete_queries(&mut self, n: i32, mut get: impl FnMut(usize) -> u32) {
        if !self.query_names(n) {
            return;
        }
        let q = &mut self.queries;
        for j in 0..n as usize {
            let id = get(j);
            if let Ok(i) = q.find(id) {
                q.names.remove(i);
                // OpenGL 4.6 section 4.2.2. End must retire the old
                // counter without publishing into a reused name.
                for a in q.active.iter_mut().flatten() {
                    if a.id == id {
                        a.deleted = true;
                    }
                }
            }
        }
    }

    pub fn is_query(&mut self, id: u32) -> bool {
        self.outside()
            && self
                .queries
                .find(id)
                .is_ok_and(|i| self.queries.names[i].target.is_some())
    }

    pub fn begin_query(&mut self, target: u32, id: u32) {
        self.begin_query_indexed(target, 0, id)
    }

    pub fn begin_query_indexed(&mut self, target: u32, index: u32, id: u32) {
        if !self.outside() {
            return;
        }
        let k = match channel(target, index) {
            Ok(k) => k,
            Err(e) => return self.error(e),
        };
        let q = &mut self.queries;
        if id == 0 || q.active[k].is_some() || q.in_use(id) {
            return self.error(INVALID_OPERATION);
        }
        match q.find(id) {
            Ok(i) => {
                if q.names[i].target.is_some_and(|t| !compatible(t, target)) {
                    return self.error(INVALID_OPERATION);
                }
                q.names[i].target = Some(target);
                q.names[i].result = 0;
            }
            Err(i) => {
                if q.names.try_reserve(1).is_err() {
                    return self.error(OUT_OF_MEMORY);
                }
                q.names.insert(
                    i,
                    Query {
                        id,
                        target: Some(target),
                        result: 0,
                    },
                );
            }
        }
        q.counts[k].set(0);
        q.active[k] = Some(Active {
            id,
            target,
            deleted: false,
        })
    }

    pub fn end_query(&mut self, target: u32) {
        self.end_query_indexed(target, 0)
    }

    pub fn end_query_indexed(&mut self, target: u32, index: u32) {
        if !self.outside() {
            return;
        }
        let k = match channel(target, index) {
            Ok(k) => k,
            Err(e) => return self.error(e),
        };
        let q = &mut self.queries;
        let Some(a) = q.active[k].filter(|a| a.target == target) else {
            return self.error(INVALID_OPERATION);
        };
        q.active[k] = None;
        if !a.deleted {
            let Ok(i) = q.find(a.id) else {
                return self.error(INVALID_OPERATION);
            };
            let count = q.counts[k].get();
            q.names[i].result = if matches!(target, ANY_SAMPLES | CONSERVATIVE) {
                u32::from(count != 0)
            } else {
                count
            };
        }
    }

    pub fn query_info(&mut self, target: u32, name: u32) -> Option<u32> {
        self.query_info_indexed(target, 0, name)
    }

    pub fn query_info_indexed(&mut self, target: u32, index: u32, name: u32) -> Option<u32> {
        if !self.outside() {
            return None;
        }
        let k = match channel(target, index) {
            Ok(k) => k,
            Err(e) => {
                self.error(e);
                return None;
            }
        };
        match name {
            0x8864 => Some(if matches!(target, SAMPLES_PASSED | GENERATED | WRITTEN) {
                32
            } else {
                1
            }),
            0x8865 => Some(
                self.queries.active[k]
                    .filter(|a| a.target == target)
                    .map_or(0, |a| a.id),
            ),
            _ => {
                self.error(INVALID_ENUM);
                None
            }
        }
    }

    pub fn query_result(&mut self, id: u32, name: u32) -> Option<u32> {
        if !self.outside() {
            return None;
        }
        let q = &self.queries;
        let Some(obj) = q
            .find(id)
            .ok()
            .map(|i| &q.names[i])
            .filter(|o| o.target.is_some() && !q.in_use(id))
        else {
            self.error(INVALID_OPERATION);
            return None;
        };
        match name {
            0x8866 | 0x9194 => Some(obj.result),
            0x8867 => Some(1),
            0x82ea => obj.target,
            _ => {
                self.error(INVALID_ENUM);
                None
            }
        }
    }
}
