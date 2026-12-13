extern crate std;
use super::{
    adapter::{Adapter, Kind},
    device::{Error, Graphics, Result},
    memory::{Access, Limits, Pool, Usage},
    render::{Blit, RasterOp},
    scheduler::{Command, Presenter},
    surface::{Format, Layout, Rect},
};
use std::{vec, vec::Vec};

#[derive(Default)]
struct Ram {
    pages: usize,
    short: bool,
    fail: bool,
}
impl Pool<Vec<u8>> for Ram {
    fn reserve(&mut self, pages: usize) -> Option<Vec<u8>> {
        if self.fail {
            return None;
        }
        self.pages += pages;
        Some(vec![0xcc; pages * 4096 - usize::from(self.short)])
    }
    fn release(&mut self, block: Vec<u8>) {
        self.pages -= block.len().div_ceil(4096);
    }
}

#[derive(Default)]
struct Output(Vec<(u32, u32, u8)>);
impl Presenter for Output {
    fn present(&mut self, owner: u32, window: u32, bytes: &[u8], _: Layout, _: Blit) -> Result<()> {
        if window != owner + 10 {
            return Err(Error::Access);
        }
        self.0.push((owner, window, bytes[0]));
        Ok(())
    }
}

type Engine = Graphics<Vec<u8>>;
fn device(g: &mut Engine, owner: u32) -> u32 {
    let a = g
        .open(
            owner,
            Adapter {
                kind: Kind::BasicRender,
                framebuffer_bytes: 0,
            },
        )
        .unwrap();
    let d = g.create_device(owner, a).unwrap();
    g.close(owner, a).unwrap();
    d
}
fn small() -> Layout {
    Layout::new(4, 4, 20, Format::Bgrx).unwrap()
}
fn rect() -> Rect {
    super::memory::full(small())
}
fn fill(dst: u32, color: u32) -> Command {
    Command::Fill {
        dst,
        area: rect(),
        color,
    }
}
fn present(src: u32, window: u32) -> Command {
    Command::Present {
        src,
        window,
        blit: Blit {
            source: rect(),
            target: rect(),
            op: RasterOp::Copy,
        },
    }
}

#[test]
fn typed_handles_are_private_and_do_not_resurrect() {
    let mut g = Engine::new(Default::default());
    let mut ram = Ram::default();
    let d = device(&mut g, 1);
    let ctx = g.create_context(1, d).unwrap();
    assert_eq!(g.create_context(2, d), Err(Error::InvalidHandle));
    assert_eq!(
        g.destroy_device(&mut ram, 1, ctx),
        Err(Error::InvalidHandle)
    );
    assert_eq!(g.close(1, d), Err(Error::InvalidHandle));
    g.destroy_context(1, ctx).unwrap();
    let next = g.create_context(1, d).unwrap();
    assert_ne!(ctx, next);
    assert_eq!(g.submit(1, ctx, fill(next, 1)), Err(Error::InvalidHandle));
    g.destroy_device(&mut ram, 1, d).unwrap();
    assert_eq!(g.handle_count(1), 0);
    assert_eq!(g.destroy_context(1, next), Err(Error::InvalidHandle));
}

#[test]
fn page_accounting_failures_resize_and_cpu_exclusion() {
    let mut ram = Ram::default();
    let mut g = Engine::new(Limits {
        resident: 12288,
        per_owner: 8192,
        stall_ms: 1,
    });
    let d = device(&mut g, 1);
    for a in [0, 2, 12, 8192] {
        assert_eq!(
            g.allocate(&mut ram, 1, d, small(), a),
            Err(Error::InvalidParameter)
        );
    }
    ram.short = true;
    assert_eq!(g.allocate(&mut ram, 1, d, small(), 4), Err(Error::NoMemory));
    assert_eq!(ram.pages, 0);
    ram.short = false;
    let a = g.allocate(&mut ram, 1, d, small(), 4096).unwrap();
    let m = g.map(1, d, a, Access::ReadWrite).unwrap();
    assert_eq!(g.read(1, m).unwrap(), &[0; 80]);
    assert!(g.read(2, m).is_err());
    g.write(1, m).unwrap().put(3, 3, 0x123456);
    assert_eq!(g.destroy_allocation(&mut ram, 1, d, a), Err(Error::Busy));
    assert_eq!(g.map(1, d, a, Access::Read), Err(Error::Busy));
    g.unmap(1, m).unwrap();
    assert!(g.read(1, m).is_err());
    let next = Layout::new(8, 5, 40, Format::Bgrx).unwrap();
    ram.fail = true;
    assert_eq!(g.resize(&mut ram, 1, d, a, next), Err(Error::NoMemory));
    assert_eq!(g.layout(1, d, a), Ok(small()));
    ram.fail = false;
    let large = Layout::new(32, 64, 128, Format::Bgrx).unwrap();
    assert_eq!(g.allocate(&mut ram, 1, d, large, 4), Err(Error::NoMemory));
    g.resize(&mut ram, 1, d, a, next).unwrap();
    assert_eq!(ram.pages, 1);
    let m = g.map(1, d, a, Access::Read).unwrap();
    assert_eq!(&g.read(1, m).unwrap()[132..136], &[0x56, 0x34, 0x12, 0]);
    assert!(g.write(1, m).is_err());
    g.terminate(&mut ram, 1);
    assert_eq!(ram.pages, 0);
}

#[test]
fn table_exhaustion_rolls_back_loans_and_mapping_state() {
    let mut ram = Ram::default();
    let mut g = Engine::new(Default::default());
    let d = device(&mut g, 1);
    let a = g.allocate(&mut ram, 1, d, small(), 4).unwrap();
    let mut last = 0;
    while let Ok(f) = g.create_fence(1, d, 0) {
        last = f;
    }
    assert_eq!(g.allocate(&mut ram, 1, d, small(), 4), Err(Error::NoMemory));
    assert_eq!(ram.pages, 1);
    assert_eq!(g.map(1, d, a, Access::Read), Err(Error::NoMemory));
    assert_eq!(g.usage().mappings, 0);
    g.destroy_fence(1, last).unwrap();
    g.map(1, d, a, Access::Read).unwrap();
    g.terminate(&mut ram, 1);
    assert_eq!(g.usage(), Usage::default());
}

#[test]
fn sharing_is_explicit_and_survives_creator_exit_until_last_reference() {
    let mut ram = Ram::default();
    let mut g = Engine::new(Default::default());
    let a = device(&mut g, 1);
    let b = device(&mut g, 2);
    let h = g.allocate(&mut ram, 1, a, small(), 4).unwrap();
    let m = g.map(1, a, h, Access::ReadWrite).unwrap();
    g.write(1, m).unwrap().put(0, 0, 45);
    assert_eq!(g.map(2, b, h, Access::Read), Err(Error::InvalidHandle));
    let shared = g.grant(1, a, h, 2, b, Access::Read).unwrap();
    assert_eq!(g.map(2, b, shared, Access::ReadWrite), Err(Error::Access));
    assert_eq!(
        g.grant(2, b, shared, 1, a, Access::Read),
        Err(Error::Access)
    );
    assert_eq!(g.map(2, b, shared, Access::Read), Err(Error::Busy));
    g.terminate(&mut ram, 1);
    let m = g.map(2, b, shared, Access::Read).unwrap();
    assert_eq!(g.read(2, m).unwrap()[0], 45);
    g.terminate(&mut ram, 2);
    assert_eq!(ram.pages, 0);
}

#[test]
fn a_wait_blocks_only_its_fifo_and_completion_follows_presentation() {
    let mut ram = Ram::default();
    let mut out = Output::default();
    let mut g = Engine::new(Default::default());
    let d = device(&mut g, 1);
    let first = g.create_context(1, d).unwrap();
    let other = g.create_context(1, d).unwrap();
    let fence = g.create_fence(1, d, 4).unwrap();
    let a = g.allocate(&mut ram, 1, d, small(), 4).unwrap();
    let b = g.allocate(&mut ram, 1, d, small(), 4).unwrap();
    g.submit(1, first, Command::Wait { fence, value: 5 })
        .unwrap();
    g.submit(1, first, fill(a, 91)).unwrap();
    let copy = Command::Blit {
        src: a,
        dst: b,
        blit: Blit {
            source: rect(),
            target: rect(),
            op: RasterOp::Copy,
        },
    };
    g.submit(1, first, copy).unwrap();
    let seq = g.submit(1, first, present(b, 11)).unwrap();
    assert_eq!(g.service(&mut ram, &mut out, 1, 16), 0);
    assert_eq!(g.completed(1, first, seq), Ok(false));
    assert_eq!(g.destroy_fence(1, fence), Err(Error::Busy));
    assert_eq!(g.map(1, d, a, Access::Read), Err(Error::Busy));
    g.submit(1, other, Command::Signal { fence, value: 5 })
        .unwrap();
    assert_eq!(g.service(&mut ram, &mut out, 2, 4), 4);
    assert_eq!(g.completed(1, first, seq), Ok(false));
    assert!(out.0.is_empty());
    assert_eq!(g.service(&mut ram, &mut out, 3, 1), 1);
    assert_eq!(out.0, [(1, 11, 91)]);
    assert_eq!(g.completed(1, first, seq), Ok(true));
    assert_eq!(g.usage().pins, 0);
    g.terminate(&mut ram, 1);
    assert_eq!(ram.pages, 0);
}

#[test]
fn backpressure_cancellation_and_timeout_release_every_pin() {
    let mut ram = Ram::default();
    let mut out = Output::default();
    let mut g = Engine::new(Default::default());
    let d = device(&mut g, 1);
    let c = g.create_context(1, d).unwrap();
    let fence = g.create_fence(1, d, 0).unwrap();
    let a = g.allocate(&mut ram, 1, d, small(), 4).unwrap();
    g.submit(1, c, Command::Wait { fence, value: 1 }).unwrap();
    for _ in 0..2 {
        g.submit(1, c, present(a, 11)).unwrap();
    }
    assert_eq!(g.submit(1, c, present(a, 11)), Err(Error::Busy));
    for _ in 0..5 {
        g.submit(1, c, fill(a, 3)).unwrap();
    }
    assert_eq!(g.submit(1, c, fill(a, 4)), Err(Error::Busy));
    assert_eq!(g.usage().pins, 7);
    assert_eq!(g.service(&mut ram, &mut out, 0, 10), 0);
    assert_eq!(g.service(&mut ram, &mut out, 1999, 10), 0);
    assert_eq!(g.service(&mut ram, &mut out, 2000, 10), 1);
    assert_eq!(g.completed(1, c, 1), Err(Error::Timeout));
    assert_eq!(g.usage().pins, 0);
    assert_eq!(g.pending(), 0);
    g.destroy_context(1, c).unwrap();
    let new = g.create_context(1, d).unwrap();
    g.submit(1, new, fill(a, 4)).unwrap();
    g.terminate(&mut ram, 1);
    assert_eq!(g.pending(), 0);
    assert_eq!(ram.pages, 0);
    assert!(out.0.is_empty());
}

#[test]
fn failing_client_does_not_consume_another_clients_progress() {
    let mut ram = Ram::default();
    let mut out = Output::default();
    let mut g = Engine::new(Default::default());
    let mut contexts = [0; 2];
    for owner in 1..=2 {
        let d = device(&mut g, owner);
        let c = g.create_context(owner, d).unwrap();
        contexts[(owner - 1) as usize] = c;
        let a = g.allocate(&mut ram, owner, d, small(), 4).unwrap();
        assert_eq!(
            g.submit(
                owner,
                c,
                Command::Fill {
                    dst: a,
                    area: Rect { left: 4, ..rect() },
                    color: 5
                }
            ),
            Err(Error::InvalidParameter)
        );
        g.submit(owner, c, fill(a, owner)).unwrap();
        g.submit(owner, c, present(a, 12)).unwrap();
        g.submit(owner, c, fill(a, 6)).unwrap();
    }
    assert_eq!(g.service(&mut ram, &mut out, 0, 16), 5);
    assert_eq!(g.completed(1, contexts[0], 3), Err(Error::Access));
    assert_eq!(g.completed(2, contexts[1], 3), Ok(true));
    assert_eq!(out.0, [(2, 12, 2)]);
    g.terminate(&mut ram, 1);
    g.terminate(&mut ram, 2);
    assert_eq!(ram.pages, 0);
}

#[test]
fn one_client_cannot_occupy_all_contexts_allocations_or_handles() {
    let mut ram = Ram::default();
    let mut g = Engine::new(Default::default());
    let first = device(&mut g, 1);
    let mut contexts = 0;
    while g.create_context(1, first).is_ok() {
        contexts += 1;
    }
    assert_eq!(contexts, 8);
    while g.allocate(&mut ram, 1, first, small(), 4).is_ok() {}
    assert_eq!(g.usage().allocations, 32);
    while g.create_fence(1, first, 0).is_ok() {}
    assert_eq!(g.handle_count(1), 128);
    let second = device(&mut g, 2);
    let ctx = g.create_context(2, second).unwrap();
    let image = g.allocate(&mut ram, 2, second, small(), 4).unwrap();
    g.submit(2, ctx, fill(image, 85)).unwrap();
    g.terminate(&mut ram, 1);
    assert_eq!(ram.pages, 1);
    assert_eq!(g.service(&mut ram, &mut Output::default(), 0, 1), 1);
    let mapping = g.map(2, second, image, Access::Read).unwrap();
    assert_eq!(g.read(2, mapping).unwrap()[0], 85);
    g.terminate(&mut ram, 2);
    assert_eq!(ram.pages, 0);
}

#[test]
fn failed_in_place_stretch_does_not_mutate_or_strand_scratch() {
    let mut ram = Ram::default();
    let mut g = Engine::new(Default::default());
    let d = device(&mut g, 1);
    let c = g.create_context(1, d).unwrap();
    let a = g.allocate(&mut ram, 1, d, small(), 4).unwrap();
    let token = g.map(1, d, a, Access::ReadWrite).unwrap();
    g.write(1, token).unwrap().put(0, 0, 26);
    g.unmap(1, token).unwrap();
    let command = Command::Blit {
        src: a,
        dst: a,
        blit: Blit {
            source: Rect {
                right: 1,
                bottom: 1,
                ..rect()
            },
            target: rect(),
            op: RasterOp::Copy,
        },
    };
    let seq = g.submit(1, c, command).unwrap();
    ram.fail = true;
    assert_eq!(g.service(&mut ram, &mut Output::default(), 0, 1), 1);
    assert_eq!(g.completed(1, c, seq), Err(Error::NoMemory));
    assert_eq!(g.usage().pins, 0);
    let m = g.map(1, d, a, Access::Read).unwrap();
    assert_eq!(g.read(1, m).unwrap()[4], 0);
    g.unmap(1, m).unwrap();
    ram.fail = false;
    let c = g.create_context(1, d).unwrap();
    g.submit(1, c, command).unwrap();
    g.service(&mut ram, &mut Output::default(), 0, 1);
    let m = g.map(1, d, a, Access::Read).unwrap();
    assert_eq!(g.read(1, m).unwrap()[4], 26);
    assert_eq!(ram.pages, 1);
    g.terminate(&mut ram, 1);
    assert_eq!(ram.pages, 0);
}
