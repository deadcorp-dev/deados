extern crate std;
mod render;
use super::super::{BATCH_END, Backing};
use super::*;
use core::cell::Cell;
use std::{collections::BTreeMap, vec, vec::Vec};

const STOLEN: u32 = 0xb0000000;
const RAM: u64 = 0x2000000;

#[derive(Default, Copy, Clone, PartialEq, Eq)]
enum Fault {
    #[default]
    None,
    Wake,
    Fifo,
    RejectPte,
    Busy,
    Occupied,
    Short,
    SecondGap,
    Fragments(u32),
    Pairs(u32),
    RejectPair,
    RejectExtra,
    Distant,
    LateFence,
    BadPixel,
    WrongFence,
    BadHead,
    Gtt,
    Stop,
    Foreign,
}

struct Model {
    time: Cell<u64>,
    regs: BTreeMap<u32, u32>,
    memory: Backing,
    fault: Fault,
    renderer: Option<render::Device>,
    writes: Vec<(u32, u32)>,
    copies: usize,
    front: Vec<u8>,
    source: Vec<u8>,
    upload_offset: usize,
}

impl Model {
    fn new(fault: Fault) -> Self {
        Self {
            time: Cell::new(0),
            regs: BTreeMap::from([(MI_MODE, IDLE), (FIFO, 32)]),
            memory: Backing {
                ring: [0; 1024],
                batch: [0; 1024],
                status: [0; 1024],
                completion: [0; 1024],
                source: [0; 4096],
                target: [0; 4096],
            },
            fault,
            renderer: None,
            writes: Vec::new(),
            copies: 0,
            front: vec![0xaa; FRONT_BYTES as usize],
            source: vec![0; DMA_BYTES],
            upload_offset: 0,
        }
    }

    fn execute(&mut self, tail: u32) {
        assert_eq!(self.read(CTL), 1);
        assert_eq!(self.read(HEAD), 128);
        let base = self.read(BASE);
        assert_eq!(base % 8192, 0);
        let dma = |addr: u32| {
            let p = self.regs[&pte(addr / PAGE)];
            assert_eq!(p & 4095, 3);
            (p & !4095) - RAM as u32 + (addr % PAGE)
        };
        assert_eq!(dma(base), 0);
        assert_eq!(self.read(HWS) % 8192, 0);
        assert_eq!(dma(self.read(HWS)), 8192);
        let words = &self.memory.ring[32..tail as usize / 4];
        assert_eq!(tail % 8, 0);
        assert_eq!(words[0], 0x18800000);
        assert_eq!(dma(words[1]), 4096);
        assert_eq!(self.memory.batch[0], BATCH_END);
        let fence = words.len() - 16;
        assert_eq!(words[fence], 0x13004002);
        assert_eq!(dma(words[fence + 1]), 12288 + 4);
        assert_eq!((fence - 2) % 6, 0);
        for cmd in words[2..fence].chunks_exact(6) {
            assert_eq!(cmd[0], 0x50f00004);
            let pitch = (cmd[1] & 65535) as usize;
            let width = (cmd[2] & 65535) as usize;
            let height = (cmd[2] >> 16) as usize;
            let stride = cmd[4] as usize;
            if self.copies == 0 {
                let mut from = (dma(cmd[5]) - 4 * 4096) as usize;
                let dst_dma = dma(cmd[3]);
                let mut to = (dst_dma - 5 * 4096) as usize;
                for _ in 0..height {
                    self.memory.target[to..to + width]
                        .copy_from_slice(&self.memory.source[from..from + width]);
                    from += stride;
                    to += pitch;
                }
                if self.fault == Fault::BadPixel {
                    self.memory.target[4] ^= 1;
                }
            } else {
                // Translate every source page using the simulated device
                // table, independently of how the CPU staged the strips.
                for y in 0..height {
                    let mut x = 0;
                    while x < width {
                        let addr = cmd[5] as usize + y * stride + x;
                        let p = self.read(pte((addr / 4096) as u32));
                        assert_eq!(p & 1, 1);
                        let from = (p & !4095) as usize - RAM as usize + (addr % 4096);
                        let n = (width - x).min(4096 - addr % 4096);
                        let to = cmd[3] as usize + y * pitch + x;
                        self.front[to..to + n].copy_from_slice(&self.source[from..from + n]);
                        x += n;
                    }
                }
            }
        }
        self.copies += 1;
        if self.fault != Fault::WrongFence && !(self.fault == Fault::LateFence && self.copies == 3)
        {
            self.memory.completion[..2].copy_from_slice(&words[fence + 2..fence + 4])
        }
        self.regs.insert(
            HEAD,
            if self.fault == Fault::BadHead {
                228
            } else {
                tail
            },
        );
        if self.fault == Fault::Gtt {
            self.regs.insert(FAULT, 1);
        }
    }
}

impl Bus for Model {
    fn read(&self, reg: u32) -> u32 {
        if reg == FIFO && self.fault == Fault::Fifo {
            return 20;
        }
        if reg == 0x203c && self.fault == Fault::Busy {
            return 1;
        }
        if let Some(&v) = self.regs.get(&reg) {
            return v;
        }
        if reg >= GTT {
            let page = (reg - GTT) / 4;
            if page < FIRST {
                return (STOLEN + page * 4096) | 3;
            }
            if self.fault == Fault::Distant
                && !(FIRST + 1..FIRST + 9).contains(&page)
                && !(LIMIT - 9..LIMIT - 1).contains(&page)
            {
                return 0x81001;
            }
            let pairs = match self.fault {
                Fault::Pairs(n) => Some(n),
                Fault::RejectPair => Some(2),
                _ => None,
            };
            if let Some(count) = pairs {
                let i = page - FIRST;
                // One seven-slot run and scattered guarded pairs.
                if !(1..8).contains(&i)
                    && !((1..=count).contains(&(i / 12)) && (1..5).contains(&(i % 12)))
                {
                    return 0x81001;
                }
            }
            let gaps = match self.fault {
                Fault::Fragments(n) => Some(n),
                Fault::RejectExtra => Some(64),
                _ => None,
            };
            if let Some(n) = gaps {
                let i = page - FIRST;
                if !(1..12).contains(&i)
                    && !((1..=n).contains(&(i / 16)) && (1..9).contains(&(i % 16)))
                {
                    return 0x81001;
                }
            }
            if self.fault == Fault::SecondGap
                && !(FIRST + 1..FIRST + 9).contains(&page)
                && !(FIRST + 13..FIRST + 53).contains(&page)
            {
                return 0x81001;
            }
            if self.fault == Fault::Occupied
                || (self.fault == Fault::Short && !(FIRST + 1..FIRST + 9).contains(&page))
            {
                return 0x81001;
            }
            return page << 3; // stable nonzero invalid metadata
        }
        0
    }

    fn write(&mut self, reg: u32, value: u32) {
        self.writes.push((reg, value));
        if let Some(renderer) = &self.renderer
            && renderer.write(&mut self.regs, reg, value)
        {
            return;
        }
        if reg >= GTT {
            assert!((pte(FIRST + 2)..pte(LIMIT - 1)).contains(&reg));
            if self.fault == Fault::RejectPair && reg == pte(FIRST + 27) {
                return;
            }
            if reg == pte(FIRST + 34) && self.fault == Fault::RejectExtra {
                return;
            }
            if reg == pte(FIRST + 9) && self.fault == Fault::RejectPte {
                return;
            }
            if reg == pte(FIRST + 9) && self.fault == Fault::Foreign {
                self.regs.insert(reg, 0x81001);
                return;
            }
        }
        match reg {
            WAKE => {
                if self.fault != Fault::Wake {
                    self.regs.insert(ACK, value);
                }
            }
            MI_MODE => {
                assert_eq!(value >> 16, STOP);
                if self.fault != Fault::Stop {
                    self.regs.insert(MI_MODE, IDLE | (value & STOP));
                }
                return;
            }
            INSTPM => {
                assert_eq!(value, 0x00200020);
                return;
            }
            HEAD | BASE | HWS => assert_eq!(self.read(CTL), 0),
            TAIL if value > BEGIN => self.execute(value),
            _ => {}
        }
        self.regs.insert(reg, value);
    }
    fn ticks(&self) -> u64 {
        let t = self.time.get();
        self.time.set(t + 1);
        t
    }
    fn initialize(&mut self, plan: &Probe) -> bool {
        plan.prepare(&mut self.memory).is_some()
    }
    fn verify(&self, plan: &Probe) -> bool {
        plan.matches_completion(&self.memory)
    }
    fn cookie(&self) -> u64 {
        u64::from(self.memory.completion[0]) | u64::from(self.memory.completion[1]) << 32
    }
    fn stage(&mut self, offset: usize, pixels: &[u32], width: usize, rect: Rect) {
        self.upload_offset = offset;
        let mut out = offset;
        for y in rect.top..rect.bottom {
            for x in rect.left..rect.right {
                let i = y as usize * width + x as usize;
                self.source[out..out + 4].copy_from_slice(&pixels[i].to_le_bytes());
                out += 4;
            }
        }
    }
    fn publish(&mut self, words: &[u32]) {
        self.memory.ring[32..32 + words.len()].copy_from_slice(words);
        self.memory.completion.fill(0);
    }
}

fn start() -> Engine<Model> {
    Engine::start(Model::new(Fault::None), RAM, STOLEN, 1000).unwrap()
}

#[test]
fn guarded_probe_then_desktop_with_pitch_and_sparse_fallback() {
    let mut engine = start();
    assert_eq!(engine.bus.copies, 1);
    assert!(engine.bus.front.iter().all(|&x| x == 0xaa));
    assert_eq!(engine.bus.read(pte(FIRST + 2)), RAM as u32 | 3);
    assert_eq!(engine.bus.read(pte(FIRST + 8)), RAM as u32 + 24576 | 5);
    let layout = Layout::new(1366, 768, 5504, Format::Bgrx).unwrap();
    let mut pixels: Vec<_> = (0..1366u32 * 768).collect();
    let mut rows = [(0, 0); 768];
    rows[0] = (0, 1366);
    rows[767] = (0, 1366);
    assert_eq!(engine.present(layout, &pixels, &rows), Ok(None));
    rows.fill((0, 1366));
    assert_eq!(engine.present(layout, &pixels, &rows), Ok(Some(0..768)));
    rows.fill((0, 0));
    rows[31..397].fill((23, 1359));
    pixels.fill(0x123456);
    assert_eq!(engine.present(layout, &pixels, &rows), Ok(Some(31..397)));
    assert_eq!(engine.bus.copies, 3);
    for (y, row) in engine.bus.front.chunks_exact(5504).enumerate() {
        for x in 0..1366 {
            let value = if (31..397).contains(&y) && (23..1359).contains(&x) {
                0x123456
            } else {
                (y * 1366 + x) as u32
            };
            assert_eq!(row[4 * x..4 * x + 4], value.to_le_bytes());
        }
        assert_eq!(row[5464..], [0xaa; 40]);
    }
    assert_eq!(engine.bus.read(CTL), 0);
    assert_eq!(engine.bus.read(ACK), 0);
}

#[test]
fn rejected_takeover_never_publishes_to_the_front() {
    for (fault, reason) in [
        (Fault::Wake, "BCS wake timeout"),
        (Fault::Busy, "BCS already configured"),
        (Fault::Occupied, "BCS no private GGTT span"),
        (Fault::Pairs(1), "BCS no private GGTT span"),
        (Fault::Fifo, "BCS FIFO timeout"),
        (Fault::BadPixel, "BCS pixel mismatch"),
        (Fault::WrongFence, "BCS completion timeout"),
        (Fault::BadHead, "BCS invalid head"),
        (Fault::Gtt, "BCS translation fault"),
        (Fault::Stop, "BCS stop timeout"),
    ] {
        assert_eq!(
            Engine::start(Model::new(fault), RAM, STOLEN, 1000).err(),
            Some(reason)
        );
    }
}

#[test]
fn rollback_preserves_invalid_metadata_and_foreign_mapping() {
    for fault in [
        Fault::RejectPte,
        Fault::Foreign,
        Fault::RejectExtra,
        Fault::RejectPair,
    ] {
        let pristine = Model::new(fault);
        let mut engine = Engine {
            bus: Model::new(fault),
            timeout: 50,
            physical: RAM,
            stolen: STOLEN,
            base: 0,
            mapped: 0,
            split: None,
            chunk: CHUNK,
            extra: [0; EXTRA],
            extras: 0,
            serial: 123,
            active: false,
            started: false,
            render: None,
        };
        assert!(engine.awake(|e| e.probe()).is_err());
        for i in FIRST + 1..FIRST + COUNT as u32 + 3 {
            let expected = if fault == Fault::Foreign && i == FIRST + 9 {
                0x81001
            } else {
                pristine.read(pte(i))
            };
            assert_eq!(engine.bus.read(pte(i)), expected);
        }
        assert_eq!(engine.bus.read(HWS), 0);
        assert_eq!(engine.bus.copies, 0);
        assert_eq!(engine.bus.read(ACK), 0);
    }
}

#[test]
fn changed_scanout_or_stale_completion_retires_once() {
    for mapping in [true, false] {
        let mut engine = start();
        if mapping {
            engine.bus.regs.insert(pte(4), 0);
        } else {
            engine.bus.fault = Fault::WrongFence;
        }
        let layout = Layout::new(1024, 768, 4096, Format::Bgrx).unwrap();
        let pixels = vec![0; 1024 * 768];
        let rows = [(0, 1024); 768];
        assert!(engine.present(layout, &pixels, &rows).is_err());
        assert_eq!(engine.bus.copies, if mapping { 1 } else { 2 });
        let writes = engine.bus.writes.len();
        assert_eq!(engine.present(layout, &pixels, &rows), Ok(None));
        assert_eq!(engine.bus.writes.len(), writes);
        assert_eq!(engine.bus.read(ACK), 0);
        assert_eq!(engine.bus.read(CTL), 0);
    }
}

#[test]
fn seven_slot_limit_can_still_cover_a_native_frame() {
    let mut e = Engine::start(Model::new(Fault::Pairs(66)), RAM, STOLEN, 1000).unwrap();
    let layout = Layout::new(1366, 768, 5504, Format::Bgrx).unwrap();
    let pixels: Vec<_> = (0..1366u32 * 768).collect();
    let rows = [(0, 1366); 768];
    let seq = e.sequence();
    assert_eq!(e.present(layout, &pixels, &rows), Ok(Some(0..768)));
    assert_eq!(e.sequence() - seq, 12);
    for (y, row) in e.bus.front.chunks_exact(5504).enumerate() {
        for x in 0..1366 {
            assert_eq!(row[4 * x..4 * x + 4], pixels[y * 1366 + x].to_le_bytes());
        }
        assert_eq!(row[5464..], [0xaa; 40]);
    }
    for n in 0..=66 {
        for page in [FIRST + n * 12 + 1, FIRST + n * 12 + 4] {
            assert_eq!(e.bus.read(pte(page)), page << 3);
        }
    }
}

#[test]
fn three_pairs_support_reuse_and_reject_a_changed_status_mapping() {
    let mut e = Engine::start(Model::new(Fault::Pairs(2)), RAM, STOLEN, 1000).unwrap();
    let layout = Layout::new(1366, 768, 5504, Format::Bgrx).unwrap();
    let pixels = vec![0x778899; 1366 * 768];
    let rows = [(0, 1366); 768];
    assert_eq!(e.present(layout, &pixels, &rows), Ok(Some(0..16)));
    assert_eq!(e.bus.read(HWS), (FIRST + 14) * PAGE);
    e.bus.regs.insert(pte(FIRST + 14), 0x81001);
    let seq = e.sequence();
    assert_eq!(
        e.present(layout, &pixels, &rows),
        Err("BCS mapping changed")
    );
    assert_eq!(e.sequence(), seq);
    assert_eq!(e.present(layout, &pixels, &rows), Ok(None));
}

#[test]
fn single_probe_region_can_use_smaller_upload_gaps() {
    let mut model = Model::new(Fault::Pairs(66));
    // Extend only the first gap to eight slots.
    model.regs.insert(pte(FIRST + 8), 0);
    let mut e = Engine::start(model, RAM, STOLEN, 1000).unwrap();
    assert_eq!(e.split, None);
    assert_eq!((e.chunk, e.extras), (2, 64));
    let layout = Layout::new(1366, 768, 5504, Format::Bgrx).unwrap();
    let rows = [(0, 1366); 768];
    assert_eq!(
        e.present(layout, &vec![0xbbaa; 1366 * 768], &rows),
        Ok(Some(0..768))
    );
    assert_eq!(e.bus.copies, 13);
    assert_eq!(e.bus.read(pte(FIRST + 8)), 0);
}

#[test]
fn guarded_minimum_can_run_the_offscreen_probe() {
    let e = Engine::start(Model::new(Fault::Short), RAM, STOLEN, 1000).unwrap();
    assert_eq!(e.bus.copies, 1);
    assert_eq!(e.bus.read(pte(FIRST + 1)), (FIRST + 1) << 3);
    assert_eq!(e.bus.read(pte(FIRST + 8)), (FIRST + 8) << 3);
    assert_eq!(e.bus.read(pte(FIRST + 9)), 0x81001);
}

#[test]
fn fragmented_table_covers_native_desktop_in_three_submissions() {
    let mut e = Engine::start(Model::new(Fault::Fragments(64)), RAM, STOLEN, 1000).unwrap();
    let layout = Layout::new(1366, 768, 5504, Format::Bgrx).unwrap();
    let pixels: Vec<_> = (0..1366u32 * 768).collect();
    let rows = [(0, 1366); 768];
    assert_eq!(e.present(layout, &pixels, &rows), Ok(Some(0..768)));
    assert_eq!(e.bus.copies, 4);
    for (y, row) in e.bus.front.chunks_exact(5504).enumerate() {
        for x in 0..1366 {
            assert_eq!(row[4 * x..4 * x + 4], pixels[y * 1366 + x].to_le_bytes());
        }
        assert_eq!(row[5464..], [0xaa; 40]);
    }
    for n in 1..=64 {
        let g = FIRST + n * 16 + 1;
        assert_eq!(e.bus.read(pte(g)), g << 3);
        assert_eq!(e.bus.read(pte(g + 7)), (g + 7) << 3);
        assert_eq!(e.bus.read(pte(g + 8)), 0x81001);
    }
    // Losing the last window invalidates the entire submission before
    // even the first strip can reach the front buffer.
    e.bus.regs.insert(pte(FIRST + 64 * 16 + 7), 0x81001);
    assert_eq!(
        e.present(layout, &pixels, &rows),
        Err("BCS mapping changed")
    );
    assert_eq!(e.bus.copies, 4);
    assert_eq!(e.present(layout, &pixels, &rows), Ok(None));
}

#[test]
fn fifteen_extra_regions_cover_native_frames_after_mode_change() {
    // Match the observed EliteBook capacities. The physical locations
    // and the width of the first damaged rectangle were not logged.
    let mut e = Engine::start(Model::new(Fault::Fragments(15)), RAM, STOLEN, 1000).unwrap();
    assert_eq!((e.mapped, e.extras), (9, 15));
    let boot = Layout::new(1024, 768, 4096, Format::Bgrx).unwrap();
    let mut rows = [(0, 0); 768];
    rows[..435].fill((0, 1024));
    let mut pixels = vec![0x112233; 1366 * 768];
    assert_eq!(e.present(boot, &pixels, &rows), Ok(Some(0..435)));
    let native = Layout::new(1366, 768, 5504, Format::Bgrx).unwrap();
    rows.fill((0, 1366));
    for seed in [0x00ab0000, 0x00120000] {
        for (i, pixel) in pixels.iter_mut().enumerate() {
            *pixel = seed ^ i as u32;
        }
        let before = e.bus.front.clone();
        let prior = e.bus.copies;
        let sequence = e.sequence();
        assert_eq!(e.present(native, &pixels, &rows), Ok(Some(0..768)));
        // Two primary rows plus four per extra region. The final group
        // is shorter and must not replay commands from the previous group.
        assert_eq!(e.bus.copies - prior, 13);
        assert_eq!(e.sequence() - sequence, 13);
        for (y, row) in e.bus.front.chunks_exact(5504).enumerate() {
            for x in 0..1366 {
                assert_eq!(row[4 * x..4 * x + 4], pixels[y * 1366 + x].to_le_bytes());
            }
            assert_eq!(row[5464..], before[y * 5504 + 5464..(y + 1) * 5504]);
        }
        assert_eq!(e.bus.read(CTL), 0);
        assert_eq!(e.bus.read(ACK), 0);
    }
}

#[test]
fn centered_copy_counts_only_completed_submissions() {
    let layout = Layout::new(1366, 768, 5504, Format::Bgrx).unwrap();
    let mut rows = [(u16::MAX, 0); 768];
    rows[184..584].fill((363, 1003));
    let pixels: Vec<_> = (0..1366u32 * 768).collect();
    for (profile, height, count) in [(Fault::Fragments(15), 400, 3), (Fault::Short, 48, 16)] {
        let mut e = Engine::start(Model::new(profile), RAM, STOLEN, 1000).unwrap();
        let sequence = e.sequence();
        assert_eq!(
            e.present(layout, &pixels, &rows),
            Ok(Some(184..184 + height))
        );
        assert_eq!(e.sequence() - sequence, count);
        assert_eq!(e.bus.copies, 1 + count as usize);
        for (y, row) in e.bus.front.chunks_exact(5504).enumerate() {
            for x in 0..1376 {
                let v = if (184..184 + height).contains(&y) && (363..1003).contains(&x) {
                    pixels[y * 1366 + x]
                } else {
                    0xaaaaaaaa
                };
                assert_eq!(row[4 * x..4 * x + 4], v.to_le_bytes());
            }
        }
    }
}

#[test]
fn distant_window_and_reused_probe_pages_share_one_fence() {
    let mut e = Engine::start(Model::new(Fault::Distant), RAM, STOLEN, 1000).unwrap();
    assert_eq!(e.mapped, PAGES);
    assert_eq!(e.extras, 1);
    assert_eq!(e.extra[0], LIMIT - 8);
    let layout = Layout::new(1366, 768, 5504, Format::Bgrx).unwrap();
    let pixels: Vec<_> = (0..1366u32 * 768).collect();
    let rows = [(0, 1366); 768];
    // One uncached row and four LLC rows per submission before the cap.
    assert_eq!(e.present(layout, &pixels, &rows), Ok(Some(0..80)));
    assert_eq!(e.bus.copies, 17);
    for (y, row) in e.bus.front.chunks_exact(5504).take(80).enumerate() {
        for x in 0..1366 {
            assert_eq!(row[4 * x..4 * x + 4], pixels[y * 1366 + x].to_le_bytes());
        }
        assert_eq!(row[5464..], [0xaa; 40]);
    }
    assert!(e.bus.front[80 * 5504..].iter().all(|&b| b == 0xaa));
    for i in [FIRST + 1, FIRST + 8, LIMIT - 9, LIMIT - 2] {
        assert_eq!(e.bus.read(pte(i)), i << 3);
    }
}

#[test]
fn minimum_window_delegates_only_fenced_rows() {
    let mut e = Engine::start(Model::new(Fault::Short), RAM, STOLEN, 1000).unwrap();
    let layout = Layout::new(1366, 768, 5504, Format::Bgrx).unwrap();
    let pixels: Vec<_> = (0..1366u32 * 768).collect();
    let mut rows = [(0, 0); 768];
    rows[31..397].fill((23, 1359));
    assert_eq!(e.present(layout, &pixels, &rows), Ok(Some(31..47)));
    assert_eq!(e.bus.upload_offset, 4 * 4096);
    assert_eq!(e.bus.copies, 17);
    for (y, row) in e.bus.front.chunks_exact(5504).enumerate() {
        for x in 0..1376 {
            let expected = if (31..47).contains(&y) && (23..1359).contains(&x) {
                (y * 1366 + x) as u32
            } else {
                0xaaaaaaaa
            };
            assert_eq!(row[4 * x..4 * x + 4], expected.to_le_bytes());
        }
    }
    // A missing second completion must leave the entire CPU damage list intact.
    e.bus.copies = 1;
    e.bus.fault = Fault::LateFence;
    assert_eq!(
        e.present(layout, &pixels, &rows),
        Err("BCS completion timeout")
    );
    assert_eq!(e.present(layout, &pixels, &rows), Ok(None));
}

#[test]
fn largest_guarded_gap_packs_strips_and_clips_the_final_one() {
    let mut e = Engine::start(Model::new(Fault::SecondGap), RAM, STOLEN, 1000).unwrap();
    assert_eq!(e.base / PAGE, FIRST + 14);
    assert_eq!(e.mapped, 38);
    let layout = Layout::new(1024, 768, 4096, Format::Bgrx).unwrap();
    let pixels: Vec<_> = (0..1024u32 * 768).collect();
    let mut rows = [(0, 0); 768];
    rows[23..156].fill((8, 1008));
    assert_eq!(e.present(layout, &pixels, &rows), Ok(Some(23..156)));
    assert_eq!(e.bus.upload_offset, BYTES);
    // One probe, then four submissions of up to 32 + 6 rows.
    assert_eq!(e.bus.copies, 5);
    for (y, row) in e.bus.front.chunks_exact(4096).enumerate() {
        for x in 0..1024 {
            let expected = if (23..156).contains(&y) && (8..1008).contains(&x) {
                (y * 1024 + x) as u32
            } else {
                0xaaaaaaaa
            };
            assert_eq!(row[4 * x..4 * x + 4], expected.to_le_bytes());
        }
    }
    assert_eq!(e.bus.read(pte(FIRST + 1)), (FIRST + 1) << 3);
    assert_eq!(e.bus.read(pte(FIRST + 8)), (FIRST + 8) << 3);
    for i in 0..6 {
        assert_eq!(
            e.bus.read(pte(FIRST + 2 + i)),
            (RAM as u32 + (38 + i) * PAGE) | 5
        );
    }
    assert_eq!(e.bus.read(pte(FIRST + 13)), (FIRST + 13) << 3);
    assert_eq!(e.bus.read(pte(FIRST + 52)), (FIRST + 52) << 3);
}
