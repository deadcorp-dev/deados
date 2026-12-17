//! Integrated GT model. Only the render doorbell executes a staged scene.
use super::{
    std::{collections::BTreeMap, rc::Rc, vec},
    *,
};
use crate::graphics::intel_3d::{
    Case,
    ring::{self, Error, Plan},
};
use core::cell::RefCell;

const ADDRESS: u64 = 0x0800_0000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Inject {
    None,
    Reject,
    Foreign,
    LostCopy,
    LostRender,
    NoFence,
    LoseNextFence,
    Overlap,
    OverlapLostHead,
    OverlapLostFence,
    OverlapLostWake,
    StalledFlush,
    StatusChanged,
}

struct State {
    trace: std::string::String,
    image: ring::Backing,
    bases: [u32; 5],
    wide: bool,
    canvas: Option<std::boxed::Box<ring::Canvas>>,
    used: usize,
    scenes: usize,
    writes: usize,
    inject: Inject,
    invalidated: bool,
    address: u64,
}

#[derive(Clone)]
pub(super) struct Device(Rc<RefCell<State>>);

impl Device {
    fn attach(owner: &mut Engine<Model>, inject: Inject) -> Self {
        let device = Self(Rc::new(RefCell::new(State {
            trace: std::string::String::new(),
            image: ring::tests::blank(),
            bases: [0; 5],
            wide: false,
            canvas: None,
            used: 0,
            scenes: 0,
            writes: 0,
            inject,
            invalidated: false,
            address: ADDRESS,
        })));
        owner.bus.renderer = Some(device.clone());
        owner.bus.regs.insert(0x209c, IDLE);
        device
    }

    pub(super) fn write(&self, regs: &mut BTreeMap<u32, u32>, reg: u32, value: u32) -> bool {
        let mut state = self.0.borrow_mut();
        let s = &mut *state;
        if reg >= GTT {
            s.writes += 1;
            let fault_at = if s.wide { 13 } else { 4 };
            if s.writes == fault_at && matches!(s.inject, Inject::Reject | Inject::Foreign) {
                if s.inject == Inject::Foreign {
                    regs.insert(reg, 0x91001);
                }
                return true;
            }
        }
        match reg {
            WAKE if value == 0 && s.inject == Inject::OverlapLostWake => true,
            0x2038 if s.inject == Inject::StatusChanged => {
                regs.insert(0x4080, 0x527d_9000);
                false
            }
            0x209c => {
                assert_eq!(value >> 16, STOP);
                regs.insert(reg, IDLE | (value & STOP));
                true
            }
            0x20c0 => {
                assert_eq!(regs[&0x209c], IDLE | STOP);
                match value {
                    0x0220_0220 => {
                        s.invalidated = true;
                        regs.insert(
                            reg,
                            if s.inject == Inject::StalledFlush {
                                0x220
                            } else {
                                0x200
                            },
                        );
                    }
                    0x0200_0000 => {
                        regs.insert(reg, 0);
                    }
                    0x0020_0020 => assert_eq!(regs[&reg], 0),
                    _ => panic!("unexpected INSTPM mask"),
                }
                true
            }
            0x203c if value == 1 => {
                assert_eq!(regs[&CTL], 0);
                assert_eq!(regs[&ACK], 1);
                assert_eq!(regs[&0x2034], regs[&0x2030]);
                assert!(s.invalidated);
                if s.inject == Inject::LostCopy {
                    regs.insert(pte(FIRST + 2), 0x81001);
                }
                if s.inject == Inject::LostRender {
                    let page = s.bases[2] / PAGE;
                    regs.insert(pte(page), 0x81001);
                }
                false
            }
            0x2030 if value == ring::TAIL => {
                if s.inject == Inject::LoseNextFence {
                    s.inject = Inject::NoFence;
                }
                assert_eq!(regs[&0x203c], 1);
                assert_eq!(regs[&0x4080], s.bases[0]);
                assert_eq!(regs[&0x2038], s.bases[0] + PAGE);
                let mut index = 0;
                for (i, &base) in s.bases.iter().enumerate() {
                    let len = if s.canvas.is_some() && (2..=3).contains(&i) {
                        5
                    } else {
                        2
                    };
                    for page in 0..len {
                        assert_eq!(
                            regs[&pte(base / PAGE + page)],
                            (s.address as u32 + index * PAGE) | 3
                        );
                        index += 1;
                    }
                }
                if let Some(canvas) = s.canvas.as_mut() {
                    Plan::<{ ring::CANVAS_PAGES }>::layout(s.address, s.bases)
                        .unwrap()
                        .replay(&mut **canvas, s.used)
                        .unwrap();
                } else {
                    Plan::new(s.address, s.bases)
                        .unwrap()
                        .replay(&mut s.image, s.used)
                        .unwrap();
                }
                if matches!(
                    s.inject,
                    Inject::Overlap
                        | Inject::OverlapLostHead
                        | Inject::OverlapLostFence
                        | Inject::OverlapLostWake
                ) {
                    ring::tests::lose_overlap(&mut s.image);
                }
                s.scenes += 1;
                regs.insert(0x2034, value);
                false
            }
            0x203c if value == 0 && s.inject == Inject::OverlapLostHead => {
                regs.insert(0x2034, 0);
                false
            }
            _ => false,
        }
    }
}

impl rcs::Memory for Device {
    fn trace(&self, detail: core::fmt::Arguments<'_>) {
        use core::fmt::Write;
        writeln!(self.0.borrow_mut().trace, "{detail}").unwrap();
    }

    fn address(&self) -> u64 {
        self.0.borrow().address
    }
    fn canvas_capacity(&self) -> bool {
        self.0.borrow().wide
    }
    fn stage<const P: usize>(
        &mut self,
        plan: &Plan<P>,
        case: Case,
        first: bool,
    ) -> core::result::Result<(), Error> {
        let mut s = self.0.borrow_mut();
        assert_eq!(first, s.scenes == 0);
        s.used = if P == ring::CANVAS_PAGES {
            let image = s
                .canvas
                .get_or_insert_with(|| std::boxed::Box::new(ring::tests::blank_target()));
            plan.stage(&mut **image, case)?
        } else {
            plan.stage(&mut s.image, case)?
        };
        s.bases = plan.bases;
        Ok(())
    }
    fn completion(&self, pages: usize) -> u64 {
        let s = self.0.borrow();
        if s.inject == Inject::NoFence {
            return 0;
        }
        if pages == ring::CANVAS_PAGES {
            s.canvas.as_ref().unwrap().fence()
        } else {
            s.image.fence()
        }
    }
    fn verify<const P: usize>(
        &self,
        plan: &Plan<P>,
        case: Case,
    ) -> core::result::Result<(), Error> {
        let mut s = self.0.borrow_mut();
        let result = if P == ring::CANVAS_PAGES {
            plan.check_device(&**s.canvas.as_ref().unwrap(), case)
        } else {
            plan.check_device(&s.image, case)
        };
        if s.inject == Inject::OverlapLostFence {
            s.inject = Inject::NoFence;
        }
        result
    }
}

#[test]
fn rejected_overlap_preserves_copies_and_the_next_generation() {
    use crate::graphics::intel_3d::Batch;
    let mut owner = start();
    let mut device = Device::attach(&mut owner, Inject::None);
    owner.render_checkpoint(&mut device).unwrap();
    let before = owner.bus.front.clone();
    let case = Case::Batch(Batch::new(1, &ring::tests::OVERLAP).unwrap());
    device.0.borrow_mut().inject = Inject::Overlap;
    let rejected = owner.render_scene(&mut device, case);
    assert!(owner.active);
    assert_eq!(rejected, Ok(None));
    assert_eq!(device.0.borrow().scenes, 4);
    assert_eq!(owner.bus.front, before);
    assert_eq!(owner.bus.read(ACK), 0);
    assert_eq!(owner.bus.read(0x203c), 0);
    let layout = Layout::new(640, 128, 2560, Format::Bgrx).unwrap();
    owner
        .present(layout, &vec![0x78563412; 640 * 128], &[(0, 640); 128])
        .unwrap()
        .unwrap();
    assert_eq!(owner.bus.front[..4], [0x12, 0x34, 0x56, 0x78]);
    device.0.borrow_mut().inject = Inject::None;
    assert_eq!(
        owner.render_scene(&mut device, Case::NearFirst),
        Ok(Some(2))
    );
    assert_eq!(device.0.borrow().scenes, 5);
}

#[test]
fn overlap_cannot_mask_lost_ownership_completion_or_wake_release() {
    use crate::graphics::intel_3d::Batch;
    for (fault, reason) in [
        (Inject::OverlapLostHead, "RCS ownership lost"),
        (Inject::OverlapLostFence, "RCS ownership lost"),
        (Inject::OverlapLostWake, "BCS wake release failed"),
    ] {
        let mut owner = start();
        let mut device = Device::attach(&mut owner, Inject::None);
        owner.render_checkpoint(&mut device).unwrap();
        let case = Case::Batch(Batch::new(1, &ring::tests::OVERLAP).unwrap());
        device.0.borrow_mut().inject = fault;
        assert_eq!(owner.render_scene(&mut device, case), Err(reason));
        assert!(!owner.active);
        assert!(!device.0.borrow().trace.contains("both engines retained"));
        let writes = owner.bus.writes.len();
        assert!(owner.render_scene(&mut device, case).is_err());
        assert_eq!(owner.bus.writes.len(), writes);
        assert_eq!(device.0.borrow().scenes, 4);
    }
}

#[test]
fn batch_completion_survives_input_release_and_return_to_single_scene() {
    use crate::graphics::intel_3d::Batch;
    let mut owner = Engine::start(Model::new(Fault::None), RAM, STOLEN, 1000).unwrap();
    let mut device = Device::attach(&mut owner, Inject::None);
    owner.render_checkpoint(&mut device).unwrap();
    let before = owner.bus.front.clone();
    for tile in 0..4 {
        let faces = [[1, 8, 509, 9, 9, 510, 0x3456, 0x78]; 20];
        let case = Case::Batch(Batch::new(tile, &faces).unwrap());
        assert_eq!(
            owner.render_scene(&mut device, case),
            Ok(Some(u32::from(tile) + 1))
        );
    }
    assert_eq!(owner.render_scene(&mut device, Case::FarFirst), Ok(Some(5)));
    assert_eq!(owner.bus.front, before);
    assert_eq!(device.0.borrow().scenes, 8);
}

#[test]
fn shared_owner_renders_then_presents_without_replacing_copy_mappings() {
    for fault in [Fault::None, Fault::Pairs(78), Fault::Fragments(76)] {
        let mut owner = Engine::start(Model::new(fault), RAM, STOLEN, 1000).unwrap();
        let mut device = Device::attach(&mut owner, Inject::None);
        let before = owner.bus.regs.clone();
        let writes = owner.bus.writes.len();
        owner.render_checkpoint(&mut device).unwrap();
        assert_eq!(device.0.borrow().trace.lines().count(), 2);
        assert_eq!(device.0.borrow().scenes, 3);
        assert_eq!(device.0.borrow().writes, 10);
        assert_eq!(owner.bus.read(ACK), 0);
        assert_eq!(owner.bus.read(0x203c), 0);
        for (&reg, &value) in before.iter().filter(|(k, _)| **k >= GTT) {
            assert_eq!(owner.bus.read(reg), value);
            assert!(!owner.bus.writes[writes..].iter().any(|&(r, _)| r == reg));
        }
        assert!(owner.bus.front.iter().all(|&b| b == 0xaa));
        let layout = Layout::new(640, 128, 2560, Format::Bgrx).unwrap();
        let pixels = vec![0x78563412; 640 * 128];
        let copied = owner
            .present(layout, &pixels, &[(0, 640); 128])
            .unwrap()
            .unwrap();
        assert!(copied.end > 0);
        assert_eq!(owner.bus.front[..4], [0x12, 0x34, 0x56, 0x78]);
    }
}

#[test]
fn runtime_draws_interleave_with_copies_without_republishing_addresses() {
    let mut owner = Engine::start(Model::new(Fault::Fragments(76)), RAM, STOLEN, 1000).unwrap();
    let mut device = Device::attach(&mut owner, Inject::None);
    assert_eq!(
        owner.render_scene(&mut device, Case::NearFirst),
        Err("RCS unavailable")
    );
    assert!(owner.active);
    owner.render_checkpoint(&mut device).unwrap();
    assert_eq!(
        owner.render_checkpoint(&mut device),
        Err("RCS already initialized")
    );
    let start = owner.bus.writes.len();
    let layout = Layout::new(640, 128, 2560, Format::Bgrx).unwrap();
    let mut fences = vec![];
    for sequence in 1..=12 {
        let pixels = vec![sequence; 640 * 128];
        owner
            .present(layout, &pixels, &[(0, 640); 128])
            .unwrap()
            .unwrap();
        let front = owner.bus.front.clone();
        let case = Case::ALL[(sequence as usize - 1) % 3];
        assert_eq!(owner.render_scene(&mut device, case), Ok(Some(sequence)));
        assert_eq!(owner.bus.front, front);
        assert_eq!(owner.bus.read(ACK), 0);
        assert_eq!(owner.bus.read(0x203c), 0);
        let fence = device.0.borrow().image.fence();
        assert!(
            fences
                .iter()
                .all(|&old: &u64| (old >> 32) != (fence >> 32) && old as u32 != fence as u32)
        );
        fences.push(fence);
    }
    assert_eq!(device.0.borrow().scenes, 15);
    assert!(
        !owner.bus.writes[start..]
            .iter()
            .any(|&(reg, _)| reg >= GTT || matches!(reg, 0x2038 | 0x4080))
    );
}

#[test]
fn desktop_resume_accepts_cleared_offsets_only_on_the_retired_owned_ring() {
    let mut owner = start();
    let mut device = Device::attach(&mut owner, Inject::None);
    owner.render_checkpoint(&mut device).unwrap();
    for (i, case) in [Case::FarFirst, Case::NearFirst, Case::NearFirst]
        .into_iter()
        .enumerate()
    {
        // EliteBook after the boot test and the first desktop copies.
        owner.bus.regs.insert(0x2034, 0);
        owner.bus.regs.insert(0x2030, 0);
        owner.bus.regs.insert(0x2520, 0x800);
        let start = owner.bus.writes.len();
        assert_eq!(
            owner.render_scene(&mut device, case),
            Ok(Some(i as u32 + 1))
        );
        assert_eq!(owner.bus.read(0x2034), ring::TAIL);
        assert_eq!(owner.bus.read(0x2030), ring::TAIL);
        assert_eq!(owner.bus.read(0x203c), 0);
        assert_eq!(owner.bus.read(ACK), 0);
        assert!(
            !owner.bus.writes[start..]
                .iter()
                .any(|&(reg, _)| reg >= GTT || matches!(reg, 0x2038 | 0x4080))
        );
    }
    assert_eq!(device.0.borrow().scenes, 6);
}

#[test]
fn cleared_offsets_do_not_authorize_a_foreign_or_unfinished_render() {
    for fault in 0..8 {
        let mut owner = start();
        let mut device = Device::attach(&mut owner, Inject::None);
        owner.render_checkpoint(&mut device).unwrap();
        owner.bus.regs.insert(0x2034, 0);
        owner.bus.regs.insert(0x2030, 0);
        match fault {
            0 => {
                owner.bus.regs.insert(0x2034, ring::TAIL);
            }
            1 => {
                owner.bus.regs.insert(0x2030, ring::TAIL);
            }
            2 => {
                owner.bus.regs.insert(0x2034, 8);
                owner.bus.regs.insert(0x2030, 8);
            }
            3 => {
                owner.bus.regs.insert(0x2038, 0x1000);
            }
            4 => {
                owner.bus.regs.insert(0x4080, 0x2000);
            }
            5 => {
                owner.bus.regs.insert(0x209c, 0);
            }
            6 => {
                owner.bus.regs.insert(0x203c, 1);
            }
            _ => device.0.borrow_mut().inject = Inject::NoFence,
        }
        let start = owner.bus.writes.len();
        assert!(owner.render_scene(&mut device, Case::NearFirst).is_err());
        assert!(
            owner.bus.writes[start..]
                .iter()
                .all(|&(reg, _)| reg == WAKE)
        );
        assert_eq!(device.0.borrow().scenes, 3);
        assert!(!owner.active);
    }
}

#[test]
fn failed_resume_cannot_overwrite_foreign_state_or_retry() {
    for fault in 0..5 {
        let mut owner = start();
        let mut device = Device::attach(&mut owner, Inject::None);
        owner.render_checkpoint(&mut device).unwrap();
        let page = device.0.borrow().bases[2] / PAGE;
        match fault {
            0 => device.0.borrow_mut().address += 4096,
            1 => {
                owner.bus.regs.insert(0x4080, 0x1000);
            }
            2 => {
                owner.bus.regs.insert(pte(page), 0x123001);
            }
            3 => {
                owner.bus.regs.insert(pte(owner.slot(2)), 0x123001);
            }
            _ => device.0.borrow_mut().inject = Inject::LoseNextFence,
        }
        let start = owner.bus.writes.len();
        assert!(owner.render_scene(&mut device, Case::FarFirst).is_err());
        assert!(!owner.active);
        assert_eq!(owner.bus.read(ACK), 0);
        assert_eq!(device.0.borrow().scenes, if fault == 4 { 4 } else { 3 });
        if fault != 4 {
            assert!(
                owner.bus.writes[start..]
                    .iter()
                    .all(|&(reg, _)| reg == WAKE)
            );
        }
        let writes = owner.bus.writes.len();
        assert!(owner.render_scene(&mut device, Case::NearFirst).is_err());
        assert_eq!(owner.bus.writes.len(), writes);
    }
}

#[test]
fn idle_board_replaces_only_a_stable_unaddressable_status_page() {
    let mut owner = start();
    let mut device = Device::attach(&mut owner, Inject::None);
    // BIOS handoff on the 8460p. GFX_MODE has PPGTT disabled.
    owner.bus.regs.insert(0x4080, 0x527d_8000);
    owner.bus.regs.insert(0x2520, 0x800);
    owner.render_checkpoint(&mut device).unwrap();
    assert_eq!(device.0.borrow().scenes, 3);
    assert_eq!(owner.bus.read(0x4080), device.0.borrow().bases[0]);
    assert!(owner.active);

    for (status, ctl, mode) in [
        (0x1fff_f000, 0, IDLE),
        (0x527d_8001, 0, IDLE),
        (u32::MAX, 0, IDLE),
        (0x527d_8000, 1, IDLE),
        (0x527d_8000, 0, 0),
    ] {
        let mut owner = start();
        let mut device = Device::attach(&mut owner, Inject::None);
        owner.bus.regs.insert(0x4080, status);
        owner.bus.regs.insert(0x203c, ctl);
        owner.bus.regs.insert(0x209c, mode);
        assert!(owner.render_checkpoint(&mut device).is_err());
        assert_eq!(device.0.borrow().writes, 0);
        assert_eq!(owner.bus.read(0x4080), status);
    }

    let mut owner = start();
    let mut device = Device::attach(&mut owner, Inject::StatusChanged);
    owner.bus.regs.insert(0x4080, 0x527d_8000);
    assert!(owner.render_checkpoint(&mut device).is_err());
    assert_eq!(owner.bus.read(0x4080), 0x527d_9000);
    assert_eq!(owner.bus.read(0x203c), 0);
    assert_eq!(device.0.borrow().scenes, 0);
    assert!(!owner.active);
}

#[test]
fn invalid_dma_occupied_ring_and_exhaustion_leave_table_alone() {
    for addr in [
        0,
        ADDRESS + 1,
        RAM,
        RAM + DMA_BYTES as u64 - 4096,
        u64::from(STOLEN),
        0xffff_f000,
    ] {
        let mut owner = start();
        let mut device = Device::attach(&mut owner, Inject::None);
        device.0.borrow_mut().address = addr;
        assert_eq!(
            owner.render_checkpoint(&mut device),
            Err("RCS invalid DMA run")
        );
        assert_eq!(device.0.borrow().writes, 0);
    }
    for fault in [Fault::Short, Fault::None] {
        let mut owner = Engine::start(Model::new(fault), RAM, STOLEN, 1000).unwrap();
        let mut device = Device::attach(&mut owner, Inject::None);
        if fault == Fault::None {
            owner.bus.regs.insert(0x4080, 0x4000);
        }
        assert!(owner.render_checkpoint(&mut device).is_err());
        if fault == Fault::None {
            let state = device.0.borrow();
            assert!(state.trace.contains("initial head="));
            assert!(state.trace.contains("hws=00004000"));
            assert!(state.trace.contains("install mode="));
        }
        assert_eq!(device.0.borrow().writes, 0);
        assert_eq!(owner.bus.read(ACK), 0);
    }
}

#[test]
fn partial_install_restores_only_owned_nonpresent_metadata() {
    for inject in [Inject::Reject, Inject::Foreign] {
        let mut owner = start();
        let mut device = Device::attach(&mut owner, inject);
        let start = owner.bus.writes.len();
        assert!(owner.render_checkpoint(&mut device).is_err());
        let installed: Vec<_> = owner.bus.writes[start..]
            .iter()
            .filter(|&&(r, _)| r >= GTT)
            .collect();
        assert_eq!(installed.len(), 7);
        for (i, &&(reg, _)) in installed[..4].iter().enumerate() {
            let expected = if i == 3 && inject == Inject::Foreign {
                0x91001
            } else {
                ((reg - GTT) / 4) << 3
            };
            assert_eq!(owner.bus.read(reg), expected);
        }
        assert_eq!(owner.bus.read(0x4080), 0);
        assert_eq!(owner.bus.read(ACK), 0);
    }
}

#[test]
fn loss_of_either_mapping_prevents_doorbell_and_fence_failure_retires_both() {
    for inject in [
        Inject::LostCopy,
        Inject::LostRender,
        Inject::NoFence,
        Inject::StalledFlush,
    ] {
        let mut owner = start();
        let mut device = Device::attach(&mut owner, inject);
        assert!(owner.render_checkpoint(&mut device).is_err());
        let state = device.0.borrow();
        if inject == Inject::StalledFlush {
            assert!(state.trace.contains("instpm=00000220"));
        } else {
            assert!(state.trace.contains("run head="));
        }
        assert_eq!(
            device.0.borrow().scenes,
            usize::from(inject == Inject::NoFence)
        );
        assert_eq!(device.0.borrow().writes, 10);
        assert!(!owner.active);
        assert_eq!(owner.bus.read(ACK), 0);
        assert_eq!(owner.bus.read(0x203c), 0);
        assert_eq!(owner.bus.copies, 1);
        assert!(owner.bus.front.iter().all(|&b| b == 0xaa));
    }
}

#[test]
fn full_frames_share_a_pinned_ring_with_tiles_and_desktop_copies() {
    use crate::graphics::intel_3d::Batch;
    let mut owner = Engine::start(Model::new(Fault::Fragments(76)), RAM, STOLEN, 1000).unwrap();
    let mut device = Device::attach(&mut owner, Inject::None);
    device.0.borrow_mut().wide = true;
    owner.render_checkpoint(&mut device).unwrap();
    assert_eq!(device.0.borrow().writes, 16);
    let full = Case::Batch(Batch::canvas(&ring::tests::OVERLAP).unwrap());
    let tile = Case::Batch(Batch::new(1, &ring::tests::OVERLAP).unwrap());
    for (i, case) in [full, tile, Case::FarFirst, full].into_iter().enumerate() {
        let before = owner.bus.front.clone();
        assert_eq!(
            owner.render_scene(&mut device, case),
            Ok(Some(i as u32 + 1))
        );
        assert_eq!(owner.bus.front, before);
        assert_eq!(owner.bus.read(ACK), 0);
        assert_eq!(owner.bus.read(0x203c), 0);
        let layout = Layout::new(640, 128, 2560, Format::Bgrx).unwrap();
        owner
            .present(layout, &vec![0x78563412; 640 * 128], &[(0, 640); 128])
            .unwrap()
            .unwrap();
    }
    let s = device.0.borrow();
    assert_eq!(s.scenes, 7);
    assert_eq!(s.writes, 16);
    assert_eq!(s.canvas.as_ref().unwrap().colors()[38 + 8 * 64], 0xff1b72ae);
}

#[test]
fn insufficient_canvas_space_preserves_the_tile_path() {
    use crate::graphics::intel_3d::Batch;
    let mut owner = start();
    // Model the post-BCS table with isolated pairs above the owner's slots.
    let mut device = Device::attach(&mut owner, Inject::None);
    device.0.borrow_mut().wide = true;
    owner.bus.fault = Fault::Pairs(100);
    owner.render_checkpoint(&mut device).unwrap();
    assert_eq!(device.0.borrow().writes, 10);
    let full = Case::Batch(Batch::canvas(&ring::tests::OVERLAP).unwrap());
    let before = owner.bus.writes.len();
    assert_eq!(owner.render_scene(&mut device, full), Ok(None));
    assert_eq!(owner.bus.writes.len(), before);
    assert_eq!(
        owner.render_scene(&mut device, Case::NearFirst),
        Ok(Some(1))
    );
    assert!(owner.active);
}

#[test]
fn canvas_late_mapping_rejection_restores_only_owned_slots() {
    for inject in [Inject::Reject, Inject::Foreign] {
        let mut owner = start();
        let mut device = Device::attach(&mut owner, inject);
        device.0.borrow_mut().wide = true;
        let start = owner.bus.writes.len();
        assert!(owner.render_checkpoint(&mut device).is_err());
        let installed: Vec<_> = owner.bus.writes[start..]
            .iter()
            .filter(|&&(r, _)| r >= GTT)
            .collect();
        assert_eq!(installed.len(), 25);
        for (i, &&(reg, _)) in installed[..13].iter().enumerate() {
            let expected = if i == 12 && inject == Inject::Foreign {
                0x91001
            } else {
                ((reg - GTT) / 4) << 3
            };
            assert_eq!(owner.bus.read(reg), expected);
        }
        assert_eq!(owner.bus.read(0x4080), 0);
        assert_eq!(device.0.borrow().scenes, 0);
    }
}

#[test]
fn damage_to_a_remote_target_page_or_outer_guard_blocks_the_doorbell() {
    for offset in [3, 4, 5] {
        let mut owner = start();
        let mut device = Device::attach(&mut owner, Inject::None);
        device.0.borrow_mut().wide = true;
        owner.render_checkpoint(&mut device).unwrap();
        let page = device.0.borrow().bases[3] / PAGE + offset;
        owner.bus.regs.insert(pte(page), 0x81001);
        assert!(owner.render_scene(&mut device, Case::NearFirst).is_err());
        assert_eq!(device.0.borrow().scenes, 3);
        assert_eq!(owner.bus.read(pte(page)), 0x81001);
        assert!(!owner.active);
    }
}
