use super::super::{DEPTH_STENCIL, FAR, GREEN, Mismatch, NEAR, RED, verify};
use super::*;
const BASES: [u32; 5] = [
    0x1000_0000,
    0x1000_2000,
    0x1000_4000,
    0x1000_6000,
    0x1000_8000,
];
const FIRST: u64 = 0x12_ffff_b000;

#[test]
fn persistent_inputs_survive_replay_and_upload_only_changed_lines() {
    use super::super::Batch;
    let tri = [[0, 0], [64 * 256, 0], [0, 64 * 256]];
    let uv = [[16384, 0, 8192], [0, 16384, 8192], [0; 3]];
    let mut texels = [0xff112233; 256];
    let mut plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut stage: Canvas = blank_target();
    let mut resident = [u32::MAX; WORDS];
    for (i, expected) in [16 * 4096, 14 * 4096, 14 * 4096 + 64, 15 * 4096]
        .into_iter()
        .enumerate()
    {
        if i == 2 {
            texels[255] ^= 0x1234;
        }
        let case = Case::Batch(Batch::rgba(&tri, &uv, &texels, false).unwrap());
        plan.advance(FIRST).unwrap();
        let (used, upload) = plan.stage_upload(&mut stage, case, i == 0, i != 3).unwrap();
        let mut bytes = 0;
        upload.ranges(|offset, len| {
            assert!(offset + len <= size_of::<Canvas>());
            assert_eq!((offset | len) & 63, 0);
            assert!(i == 0 || offset >= 4096);
            let start = offset.max(STATE);
            let end = (offset + len).min(OUTPUT_OFFSET);
            if start < end {
                let words = (start - STATE) / 4..(end - STATE) / 4;
                resident[words.clone()].copy_from_slice(&stage.state[words]);
            }
            bytes += len;
        });
        assert_eq!(bytes, expected);
        assert_eq!(stage.state, resident);
        stage.state = resident;
        plan.replay(&mut stage, used).unwrap();
        plan.check(&stage, case).unwrap();
    }
}

#[test]
fn canvas_retires_then_reuses_the_ring() {
    let mut image: Canvas = blank_target();
    rehearse_canvas(&mut image, FIRST).unwrap();
    // The second draw must clear the first triangle and retain the other.
    assert_eq!(image.color[5 + 6 * 64], CLEAR);
    assert_eq!(image.color[58 + 57 * 64], 0xff34_5678);
}

#[test]
fn affine_pixels_match_float_arithmetic_and_reject_bad_programs() {
    use super::super::Batch;
    let points = [[0, 0], [128 * 256, 0], [0, 128 * 256]];
    let mut planes = [[1024, 0, 512], [0, 1024, 512], [-512, -512, 65536]];
    let plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    for coeff in [
        planes,
        [[65536, 0, -65536], [0, -65536, 65536], [513, 111, 32768]],
        [[-1, 1, 1 << 22], [1, 0, -(1 << 22)], [0, 0, 32768]],
    ] {
        let case = Case::Batch(Batch::shade(&points, &coeff).unwrap());
        let n = plan.stage(&mut image, case).unwrap();
        plan.replay(&mut image, n).unwrap();
        plan.check(&image, case).unwrap();
        for (i, pixel) in image.colors().iter().enumerate() {
            let [r, g, b] = coeff.map(|[dx, dy, bias]| {
                let v = (dx as f32 * (i % 64) as f32 + dy as f32 * (i / 64) as f32 + bias as f32)
                    / 65536.;
                (v.clamp(0., 1.) * 255.).round_ties_even() as u8
            });
            assert_eq!(*pixel, u32::from_be_bytes([0, r, g, b]));
        }
        image.color[129] ^= 1;
        assert_eq!(plan.check_device(&image, case), Err(Error::Readback));
        for (index, value) in [
            (3, 0),
            (6, 0),
            (19, 0x7fc00000),
            (23, 0x40000000),
            (31, 0x3f800001),
            (45, 0),
            (67, ONE),
            (71, 0),
        ] {
            plan.stage(&mut image, case).unwrap();
            let at = image.state.iter().position(|&v| v == 0x00800040).unwrap();
            image.state[at + index] = value;
            assert_eq!(plan.replay(&mut image, n), Err(Error::Shader));
        }
    }
    for i in 0..3 {
        for v in [i32::MIN, i32::MAX, -(1 << 22) - 1, (1 << 22) + 1] {
            planes[1][i] = v;
            assert!(Batch::shade(&points, &planes).is_none());
        }
        planes[1][i] = 0;
    }
}

#[test]
fn texture_sampler_checks_descriptor_address_cache_and_rgb() {
    use super::super::Batch;
    let points = [[0, 0], [128 * 256, 0], [0, 128 * 256]];
    let mut uv = [[16384, 0, 8192], [0, -16384, 16 * 65536 - 8192], [0; 3]];
    let mut texels = core::array::from_fn(|i| 0xff00_0000 | (i as u32 * 0x010101));
    let plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    for _ in 0..2 {
        let case = Case::Batch(Batch::texture(&points, &uv, &texels, false).unwrap());
        let n = plan.stage(&mut image, case).unwrap();
        plan.replay(&mut image, n).unwrap();
        plan.check(&image, case).unwrap();
        // 1/4 texel per pixel and 1/8 texel center offset on a 16x16 view.
        assert_eq!(image.state[(0x580 + 64 + 12) / 4], (1f32 / 64.).to_bits());
        assert_eq!(image.state[(0x580 + 64 + 60) / 4], (1f32 / 128.).to_bits());
        assert_eq!(image.state[0x74c / 4] & 1, 0);
        for (i, &word) in image.colors().iter().enumerate() {
            assert_eq!(word, texels[(i % 64) / 4 + (15 - i / 256) * 16] & 0xffffff);
        }
        for word in [
            0x44, 0x740, 0x744, 0x74c, 0x780, 0x784, 0x788, 0x78c, 0x640, 0x64c, 0x654,
        ] {
            plan.stage(&mut image, case).unwrap();
            image.state[word / 4] ^= 1;
            assert!(plan.replay(&mut image, n).is_err(), "word {word:x}");
        }
        plan.stage(&mut image, case).unwrap();
        let i = image.batch.iter().position(|v| *v == 0x0010_1c15).unwrap();
        image.batch[i] ^= 1 << 10;
        assert_eq!(plan.replay(&mut image, n), Err(Error::State));
        plan.stage(&mut image, case).unwrap();
        image.state[0x800 / 4 + 255] ^= 0x40;
        plan.replay(&mut image, n).unwrap();
        assert_eq!(plan.check_device(&image, case), Err(Error::Readback));
        texels.reverse();
    }
    texels[197] = 0;
    assert!(Batch::texture(&points, &uv, &texels, false).is_none());
    texels[197] = 0xff000000;
    uv[2][1] = 1;
    assert!(Batch::texture(&points, &uv, &texels, false).is_none());
}

#[test]
fn bilinear_sampling_checks_clamped_edges_taps_and_precision() {
    use super::super::Batch;
    let points = [[0, 0], [128 * 256, 0], [0, 128 * 256]];
    let mut uv = [[16384, 0, 8192], [0, -16384, 16 * 65536 - 8192], [0; 3]];
    let texels = core::array::from_fn(|i| {
        let (x, y) = (i as u32 % 16, i as u32 / 16);
        0xff000000 | (x * 16 << 16) | (y * 16 << 8) | (x * y)
    });
    let plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    let case = Case::Batch(Batch::texture(&points, &uv, &texels, true).unwrap());
    let n = plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, n).unwrap();
    plan.check_device(&image, case).unwrap();
    for (i, &word) in image.colors().iter().enumerate() {
        let r = (i as i32 % 64 * 4 - 6).clamp(0, 240) as u32;
        let g = (246 - i as i32 / 64 * 4).clamp(0, 240) as u32;
        assert_eq!(word, (r << 16) | (g << 8) | ((r * g + 128) >> 8));
    }
    for (at, bit) in [(0x740, 14), (0x740, 17), (0x74c, 16)] {
        plan.stage(&mut image, case).unwrap();
        image.state[at / 4] ^= 1 << bit;
        assert_eq!(plan.replay(&mut image, n), Err(Error::State));
    }
    plan.stage(&mut image, case).unwrap();
    image.state[0x740 / 4] = 1 << 28;
    image.state[0x74c / 4] = 0;
    plan.replay(&mut image, n).unwrap();
    assert_eq!(plan.check_device(&image, case), Err(Error::Readback));
    uv[1][2] += 1;
    assert!(Batch::texture(&points, &uv, &texels, true).is_none());
    assert!(Batch::texture(&points, &uv, &texels, false).is_some());
}

#[test]
fn rgba_sampler_keeps_coverage_separate_even_at_clear_color() {
    use super::super::{Batch, CLEAR};
    let tri = [[0, 0], [64 * 256, 0], [0, 64 * 256]];
    let uv = [[16384, 0, 8192], [0, 16384, 8192], [0; 3]];
    let mut texels = core::array::from_fn(|i| ((i as u32) << 24) | 0x112233);
    texels[1] = CLEAR;
    let plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    let mut out = [255; 16900];
    for linear in [false, true] {
        let batch = Batch::rgba(&tri, &uv, &texels, linear).unwrap();
        let case = Case::Batch(batch);
        let n = plan.stage(&mut image, case).unwrap();
        plan.replay(&mut image, n).unwrap();
        plan.check(&image, case).unwrap();
        assert!(batch.copy_rgba(image.colors(), &mut out).is_none());
        let bytes = &mut out[..16896];
        batch.copy_rgba(image.colors(), bytes).unwrap();
        assert_eq!(&bytes[..4], &[51, 34, 17, 0]);
        for y in 0..64 {
            for x in 0..64 {
                let i = y * 64 + x;
                assert_eq!(bytes[16384 + i / 8] >> (i % 8) & 1, u8::from(x + y < 63));
            }
        }
        assert_eq!(bytes[4 * 4 + 3], if linear { 159 } else { 255 });
        image.state[(0x580 + 256 + 8) / 4] ^= 64;
        assert_eq!(plan.replay(&mut image, n), Err(Error::Shader));
        plan.stage(&mut image, case).unwrap();
        plan.replay(&mut image, n).unwrap();
        image.color[4] ^= 1 << 24;
        assert_eq!(plan.check_device(&image, case), Err(Error::Readback));
    }
}

#[test]
fn projected_sampler_divides_both_quarters_and_checks_the_denominator() {
    use super::super::Batch;
    let tri = [[0, 0], [128 * 256, 0], [0, 128 * 256]];
    let uv = [[4096, 0, 2048], [0, 4096, 2048], [-512, 0, 65280]];
    let texels = core::array::from_fn(|i| (i as u32) * 0x01010101);
    let plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    let case = Case::Batch(Batch::projected(&tri, &uv, &texels).unwrap());
    let n = plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, n).unwrap();
    plan.check(&image, case).unwrap();
    for (i, &pixel) in image.colors().iter().enumerate() {
        let x = i % 64;
        let y = i / 64;
        let at = |j| 8 * (2 * j + 1) / (255 - 2 * x);
        assert_eq!(pixel, texels[at(y) * 16 + at(x)]);
    }
    for byte in [192, 256, 272, 288, 304, 320] {
        image.state[(0x480 + byte) / 4] ^= 1 << 12;
        assert_eq!(plan.replay(&mut image, n), Err(Error::Shader));
        image.state[(0x480 + byte) / 4] ^= 1 << 12;
    }
    for q in [[0; 3], [-512, 0, 63 * 512], [1, 1, 1 << 22]] {
        assert!(Batch::projected(&tri, &[uv[0], uv[1], q], &texels).is_none());
    }
}

#[test]
fn projected_filter_verifies_address_rounding_and_sampler_selection() {
    use super::super::Batch;
    let tri = [[0, 0], [128 * 256, 0], [0, 128 * 256]];
    let uv = [[2048, 0, 1024], [0, 2048, 1024], [-512, 0, 65280]];
    let texels =
        core::array::from_fn(|i| ((i % 16) as u32 * 77 << 24) | ((i / 16) as u32 * 13 << 8) | 127);
    let plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    for truncate in [false, true] {
        let case = Case::Batch(Batch::projected_linear(&tri, &uv, &texels, truncate).unwrap());
        let n = plan.stage(&mut image, case).unwrap();
        plan.replay(&mut image, n).unwrap();
        plan.check_device(&image, case).unwrap();
        // U at x=21 is 172/213. Alpha differs by one byte between
        // truncating the weight and rounding to its nearest Q8 value.
        assert_eq!(image.colors()[21] >> 24, if truncate { 23 } else { 24 });
        plan.stage(&mut image, case).unwrap();
        image.state[0x74c / 4] ^= 0x78000;
        plan.replay(&mut image, n).unwrap();
        assert_eq!(plan.check_device(&image, case), Err(Error::Readback));
        plan.stage(&mut image, case).unwrap();
        image.state[0x74c / 4] = 0;
        image.state[0x740 / 4] = 1 << 28;
        plan.replay(&mut image, n).unwrap();
        assert_eq!(plan.check_device(&image, case), Err(Error::Readback));
    }
}

#[test]
fn word_shader_validates_integer_surfaces_operations_and_partial_products() {
    use super::super::Batch;
    let input = core::array::from_fn(|i| (i as u32).wrapping_mul(0xfacebeef));
    let ops = [
        [82, 0xfffffff1],
        [30, 37],
        [343, 0],
        [1, 0x7fffffff],
        [60, 8],
        [85, 3],
        [41, 2],
        [87, 9],
    ];
    let case = Case::Batch(Batch::words(512, &ops, &input).unwrap());
    let plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    let n = plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, n).unwrap();
    plan.check_device(&image, case).unwrap();
    for (i, &word) in input.iter().enumerate() {
        let v = word.wrapping_mul(0xfffffff1).wrapping_add(37) ^ (512 + i as u32);
        assert_eq!(
            image.colors()[i / 16 * 64 + i % 16],
            (((v & 0x7fffffff) | 8) >> 3 << 2) ^ 9
        );
    }
    for i in [
        0x300 + 9 * 16 + 12,
        0x300 + 12 * 16 + 12,
        0x300 + 14 * 16,
        0x300 + 15 * 16 + 12,
        0x300 + 19 * 16,
        0x300 + 20 * 16 + 12,
    ] {
        image.state[i / 4] ^= 1 << 12;
        assert_eq!(plan.replay(&mut image, n), Err(Error::Shader));
        image.state[i / 4] ^= 1 << 12;
    }
    image.state[0x780 / 4] = 0x23000000;
    assert_eq!(plan.replay(&mut image, n), Err(Error::State));
    for bad in [
        [0, 0],
        [41, 32],
        [85, 99],
        [257, 1],
        [338, 0],
        [0xffffffff, 0],
    ] {
        let mut altered = ops;
        altered[0] = bad;
        assert!(Batch::words(512, &altered, &input).is_none());
    }
    assert!(Batch::words(1, &ops, &input).is_none());
    assert!(Batch::words(0, &[[0, 0]; 8], &input).is_none());
    let full = [[82, 0x76543211]; 8];
    let case = Case::Batch(Batch::words(0, &full, &input).unwrap());
    let n = plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, n).unwrap();
    plan.check_device(&image, case).unwrap();
}

#[test]
fn float_word_program_checks_operands_and_replays_both_sources() {
    use super::super::Batch;
    let left = core::array::from_fn(|i| ((i as f32 - 125.) / 13.).to_bits());
    let right = core::array::from_fn(|i| ((i as f32 + 3.) / 97.).to_bits());
    let mut ops = [[0; 2]; 8];
    ops[..4].copy_from_slice(&[
        [696, 0],
        [128, (-2.75f32).to_bits()],
        [184, 0.375f32.to_bits()],
        [640, 0],
    ]);
    let case = Case::Batch(Batch::word_pair(0, &ops, &left, &right).unwrap());
    let plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    let n = plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, n).unwrap();
    plan.check_device(&image, case).unwrap();
    for i in 0..256 {
        let a = f32::from_bits(left[i]);
        let b = f32::from_bits(right[i]);
        assert_eq!(
            image.colors()[i / 16 * 64 + i % 16],
            ((a * b - 2.75) * 0.375 + b).to_bits()
        );
    }
    // Switching the first multiplier from g14 to an immediate still
    // decodes. The later add uses g14, so both sampler columns are live.
    // The independently computed readback must catch this valid mutation.
    // Clear the depth from the first draw so the mutated shader runs.
    let n = plan.stage(&mut image, case).unwrap();
    let mode = (0x300 + 14 * 16 + 4) / 4;
    image.state[mode] ^= 1 << 11;
    plan.replay(&mut image, n).unwrap();
    assert!(plan.check_device(&image, case).is_err());
    image.state[mode] ^= 1 << 11;
    for (offset, mask) in [(0, 2), (4, 1 << 9), (8, 64), (12, 64), (20, 1 << 9)] {
        let word = (0x300 + 14 * 16 + offset) / 4;
        image.state[word] ^= mask;
        assert_eq!(plan.replay(&mut image, n), Err(Error::Shader));
        image.state[word] ^= mask;
    }
    for bad in [
        [128, f32::INFINITY.to_bits()],
        [184, 1],
        [30, 0],
        [384, 0],
        [640, 1],
        [696, 3],
    ] {
        let mut altered = ops;
        altered[1] = bad;
        assert!(Batch::word_pair(0, &altered, &left, &right).is_none());
    }
    for invalid in [
        f32::NAN.to_bits(),
        f32::NEG_INFINITY.to_bits(),
        1,
        f32::MAX.to_bits(),
    ] {
        let mut altered = left;
        altered[255] = invalid;
        assert!(Batch::word_pair(0, &ops, &altered, &right).is_none());
    }
    let add_zero = [[128, 0]; 8];
    let single = Case::Batch(Batch::words(0, &add_zero, &left).unwrap());
    let n = plan.stage(&mut image, single).unwrap();
    plan.replay(&mut image, n).unwrap();
    plan.check_device(&image, single).unwrap();
}

#[test]
fn selection_replays_existing_masks_but_rejects_native_comparison() {
    use super::super::Batch;
    let mask = core::array::from_fn(|i| if i % 2 == 0 { 0 } else { u32::MAX });
    let right = core::array::from_fn(|i| (i as u32).wrapping_mul(0x81234567));
    let fixed = 0x1234aaaau32;
    let plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    for (op, key) in [(1, fixed), (60, !fixed)] {
        let mut ops = [[0; 2]; 8];
        ops[..4].copy_from_slice(&[[1024 | 30, 17], [1024 | 87, key], [512 | op, 0], [87, key]]);
        let case = Case::Batch(Batch::word_pair(0, &ops, &mask, &right).unwrap());
        let n = plan.stage(&mut image, case).unwrap();
        plan.replay(&mut image, n).unwrap();
        plan.check_device(&image, case).unwrap();
        for i in 0..256 {
            let from_right = (mask[i] != 0) == (op == 1);
            let expected = if from_right {
                right[i].wrapping_add(17)
            } else {
                fixed
            };
            assert_eq!(image.colors()[i / 16 * 64 + i % 16], expected);
        }
        // The VirGL program obtains its mask from ULT. Gen6 still
        // rejects that instruction before the ring is touched.
        ops.copy_within(2..4, 3);
        ops[2] = [79, 0x91234567];
        assert!(Batch::word_pair(0, &ops, &mask, &right).is_none());
    }
}

#[test]
fn complemented_words_replay_on_both_registers_without_variable_shifts() {
    use super::super::Batch;
    let left = core::array::from_fn(|i| [0, 1, 0x80000000, u32::MAX][i % 4]);
    let right = core::array::from_fn(|i| (i as u32).wrapping_mul(0x81234567));
    let mut ops = [[0; 2]; 8];
    ops[..5].copy_from_slice(&[
        [1024 | 87, u32::MAX],
        [82, u32::MAX],
        [87, u32::MAX],
        [512 | 30, 0],
        [85, 3],
    ]);
    let case = Case::Batch(Batch::word_pair(0, &ops, &left, &right).unwrap());
    let plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    let n = plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, n).unwrap();
    plan.check_device(&image, case).unwrap();
    for i in 0..256 {
        let v = (!left[i].wrapping_neg()).wrapping_add(!right[i]);
        assert_eq!(image.colors()[i / 16 * 64 + i % 16], v >> 3);
    }
    ops[4] = [512 | 85, 0];
    assert!(Batch::word_pair(0, &ops, &left, &right).is_none());
}

#[test]
fn word_pair_subtraction_wraps_both_registers() {
    use super::super::Batch;
    let left = core::array::from_fn(|i| (i as u32).wrapping_mul(0x81234567));
    let right = core::array::from_fn(|i| [0, 1, 0x80000000, u32::MAX][i % 4]);
    let mut ops = [[0; 2]; 8];
    ops[..5].copy_from_slice(&[
        [1024 | 82, 3],
        [1024 | 82, u32::MAX],
        [30, 17],
        [512 | 30, 0],
        [87, 0x80000000],
    ]);
    let case = Case::Batch(Batch::word_pair(0, &ops, &left, &right).unwrap());
    let plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    let n = plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, n).unwrap();
    plan.check_device(&image, case).unwrap();
    for i in 0..256 {
        let v = left[i]
            .wrapping_add(17)
            .wrapping_sub(right[i].wrapping_mul(3));
        assert_eq!(image.colors()[i / 16 * 64 + i % 16], v ^ 0x80000000);
    }
}

#[test]
fn word_pair_keeps_the_transformed_second_register_until_the_last_read() {
    use super::super::Batch;
    let left = core::array::from_fn(|i| (i as u32 + 3).wrapping_mul(0x7fafce21));
    let right = core::array::from_fn(|i| (i as u32 + 9).wrapping_mul(0xdeadbeef));
    let ops = [
        [1024 | 82, 0x98761234],
        [1024 | 343, 0],
        [82, 0x10007],
        [594, 0],
        [542, 0],
        [0; 2],
        [0; 2],
        [0; 2],
    ];
    let plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    let case = Case::Batch(Batch::word_pair(256, &ops, &left, &right).unwrap());
    let n = plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, n).unwrap();
    plan.check_device(&image, case).unwrap();
    for offset in [2, 4 * 3 + 1, 4 * 4 + 2, 4 * 5 + 1] {
        let at = 0x300 / 4 + 14 * 4 + offset;
        image.state[at] ^= 64;
        assert_eq!(plan.replay(&mut image, n), Err(Error::Shader));
        image.state[at] ^= 64;
    }
    let mut fp = [[0; 2]; 8];
    fp[..3].copy_from_slice(&[
        [1024 | 184, 0.25f32.to_bits()],
        [184, 0.5f32.to_bits()],
        [640, 0],
    ]);
    let a = [3.0f32.to_bits(); 256];
    let b = [5.0f32.to_bits(); 256];
    let case = Case::Batch(Batch::word_pair(0, &fp, &a, &b).unwrap());
    let n = plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, n).unwrap();
    plan.check_device(&image, case).unwrap();
}

#[test]
fn word_pair_samples_interleaved_columns_and_checks_register_sources() {
    use super::super::Batch;
    let left = core::array::from_fn(|i| (i as u32 + 7).wrapping_mul(0xdeadbeef));
    let right = core::array::from_fn(|i| (i as u32 + 1).wrapping_mul(0xf0000031));
    let ops = [
        [594, 0],
        [30, 11],
        [343, 0],
        [542, 0],
        [513, 0],
        [599, 0],
        [572, 0],
        [0; 2],
    ];
    assert!(Batch::words(0, &ops, &left).is_none());
    for first in [[594, 1], [850, 0], [553, 0], [0, 1]] {
        let mut bad = ops;
        bad[0] = first;
        assert!(Batch::word_pair(0, &bad, &left, &right).is_none());
    }
    let plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    let case = Case::Batch(Batch::word_pair(256, &ops, &left, &right).unwrap());
    let n = plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, n).unwrap();
    plan.check_device(&image, case).unwrap();
    for i in 0..256 {
        assert_eq!(&image.state[512 + 2 * i..514 + 2 * i], &[left[i], right[i]]);
    }
    for (at, err) in [
        (0x780, Error::State),
        (0x78c, Error::State),
        (0x300 + 15 * 16 + 12, Error::Shader),
        (0x300 + 17 * 16 + 12, Error::Shader),
    ] {
        image.state[at / 4] ^= 64;
        assert_eq!(plan.replay(&mut image, n), Err(err));
        image.state[at / 4] ^= 64;
    }
    let mul = [[594, 0]; 8];
    let case = Case::Batch(Batch::word_pair(256, &mul, &left, &right).unwrap());
    let n = plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, n).unwrap();
    plan.check_device(&image, case).unwrap();
    for i in 0..256 {
        assert_eq!(
            image.colors()[i / 16 * 64 + i % 16],
            left[i].wrapping_mul(right[i].wrapping_pow(8))
        );
    }
}

#[test]
fn canvas_y_walk_covers_each_page_exactly_once() {
    for (x, y, word) in [
        (0, 0, 0),
        (4, 0, 128),
        (31, 31, 1023),
        (32, 0, 1024),
        (0, 32, 2048),
        (32, 32, 3072),
        (63, 63, 4095),
    ] {
        assert_eq!(y_word(x + 64 * y, 64), word);
    }
    let mut seen = [false; 4096];
    for pixel in 0..4096 {
        let word = y_word(pixel, 64);
        assert!(!seen[word]);
        seen[word] = true;
    }
}

#[test]
fn canvas_rejects_short_aliasing_and_truncated_ranges() {
    use canvas::CanvasPlan;
    let plan = CanvasPlan::shadow(FIRST).unwrap();
    let mut bases = plan.bases;
    bases[3] = bases[2] + 4 * PAGE; // color guard
    assert!(matches!(
        CanvasPlan::layout(FIRST, bases),
        Err(Error::Placement)
    ));
    bases[3] = (512 << 20) - 4 * PAGE;
    assert!(matches!(
        CanvasPlan::layout(FIRST, bases),
        Err(Error::Placement)
    ));
    assert!(matches!(
        CanvasPlan::shadow((1 << 40) - 15 * 4096),
        Err(Error::Translation)
    ));

    let case = Case::Batch(super::super::Batch::canvas(&OVERLAP).unwrap());
    let legacy = Plan::new(FIRST, BASES).unwrap();
    let mut small = blank();
    small.status[0] = 9;
    assert_eq!(legacy.stage(&mut small, case), Err(Error::Placement));
    assert_eq!(small.status[0], 9);
    assert_eq!(plan.stage(&mut small, case), Err(Error::Placement));
    assert_eq!(legacy.readback(&small, case), Err(Mismatch::Size));
    let mut large: Canvas = blank_target();
    let n = plan.stage(&mut large, Case::NearFirst).unwrap();
    plan.replay(&mut large, n).unwrap();
    plan.check(&large, Case::NearFirst).unwrap();
    large.color[WORDS] ^= 1;
    assert_eq!(plan.check(&large, Case::NearFirst), Err(Error::Guard));
    large.color[WORDS] ^= 1;
    large.depth[4 * WORDS - 1] ^= 1;
    assert_eq!(plan.check(&large, Case::NearFirst), Err(Error::Guard));
    let probe = Probe::new(case);
    let mut placement = plan.placement();
    placement.sync = placement.depth + 4 * PAGE;
    assert!(
        probe
            .stage(placement, &mut large.batch, &mut large.state)
            .is_none()
    );
    assert_eq!(large.batch[0], super::super::END);
}

#[test]
fn canvas_requires_every_translation_and_full_size_packets() {
    let mut plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    let faces = [OVERLAP[0]; 20];
    let case = Case::Batch(super::super::Batch::canvas(&faces).unwrap());
    let used = plan.stage(&mut image, case).unwrap();
    for i in 0..16 {
        let old = plan.entries[i];
        plan.entries[i] = plan.entries[(i + 1) % 16];
        assert_eq!(plan.replay(&mut image, used), Err(Error::Translation));
        plan.entries[i] = old;
    }
    for (op, field, bad) in [
        (0x7905_0005, 1, 0x2c04_007f),
        (0x7905_0005, 3, 0x00f8_07c0),
        (0x7900_0002, 2, 0x001f_001f),
        (0x7900_0002, 3, 0x0000_ffe0),
    ] {
        plan.stage(&mut image, case).unwrap();
        let i = image.batch.iter().position(|&w| w == op).unwrap();
        image.batch[i + field] = bad;
        assert!(plan.replay(&mut image, used).is_err());
    }
    plan.stage(&mut image, case).unwrap();
    image.state[super::super::RT as usize / 4 + 3] = 0x3f8;
    assert_eq!(plan.replay(&mut image, used), Err(Error::State));
    plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, used).unwrap();
    plan.check(&image, case).unwrap();
}

#[test]
fn canvas_detects_guard_damage_swapped_depth_and_stale_completion() {
    let mut plan = canvas::CanvasPlan::shadow(FIRST).unwrap();
    let mut image: Canvas = blank_target();
    let case = Case::Batch(super::super::Batch::canvas(&OVERLAP).unwrap());
    plan.advance(FIRST).unwrap();
    let used = plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, used).unwrap();
    plan.check(&image, case).unwrap();
    assert_eq!(image.color[38 + 8 * 64], 0xff1b72ae);
    for guard in 0..3 {
        let damage = |b: &mut Canvas| match guard {
            0 => b.color_guard[0] ^= 1,
            1 => b.depth_guard[1023] ^= 1,
            _ => b.sync_guard[0] ^= 1,
        };
        damage(&mut image);
        assert_eq!(plan.check(&image, case), Err(Error::Guard));
        damage(&mut image);
    }
    let near = y_word(38 + 8 * 64, 64);
    image.depth.swap(near, 4095);
    assert_eq!(plan.check(&image, case), Err(Error::Depth));
    image.depth.swap(near, 4095);
    image.color[4095] ^= 1;
    assert!(matches!(
        plan.readback(&image, case),
        Err(Mismatch::Color { pixel: 4095, .. })
    ));
    image.color[4095] ^= 1;
    plan.advance(FIRST).unwrap();
    assert!(matches!(
        plan.readback(&image, case),
        Err(Mismatch::Marker { .. })
    ));
}

pub(in crate::graphics) const OVERLAP: [[u16; 8]; 2] = [
    [277, 45, 377, 107, 137, 92, 0x2d94, 0x1c2],
    [277, 45, 377, 107, 461, 198, 0x1b72, 0xae],
];

pub(in crate::graphics) fn lose_overlap(image: &mut Backing) {
    assert_eq!(image.color[0x106], 0xff1b72ae);
    image.color[0x106] = 0xff2d94c2;
}

pub(in crate::graphics) fn blank() -> Backing {
    blank_target()
}

pub(in crate::graphics) fn blank_target<const N: usize>() -> Backing<N> {
    Backing {
        status: [0; WORDS],
        ring: [0; WORDS],
        batch: [0; WORDS],
        state: [0; WORDS],
        color: [0; N],
        color_guard: [0; WORDS],
        depth: [0; N],
        depth_guard: [0; WORDS],
        sync: [0; WORDS],
        sync_guard: [0; WORDS],
    }
}

fn simulate(probe: &Probe) -> (Page, Page, Page) {
    let mut b = blank();
    let plan = Plan::new(FIRST, BASES).unwrap();
    let n = plan.prepare(&mut b, probe).unwrap();
    plan.replay(&mut b, n).unwrap();
    (b.color, b.depth, b.sync)
}

#[test]
fn mesh_batch_orders_the_observed_overlap_and_preserves_layer_ties() {
    use super::super::Batch;
    // EliteBook MeshBatch, pose 2, tile 1. Faces 10 and 12 both
    // cover local (6,8). The device returned the far color at 0x106.
    let [far, near] = OVERLAP;
    let mut tie = near;
    tie[6] = 0x489c;
    let faces = [far, near, far, tie];
    let batch = Batch::new(1, &faces).unwrap();
    let case = Case::Batch(batch);
    let probe = Probe::new(case);
    let plan = Plan::new(FIRST, BASES).unwrap();
    let mut image = blank();
    let n = plan.prepare(&mut image, &probe).unwrap();
    plan.replay(&mut image, n).unwrap();
    assert_eq!(image.color[0x106], 0xff1b72ae);
    assert_eq!(image.depth[y_word(0x106, 32)], NEAR);
    let counts = plan.readback(&image, case).unwrap();
    image.color[0x106] = 0xff2d94c2;
    assert_eq!(
        plan.readback(&image, case),
        Err(Mismatch::Color {
            pixel: 0x106,
            expected: 0xff1b72ae,
            actual: 0xff2d94c2,
        })
    );
    let [near, far, clear] = counts;
    assert_eq!(
        image.batch_differences(batch),
        (1, counts, [near, far, clear, 0])
    );
    image.depth[y_word(0x106, 32)] = FAR;
    assert_eq!(
        image.batch_differences(batch),
        (1, counts, [near - 1, far + 1, clear, 0])
    );

    // A strict LESS test makes the first draw at each depth win.
    let words = probe.commands();
    let mut draws = words
        .windows(6)
        .enumerate()
        .filter(|(_, p)| p[0] == 0x7b00_1004);
    let mut last = None;
    for (i, expected) in [3, 9, 0, 6].into_iter().enumerate() {
        let (at, p) = draws.next().unwrap();
        assert_eq!(p[2], expected);
        if i == 2 {
            assert!(
                words[last.unwrap()..at]
                    .windows(5)
                    .any(|p| p == [0x7a00_0003, 0x0010_0002, 0, 0, 0])
            );
        }
        last = Some(at + 6);
    }
    assert!(draws.next().is_none());
}

#[test]
fn overlap_exception_rechecks_the_whole_runtime_tile() {
    use super::super::Batch;
    let case = Case::Batch(Batch::new(1, &OVERLAP).unwrap());
    let mut plan = Plan::new(FIRST, BASES).unwrap();
    let mut image = blank();
    let n = plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, n).unwrap();
    lose_overlap(&mut image);
    // A boot-time mismatch is always fatal.
    assert_eq!(plan.check_device(&image, case), Err(Error::Readback));
    plan.advance(FIRST).unwrap();
    let n = plan.stage(&mut image, case).unwrap();
    plan.replay(&mut image, n).unwrap();
    lose_overlap(&mut image);
    assert_eq!(plan.check_device(&image, case), Err(Error::Overlap));
    image.depth[y_word(0x106, 32)] = FAR;
    assert_eq!(plan.check_device(&image, case), Err(Error::Overlap));
    let mut check_word = |page: fn(&mut Backing) -> &mut Page, i, replacement, expected| {
        let old = core::mem::replace(&mut page(&mut image)[i], replacement);
        assert_ne!(old, replacement);
        assert_eq!(plan.check_device(&image, case), Err(expected));
        page(&mut image)[i] = old;
    };
    check_word(|b| &mut b.color, 0x106, CLEAR, Error::Readback);
    check_word(|b| &mut b.color, WORDS - 1, 0xff2d94c2, Error::Readback);
    check_word(|b| &mut b.depth, WORDS - 1, FAR, Error::Readback);
    check_word(|b| &mut b.depth, WORDS - 1, u32::MAX, Error::Readback);
    check_word(|b| &mut b.sync, WORDS - 1, 1, Error::Readback);
    check_word(|b| &mut b.sync, 0, 0, Error::Readback);
    check_word(|b| &mut b.sync_guard, 0, 0, Error::Guard);
    check_word(|b| &mut b.depth_guard, 0, 0, Error::Guard);
    check_word(|b| &mut b.color_guard, 0, 0, Error::Guard);
}

#[test]
fn batch_bounds_and_flat_depth_order() {
    use super::super::Batch;
    let near = [1, 8, 509, 9, 9, 510, 0x3456, 0x78];
    let mut far = near;
    far[6] = 0x1234;
    far[7] = 0x156;
    assert!(Batch::new(0, &[]).is_none());
    assert!(Batch::new(0, &[near; 21]).is_none());
    assert!(Batch::new(4, &[near]).is_none());
    for (i, v) in [(0, 0), (2, 512), (3, u16::MAX), (7, 0x200)] {
        let mut bad = [near; 20];
        bad[19][i] = v;
        assert!(Batch::new(1, &bad).is_none());
    }
    for invalid in [
        [4, 4, 80, 4, 4, 80, 0, 0],
        [1, 8, 9, 510, 509, 9, 0, 0],
        [1; 8],
    ] {
        assert!(Batch::new(0, &[invalid]).is_none());
    }
    for faces in [&[far][..], &[near, far], &[far, near], &[near; 20]] {
        let case = Case::Batch(Batch::new(0, faces).unwrap());
        let probe = Probe::new(case);
        assert_eq!(probe.relocations().len(), 11);
        let (color, depth, sync) = simulate(&probe);
        verify(case, &color, &depth, &sync).unwrap();
        let expected = if faces.len() == 1 {
            0xff123456
        } else {
            0xff345678
        };
        assert_eq!(color[32 * 6 + 5], expected);
    }
}

#[test]
fn batch_replay_rejects_bad_rectangle_duplicate_face_and_missing_draw() {
    use super::super::Batch;
    let faces = [[1, 8, 509, 9, 9, 510, 0x3456, 0x78]; 20];
    let case = Case::Batch(Batch::new(3, &faces).unwrap());
    let mut b = blank();
    let plan = Plan::new(FIRST, BASES).unwrap();
    for (op, delta, value) in [
        (0x7900_0002, 3, 0xffff_ffe0),
        (0x7b00_1004, 2, 0),
        (0x7b00_1004, 2, 60),
        (0x7b00_1004, 1, 0),
    ] {
        let n = plan.stage(&mut b, case).unwrap();
        let pos = b.batch[..n].iter().rposition(|&w| w == op).unwrap();
        b.batch[pos + delta] = value;
        assert!(plan.replay(&mut b, n).is_err());
    }
}

#[test]
fn subpixel_vertices_are_bounded_and_do_not_change_the_command_stream() {
    use super::super::{Triangle, VERTICES};
    for rejected in [
        [[0, 3], [201, 4], [85, 151]],
        [[1, 1]; 3],
        [[1, 1], [3, 3], [5, 5]],
        [[1, 1], [5, 6], [101, 3]],
        [[4, 4], [80, 4], [4, 80]],
    ] {
        assert!(Triangle::new(rejected).is_none());
    }
    let points = [[1, 8], [253, 9], [9, 254]];
    let case = Case::Moving(Triangle::new(points).unwrap());
    let fixed = Probe::new(Case::NearFirst);
    let moving = Probe::new(case);
    assert_eq!(moving.commands(), fixed.commands());
    assert_eq!(moving.relocations(), fixed.relocations());
    for (i, &v) in moving.state().iter().enumerate() {
        let offset = i.wrapping_sub(VERTICES as usize / 4);
        if offset < 12 && offset % 4 < 2 {
            assert_eq!(v, (points[offset / 4][offset % 4] as f32 / 8.0).to_bits());
        } else {
            assert_eq!(v, fixed.state()[i]);
        }
    }
    let (color, depth, sync) = simulate(&moving);
    let counts = verify(case, &color, &depth, &sync).unwrap();
    assert!(counts.iter().all(|&n| n != 0));
    assert!(verify(Case::NearFirst, &color, &depth, &sync).is_err());
}

#[test]
fn repeated_scene_rejects_stale_markers_and_exhaustion() {
    let mut plan = Plan::new(FIRST, BASES).unwrap();
    let mut b = blank();
    let case = Case::NearFirst;
    for generation in 0..=2 {
        let n = plan.stage(&mut b, case).unwrap();
        plan.replay(&mut b, n).unwrap();
        plan.check(&b, case).unwrap();
        assert_eq!(plan.advance(FIRST), Ok(generation + 1));
        assert_eq!(plan.check(&b, case), Err(Error::Readback));
    }
    plan.generation = (u32::MAX >> 4) - 1;
    assert_eq!(plan.advance(FIRST), Ok(u32::MAX >> 4));
    assert_eq!(plan.advance(FIRST), Err(Error::Ownership));
}

#[test]
fn rejects_aliases_misalignment_and_address_wrap() {
    for base in [0, BASES[0], BASES[1] + PAGE, 512 << 20] {
        let mut bases = BASES;
        bases[1] = base;
        assert!(matches!(Plan::new(FIRST, bases), Err(Error::Placement)));
    }
    for addr in [0, 1, FIRST + 1, (1 << 40) - 4096, u64::MAX] {
        assert!(matches!(Plan::new(addr, BASES), Err(Error::Translation)));
    }
    let mut b = blank();
    rehearse(&mut b, FIRST).unwrap();
    // Cross 4 GiB, then exercise the last valid 40-bit physical page.
    rehearse(&mut b, 0xffff_b000).unwrap();
    rehearse(&mut b, (1 << 40) - BYTES as u64).unwrap();
}

#[test]
fn ring_requires_correct_batch_mapping_and_following_page() {
    let mut b = blank();
    let mut plan = Plan::new(FIRST, BASES).unwrap();
    let n = plan.prepare(&mut b, &Probe::new(Case::NearFirst)).unwrap();
    b.ring[START + 1] = BASES[2];
    assert_eq!(plan.replay(&mut b, n), Err(Error::Translation));
    b.ring[START + 1] = BASES[1];
    plan.entries[3] = 0;
    assert_eq!(plan.replay(&mut b, n), Err(Error::Translation));
    assert!(b.sync.iter().all(|&v| v == 0));
}

#[test]
fn truncated_packets_bad_relocations_and_missing_flush_fail() {
    let mut b = blank();
    let plan = Plan::new(FIRST, BASES).unwrap();
    let probe = Probe::new(Case::NearFirst);
    let n = plan.prepare(&mut b, &probe).unwrap();
    for used in 0..n {
        assert!(plan.replay(&mut b, used).is_err());
    }
    for patch in probe.relocations() {
        plan.prepare(&mut b, &probe).unwrap();
        let owner = if patch.owner == super::super::Object::Batch {
            &mut b.batch
        } else {
            &mut b.state
        };
        owner[patch.word] = 0xffff_ffff;
        assert!(plan.replay(&mut b, n).is_err());
    }
    plan.prepare(&mut b, &probe).unwrap();
    let flush = b.batch.iter().rposition(|&w| w == 0x0010_1001).unwrap();
    b.batch[flush] = 0;
    assert_eq!(plan.replay(&mut b, n), Err(Error::Packet));
    plan.prepare(&mut b, &probe).unwrap();
    b.state[super::super::SHADERS[0] as usize / 4 + 19] = 0;
    assert_eq!(plan.replay(&mut b, n), Err(Error::Shader));
}

#[test]
fn detects_reordered_depth_and_stray_writes() {
    let mut b = blank();
    let plan = Plan::new(FIRST, BASES).unwrap();
    let case = Case::NearFirst;
    let n = plan.prepare(&mut b, &Probe::new(case)).unwrap();
    plan.replay(&mut b, n).unwrap();
    plan.check(&b, case).unwrap();
    // Y tile column 1, row 4, first lane is a red sample.
    assert_eq!(b.depth[128 + 4 * 4], super::super::NEAR);
    b.depth.swap(0, 144);
    assert_eq!(plan.check(&b, case), Err(Error::Depth));
    b.depth.swap(0, 144);
    b.sync[2] = 1;
    assert_eq!(plan.check(&b, case), Err(Error::Readback));
    b.sync[2] = 0;
    b.depth_guard[WORDS - 1] = 0;
    assert_eq!(plan.check(&b, case), Err(Error::Guard));
    rehearse(&mut b, FIRST).unwrap();
}

#[test]
fn both_orders_preserve_nearest_fragment() {
    let mut results = None;
    for case in [Case::NearFirst, Case::FarFirst] {
        let probe = Probe::new(case);
        let (color, depth, sync) = simulate(&probe);
        let counts = verify(case, &color, &depth, &sync).unwrap();
        assert_eq!(counts, [240, 111, 673]);
        if let Some(previous) = results {
            assert_eq!(previous, (color, depth));
        }
        results = Some((color, depth));
    }
}

#[test]
fn stale_completion_wrong_depth_overdraw_and_stray_pixels_fail() {
    let mut probe = Probe::new(Case::NearFirst);
    let (mut color, mut depth, sync) = simulate(&probe);
    assert!(matches!(
        verify(Case::NearFirst, &color, &depth, &[0; WORDS]),
        Err(Mismatch::Marker { .. })
    ));
    depth[0] = 123;
    assert!(matches!(
        verify(Case::NearFirst, &color, &depth, &sync),
        Err(Mismatch::Depth { .. })
    ));
    depth[0] = NEAR;
    assert!(matches!(
        verify(Case::NearFirst, &color, &depth, &sync),
        Err(Mismatch::Counts { .. })
    ));
    color[0] = RED;
    assert!(matches!(
        verify(Case::NearFirst, &color, &depth, &sync),
        Err(Mismatch::Color { pixel: 0, .. })
    ));
    probe.state[DEPTH_STENCIL as usize / 4 + 2] = 0;
    let (bad, z, s) = simulate(&probe);
    assert!(matches!(
        verify(Case::NearFirst, &bad, &z, &s),
        Err(Mismatch::Color {
            expected: RED,
            actual: GREEN,
            ..
        })
    ));
}

#[test]
fn disabled_depth_reverses_overlap_and_leaves_depth_clear() {
    let (color, mut depth, sync) = simulate(&Probe::new(Case::DepthDisabled));
    assert_eq!(
        verify(Case::DepthDisabled, &color, &depth, &sync),
        Ok([191, 160, 673])
    );
    assert!(depth.iter().all(|&z| z == ONE));
    depth[10] = FAR;
    assert!(matches!(
        verify(Case::DepthDisabled, &color, &depth, &sync),
        Err(Mismatch::Counts { .. })
    ));
}

#[test]
fn previous_scene_cannot_complete_current_draw() {
    // These two cases have identical color and depth readback. The fence
    // must independently establish which submission produced them.
    let (color, depth, previous) = simulate(&Probe::new(Case::NearFirst));
    let (_, _, mut sync) = simulate(&Probe::new(Case::FarFirst));
    for word in [48, 49] {
        let saved = sync[word];
        sync[word] = previous[word];
        assert!(matches!(
            verify(Case::FarFirst, &color, &depth, &sync),
            Err(Mismatch::Marker { slot: 3, .. })
        ));
        sync[word] = saved;
    }
}
