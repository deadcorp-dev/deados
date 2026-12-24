use crate::{
    ComputeGrid::*, Context, CoverageSource, INVALID_OPERATION, INVALID_VALUE, OUT_OF_MEMORY,
};

const CS: u32 = 0x91b9;
const STORAGE: u32 = 0x90d2;
const INDIRECT: u32 = 0x90ee;
const IN_PLACE: &str = r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
uniform uint mask;
uniform uint unused;
void main(){
    uint i=gl_GlobalInvocationID.x;
    if(i>=277u){return;}
    words[i]=((words[i]^mask)*3u+5u)<<1u;
}";

pub(super) fn program(c: &mut Context, src: &str) -> (u32, u32) {
    let p = &mut c.programs;
    let s = p.create(Some(CS)).unwrap();
    p.source(s, src.into()).unwrap();
    p.compile(s).unwrap();
    assert_eq!(
        p.query(s, true, 0x8b81),
        Ok(1),
        "{:?}",
        core::str::from_utf8(p.text(s, true, false).unwrap())
    );
    let id = p.create(None).unwrap();
    p.attach(id, s, true).unwrap();
    p.link(id).unwrap();
    p.select(id).unwrap();
    (s, id)
}

fn storage(c: &mut Context, n: isize) {
    c.bind_buffer(STORAGE, 1);
    c.buffer_data(STORAGE, n * 4, 0x88e8, |b| {
        for (i, w) in b.chunks_exact_mut(4).enumerate() {
            w.copy_from_slice(&(i as u32).to_le_bytes());
        }
    });
    c.bind_indexed_buffer(STORAGE, 1, 1, None);
    assert_eq!(c.take_error(), 0);
}

fn check(c: &mut Context, n: isize, expected: impl Fn(u32) -> u32) {
    c.get_buffer_sub_data(STORAGE, 0, n * 4, |b| {
        for (i, w) in b.chunks_exact(4).enumerate() {
            assert_eq!(
                u32::from_le_bytes(w.try_into().unwrap()),
                expected(i as u32)
            );
        }
    });
    assert_eq!(c.take_error(), 0);
}

#[test]
fn stale_second_tile_replays_in_place_with_original_inputs() {
    let mut c = Context::new(1, 1);
    let (_, p) = program(&mut c, IN_PLACE);
    let loc = c.programs.location(p, "mask", true).unwrap();
    let mask = 0xff000001;
    assert_eq!(
        c.programs
            .uniform_integer(Some(p), loc, 1, 0x1405, |_| mask),
        Ok(())
    );
    assert_eq!(c.programs.query(p, false, 0x8b86), Ok(1));
    assert_eq!(c.programs.variable(p, 0, true), Ok(("mask", 1, 0x1405)));
    assert_eq!(c.programs.location(p, "unused", true), Ok(-1));
    assert_eq!(
        c.programs
            .read_uniform_uint(p, loc, Some(3), |_, _| panic!()),
        Err(INVALID_OPERATION)
    );
    c.programs
        .read_uniform_uint(p, loc, Some(4), |_, v| assert_eq!(v, mask))
        .unwrap();
    storage(&mut c, 277);
    let mut device = CoverageSource::default().with_words(|base, ops, values, second, out| {
        assert_eq!(&ops[..4], &[[87, 0xff000001], [82, 3], [30, 5], [41, 1]]);
        assert!(second.is_none());
        assert_eq!(values[0], base);
        out.fill(0xdeadbeef);
        Some(17)
    });
    assert_eq!(c.dispatch_compute(Direct([5, 1, 1]), &mut device), None);
    assert!(!device.accepts_words());
    check(&mut c, 277, |i| {
        (i ^ mask).wrapping_mul(3).wrapping_add(5) << 1
    });
}

#[test]
fn invalid_access_and_mapping_do_not_publish_first_tile() {
    let mut c = Context::new(1, 1);
    program(&mut c, IN_PLACE);
    storage(&mut c, 276);
    let mut device = CoverageSource::default().with_words(|_, _, _, _, out| {
        out.fill(42);
        Some(2)
    });
    c.dispatch_compute(Direct([5, 1, 1]), &mut device);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    check(&mut c, 276, |i| i);
    assert!(!c.map_buffer_range(STORAGE, 0, 4, 1).is_null());
    c.dispatch_compute(Direct([1, 1, 1]), &mut device);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert!(c.unmap_buffer(STORAGE));
    check(&mut c, 276, |i| i);
    c.bind_indexed_buffer(STORAGE, 1, 1, Some((4, 4)));
    c.dispatch_compute(Direct([1, 1, 1]), &mut device);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    check(&mut c, 276, |i| i);
}

#[test]
fn invalid_indirect_grids_and_replaced_arguments() {
    let mut c = Context::new(1, 1);
    program(&mut c, IN_PLACE);
    storage(&mut c, 64);
    let mut device = CoverageSource::default();
    c.bind_buffer(INDIRECT, 2);
    c.buffer_data(INDIRECT, 16, 0x88e8, |b| {
        for w in b.chunks_exact_mut(4) {
            w.copy_from_slice(&1u32.to_le_bytes());
        }
    });
    for (offset, err) in [
        (-4, INVALID_VALUE),
        (3, INVALID_VALUE),
        (isize::MAX & !3, INVALID_OPERATION),
        (8, INVALID_OPERATION),
    ] {
        c.dispatch_compute(Indirect(offset), &mut device);
        assert_eq!(c.take_error(), err);
    }
    c.dispatch_compute(Direct([65535; 3]), &mut device);
    assert_eq!(c.take_error(), OUT_OF_MEMORY);
    c.dispatch_compute(Direct([65536, 0, 0]), &mut device);
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.dispatch_compute(Direct([65535, 0, 1]), &mut device);
    check(&mut c, 64, |i| i);
    assert!(!c.map_buffer_range(INDIRECT, 0, 16, 1).is_null());
    c.dispatch_compute(Indirect(4), &mut device);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    assert!(c.unmap_buffer(INDIRECT));
    c.dispatch_compute(Indirect(4), &mut device);
    check(&mut c, 64, |i| (i * 3 + 5) * 2);
    c.buffer_data(INDIRECT, 8, 0x88e8, |_| {});
    c.dispatch_compute(Indirect(0), &mut device);
    assert_eq!(c.take_error(), INVALID_OPERATION);
}

#[test]
fn invalid_shaders_do_not_discard_the_current_executable() {
    let mut c = Context::new(1, 1);
    let (s, p) = program(&mut c, IN_PLACE);
    storage(&mut c, 64);
    for invalid in [
        IN_PLACE.replace("64", "0"),
        IN_PLACE.replace("64", "1024,local_size_y=2"),
        IN_PLACE.replace("buffer", "readonly buffer"),
        IN_PLACE.replace("buffer", "writeonly buffer"),
        IN_PLACE.replace("430", "420"),
        IN_PLACE.replace("binding=1", "binding=16"),
        IN_PLACE.replace("uint i=", "float i="),
        IN_PLACE.replace("uint words[]", "vec4 words[]"),
        IN_PLACE.replace("void main()", "shared uint cache[32]; void main()"),
    ] {
        c.programs.source(s, invalid.into_bytes()).unwrap();
        c.programs.compile(s).unwrap();
        assert_eq!(c.programs.query(s, true, 0x8b81), Ok(0));
        assert!(!c.programs.text(s, true, false).unwrap().is_empty());
    }
    let missing = IN_PLACE.replace("layout(local_size_x=64) in;", "");
    c.programs.source(s, missing.into_bytes()).unwrap();
    c.programs.compile(s).unwrap();
    assert_eq!(c.programs.query(s, true, 0x8b81), Ok(1));
    c.programs.link(p).unwrap();
    assert_eq!(c.programs.query(p, false, 0x8b82), Ok(0));
    assert_eq!(c.programs.work_group_size(p), Err(INVALID_OPERATION));
    assert_eq!(c.programs.select(p), Err(INVALID_OPERATION));
    c.programs.delete(s, true).unwrap();
    c.programs.delete(p, false).unwrap();
    c.dispatch_compute(Direct([1, 1, 1]), &mut CoverageSource::default());
    check(&mut c, 64, |i| (i * 3 + 5) * 2);
    c.programs.select(0).unwrap();
    assert!(!c.programs.exists(p, false));
    assert!(!c.programs.exists(s, true));
}

#[test]
fn paired_inputs_and_holes_use_only_completed_device_lanes() {
    let mut c = Context::new(1, 1);
    program(
        &mut c,
        r"#version 430
layout(local_size_x=8) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    if((i&1u)==1u) return;
    words[i]=(words[i]+words[i+1u])*7u;
}",
    );
    storage(&mut c, 264);
    let mut device = CoverageSource::default().with_words(|base, ops, values, second, out| {
        let rhs = second.unwrap();
        assert_eq!(&ops[..2], &[[512 | 30, 0], [82, 7]]);
        for j in 0..if base == 0 { 128 } else { 4 } {
            assert_eq!(values[j], base + 2 * j as u32);
            assert_eq!(rhs[j], values[j] + 1);
            // Distinguish the returned data from software re-evaluation.
            out[j] = rhs[j] + 400;
        }
        Some(base + 1)
    });
    assert_eq!(
        c.dispatch_compute(Direct([33, 1, 1]), &mut device),
        Some(false)
    );
    check(&mut c, 264, |i| if i & 1 == 0 { i + 401 } else { i });
}
