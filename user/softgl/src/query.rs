//! Synchronous occlusion and primitive queries. A generated name is reserved
//! until its first BeginQuery. Results belong to the rendering context.
use crate::{Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, OUT_OF_MEMORY};
use alloc::vec::Vec;
use core::cell::Cell;

const SAMPLES_PASSED: u32 = 0x8914;
fn channel(target: u32) -> Option<usize> {
    match target {
        SAMPLES_PASSED => Some(0),
        0x8c87 => Some(1),
        0x8c88 => Some(2),
        _ => None,
    }
}
struct Query {
    target: Option<usize>,
    id: u32,
    result: Option<u32>,
}

#[derive(Default)]
pub(super) struct Queries {
    names: Vec<Query>,
    // IDs stay valid when generation inserts a lower name.
    active: [Option<u32>; 3],
    counts: [Cell<u32>; 3],
}
impl Queries {
    // Called after coverage, alpha/discard and depth tests, independently
    // of the color and depth write masks.
    #[inline]
    pub fn samples_active(&self) -> bool {
        self.active[0].is_some()
    }
    #[inline]
    pub fn pass(&self) {
        self.increment(0)
    }
    fn increment(&self, index: usize) {
        if self.active[index].is_some() {
            let v = &self.counts[index];
            v.set(v.get().saturating_add(1));
        }
    }
    pub fn generated(&self, count: u32) {
        if self.active[1].is_some() {
            let v = &self.counts[1];
            v.set(v.get().saturating_add(count));
        }
    }
    pub fn primitive(&self, written: bool) {
        self.increment(1);
        if written {
            self.increment(2);
        }
    }
    fn find(&self, id: u32) -> Result<usize, usize> {
        self.names.binary_search_by_key(&id, |q| q.id)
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
    pub fn gen_queries(&mut self, n: i32, mut out: impl FnMut(usize, u32)) {
        if !self.query_names(n) {
            return;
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
                    target: None,
                    result: None,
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
        for j in 0..n as usize {
            let id = get(j);
            if self.queries.active.contains(&Some(id)) {
                return self.error(INVALID_OPERATION);
            }
            if let Ok(i) = self.queries.find(id) {
                self.queries.names.remove(i);
            }
        }
    }
    pub fn is_query(&mut self, id: u32) -> bool {
        self.outside()
            && self
                .queries
                .find(id)
                .is_ok_and(|i| self.queries.names[i].result.is_some())
    }
    pub fn begin_query(&mut self, target: u32, id: u32) {
        if !self.outside() {
            return;
        }
        let Some(k) = channel(target) else {
            return self.error(INVALID_ENUM);
        };
        let q = &mut self.queries;
        if id == 0 || q.active[k].is_some() {
            return self.error(INVALID_OPERATION);
        }
        let i = match q.find(id) {
            Ok(i) => i,
            Err(i) => {
                if q.names.try_reserve(1).is_err() {
                    return self.error(OUT_OF_MEMORY);
                }
                q.names.insert(
                    i,
                    Query {
                        id,
                        target: None,
                        result: None,
                    },
                );
                i
            }
        };
        if q.names[i].target.is_some_and(|t| t != k) {
            return self.error(INVALID_OPERATION);
        }
        q.names[i].target = Some(k);
        q.names[i].result = Some(0);
        q.counts[k].set(0);
        q.active[k] = Some(id)
    }
    pub fn end_query(&mut self, target: u32) {
        if !self.outside() {
            return;
        }
        let Some(k) = channel(target) else {
            return self.error(INVALID_ENUM);
        };
        let q = &mut self.queries;
        let Some(id) = q.active[k].take() else {
            return self.error(INVALID_OPERATION);
        };
        let Ok(i) = q.find(id) else {
            return self.error(INVALID_OPERATION);
        };
        q.names[i].result = Some(q.counts[k].get());
    }
    pub fn query_info(&mut self, target: u32, name: u32) -> Option<u32> {
        if !self.outside() {
            return None;
        }
        let q = &self.queries;
        match (channel(target), name) {
            (Some(_), 0x8864) => Some(32),
            (Some(k), 0x8865) => Some(q.active[k].unwrap_or(0)),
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
        let Some(result) = q
            .find(id)
            .ok()
            .filter(|_| !q.active.contains(&Some(id)))
            .and_then(|i| q.names[i].result)
        else {
            self.error(INVALID_OPERATION);
            return None;
        };
        match name {
            0x8866 => Some(result),
            0x8867 => Some(1),
            _ => {
                self.error(INVALID_ENUM);
                None
            }
        }
    }
}
