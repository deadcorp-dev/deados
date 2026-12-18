extern crate std;
use super::*;
use std::{vec, vec::Vec};

struct Block(u64, Vec<u8>);
impl Backing for Block {
    fn physical(&self) -> u64 {
        self.0
    }
}

impl AsRef<[u8]> for Block {
    fn as_ref(&self) -> &[u8] {
        &self.1
    }
}
impl AsMut<[u8]> for Block {
    fn as_mut(&mut self) -> &mut [u8] {
        &mut self.1
    }
}
struct Ram {
    base: u64,
    outstanding: usize,
    short: bool,
}
impl Ram {
    fn new() -> Self {
        Self {
            base: 0x12_ffff_f000,
            outstanding: 0,
            short: false,
        }
    }
}
impl Pool<Block> for Ram {
    fn reserve(&mut self, pages: usize) -> Option<Block> {
        let start = self.base;
        self.base += (pages * PAGE) as u64;
        self.outstanding += 1;
        Some(Block(
            start,
            vec![0x5a; pages * PAGE - usize::from(self.short)],
        ))
    }
    fn release(&mut self, _: Block) {
        self.outstanding -= 1;
    }
}

#[test]
fn scanout_backing_is_exclusive_until_confirmed_retirement() {
    let mut ram = Ram::new();
    let address = ram.base;
    let mut set = ResourceSet::<Block, 2>::new(4 * PAGE, 2 * PAGE);
    let id = set
        .create(
            &mut ram,
            1,
            Kind::Color {
                width: 64,
                height: 32,
            },
        )
        .unwrap();
    let ticket = set.pin(1, &[id]).unwrap();
    assert_eq!(set.pinned_physical(1, id, ticket), Ok(address));
    assert_eq!(set.pinned_physical(1, id, ticket + 1), Err(Error::Busy));
    assert_eq!(
        set.pinned_physical(2, id, ticket),
        Err(Error::InvalidHandle)
    );
    set.terminate(&mut ram, 1);
    assert_eq!(
        set.pinned_physical(1, id, ticket),
        Err(Error::InvalidHandle)
    );
    assert_eq!(ram.outstanding, 1);
    set.retire(&mut ram, 1, ticket).unwrap();
    assert_eq!(ram.outstanding, 0);
}

const SMALL: Kind = Kind::Index16 { count: 32 };

#[test]
fn guarded_process_tables_and_high_physical_pages() {
    let mut ram = Ram::new();
    let mut g = Resources::new(32 * PAGE, 8 * PAGE);
    let a = g
        .create(&mut ram, 1, Kind::Vertex { bytes: PAGE + 3 })
        .unwrap();
    let b = g.create(&mut ram, 1, SMALL).unwrap();
    let c = g.create(&mut ram, 2, SMALL).unwrap();
    let t = g.pin(1, &[a, b, a]).unwrap();
    let s = g.pin(2, &[c]).unwrap();
    let mut table = [u32::MAX; WORDS];
    g.table(1, t, 128, &mut table).unwrap();
    assert_eq!(table[..4], [0xffff_f123, 0x133, 0, 0x1133]);
    assert!(table[4..].iter().all(|&v| v == 0));
    assert_eq!(g.view(1, a, t).unwrap().1, g.view(2, c, s).unwrap().1);
    assert_eq!(g.view(1, b, t).unwrap().1, (512 << 20) + 3 * 4096);
    assert_eq!(g.view(2, a, t), Err(Error::InvalidHandle));
    assert_eq!(g.table(2, t, 128, &mut table), Err(Error::InvalidHandle));
    assert!(table.iter().all(|&v| v == 0));
    g.table(2, s, 128, &mut table).unwrap();
    assert_eq!(table[0], 0x2133);
    assert_eq!(g.table(2, s, 127, &mut table), Err(Error::InvalidParameter));
    assert!(table.iter().all(|&v| v == 0));
    g.terminate(&mut ram, 1);
    g.terminate(&mut ram, 2);
    assert_eq!(ram.outstanding, 3);
    assert_eq!(g.retire(&mut ram, 1, s), Err(Error::InvalidHandle));
    g.retire(&mut ram, 1, t).unwrap();
    g.retire(&mut ram, 2, s).unwrap();
    assert_eq!(ram.outstanding, 0);
}

#[test]
fn packed_mips_survive_lru_eviction_and_failed_requests() {
    let mut ram = Ram::new();
    let mut g = Resources::new(16 * PAGE, 2 * PAGE);
    let kind = Kind::Texture {
        width: 7,
        height: 3,
        levels: 3,
    };
    let a = g.create(&mut ram, 1, kind).unwrap();
    let b = g
        .create(
            &mut ram,
            1,
            Kind::Color {
                width: 32,
                height: 32,
            },
        )
        .unwrap();
    let c = g
        .create(
            &mut ram,
            1,
            Kind::DepthStencil {
                width: 32,
                height: 32,
            },
        )
        .unwrap();
    g.upload(1, a, 96, &[1, 2, 3, 4]).unwrap();
    assert_eq!(g.upload(1, a, 99, &[5, 6]), Err(Error::InvalidParameter));
    assert_eq!(
        g.upload(1, a, usize::MAX, &[5]),
        Err(Error::InvalidParameter)
    );
    let t = g.pin(1, &[a]).unwrap();
    assert_eq!(g.upload(1, a, 0, &[1]), Err(Error::Busy));
    assert_eq!(g.pin(1, &[b, a]), Err(Error::Busy));
    assert_eq!(g.pin(1, &[b, c]), Err(Error::NoMemory));
    assert_eq!(g.pin(1, &[b, 999]), Err(Error::InvalidHandle));
    g.retire(&mut ram, 1, t).unwrap();
    for h in [b, c] {
        let t = g.pin(1, &[h]).unwrap();
        g.retire(&mut ram, 1, t).unwrap();
    }
    assert_eq!(g.live().find(|r| r.handle == a).unwrap().used, 0);
    let t = g.pin(1, &[a]).unwrap();
    let (actual, _, data) = g.view(1, a, t).unwrap();
    assert_eq!(actual, kind);
    assert_eq!(data[..96], [0; 96]);
    assert_eq!(data[96..], [1, 2, 3, 4]);
    g.destroy(&mut ram, 1, a).unwrap();
    assert_eq!(g.view(1, a, t), Err(Error::InvalidHandle));
    assert_eq!(g.destroy(&mut ram, 1, a), Err(Error::InvalidHandle));
    assert_eq!(ram.outstanding, 3);
    g.retire(&mut ram, 1, t).unwrap();
    assert_eq!(ram.outstanding, 2);
    assert_eq!(g.retire(&mut ram, 1, t), Err(Error::InvalidHandle));
    let replacement = g.create(&mut ram, 1, SMALL).unwrap();
    assert_ne!(replacement, a);
    assert_eq!(g.pin(1, &[a]), Err(Error::InvalidHandle));
    g.terminate(&mut ram, 1);
    assert_eq!(ram.outstanding, 0);
}

#[test]
fn rollback_bad_backing_and_limits() {
    let mut ram = Ram::new();
    let mut g = Resources::new(4 * PAGE, 4 * PAGE);
    for kind in [
        Kind::Vertex { bytes: 0 },
        Kind::Index32 { count: usize::MAX },
        Kind::Texture {
            width: 3,
            height: 2,
            levels: 3,
        },
        Kind::Color {
            width: u32::MAX,
            height: u32::MAX,
        },
        Kind::DepthStencil {
            width: 0,
            height: 1,
        },
    ] {
        assert_eq!(g.create(&mut ram, 1, kind), Err(Error::InvalidParameter));
    }
    for address in [0, 1, 1 << 40, (1 << 40) - 4096] {
        ram.base = address;
        assert_eq!(
            g.create(&mut ram, 1, Kind::Index32 { count: 1025 }),
            Err(Error::NoMemory)
        );
        assert_eq!(ram.outstanding, 0);
    }
    ram.base = 0x200000;
    ram.short = true;
    assert_eq!(g.create(&mut ram, 1, SMALL), Err(Error::NoMemory));
    assert_eq!(ram.outstanding, 0);
    ram.short = false;
    assert_eq!(g.create(&mut ram, 1, Kind::Index32 { count: 1025 }), Ok(1));
    assert_eq!(g.create(&mut ram, 1, SMALL), Err(Error::NoMemory));
    assert_eq!(g.create(&mut ram, 2, Kind::Index32 { count: 1025 }), Ok(2));
    assert_eq!(g.create(&mut ram, 3, SMALL), Err(Error::NoMemory));
    g.terminate(&mut ram, 1);
    g.terminate(&mut ram, 2);
    assert_eq!(ram.outstanding, 0);
}

#[test]
fn resource_straddles_directory_and_holes_stay_invalid() {
    let mut ram = Ram::new();
    let mut g = Resources::new(4096 * PAGE, 2048 * PAGE);
    let a = g
        .create(
            &mut ram,
            1,
            Kind::Vertex {
                bytes: 1024 * PAGE + 1,
            },
        )
        .unwrap();
    let t = g.pin(1, &[a]).unwrap();
    let mut table = [0; WORDS];
    g.table(1, t, 128, &mut table).unwrap();
    assert!(table.iter().all(|&v| v & 1 == 1));
    g.table(1, t, 129, &mut table).unwrap();
    assert_eq!(table[0], entry(ram.base - PAGE as u64).unwrap());
    assert!(table[1..].iter().all(|&v| v == 0));
    let mut directory = [u32::MAX; WORDS];
    let mut pages = Block(0x1_ffff_f000, vec![0x5a; PAGE]);
    assert_eq!(
        g.stage_tables(1, t, &mut pages, &mut directory),
        Err(Error::NoMemory)
    );
    assert_eq!(directory, [0; WORDS]);
    assert!(pages.1.iter().all(|&v| v == 0));
    pages.1.resize(2 * PAGE, 0x5a);
    assert_eq!(g.stage_tables(1, t, &mut pages, &mut directory), Ok(2));
    assert_eq!(directory[128..130], [0xffff_f011, 0x21]);
    assert_eq!(directory.iter().filter(|&&e| e != 0).count(), 2);
    assert_eq!(&pages.1[PAGE..PAGE + 4], &table[0].to_le_bytes());
    assert!(pages.1[PAGE + 4..].iter().all(|&b| b == 0));
    pages.0 = (1 << 36) - PAGE as u64;
    assert_eq!(
        g.stage_tables(1, t, &mut pages, &mut directory),
        Err(Error::NoMemory)
    );
    assert_eq!(directory, [0; WORDS]);
    assert!(pages.1.iter().all(|&v| v == 0));
    g.retire(&mut ram, 1, t).unwrap();
    g.destroy(&mut ram, 1, a).unwrap();
    assert_eq!(ram.outstanding, 0);
}
