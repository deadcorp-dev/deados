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
fn dense_grid_keeps_source_and_replays_both_dimensions_after_loss() {
    use core::sync::atomic::{AtomicU32, Ordering};
    use deados_abi::graphics as op;
    static SEQUENCE: AtomicU32 = AtomicU32::new(0);
    let mut device = CoverageSource::default()
        .with_words(|_, _, _, _, _| panic!("unexpected tile"))
        .with_stream(|a| match (SEQUENCE.fetch_add(1, Ordering::Relaxed), a) {
            (0, [op::STREAM_RUN, 0, 65536, ..]) => Some(1),
            (1, [op::STREAM_RUN, 1, 65536, 0, 0, ..]) => Some(2),
            (2, [op::STREAM_READ, 2, 65536, ..]) => None,
            (3, [op::STREAM_RELEASE, 2]) => Some(0),
            (4, [op::STREAM_READ, 1, 65536, ..]) => None,
            (5, [op::STREAM_RELEASE, 1]) => Some(0),
            _ => panic!("unexpected command {a:?}"),
        });
    let mut c = Context::new(1, 1);
    program(
        &mut c,
        r"#version 430
layout(local_size_x=8,local_size_y=8) in;
layout(std430,binding=2) readonly buffer InputWords { uint source[]; };
layout(std430,binding=3) buffer Packed { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x+256u*gl_GlobalInvocationID.y;
    words[i]=(source[i]+1u)^i;
}",
    );
    storage(&mut c, 65536);
    for id in 2..=3 {
        c.bind_buffer(STORAGE, id);
        c.buffer_data(STORAGE, 65536 * 4, 0x88e8, |b| b.fill(0));
        c.bind_indexed_buffer(STORAGE, 2, id - 1, None);
        c.bind_indexed_buffer(STORAGE, 3, id, None);
        assert_eq!(c.dispatch_compute(Direct([32, 32, 1]), &mut device), None);
        assert_eq!(c.take_error(), 0);
    }
    assert_eq!(SEQUENCE.load(Ordering::Relaxed), 2);
    check(&mut c, 65536, |i| (((i + 1) ^ i) + 1) ^ i);
    c.bind_buffer(STORAGE, 2);
    check(&mut c, 65536, |i| (i + 1) ^ i);
    assert_eq!(SEQUENCE.load(Ordering::Relaxed), 6);
}

#[test]
fn unsigned_extrema_match_software_and_replay_across_the_sign_bit() {
    use deados_abi::graphics as op;
    for stream in [false, true] {
        let mut c = Context::new(1, 1);
        program(
            &mut c,
            r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    words[i]=min(max(words[i]+0x7ffffc00u,0x7ffffe00u),0x80000200u);
}",
        );
        storage(&mut c, 2048);
        let mut device = CoverageSource::default();
        if stream {
            device = device
                .with_words(|_, _, _, _, _| panic!("unexpected tile"))
                .with_stream(|a| match a {
                    [op::STREAM_RUN, 0, 2048, ..] => Some(1),
                    [op::STREAM_READ, 1, 2048, ..] => None,
                    [op::STREAM_RELEASE, 1] => Some(0),
                    _ => panic!("unexpected command {a:?}"),
                });
        }
        assert_eq!(c.dispatch_compute(Direct([32, 1, 1]), &mut device), None);
        check(&mut c, 2048, |i| {
            (i + 0x7ffffc00).clamp(0x7ffffe00, 0x80000200)
        });
    }
}

#[test]
fn guarded_subrange_uses_local_lane_numbers_and_preserves_neighbors_on_loss() {
    use core::sync::atomic::{AtomicU32, Ordering};
    use deados_abi::graphics as op;
    static SEQUENCE: AtomicU32 = AtomicU32::new(0);
    let mut device = CoverageSource::default()
        .with_words(|_, _, _, _, _| panic!("unexpected tile"))
        .with_stream(|a| match (SEQUENCE.fetch_add(1, Ordering::Relaxed), a) {
            (0, [op::STREAM_RUN, 0, 512, ..]) => Some(1),
            (1, [op::STREAM_RUN, 1, 512, 0, 0, _, _, 67, 277]) => Some(2),
            (2, [op::STREAM_RELEASE, 1]) | (4, [op::STREAM_RELEASE, 2]) => Some(0),
            (3, [op::STREAM_READ, 2, 512, ..]) => None,
            // Preserve a preceding assertion failure during unwinding.
            (_, [op::STREAM_RELEASE, _]) => {
                SEQUENCE.store(100, Ordering::Relaxed);
                None
            }
            _ => panic!("unexpected command {a:?}"),
        });
    let mut c = Context::new(1, 1);
    storage(&mut c, 512);
    program(
        &mut c,
        r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    words[i]=words[i]+3u;
}",
    );
    c.dispatch_compute(Direct([8, 1, 1]), &mut device);
    c.bind_indexed_buffer(STORAGE, 1, 1, Some((256, 280 * 4)));
    program(
        &mut c,
        r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    if (276u<i) return;
    words[i+3u]=(words[i+3u]-101u)*i;
}",
    );
    c.dispatch_compute(Direct([5, 1, 1]), &mut device);
    assert_eq!(c.take_error(), 0);
    check(&mut c, 512, |i| {
        if (67..344).contains(&i) {
            (i + 3).wrapping_sub(101).wrapping_mul(i - 67)
        } else {
            i + 3
        }
    });
    assert_eq!(SEQUENCE.load(Ordering::Relaxed), 5);
}

#[test]
fn unary_words_keep_precedence_and_replay_with_the_original_uniforms() {
    use deados_abi::graphics as op;
    let mut device = CoverageSource::default()
        .with_words(|_, _, _, _, _| panic!("unexpected tile"))
        .with_word_prefix(true)
        .with_stream(|a| match a {
            [op::STREAM_RUN, 0, 512, ..] => Some(1),
            [op::STREAM_RUN, 1, 512, 0, 0, ..] => Some(2),
            [op::STREAM_RELEASE, 1 | 2] => Some(0),
            [op::STREAM_READ, 2, 512, ..] => None,
            _ => panic!("unexpected command {a:?}"),
        });
    let mut c = Context::new(1, 1);
    let (_, p) = program(
        &mut c,
        r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
uniform uint m;
void main(){
    uint i=gl_GlobalInvocationID.x;
    uint factor=gl_NumWorkGroups.x+gl_WorkGroupSize.x;
    words[i]=factor * ~-words[i] + (~m ^ 2147483648u);
}",
    );
    let loc = c.programs.location(p, "m", true).unwrap();
    for target in [&mut device, &mut CoverageSource::default()] {
        storage(&mut c, 512);
        for m in [0x80000000, 0x7ffffffe] {
            c.programs
                .uniform_integer(Some(p), loc, 1, 0x1405, |_| m)
                .unwrap();
            c.dispatch_compute(Direct([8, 1, 1]), target);
            assert_eq!(c.take_error(), 0);
        }
        let apply = |x: u32, m: u32| {
            (!x.wrapping_neg())
                .wrapping_mul(72)
                .wrapping_add(!m ^ 0x80000000)
        };
        check(&mut c, 512, |x| apply(apply(x, 0x80000000), 0x7ffffffe));
    }
}

#[test]
fn masked_uniform_bounds_are_checked_again_for_every_grid() {
    use deados_abi::graphics as op;
    let mut device = CoverageSource::default()
        .with_words(|_, _, _, _, _| panic!("unexpected tile"))
        .with_stream(|a| match a {
            [op::STREAM_RUN, 0, 512, ..] => Some(1),
            [op::STREAM_RUN, 1, 512, 0, 0, _, _, 0, 277] => Some(2),
            [op::STREAM_READ, 2, 512, ..] => None,
            [op::STREAM_RELEASE, 1 | 2] => Some(0),
            _ => panic!("unexpected command {a:?}"),
        });
    let mut c = Context::new(1, 1);
    storage(&mut c, 512);
    let (_, p) = program(
        &mut c,
        r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
uniform uint limit;
void main(){
    uint i=gl_GlobalInvocationID.x;
    if (i >= (limit & 1023u)) return;
    words[i]=words[i]+1u;
}",
    );
    let loc = c.programs.location(p, "limit", true).unwrap();
    for bound in [512, 277] {
        c.programs
            .uniform_integer(Some(p), loc, 1, 0x1405, |_| 0xfffffc00 | bound)
            .unwrap();
        c.dispatch_compute(Direct([8, 1, 1]), &mut device);
        assert_eq!(c.take_error(), 0);
    }
    check(&mut c, 512, |x| x + 1 + u32::from(x < 277));
}

#[test]
fn dispatch_constants_on_either_side_do_not_displace_a_second_load() {
    use deados_abi::graphics as op;
    let mut c = Context::new(1, 1);
    storage(&mut c, 512);
    program(
        &mut c,
        r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    uint m=(1u<<gl_NumWorkGroups.x)-1u;
    words[i]=(m ^ words[i]) + (m & (words[i]+3u));
}",
    );
    let mut device = CoverageSource::default()
        .with_words(|_, _, _, _, _| panic!("unexpected tile"))
        .with_word_prefix(true)
        .with_stream(|a| match a {
            [op::STREAM_RUN, 0, 512, _, _, _, _, 0, 1, 0, 0] => Some(1),
            [op::STREAM_READ, 1, 512, ..] => None,
            [op::STREAM_RELEASE, 1] => Some(0),
            _ => panic!("unexpected command {a:?}"),
        });
    c.dispatch_compute(Direct([8, 1, 1]), &mut device);
    assert_eq!(c.take_error(), 0);
    check(&mut c, 512, |i| (255 ^ i) + (255 & (i + 3)));
}

#[test]
fn conditional_values_fold_dispatch_constants_without_discarding_the_condition() {
    use core::sync::atomic::{AtomicU32, Ordering};
    use deados_abi::graphics as op;
    static SEQUENCE: AtomicU32 = AtomicU32::new(0);
    let mut device = CoverageSource::default()
        .with_words(|_, _, _, _, _| panic!("unexpected tile"))
        .with_word_prefix(true)
        .with_stream(|a| match (SEQUENCE.fetch_add(1, Ordering::Relaxed), a) {
            (0, [op::STREAM_RUN, 0, 512, _, _, _, _, 0, 1, 0, 0]) => Some(1),
            (1, [op::STREAM_READ, 1, 512, ..]) => None,
            (2, [op::STREAM_RELEASE, 1]) => Some(0),
            _ => panic!("unexpected command {a:?}"),
        });
    let mut c = Context::new(1, 1);
    let (_, p) = program(
        &mut c,
        r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
uniform uint yes;
void main(){
    uint i=gl_GlobalInvocationID.x;
    uint mask=(words[i] >= (words[i]*0u+256u)) ? yes : (17u+gl_NumWorkGroups.x);
    words[i]=mask ^ 0x80000000u;
}",
    );
    let loc = c.programs.location(p, "yes", true).unwrap();
    c.programs
        .uniform_integer(Some(p), loc, 1, 0x1405, |_| 0xff00ff00)
        .unwrap();
    for target in [&mut device, &mut CoverageSource::default()] {
        storage(&mut c, 512);
        c.dispatch_compute(Direct([8, 1, 1]), target);
        assert_eq!(c.take_error(), 0);
        check(
            &mut c,
            512,
            |x| if x >= 256 { 0x7f00ff00 } else { 0x80000019 },
        );
    }
    assert_eq!(SEQUENCE.load(Ordering::Relaxed), 3);
}

#[test]
fn conditional_input_uses_one_paired_submission_in_both_directions() {
    use core::sync::atomic::{AtomicU32, Ordering};
    use deados_abi::graphics as op;
    static SEQUENCE: AtomicU32 = AtomicU32::new(0);
    let mut device = CoverageSource::default()
        .with_words(|_, _, _, _, _| panic!("unexpected tile"))
        .with_word_prefix(true)
        .with_stream(
            |a| match (SEQUENCE.fetch_add(1, Ordering::Relaxed) % 3, a) {
                (0, [op::STREAM_RUN, 0, 512, _, _, _, _, 0, 1, 0, 0]) => Some(1),
                (1, [op::STREAM_READ, 1, 512, ..]) => None,
                (2, [op::STREAM_RELEASE, 1]) => Some(0),
                _ => panic!("unexpected command {a:?}"),
            },
        );
    for (n, test) in ["x<256u ? 0x80000007u : y", "x>=256u ? y : 0x80000007u"]
        .into_iter()
        .enumerate()
    {
        let mut c = Context::new(1, 1);
        let source = r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    uint x=words[i];
    uint y=words[i]+17u;
    words[i]=SELECT;
}";
        program(&mut c, &source.replace("SELECT", test));
        storage(&mut c, 512);
        c.dispatch_compute(Direct([8, 1, 1]), &mut device);
        assert_eq!(c.take_error(), 0);
        check(&mut c, 512, |x| if x < 256 { 0x80000007 } else { x + 17 });
        assert_eq!(SEQUENCE.load(Ordering::Relaxed), 3 * (n as u32 + 1));
    }
}

#[test]
fn selection_binds_after_shifts_and_rejects_conditional_buffer_reads() {
    let mut c = Context::new(1, 1);
    let source = r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    words[i]=i>>1u < 4u ? 7u : i==8u ? 11u : 15u;
}";
    let (shader, _) = program(&mut c, source);
    storage(&mut c, 64);
    c.dispatch_compute(Direct([1, 1, 1]), &mut CoverageSource::default());
    check(&mut c, 64, |i| {
        if i < 8 {
            7
        } else if i == 8 {
            11
        } else {
            15
        }
    });
    for invalid in [
        "i ? 7u : 8u",
        "i<3u ? 7u : 1.0",
        "i==0u ? words[99u] : 7u",
        "i!=0u ? 7u : words[i]",
        "i&1u==1u ? 1u : 0u",
        "i<1u",
        "i>0u ? 7u",
    ] {
        let text = source.replace("i>>1u < 4u ? 7u : i==8u ? 11u : 15u", invalid);
        c.programs.source(shader, text.into_bytes()).unwrap();
        c.programs.compile(shader).unwrap();
        assert_eq!(c.programs.query(shader, true, 0x8b81), Ok(0), "{invalid}");
    }
}

#[test]
fn scalar_comparisons_convert_masks_to_one_and_recover_after_loss() {
    use deados_abi::graphics as op;
    for (test, expected) in [
        ("<", [1, 0, 0]),
        ("<=", [1, 1, 0]),
        ("==", [0, 1, 0]),
        ("!=", [1, 0, 1]),
        (">=", [0, 1, 1]),
        (">", [0, 0, 1]),
    ] {
        let mut c = Context::new(1, 1);
        storage(&mut c, 512);
        let source = alloc::format!(
            r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data {{ uint words[]; }};
void main() {{
    uint i=gl_GlobalInvocationID.x;
    words[i]=uint((words[i]^2147483648u) {test} (words[i]*0u+2147483904u))*7u;
}}"
        );
        program(&mut c, &source);
        let mut device = CoverageSource::default()
            .with_words(|_, _, _, _, _| panic!("unexpected comparison tile"))
            .with_word_prefix(true)
            .with_stream(|a| match a {
                [op::STREAM_RUN, 0, 512, _, _, _, _, 0, 1, 0, 0] => Some(1),
                [op::STREAM_READ, 1, 512, ..] => None,
                [op::STREAM_RELEASE, 1] => Some(0),
                _ => panic!("unexpected command {a:?}"),
            });
        c.dispatch_compute(Direct([8, 1, 1]), &mut device);
        assert_eq!(c.take_error(), 0);
        check(&mut c, 512, |i| {
            7 * expected[usize::from(i >= 256) + usize::from(i > 256)]
        });
        storage(&mut c, 512);
        c.dispatch_compute(Direct([8, 1, 1]), &mut CoverageSource::default());
        assert_eq!(c.take_error(), 0);
        check(&mut c, 512, |i| {
            7 * expected[usize::from(i >= 256) + usize::from(i > 256)]
        });
    }
}

#[test]
fn subtraction_keeps_both_chains_resident_and_replays_after_loss() {
    use core::sync::atomic::{AtomicU32, Ordering};
    use deados_abi::graphics as op;
    static SEQUENCE: AtomicU32 = AtomicU32::new(0);
    let mut device = CoverageSource::default()
        .with_words(|_, _, _, _, _| panic!("unexpected tile"))
        .with_word_prefix(true)
        .with_stream(|a| match (SEQUENCE.fetch_add(1, Ordering::Relaxed), a) {
            (0, [op::STREAM_RUN, 0, 512, _, _, _, _, 0, 1, 0, 0]) => Some(1),
            (1, [op::STREAM_RUN, 1, 512, 0, 0, _, _, 0, 1, 0]) => Some(2),
            (2, [op::STREAM_RELEASE, 1]) => Some(0),
            (3, [op::STREAM_READ, 2, 512, ..]) => None,
            (4, [op::STREAM_RELEASE, 2]) => Some(0),
            _ => panic!("unexpected command {a:?}"),
        });
    let mut c = Context::new(1, 1);
    storage(&mut c, 512);
    program(
        &mut c,
        r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    words[i]=((words[i]+17u)-(words[i]*3u))^2147483648u;
}",
    );
    for _ in 0..2 {
        c.dispatch_compute(Direct([8, 1, 1]), &mut device);
        assert_eq!(c.take_error(), 0);
    }
    let apply = |v: u32| v.wrapping_add(17).wrapping_sub(v.wrapping_mul(3)) ^ 0x80000000;
    check(&mut c, 512, |i| apply(apply(i)));
    assert_eq!(SEQUENCE.load(Ordering::Relaxed), 5);
}

#[test]
fn paired_transform_can_replace_a_repeated_input_without_materializing_it() {
    use deados_abi::graphics as op;
    let mut device = CoverageSource::default()
        .with_words(|_, _, _, _, _| panic!("unexpected tile"))
        .with_word_prefix(true)
        .with_stream(|a| match a {
            [op::STREAM_RUN, 0, 512, ..] => Some(1),
            [op::STREAM_RUN, 1, 512, 0, 0, _, _, 0, 1, 0] => Some(2),
            [op::STREAM_RELEASE, 1 | 2] => Some(0),
            [op::STREAM_READ, 2, 512, ..] => None,
            _ => panic!("unexpected command {a:?}"),
        });
    let mut c = Context::new(1, 1);
    storage(&mut c, 512);
    program(
        &mut c,
        r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    words[i]=words[i]+3u;
}",
    );
    c.dispatch_compute(Direct([8, 1, 1]), &mut device);
    program(
        &mut c,
        r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    words[i]=(words[i]+17u)^(words[i]*3u);
}",
    );
    c.dispatch_compute(Direct([8, 1, 1]), &mut device);
    assert_eq!(c.take_error(), 0);
    check(&mut c, 512, |i| (i + 20) ^ ((i + 3) * 3));
}

#[test]
fn paired_partial_write_replays_the_old_edges_and_both_aliases() {
    use deados_abi::graphics as op;
    let mut device = CoverageSource::default()
        .with_words(|_, _, _, _, _| panic!("unexpected tile"))
        .with_word_prefix(true)
        .with_stream(|a| match a {
            [op::STREAM_RUN, 0, 512, ..] => Some(1),
            [op::STREAM_COPY, 1, 0, 512, 13, 448, 1, 13, _, _, 1, 13] => Some(2),
            [op::STREAM_RELEASE, 1 | 2] => Some(0),
            [op::STREAM_READ, 2, 512, ..] => None,
            _ => panic!("unexpected command {a:?}"),
        });
    let mut c = Context::new(1, 1);
    storage(&mut c, 512);
    program(
        &mut c,
        r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    words[i]=words[i]+3u;
}",
    );
    c.dispatch_compute(Direct([8, 1, 1]), &mut device);
    program(
        &mut c,
        r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    words[i+13u]=(words[i+13u]+17u)^(words[i+13u]*3u);
}",
    );
    c.dispatch_compute(Direct([7, 1, 1]), &mut device);
    assert_eq!(c.take_error(), 0);
    check(&mut c, 512, |i| {
        if (13..461).contains(&i) {
            (i + 20) ^ ((i + 3) * 3)
        } else {
            i + 3
        }
    });
}

#[test]
fn disjoint_transform_uses_one_new_generation_and_replays_its_donor() {
    use deados_abi::graphics as op;
    let mut device = CoverageSource::default()
        .with_words(|_, _, _, _, _| panic!("unexpected tile"))
        .with_stream(|a| match a {
            [op::STREAM_RUN, 0, 512, ..] => Some(1),
            [op::STREAM_COPY, 1, 0, 512, 291, 192, 1, 17, _, _] => Some(2),
            [op::STREAM_RELEASE, 1 | 2] => Some(0),
            [op::STREAM_READ, 2, 512, ..] => None,
            _ => panic!("unexpected command {a:?}"),
        });
    let mut c = Context::new(1, 1);
    storage(&mut c, 512);
    program(
        &mut c,
        r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    words[i]=words[i]+3u;
}",
    );
    c.dispatch_compute(Direct([8, 1, 1]), &mut device);
    program(
        &mut c,
        r"#version 430
layout(local_size_x=64) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    words[i+291u]=words[i+17u]^i;
}",
    );
    c.dispatch_compute(Direct([3, 1, 1]), &mut device);
    assert_eq!(c.take_error(), 0);
    check(&mut c, 512, |i| {
        if (291..483).contains(&i) {
            (i - 291 + 20) ^ (i - 291)
        } else {
            i + 3
        }
    });
}

#[test]
fn transposed_store_is_not_a_linear_stream() {
    let mut c = Context::new(1, 1);
    program(
        &mut c,
        r"#version 430
layout(local_size_x=4,local_size_y=2) in;
layout(std430,binding=1) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x+4u*gl_GlobalInvocationID.y;
    words[gl_GlobalInvocationID.y+2u*gl_GlobalInvocationID.x]=words[i]+1u;
}",
    );
    storage(&mut c, 8);
    let mut device = CoverageSource::default()
        .with_words(|_, _, _, _, _| None)
        .with_stream(|_| panic!("transposed store submitted"));
    c.dispatch_compute(Direct([1, 1, 1]), &mut device);
    check(&mut c, 8, |i| 1 + i / 2 + 4 * (i % 2));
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
        IN_PLACE.replace("words[i]^mask", "~1.0"),
        IN_PLACE.replace("words[i]^mask", "--words[i]"),
        IN_PLACE.replace("words[i]^mask", "~~~~~~~~~~~~~~~~~~~~~~~~~~words[i]"),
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
fn variable_shifts_fuse_the_count_expression_and_replay_a_failed_tile() {
    let mut c = Context::new(1, 1);
    program(
        &mut c,
        r"#version 430
layout(local_size_x=8) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    words[i]=(words[i]<<(words[i]&31u))>>3u;
}",
    );
    storage(&mut c, 264);
    let mut device = CoverageSource::default()
        .with_words(|base, ops, values, second, out| {
            assert_eq!(
                &ops[..4],
                &[
                    [deados_abi::WORD_WRITE_SECOND | 1, 31],
                    [41 | 512, 0],
                    [85, 3],
                    [0, 0]
                ]
            );
            assert_eq!(second, Some(values));
            out.fill(u32::MAX);
            (base == 0).then_some(1)
        })
        .with_word_prefix(true);
    assert_eq!(c.dispatch_compute(Direct([33, 1, 1]), &mut device), None);
    assert_eq!(device.fused_tiles(), 1);
    check(&mut c, 264, |i| (i << (i & 31)) >> 3);
}

#[test]
fn fused_second_input_preserves_holes_and_replays_the_whole_failed_grid() {
    use deados_abi::WORD_WRITE_SECOND;
    let mut c = Context::new(1, 1);
    program(
        &mut c,
        r"#version 430
layout(local_size_x=8) in;
layout(binding=1,std430) buffer Data { uint words[]; };
void main() {
    uint i=gl_GlobalInvocationID.x;
    if((i&1u)==1u) return;
    words[i]=(words[i]*7u)^((words[i+1u]+3u)*17u);
}",
    );
    for fallback in [false, true] {
        storage(&mut c, 264);
        let mut device = CoverageSource::default()
            .with_words(|base, ops, values, second, out| {
                assert_eq!(
                    &ops[..4],
                    &[
                        [WORD_WRITE_SECOND | 30, 3],
                        [WORD_WRITE_SECOND | 82, 17],
                        [82, 7],
                        [512 | 87, 0],
                    ]
                );
                let b = second.unwrap();
                let n = if base == 0 { 128 } else { 4 };
                for i in 0..n {
                    assert_eq!(values[i], base + 2 * i as u32);
                    assert_eq!(b[i], values[i] + 1);
                    out[i] = b[i] + 99;
                }
                assert!(b[n..].iter().all(|&v| v == 0));
                Some(base + 1)
            })
            .with_word_prefix(true);
        if fallback {
            device = device.with_words(|_, _, _, _, out| {
                out.fill(0xdeadbeef);
                Some(1)
            });
        }
        let result = c.dispatch_compute(Direct([33, 1, 1]), &mut device);
        assert_eq!(result, (!fallback).then_some(false));
        assert_eq!(device.fused_tiles(), if fallback { 1 } else { 2 });
        check(&mut c, 264, |i| {
            if i & 1 != 0 {
                i
            } else if fallback {
                (i * 7) ^ ((i + 4) * 17)
            } else {
                i + 100
            }
        });
    }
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

#[test]
fn conditional_compute_validates_arguments_but_skips_both_kinds_of_dispatch() {
    use crate::Command::*;
    let (mut c, mut s) = super::target();
    let mut device = CoverageSource::default();
    program(&mut c, IN_PLACE);
    storage(&mut c, 64);
    c.begin_query(0x8914, 1);
    c.end_query(0x8914);
    c.submit(&mut s, BeginConditionalRender(1, 0x8e13));
    c.dispatch_compute(Indirect(0), &mut device);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.dispatch_compute(Direct([65536, 1, 1]), &mut device);
    assert_eq!(c.take_error(), INVALID_VALUE);
    c.bind_buffer(INDIRECT, 2);
    c.buffer_data(INDIRECT, 12, 0x88e8, |b| {
        for w in b.chunks_exact_mut(4) {
            w.copy_from_slice(&1u32.to_le_bytes());
        }
    });
    c.dispatch_compute(Indirect(4), &mut device);
    assert_eq!(c.take_error(), INVALID_OPERATION);
    c.dispatch_compute(Indirect(0), &mut device);
    c.dispatch_compute(Direct([1, 1, 1]), &mut device);
    check(&mut c, 64, |i| i);
    c.submit(&mut s, EndConditionalRender);
    c.dispatch_compute(Indirect(0), &mut device);
    check(&mut c, 64, |i| (i * 3 + 5) * 2);
}
