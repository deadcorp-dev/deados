//! Host checks on the exact bytecode embedded in the SDK probes.
extern crate alloc;
// The standalone harness only needs the shared DXGI color conversion.
#[path = "../../win32/src/dxgi/d3d11/pipeline/address.rs"]
mod address;
#[path = "../../win32/src/dxgi/color.rs"]
mod dxgi;
#[path = "../../win32/src/dxgi/d3d11/pipeline/filter.rs"]
mod filter;
#[path = "../../win32/src/dxgi/d3d11/resource/float.rs"]
mod float_target;
#[path = "../../win32/src/dxgi/d3d11/pipeline/input.rs"]
mod input;
#[path = "../../win32/src/dxgi/d3d11/resource/packed.rs"]
mod packed;
#[path = "../../win32/src/dxgi/d3d11/pipeline/stream/packing.rs"]
mod packing;
#[path = "../../win32/src/dxgi/d3d11/resource/unorm.rs"]
mod unorm;
use program::vertex::{self, BufferKind, ShaderBuffer};
#[path = "../../win32/src/dxgi/d3d11/program.rs"]
mod program;
#[path = "../../win32/src/dxgi/d3d11/resource/subresource.rs"]
mod subresource;
use program::{Compute, Lod, Program, TextureKind, TextureRead, ZERO};
const GS: &[u8] = include_bytes!(env!("DEADOS_GS"));
const LAYER_STRIP: &[u8] = include_bytes!(env!("DEADOS_LAYER_STRIP"));
const LAYER_COLOR: &[u8] = include_bytes!(env!("DEADOS_LAYER_COLOR"));
const VP_TRIANGLE: &[u8] = include_bytes!(env!("DEADOS_VP_TRIANGLE"));
const VP_COLOR: &[u8] = include_bytes!(env!("DEADOS_VP_COLOR"));
const VP_STRIP: &[u8] = include_bytes!(env!("DEADOS_VP_STRIP"));
const VP_MULTI: &[u8] = include_bytes!(env!("DEADOS_VP_MULTI"));
const SAMPLE_NUMBER: &[u8] = include_bytes!(env!("DEADOS_SAMPLE_NUMBER"));
const SAMPLE_COLOR: &[u8] = include_bytes!(env!("DEADOS_SAMPLE_COLOR"));
const SAMPLE_LINEAR: &[u8] = include_bytes!(env!("DEADOS_SAMPLE_LINEAR"));
const SAMPLE_MIXED: &[u8] = include_bytes!(env!("DEADOS_SAMPLE_MIXED"));
const SAMPLE_ALPHA: &[u8] = include_bytes!(env!("DEADOS_SAMPLE_ALPHA"));
const OUTPUT_COVERAGE: &[u8] = include_bytes!(env!("DEADOS_OUTPUT_COVERAGE"));
const SAMPLE_COVERAGE: &[u8] = include_bytes!(env!("DEADOS_SAMPLE_COVERAGE"));
const SELECTED_COVERAGE: &[u8] = include_bytes!(env!("DEADOS_SELECTED_COVERAGE"));
const DEPTH_COVERAGE: &[u8] = include_bytes!(env!("DEADOS_DEPTH_COVERAGE"));
const INPUT_COVERAGE: &[u8] = include_bytes!(env!("DEADOS_INPUT_COVERAGE"));
const CENTROID_COLOR: &[u8] = include_bytes!(env!("DEADOS_CENTROID_COLOR"));
const CENTROID_LINEAR: &[u8] = include_bytes!(env!("DEADOS_CENTROID_LINEAR"));
const PIXEL_LINEAR: &[u8] = include_bytes!(env!("DEADOS_PIXEL_LINEAR"));
const CENTROID_GRADIENT: &[u8] = include_bytes!(env!("DEADOS_CENTROID_GRADIENT"));
const CENTROID_MIXED: &[u8] = include_bytes!(env!("DEADOS_CENTROID_MIXED"));
const CENTROID_MASK: &[u8] = include_bytes!(env!("DEADOS_CENTROID_MASK"));
const PIXEL_POSITION: &[u8] = include_bytes!(env!("DEADOS_PIXEL_POSITION"));
const POSITION_XY: &[u8] = include_bytes!(env!("DEADOS_POSITION_XY"));
const CENTROID_POSITION: &[u8] = include_bytes!(env!("DEADOS_CENTROID_POSITION"));
const POSITION_DELTA: &[u8] = include_bytes!(env!("DEADOS_POSITION_DELTA"));
const SAMPLE_POSITION: &[u8] = include_bytes!(env!("DEADOS_SAMPLE_POSITION"));
const MIXED_POSITION: &[u8] = include_bytes!(env!("DEADOS_MIXED_POSITION"));
const FACE_COLOR: &[u8] = include_bytes!(env!("DEADOS_FACE_COLOR"));
const FACE_TINT: &[u8] = include_bytes!(env!("DEADOS_FACE_TINT"));
const FACE_BITS: &[u8] = include_bytes!(env!("DEADOS_FACE_BITS"));
const FACE_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_FACE_SAMPLE"));
const FACE_MASK: &[u8] = include_bytes!(env!("DEADOS_FACE_MASK"));
const PRIMITIVE_COLOR: &[u8] = include_bytes!(env!("DEADOS_PRIMITIVE_COLOR"));
const PRIMITIVE_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_PRIMITIVE_SAMPLE"));
const PRIMITIVE_STRIP: &[u8] = include_bytes!(env!("DEADOS_PRIMITIVE_STRIP"));
const PRIMITIVE_OUTPUT: &[u8] = include_bytes!(env!("DEADOS_PRIMITIVE_OUTPUT"));
const WRITE_DEPTH: &[u8] = include_bytes!(env!("DEADOS_WRITE_DEPTH"));
const COLOR_DEPTH: &[u8] = include_bytes!(env!("DEADOS_COLOR_DEPTH"));
const RAMP_DEPTH: &[u8] = include_bytes!(env!("DEADOS_RAMP_DEPTH"));
const SAMPLE_DEPTH: &[u8] = include_bytes!(env!("DEADOS_SAMPLE_DEPTH"));
const MASKED_DEPTH: &[u8] = include_bytes!(env!("DEADOS_MASKED_DEPTH"));
const ALPHA_CLIP: &[u8] = include_bytes!(env!("DEADOS_ALPHA_CLIP"));
const VECTOR_CLIP: &[u8] = include_bytes!(env!("DEADOS_VECTOR_CLIP"));
const DISCARD_FACE: &[u8] = include_bytes!(env!("DEADOS_DISCARD_FACE"));
const DISCARD_ONLY: &[u8] = include_bytes!(env!("DEADOS_DISCARD_ONLY"));
const DISCARD_GRADIENT: &[u8] = include_bytes!(env!("DEADOS_DISCARD_GRADIENT"));
const DISCARD_ALL: &[u8] = include_bytes!(env!("DEADOS_DISCARD_ALL"));
const DISCARD_ZERO: &[u8] = include_bytes!(env!("DEADOS_DISCARD_ZERO"));
const DISCARD_GE: &[u8] = include_bytes!(env!("DEADOS_DISCARD_GE"));
const DISCARD_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_DISCARD_SAMPLE"));
const BRANCH_NESTED: &[u8] = include_bytes!(env!("DEADOS_BRANCH_NESTED"));
const BRANCH_ZERO: &[u8] = include_bytes!(env!("DEADOS_BRANCH_ZERO"));
const BRANCH_GRADIENT: &[u8] = include_bytes!(env!("DEADOS_BRANCH_GRADIENT"));
const BRANCH_DEPTH: &[u8] = include_bytes!(env!("DEADOS_BRANCH_DEPTH"));
const BRANCH_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_BRANCH_SAMPLE"));
const BRANCH_VERTEX: &[u8] = include_bytes!(env!("DEADOS_BRANCH_VERTEX"));
const BRANCH_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_BRANCH_GEOMETRY"));
const BRANCH_TEXTURE: &[u8] = include_bytes!(env!("DEADOS_BRANCH_TEXTURE"));
const RETURN_NESTED: &[u8] = include_bytes!(env!("DEADOS_RETURN_NESTED"));
const RETURN_TEXTURE: &[u8] = include_bytes!(env!("DEADOS_RETURN_TEXTURE"));
const RETURN_DEPTH: &[u8] = include_bytes!(env!("DEADOS_RETURN_DEPTH"));
const RETURN_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_RETURN_SAMPLE"));
const RETURN_VERTEX: &[u8] = include_bytes!(env!("DEADOS_RETURN_VERTEX"));
const RETURN_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_RETURN_GEOMETRY"));
const RETURN_ZERO: &[u8] = include_bytes!(env!("DEADOS_RETURN_ZERO"));
const LOOP_COLOR: &[u8] = include_bytes!(env!("DEADOS_LOOP_COLOR"));
const LOOP_SKIP: &[u8] = include_bytes!(env!("DEADOS_LOOP_SKIP"));
const LOOP_NESTED: &[u8] = include_bytes!(env!("DEADOS_LOOP_NESTED"));
const LOOP_RETURN: &[u8] = include_bytes!(env!("DEADOS_LOOP_RETURN"));
const LOOP_TEXTURE: &[u8] = include_bytes!(env!("DEADOS_LOOP_TEXTURE"));
const LOOP_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_LOOP_SAMPLE"));
const LOOP_VERTEX: &[u8] = include_bytes!(env!("DEADOS_LOOP_VERTEX"));
const LOOP_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_LOOP_GEOMETRY"));
const SWITCH_COLOR: &[u8] = include_bytes!(env!("DEADOS_SWITCH_COLOR"));
const SWITCH_BITS: &[u8] = include_bytes!(env!("DEADOS_SWITCH_BITS"));
const SWITCH_NESTED: &[u8] = include_bytes!(env!("DEADOS_SWITCH_NESTED"));
const SWITCH_LOOP: &[u8] = include_bytes!(env!("DEADOS_SWITCH_LOOP"));
const SWITCH_LOOP_INSIDE: &[u8] = include_bytes!(env!("DEADOS_SWITCH_LOOP_INSIDE"));
const SWITCH_CLIP: &[u8] = include_bytes!(env!("DEADOS_SWITCH_CLIP"));
const SWITCH_TEXTURE: &[u8] = include_bytes!(env!("DEADOS_SWITCH_TEXTURE"));
const SWITCH_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_SWITCH_SAMPLE"));
const SWITCH_VERTEX: &[u8] = include_bytes!(env!("DEADOS_SWITCH_VERTEX"));
const SWITCH_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_SWITCH_GEOMETRY"));
const DOT_COLOR: &[u8] = include_bytes!(env!("DEADOS_DOT_COLOR"));
const DOT_LIGHTING: &[u8] = include_bytes!(env!("DEADOS_DOT_LIGHTING"));
const DOT_DEPTH: &[u8] = include_bytes!(env!("DEADOS_DOT_DEPTH"));
const DOT_TEXTURE: &[u8] = include_bytes!(env!("DEADOS_DOT_TEXTURE"));
const DOT_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_DOT_SAMPLE"));
const DOT_VERTEX: &[u8] = include_bytes!(env!("DEADOS_DOT_VERTEX"));
const DOT_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_DOT_GEOMETRY"));
const ROOT_NORMAL: &[u8] = include_bytes!(env!("DEADOS_ROOT_NORMAL"));
const ROOT_INVERSE: &[u8] = include_bytes!(env!("DEADOS_ROOT_INVERSE"));
const ROOT_CLAMP: &[u8] = include_bytes!(env!("DEADOS_ROOT_CLAMP"));
const ROOT_SIGNED: &[u8] = include_bytes!(env!("DEADOS_ROOT_SIGNED"));
const ROOT_DEPTH: &[u8] = include_bytes!(env!("DEADOS_ROOT_DEPTH"));
const ROOT_TEXTURE: &[u8] = include_bytes!(env!("DEADOS_ROOT_TEXTURE"));
const ROOT_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_ROOT_SAMPLE"));
const ROOT_VERTEX: &[u8] = include_bytes!(env!("DEADOS_ROOT_VERTEX"));
const ROOT_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_ROOT_GEOMETRY"));
const ROOTS: &[u8] = include_bytes!(env!("DEADOS_ROOTS"));
const FRAC_MODES: &[u8] = include_bytes!(env!("DEADOS_FRAC_MODES"));
const FRAC_WRAP: &[u8] = include_bytes!(env!("DEADOS_FRAC_WRAP"));
const FRAC_MIRROR: &[u8] = include_bytes!(env!("DEADOS_FRAC_MIRROR"));
const FRAC_DEPTH: &[u8] = include_bytes!(env!("DEADOS_FRAC_DEPTH"));
const FRAC_TEXTURE: &[u8] = include_bytes!(env!("DEADOS_FRAC_TEXTURE"));
const FRAC_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_FRAC_SAMPLE"));
const FRAC_VERTEX: &[u8] = include_bytes!(env!("DEADOS_FRAC_VERTEX"));
const FRAC_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_FRAC_GEOMETRY"));
const CMP_PAIRS: &[u8] = include_bytes!(env!("DEADOS_CMP_PAIRS"));
const CMP_VECTOR: &[u8] = include_bytes!(env!("DEADOS_CMP_VECTOR"));
const CMP_GATE: &[u8] = include_bytes!(env!("DEADOS_CMP_GATE"));
const CMP_CLIP: &[u8] = include_bytes!(env!("DEADOS_CMP_CLIP"));
const CMP_TEXTURE: &[u8] = include_bytes!(env!("DEADOS_CMP_TEXTURE"));
const CMP_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_CMP_SAMPLE"));
const CMP_VERTEX: &[u8] = include_bytes!(env!("DEADOS_CMP_VERTEX"));
const CMP_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_CMP_GEOMETRY"));
const IC_PAIRS: &[u8] = include_bytes!(env!("DEADOS_IC_PAIRS"));
const IC_VECTOR: &[u8] = include_bytes!(env!("DEADOS_IC_VECTOR"));
const IC_LOOP: &[u8] = include_bytes!(env!("DEADOS_IC_LOOP"));
const IC_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_IC_SAMPLE"));
const IC_VERTEX: &[u8] = include_bytes!(env!("DEADOS_IC_VERTEX"));
const IC_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_IC_GEOMETRY"));
const BW_SHIFT: &[u8] = include_bytes!(env!("DEADOS_BW_SHIFT"));
const BW_LOGIC: &[u8] = include_bytes!(env!("DEADOS_BW_LOGIC"));
const BW_VECTOR: &[u8] = include_bytes!(env!("DEADOS_BW_VECTOR"));
const BW_LOOP: &[u8] = include_bytes!(env!("DEADOS_BW_LOOP"));
const BW_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_BW_SAMPLE"));
const BW_VERTEX: &[u8] = include_bytes!(env!("DEADOS_BW_VERTEX"));
const BW_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_BW_GEOMETRY"));
const IM_PRODUCTS: &[u8] = include_bytes!(env!("DEADOS_IM_PRODUCTS"));
const IM_BOUNDS: &[u8] = include_bytes!(env!("DEADOS_IM_BOUNDS"));
const IM_DIVIDE: &[u8] = include_bytes!(env!("DEADOS_IM_DIVIDE"));
const IM_VECTOR: &[u8] = include_bytes!(env!("DEADOS_IM_VECTOR"));
const IM_LOOP: &[u8] = include_bytes!(env!("DEADOS_IM_LOOP"));
const IM_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_IM_SAMPLE"));
const IM_VERTEX: &[u8] = include_bytes!(env!("DEADOS_IM_VERTEX"));
const IM_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_IM_GEOMETRY"));
const TR_EXP: &[u8] = include_bytes!(env!("DEADOS_TR_EXP"));
const TR_LOG: &[u8] = include_bytes!(env!("DEADOS_TR_LOG"));
const TR_SIN: &[u8] = include_bytes!(env!("DEADOS_TR_SIN"));
const TR_COS: &[u8] = include_bytes!(env!("DEADOS_TR_COS"));
const TR_PAIR: &[u8] = include_bytes!(env!("DEADOS_TR_PAIR"));
const TR_MODS: &[u8] = include_bytes!(env!("DEADOS_TR_MODS"));
const TR_POWER: &[u8] = include_bytes!(env!("DEADOS_TR_POWER"));
const TR_DEPTH: &[u8] = include_bytes!(env!("DEADOS_TR_DEPTH"));
const TR_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_TR_SAMPLE"));
const TR_VERTEX: &[u8] = include_bytes!(env!("DEADOS_TR_VERTEX"));
const TR_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_TR_GEOMETRY"));
const GA_DIVIDE: &[u8] = include_bytes!(env!("DEADOS_GA_DIVIDE"));
const GA_SIGNED: &[u8] = include_bytes!(env!("DEADOS_GA_SIGNED"));
const GA_UNSIGNED: &[u8] = include_bytes!(env!("DEADOS_GA_UNSIGNED"));
const GA_CLAMP: &[u8] = include_bytes!(env!("DEADOS_GA_CLAMP"));
const GA_VERTEX: &[u8] = include_bytes!(env!("DEADOS_GA_VERTEX"));
const GA_PIXEL: &[u8] = include_bytes!(env!("DEADOS_GA_PIXEL"));
const GA_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_GA_SAMPLE"));
const GT_LOAD: &[u8] = include_bytes!(env!("DEADOS_GT_LOAD"));
const GT_LEVEL: &[u8] = include_bytes!(env!("DEADOS_GT_LEVEL"));
const GT_INFO: &[u8] = include_bytes!(env!("DEADOS_GT_INFO"));
const GT_ARRAY: &[u8] = include_bytes!(env!("DEADOS_GT_ARRAY"));
const GT_BUFFER: &[u8] = include_bytes!(env!("DEADOS_GT_BUFFER"));
const GT_SHADOW: &[u8] = include_bytes!(env!("DEADOS_GT_SHADOW"));
const GT_MS: &[u8] = include_bytes!(env!("DEADOS_GT_MS"));
const GP_EXPAND: &[u8] = include_bytes!(env!("DEADOS_GP_EXPAND"));
const GP_ENDS: &[u8] = include_bytes!(env!("DEADOS_GP_ENDS"));
const GP_EDGES: &[u8] = include_bytes!(env!("DEADOS_GP_EDGES"));
const GP_LOOP: &[u8] = include_bytes!(env!("DEADOS_GP_LOOP"));
const GJ_LINE: &[u8] = include_bytes!(env!("DEADOS_GJ_LINE"));
const GJ_TRIANGLE: &[u8] = include_bytes!(env!("DEADOS_GJ_TRIANGLE"));
const GJ_LOOP: &[u8] = include_bytes!(env!("DEADOS_GJ_LOOP"));
const GJ_FACE: &[u8] = include_bytes!(env!("DEADOS_GJ_FACE"));
const GJ_ID: &[u8] = include_bytes!(env!("DEADOS_GJ_ID"));
const VF_VERTEX: &[u8] = include_bytes!(env!("DEADOS_VF_VERTEX"));
const VF_SHORT: &[u8] = include_bytes!(env!("DEADOS_VF_SHORT"));
const VI_UINT: &[u8] = include_bytes!(env!("DEADOS_VI_UINT"));
const VI_SINT: &[u8] = include_bytes!(env!("DEADOS_VI_SINT"));
const VI_MIXED: &[u8] = include_bytes!(env!("DEADOS_VI_MIXED"));
const TB_FLOAT: &[u8] = include_bytes!(env!("DEADOS_TB_FLOAT"));
const TB_SINT: &[u8] = include_bytes!(env!("DEADOS_TB_SINT"));
const TB_UINT: &[u8] = include_bytes!(env!("DEADOS_TB_UINT"));
const TB_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_TB_GEOMETRY"));
const TB_PIXEL: &[u8] = include_bytes!(env!("DEADOS_TB_PIXEL"));
const CV_VERTEX: &[u8] = include_bytes!(env!("DEADOS_CV_VERTEX"));
const CV_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_CV_GEOMETRY"));
const CV_PIXEL: &[u8] = include_bytes!(env!("DEADOS_CV_PIXEL"));
const CV_PARTIAL: &[u8] = include_bytes!(env!("DEADOS_CV_PARTIAL"));
const FLAT_VERTEX: &[u8] = include_bytes!(env!("DEADOS_FLAT_VERTEX"));
const FLAT_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_FLAT_GEOMETRY"));
const FLAT_PIXEL: &[u8] = include_bytes!(env!("DEADOS_FLAT_PIXEL"));
const FLAT_MIXED: &[u8] = include_bytes!(env!("DEADOS_FLAT_MIXED"));
const FLAT_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_FLAT_SAMPLE"));
const WIDE_VERTEX: &[u8] = include_bytes!(env!("DEADOS_WIDE_VERTEX"));
const WIDE_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_WIDE_GEOMETRY"));
const WIDE_PIXEL: &[u8] = include_bytes!(env!("DEADOS_WIDE_PIXEL"));
const WIDE_LOOP: &[u8] = include_bytes!(env!("DEADOS_WIDE_LOOP"));
const CBG_VERTEX: &[u8] = include_bytes!(env!("DEADOS_CBG_VERTEX"));
const CBG_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_CBG_GEOMETRY"));
const CBG_PIXEL: &[u8] = include_bytes!(env!("DEADOS_CBG_PIXEL"));
const DYN_VERTEX: &[u8] = include_bytes!(env!("DEADOS_DYN_VERTEX"));
const DYN_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_DYN_GEOMETRY"));
const DYN_PIXEL: &[u8] = include_bytes!(env!("DEADOS_DYN_PIXEL"));
const ICB_VERTEX: &[u8] = include_bytes!(env!("DEADOS_ICB_VERTEX"));
const ICB_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_ICB_GEOMETRY"));
const ICB_PIXEL: &[u8] = include_bytes!(env!("DEADOS_ICB_PIXEL"));
const ICB_COMPUTE: &[u8] = include_bytes!(env!("DEADOS_ICB_COMPUTE"));
const IO_VERTEX: &[u8] = include_bytes!(env!("DEADOS_IO_VERTEX"));
const IO_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_IO_GEOMETRY"));
const IO_PIXEL: &[u8] = include_bytes!(env!("DEADOS_IO_PIXEL"));
const IO_WIDE_VERTEX: &[u8] = include_bytes!(env!("DEADOS_IO_WIDE_VERTEX"));
const IO_WIDE_GEOMETRY: &[u8] = include_bytes!(env!("DEADOS_IO_WIDE_GEOMETRY"));
const MRT_VERTEX: &[u8] = include_bytes!(env!("DEADOS_MRT_VERTEX"));
const MRT_PIXEL: &[u8] = include_bytes!(env!("DEADOS_MRT_PIXEL"));
const MRT_LAST: &[u8] = include_bytes!(env!("DEADOS_MRT_LAST"));
const R32_VERTEX: &[u8] = include_bytes!(env!("DEADOS_R32_VERTEX"));
const R32_COLOR: &[u8] = include_bytes!(env!("DEADOS_R32_COLOR"));

#[test]
fn packed_programs_use_the_resident_layout() {
    assert!(vertex::Format::from_dxgi(2).unwrap().float4());
    assert!(!vertex::Format::from_dxgi(3).unwrap().float4());
    assert!(!vertex::Format::from_dxgi(6).unwrap().float4());
    assert!(vertex::Format::from_dxgi(28).unwrap().packed_rgba());
    for format in [30, 49, 61, 87] {
        assert!(!vertex::Format::from_dxgi(format).unwrap().packed_rgba());
    }
    let ps = Program::parse(R32_COLOR, 0).unwrap();
    let vs = Program::parse(include_bytes!(env!("DEADOS_PACKED_VERTEX")), 1).unwrap();
    assert_eq!(vs.stream_inputs(&ps), Some((0, 1)));
    let sample = Program::parse(RGB_SAMPLE, 0).unwrap();
    assert_eq!(vs.stream_inputs(&sample), Some((0, 1)));
    assert!(
        vs.stream_inputs(&Program::parse(RGB_READ, 0).unwrap())
            .is_none()
    );
    assert!(
        Program::parse(RGB_UV, 1)
            .unwrap()
            .stream_inputs(&sample)
            .is_none()
    );
    assert!(vertex::Format::from_dxgi(16).unwrap().float2());
    for format in [2, 6, 28, 41] {
        assert!(!vertex::Format::from_dxgi(format).unwrap().float2());
    }
    let cs = Compute::parse(include_bytes!(env!("DEADOS_PACKED_RAW"))).unwrap();
    let run = cs.dense_stream([256, 1], &[]).unwrap();
    assert!(run.second.is_none());
    let (slot, n, ops) = (run.first, run.count, run.ops);
    assert_eq!((slot, n, ops[0]), (0, 16384, [30, 1]));
}
const R32_READ: &[u8] = include_bytes!(env!("DEADOS_R32_READ"));
const RGB_VERTEX: &[u8] = include_bytes!(env!("DEADOS_RGB_VERTEX"));
const RGB_UV: &[u8] = include_bytes!(env!("DEADOS_RGB_UV"));
const RGB_SAMPLE: &[u8] = include_bytes!(env!("DEADOS_RGB_SAMPLE"));
const RGB_READ: &[u8] = include_bytes!(env!("DEADOS_RGB_READ"));
const BC_SIGNED: &[u8] = include_bytes!(env!("DEADOS_BC_SIGNED"));
const R8_VERTEX: &[u8] = include_bytes!(env!("DEADOS_R8_VERTEX"));
const A8_VERTEX: &[u8] = include_bytes!(env!("DEADOS_A8_VERTEX"));
const R16_VERTEX: &[u8] = include_bytes!(env!("DEADOS_R16_VERTEX"));
const TR_COMPUTE: &[u8] = include_bytes!(env!("DEADOS_TR_COMPUTE"));
const FRACTIONS: &[u8] = include_bytes!(env!("DEADOS_FRACTIONS"));
const PROJECT: &[u8] = include_bytes!(env!("DEADOS_PROJECT"));
const ROUNDING: &[u8] = include_bytes!(env!("DEADOS_ROUNDING"));
const TRANSFORM: &[u8] = include_bytes!(env!("DEADOS_TRANSFORM"));
const CONVERT: &[u8] = include_bytes!(env!("DEADOS_CONVERT"));
const INTEGER: &[u8] = include_bytes!(env!("DEADOS_INTEGER"));
const VECTORS: &[u8] = include_bytes!(env!("DEADOS_VECTORS"));
const EXCHANGE: &[u8] = include_bytes!(env!("DEADOS_EXCHANGE"));
const BARS: &[u8] = include_bytes!(env!("DEADOS_BARS"));
const CS: &[u8] = include_bytes!(env!("DEADOS_CS"));

const TILES40: &[u8] = include_bytes!(env!("DEADOS_TILES40"));
const PIXEL40: &[u8] = include_bytes!(env!("DEADOS_PIXEL40"));
const MS_READ: &[u8] = include_bytes!(env!("DEADOS_MS_READ"));
const MS_OFFSET: &[u8] = include_bytes!(env!("DEADOS_MS_OFFSET"));
const MS_INFO: &[u8] = include_bytes!(env!("DEADOS_MS_INFO"));
const MS_VERTEX: &[u8] = include_bytes!(env!("DEADOS_MS_VERTEX"));
const SHADOW_READ: &[u8] = include_bytes!(env!("DEADOS_SHADOW_READ"));
const SHADOW_CMP: &[u8] = include_bytes!(env!("DEADOS_SHADOW_CMP"));
const SHADOW_OFFSET: &[u8] = include_bytes!(env!("DEADOS_SHADOW_OFFSET"));
const SHADOW_LINEAR: &[u8] = include_bytes!(env!("DEADOS_SHADOW_LINEAR"));
const SHADOW_VS: &[u8] = include_bytes!(env!("DEADOS_SHADOW_VS"));
const SHADOW_MS: &[u8] = include_bytes!(env!("DEADOS_SHADOW_MS"));
const CASCADE_READ: &[u8] = include_bytes!(env!("DEADOS_CASCADE_READ"));
const CASCADE_CMP: &[u8] = include_bytes!(env!("DEADOS_CASCADE_CMP"));
const CASCADE_MS: &[u8] = include_bytes!(env!("DEADOS_CASCADE_MS"));
const COMPUTE40: &[u8] = include_bytes!(env!("DEADOS_COMPUTE40"));
const ARRAY_LOAD: &[u8] = include_bytes!(env!("DEADOS_ARRAY_LOAD"));
const ARRAY_LEVEL: &[u8] = include_bytes!(env!("DEADOS_ARRAY_LEVEL"));
const ARRAY_INFO: &[u8] = include_bytes!(env!("DEADOS_ARRAY_INFO"));
const ARRAY_UV: &[u8] = include_bytes!(env!("DEADOS_ARRAY_UV"));
const ARRAY_PAIR: &[u8] = include_bytes!(env!("DEADOS_ARRAY_PAIR"));
const ARRAY_GRID: &[u8] = include_bytes!(env!("DEADOS_ARRAY_GRID"));
const NEIGHBOR: &[u8] = include_bytes!(env!("DEADOS_NEIGHBOR"));
const DIMENSIONS: &[u8] = include_bytes!(env!("DEADOS_DIMENSIONS"));
const FIRST_SIZE: &[u8] = include_bytes!(env!("DEADOS_FIRST_SIZE"));
const TEXEL_SIZE: &[u8] = include_bytes!(env!("DEADOS_TEXEL_SIZE"));
const DIMENSION_GRID: &[u8] = include_bytes!(env!("DEADOS_DIMENSION_GRID"));
const FILTERED: &[u8] = include_bytes!(env!("DEADOS_FILTERED"));
const TEXELS: &[u8] = include_bytes!(env!("DEADOS_TEXELS"));
const FETCH: &[u8] = include_bytes!(env!("DEADOS_FETCH"));
const PALETTE: &[u8] = include_bytes!(env!("DEADOS_PALETTE"));
const TILES: &[u8] = include_bytes!(env!("DEADOS_TILES"));
const SHIFTED: &[u8] = include_bytes!(env!("DEADOS_SHIFTED"));
const INSTANCED: &[u8] = include_bytes!(env!("DEADOS_INSTANCED"));
const VS: &[u8] = include_bytes!(env!("DEADOS_VS"));
const LAYERED: &[u8] = include_bytes!(env!("DEADOS_LAYERED"));
const DIRECTED: &[u8] = include_bytes!(env!("DEADOS_DIRECTED_UV"));
const PER_PIXEL: &[u8] = include_bytes!(env!("DEADOS_PER_PIXEL_UV"));
const SCALED: &[u8] = include_bytes!(env!("DEADOS_SCALED_UV"));
const CURVED: &[u8] = include_bytes!(env!("DEADOS_CURVED_UV"));
const LOOKUP: &[u8] = include_bytes!(env!("DEADOS_LOOKUP_UV"));
const BIASED: &[u8] = include_bytes!(env!("DEADOS_BIASED"));
const VARYINGBIAS: &[u8] = include_bytes!(env!("DEADOS_VARYINGBIAS"));
const OFFSETSAMPLE: &[u8] = include_bytes!(env!("DEADOS_OFFSETSAMPLE"));
const OFFSETLEVEL: &[u8] = include_bytes!(env!("DEADOS_OFFSETLEVEL"));
const OFFSETGRAD: &[u8] = include_bytes!(env!("DEADOS_OFFSETGRAD"));
const OFFSETLOAD: &[u8] = include_bytes!(env!("DEADOS_OFFSETLOAD"));
const SHIFTEDLOAD: &[u8] = include_bytes!(env!("DEADOS_SHIFTEDLOAD"));
const SHIFTEDLEVEL: &[u8] = include_bytes!(env!("DEADOS_SHIFTEDLEVEL"));
const SPLIT_CHANNELS: &[u8] = include_bytes!(env!("DEADOS_SPLIT_CHANNELS"));
const COMBINED: &[u8] = include_bytes!(env!("DEADOS_COMBINED"));
const TEX: &[u8] = include_bytes!(env!("DEADOS_TEXTURE"));
const PS: &[u8] = include_bytes!(env!("DEADOS_PS"));

#[test]
fn validate_container_and_stage() {
    for (blob, stage) in [
        (VS, 1),
        (INSTANCED, 1),
        (TILES, 1),
        (FETCH, 1),
        (TEXELS, 1),
        (FILTERED, 1),
        (TILES40, 1),
        (PIXEL40, 0),
        (MS_READ, 0),
        (MS_OFFSET, 0),
        (MS_INFO, 0),
        (MS_VERTEX, 1),
        (SHADOW_READ, 0),
        (SHADOW_CMP, 0),
        (SHADOW_OFFSET, 0),
        (SHADOW_LINEAR, 0),
        (SHADOW_VS, 1),
        (SHADOW_MS, 0),
        (CASCADE_READ, 0),
        (CASCADE_CMP, 0),
        (CASCADE_MS, 0),
        (ARRAY_LOAD, 0),
        (ARRAY_LEVEL, 0),
        (ARRAY_INFO, 0),
        (ARRAY_UV, 0),
        (ARRAY_PAIR, 0),
        (ARRAY_GRID, 1),
        (NEIGHBOR, 0),
        (DIMENSIONS, 0),
        (FIRST_SIZE, 0),
        (TEXEL_SIZE, 0),
        (DIMENSION_GRID, 1),
        (SHIFTED, 1),
        (PS, 0),
        (TEX, 0),
        (COMBINED, 0),
        (SPLIT_CHANNELS, 0),
        (BIASED, 0),
        (VARYINGBIAS, 0),
        (OFFSETSAMPLE, 0),
        (OFFSETLEVEL, 0),
        (OFFSETGRAD, 0),
        (OFFSETLOAD, 0),
        (SHIFTEDLOAD, 1),
        (SHIFTEDLEVEL, 1),
        (SCALED, 0),
        (DIRECTED, 0),
        (PER_PIXEL, 0),
        (CURVED, 0),
        (LOOKUP, 0),
        (LAYERED, 0),
        (GS, 2),
        (LAYER_STRIP, 2),
        (LAYER_COLOR, 0),
        (VP_TRIANGLE, 2),
        (VP_COLOR, 0),
        (VP_STRIP, 2),
        (VP_MULTI, 0),
        (SAMPLE_NUMBER, 0),
        (SAMPLE_COLOR, 0),
        (SAMPLE_LINEAR, 0),
        (SAMPLE_MIXED, 0),
        (SAMPLE_ALPHA, 0),
        (OUTPUT_COVERAGE, 0),
        (SAMPLE_COVERAGE, 0),
        (SELECTED_COVERAGE, 0),
        (DEPTH_COVERAGE, 0),
        (CENTROID_COLOR, 0),
        (CENTROID_LINEAR, 0),
        (PIXEL_LINEAR, 0),
        (CENTROID_GRADIENT, 0),
        (CENTROID_MIXED, 0),
        (CENTROID_MASK, 0),
        (PIXEL_POSITION, 0),
        (POSITION_XY, 0),
        (CENTROID_POSITION, 0),
        (POSITION_DELTA, 0),
        (SAMPLE_POSITION, 0),
        (MIXED_POSITION, 0),
        (FACE_COLOR, 0),
        (FACE_TINT, 0),
        (FACE_BITS, 0),
        (FACE_SAMPLE, 0),
        (FACE_MASK, 0),
        (PRIMITIVE_COLOR, 0),
        (PRIMITIVE_SAMPLE, 0),
        (PRIMITIVE_STRIP, 2),
        (PRIMITIVE_OUTPUT, 0),
        (WRITE_DEPTH, 0),
        (COLOR_DEPTH, 0),
        (RAMP_DEPTH, 0),
        (SAMPLE_DEPTH, 0),
        (MASKED_DEPTH, 0),
        (ALPHA_CLIP, 0),
        (VECTOR_CLIP, 0),
        (DISCARD_FACE, 0),
        (DISCARD_ONLY, 0),
        (DISCARD_GRADIENT, 0),
        (DISCARD_ALL, 0),
        (DISCARD_ZERO, 0),
        (DISCARD_GE, 0),
        (DISCARD_SAMPLE, 0),
        (BRANCH_NESTED, 0),
        (BRANCH_ZERO, 0),
        (BRANCH_GRADIENT, 0),
        (BRANCH_DEPTH, 0),
        (BRANCH_SAMPLE, 0),
        (BRANCH_VERTEX, 1),
        (BRANCH_GEOMETRY, 2),
        (BRANCH_TEXTURE, 0),
        (RETURN_NESTED, 0),
        (RETURN_TEXTURE, 0),
        (RETURN_DEPTH, 0),
        (RETURN_SAMPLE, 0),
        (RETURN_VERTEX, 1),
        (RETURN_GEOMETRY, 2),
        (RETURN_ZERO, 0),
        (LOOP_COLOR, 0),
        (LOOP_SKIP, 0),
        (LOOP_NESTED, 0),
        (LOOP_RETURN, 0),
        (LOOP_TEXTURE, 0),
        (LOOP_SAMPLE, 0),
        (LOOP_VERTEX, 1),
        (LOOP_GEOMETRY, 2),
        (SWITCH_COLOR, 0),
        (SWITCH_BITS, 0),
        (SWITCH_NESTED, 0),
        (SWITCH_LOOP, 0),
        (SWITCH_LOOP_INSIDE, 0),
        (SWITCH_CLIP, 0),
        (SWITCH_TEXTURE, 0),
        (SWITCH_SAMPLE, 0),
        (SWITCH_VERTEX, 1),
        (SWITCH_GEOMETRY, 2),
        (DOT_COLOR, 0),
        (DOT_LIGHTING, 0),
        (DOT_DEPTH, 0),
        (DOT_TEXTURE, 0),
        (DOT_SAMPLE, 0),
        (DOT_VERTEX, 1),
        (DOT_GEOMETRY, 2),
        (ROOT_NORMAL, 0),
        (ROOT_INVERSE, 0),
        (ROOT_CLAMP, 0),
        (ROOT_SIGNED, 0),
        (ROOT_DEPTH, 0),
        (ROOT_TEXTURE, 0),
        (ROOT_SAMPLE, 0),
        (ROOT_VERTEX, 1),
        (ROOT_GEOMETRY, 2),
        (FRAC_MODES, 0),
        (FRAC_WRAP, 0),
        (FRAC_MIRROR, 0),
        (FRAC_DEPTH, 0),
        (FRAC_TEXTURE, 0),
        (FRAC_SAMPLE, 0),
        (FRAC_VERTEX, 1),
        (FRAC_GEOMETRY, 2),
        (CMP_PAIRS, 0),
        (CMP_VECTOR, 0),
        (CMP_GATE, 0),
        (CMP_CLIP, 0),
        (CMP_TEXTURE, 0),
        (CMP_SAMPLE, 0),
        (CMP_VERTEX, 1),
        (CMP_GEOMETRY, 2),
        (IC_PAIRS, 0),
        (IC_VECTOR, 0),
        (IC_LOOP, 0),
        (IC_SAMPLE, 0),
        (IC_VERTEX, 1),
        (IC_GEOMETRY, 2),
        (BW_SHIFT, 0),
        (BW_LOGIC, 0),
        (BW_VECTOR, 0),
        (BW_LOOP, 0),
        (BW_SAMPLE, 0),
        (BW_VERTEX, 1),
        (BW_GEOMETRY, 2),
        (IM_PRODUCTS, 0),
        (IM_BOUNDS, 0),
        (IM_DIVIDE, 0),
        (IM_VECTOR, 0),
        (IM_LOOP, 0),
        (IM_SAMPLE, 0),
        (IM_VERTEX, 1),
        (IM_GEOMETRY, 2),
        (TR_EXP, 0),
        (TR_LOG, 0),
        (TR_SIN, 0),
        (TR_COS, 0),
        (TR_PAIR, 0),
        (TR_MODS, 0),
        (TR_POWER, 0),
        (TR_DEPTH, 0),
        (TR_SAMPLE, 0),
        (TR_VERTEX, 1),
        (TR_GEOMETRY, 2),
        (GA_DIVIDE, 2),
        (GA_SIGNED, 2),
        (GA_UNSIGNED, 2),
        (GA_CLAMP, 2),
        (GA_VERTEX, 1),
        (GA_PIXEL, 0),
        (GA_SAMPLE, 0),
        (GT_LOAD, 2),
        (GT_LEVEL, 2),
        (GT_INFO, 2),
        (GT_ARRAY, 2),
        (GT_BUFFER, 2),
        (GT_SHADOW, 2),
        (GT_MS, 2),
        (GP_EXPAND, 2),
        (GP_ENDS, 2),
        (GP_EDGES, 2),
        (GP_LOOP, 2),
        (GJ_LINE, 2),
        (GJ_TRIANGLE, 2),
        (GJ_LOOP, 2),
        (GJ_FACE, 2),
        (GJ_ID, 2),
        (VF_VERTEX, 1),
        (VF_SHORT, 1),
        (VI_UINT, 1),
        (VI_SINT, 1),
        (VI_MIXED, 1),
        (TB_FLOAT, 1),
        (TB_SINT, 1),
        (TB_UINT, 1),
        (TB_GEOMETRY, 2),
        (TB_PIXEL, 0),
        (CV_VERTEX, 1),
        (CV_GEOMETRY, 2),
        (CV_PIXEL, 0),
        (CV_PARTIAL, 0),
        (FLAT_VERTEX, 1),
        (FLAT_GEOMETRY, 2),
        (FLAT_PIXEL, 0),
        (FLAT_MIXED, 0),
        (FLAT_SAMPLE, 0),
        (CBG_VERTEX, 1),
        (CBG_GEOMETRY, 2),
        (CBG_PIXEL, 0),
        (DYN_VERTEX, 1),
        (DYN_GEOMETRY, 2),
        (DYN_PIXEL, 0),
        (ICB_VERTEX, 1),
        (ICB_GEOMETRY, 2),
        (ICB_PIXEL, 0),
    ] {
        assert!(Program::parse(blob, stage).is_some());
        assert!(Program::parse(blob, stage ^ 1).is_none());
        for len in 0..blob.len() {
            assert!(Program::parse(&blob[..len], stage).is_none());
        }
        let mut damaged = blob.to_vec();
        damaged[32..36].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Program::parse(&damaged, stage).is_none());
        // A single damaged byte must never lead to a register or slice panic.
        for i in 0..blob.len() {
            let mut mutated = blob.to_vec();
            mutated[i] ^= 0xff;
            if let Some(p) = Program::parse(&mutated, stage) {
                if stage == 2 {
                    p.run_geometry(&[ZERO; 6], 0, &ZERO, &[], |_, _| [0.; 4], |_| Some(()))
                        .unwrap();
                } else {
                    p.run(&ZERO, &ZERO);
                }
            }
        }
    }
}

#[test]
fn graphics_registers_link_across_both_shader_models() {
    let ps = Program::parse_for_level(IO_PIXEL, 0, 0xa000).unwrap();
    assert_eq!(ps.inputs.flat, 1u32 << 31);
    assert_eq!(ps.screen_linear, 1u32 << 30);
    for (level, vertex, geometry, last, expected) in [
        (0xa000, IO_VERTEX, IO_GEOMETRY, 15, 1 + 15 + 14 + 14 + 15),
        (
            0xa100,
            IO_WIDE_VERTEX,
            IO_WIDE_GEOMETRY,
            31,
            1 + 15 + 29 + 30 + 42,
        ),
    ] {
        let vs = Program::parse_for_level(vertex, 1, level).unwrap();
        let gs = Program::parse_for_level(geometry, 2, level).unwrap();
        assert!(gs.inputs.links(&vs.outputs, false));
        assert!(ps.inputs.links(&gs.outputs, true));
        assert_eq!(ps.inputs.links(&vs.outputs, false), last == 31);
        let mut input = ZERO;
        for (i, v) in input.iter_mut().enumerate() {
            *v = [i as f32; 4];
        }
        let v = vs.run(&input, &ZERO);
        assert_eq!(v[last], input[last]);
        let mut calls = 0;
        gs.run_geometry(
            &[v; 3],
            0,
            &ZERO,
            &[],
            |_, _| unreachable!(),
            |mut triangle| {
                calls += 1;
                let r = ps.inputs.flat.trailing_zeros() as usize;
                let tag = triangle[0][r];
                triangle[1][r] = [f32::NAN; 4];
                ps.inputs.apply_flat(&mut triangle);
                assert_eq!(triangle[1][r], tag);
                let out = ps.run(&triangle[1], &ZERO);
                assert!((out[0][2] * 255. - expected as f32).abs() < 0.00002);
                Some(())
            },
        )
        .unwrap();
        assert_eq!(calls, 1);
    }
}

#[test]
fn stream_output_can_pack_the_last_sixteen_varyings() {
    let vs = Program::parse(IO_WIDE_VERTEX, 1).unwrap();
    let entries: [_; 16] = core::array::from_fn(|i| packing::Entry {
        stream: 0,
        name: c"TEXCOORD".as_ptr().cast(),
        index: i as u32 + 15,
        start: 0,
        count: 4,
        slot: 0,
    });
    // SAFETY: all entries refer to the same terminated static string.
    let decl = unsafe { packing::Declaration::resolve(&vs.outputs, &entries, &[], true) }.unwrap();
    let mut bytes = [0u8; 256];
    let mut filled = 0;
    let mut writer = packing::Writer {
        decl: &decl,
        targets: [Some((&mut bytes, &mut filled)), None, None, None],
    };
    let input = core::array::from_fn(|i| [i as f32; 4]);
    assert!(writer.primitive(&[vs.run(&input, &ZERO)]));
    assert_eq!(filled, 256);
    for (i, word) in bytes.chunks_exact(4).enumerate() {
        assert_eq!(word, ((16 + i / 4) as f32).to_le_bytes());
    }
}

#[test]
fn high_pixel_inputs_select_their_own_evaluation_points() {
    // Use centroid on v29 and sample frequency on screen-linear v30.
    let ps = edit_shader(IO_PIXEL, |code| code[0] = 0x41);
    let ps = change_word(&ps, &[0x3001062, 0x101042, 29], 0, 0x3001862);
    let ps = change_word(&ps, &[0x3002062, 0x101012, 30], 0, 0x3003862);
    let ps = Program::parse(&ps, 0).unwrap();
    assert!(ps.sample_frequency());
    assert_eq!(ps.interpolation_point(29, 1, 2, 3), 2);
    assert_eq!(ps.interpolation_point(30, 1, 2, 3), 3);
    for r in [1, 5, 6, 15, 31] {
        assert_eq!(ps.interpolation_point(r, 1, 2, 3), 1);
    }
}

#[test]
fn shader_register_limits_apply_to_signatures_declarations_and_operands() {
    for (blob, stage) in [(IO_WIDE_VERTEX, 1), (IO_WIDE_GEOMETRY, 2)] {
        assert!(Program::parse_for_level(blob, stage, 0xa000).is_none());
        let downlevel = edit_shader(blob, |code| code[0] -= 1);
        assert!(Program::parse(&downlevel, stage).is_none());
    }
    for invalid in [
        change_word(IO_PIXEL, &[30, 0, 3, 31, 0x80f], 3, 32),
        change_word(IO_PIXEL, &[0x3000862, 0x101082, 31], 2, 32),
        change_word(IO_PIXEL, &[0x10103a, 31], 1, 32),
        change_word(IO_PIXEL, &[0x10103a, 31], 1, 28), // in signature but undeclared
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
    let missing = change_word(IO_GEOMETRY, &[0x1020f2, 31, 0x201e46, 0, 15], 1, 30);
    assert!(Program::parse(&missing, 2).is_none());
}

#[test]
fn float_target_programs_preserve_non_normalized_colors() {
    let vs = Program::parse_for_level(R32_VERTEX, 1, 0xa000).unwrap();
    let ps = Program::parse_for_level(R32_COLOR, 0, 0xa000).unwrap();
    let load = Program::parse_for_level(R32_READ, 0, 0xa000).unwrap();
    assert!(ps.inputs.links(&vs.outputs, false));
    assert!(load.inputs.links(&vs.outputs, false));
    for (id, value) in [-5.125, 2.875, 2.875, 10.875].into_iter().enumerate() {
        let vertex = vs.run(&vs.vertex_inputs(id as u32, 0), &ZERO);
        let green = [6.25, 2.25, -1.75, -5.75][id];
        let blue = [2.125, 4.125, -1.875, 0.125][id];
        assert_eq!(ps.run(&vertex, &ZERO)[0], [value, green, blue, 0.5]);
    }
    let input = [0., 1., 2., 3.].map(|x| {
        let mut v = ZERO;
        v[0] = [x + 0.5, 0.5, 0., 1.];
        v
    });
    let outputs = load.run_quad(&input, &ZERO, |slot, read| {
        assert_eq!(slot, 0);
        let TextureRead::Load([x, 0, 0, 0]) = read else {
            panic!()
        };
        [2. * x as f32 - 2.125, 0., 0., 1.]
    });
    assert_eq!(outputs.map(|o| o[0][0]), [-1.125, 0.875, 2.875, 4.875]);
}

#[test]
fn r8_strip_links_and_preserves_both_ramps_and_source_alpha() {
    let vs = Program::parse_for_level(R8_VERTEX, 1, 0xa000).unwrap();
    let ps = Program::parse_for_level(R32_COLOR, 0, 0xa000).unwrap();
    assert!(ps.inputs.links(&vs.outputs, false));
    for (id, code) in [8, 48, 80, 120].into_iter().enumerate() {
        let vertex = vs.run(&vs.vertex_inputs(id as u32, 0), &ZERO);
        let color = ps.run(&vertex, &ZERO)[0];
        assert_eq!(unorm::quantize(color[0], 255), code);
        assert_eq!(unorm::quantize(color[1], 255), [126, 46, 174, 94][id]);
        assert_eq!(color[3], 0.5);
    }
}

#[test]
fn alpha_strip_places_the_ramp_in_the_fourth_component() {
    let vs = Program::parse_for_level(A8_VERTEX, 1, 0xa000).unwrap();
    let ps = Program::parse_for_level(R32_COLOR, 0, 0xa000).unwrap();
    assert!(ps.inputs.links(&vs.outputs, false));
    for (id, alpha) in [8, 48, 80, 120].into_iter().enumerate() {
        let vertex = vs.run(&vs.vertex_inputs(id as u32, 0), &ZERO);
        let color = ps.run(&vertex, &ZERO)[0];
        assert_eq!(unorm::quantize(color[3], 255), alpha);
        assert_ne!(color[0], color[3]);
    }
}

#[test]
fn r16_strip_preserves_low_bits_and_source_alpha() {
    let vs = Program::parse_for_level(R16_VERTEX, 1, 0xa000).unwrap();
    let ps = Program::parse_for_level(R32_COLOR, 0, 0xa000).unwrap();
    assert!(ps.inputs.links(&vs.outputs, false));
    for (id, code) in [994, 1034, 1018, 1058].into_iter().enumerate() {
        let vertex = vs.run(&vs.vertex_inputs(id as u32, 0), &ZERO);
        let color = ps.run(&vertex, &ZERO)[0];
        let codes = color.map(|v| unorm::quantize(v, unorm::MAX16));
        let green = [30002, 29922, 30050, 29970][id];
        let blue = [58000, 58120, 57976, 58096][id];
        assert_eq!(codes, [code, green, blue, 32768]);
        assert_eq!(color[3], 0.5);
    }
}

#[test]
fn rgb10_shader_paths_preserve_packed_components() {
    let vs = Program::parse_for_level(RGB_VERTEX, 1, 0xa000).unwrap();
    let ps = Program::parse_for_level(R32_COLOR, 0, 0xa000).unwrap();
    let uv = Program::parse_for_level(RGB_UV, 1, 0xa000).unwrap();
    let sample = Program::parse_for_level(RGB_SAMPLE, 0, 0xa000).unwrap();
    let load = Program::parse_for_level(RGB_READ, 0, 0xa000).unwrap();
    assert!(ps.inputs.links(&vs.outputs, false));
    assert!(load.inputs.links(&vs.outputs, false));
    assert!(sample.inputs.links(&uv.outputs, false));
    let input = [0, 1, 2, 3].map(|id| {
        let vertex = vs.run(&vs.vertex_inputs(id, 0), &ZERO);
        let color = ps.run(&vertex, &ZERO)[0];
        let x = id & 1;
        let y = id >> 1;
        assert_eq!(
            vertex::rgb10_channels(packed::pack(color)),
            [
                (x * 16).saturating_sub(1),
                199 + y * 16,
                999 - 16 * (x + y),
                2
            ]
        );
        uv.run(&uv.vertex_inputs(id, 0), &ZERO)
    });
    let words = [0x8000_0001, 0x7ff0_0401, 0x000f_fc00, 0xffff_ffff];
    let out = sample.run_quad(&input, &ZERO, |slot, read| {
        let TextureRead::Sample {
            sampler,
            uv: [x, y],
            ..
        } = read
        else {
            panic!()
        };
        assert_eq!((slot, sampler), (0, 0));
        vertex::rgb10_unorm(words[x as usize + 2 * y as usize])
    });
    assert_eq!(out.map(|o| packed::pack(o[0])), words);
}

#[test]
fn signed_texture_probe_keeps_negative_loads_and_samples() {
    let vs = Program::parse_for_level(RGB_UV, 1, 0xa000).unwrap();
    let ps = Program::parse_for_level(BC_SIGNED, 0, 0xa000).unwrap();
    assert!(ps.inputs.links(&vs.outputs, false));
    let input = [0, 1, 2, 3].map(|id| vs.run(&vs.vertex_inputs(id, 0), &ZERO));
    let out = ps.run_quad(&input, &ZERO, |slot, read| match (slot, read) {
        (0, TextureRead::Load(_)) => [-1., 0.5, 0., 1.],
        (11, TextureRead::Sample { sampler: 0, .. }) => [1., -0.5, 0., 1.],
        _ => panic!(),
    });
    assert_eq!(out.map(|o| o[0]), [[0., 0.75, 1., 0.25]; 4]);
}

#[test]
fn eight_color_outputs_keep_separate_lanes() {
    let vs = Program::parse_for_level(MRT_VERTEX, 1, 0xa000).unwrap();
    let ps = Program::parse_for_level(MRT_PIXEL, 0, 0xa000).unwrap();
    assert!(ps.inputs.links(&vs.outputs, false));
    assert!(ps.pixel_expression(&ZERO).is_none());
    let quad = ps.run_quad(&[ZERO; 4], &ZERO, |_, _| unreachable!());
    for outputs in quad {
        for i in 0..8 {
            assert!(ps.outputs.values[i].is_some());
            assert_eq!(
                ps.output_colors(i, &[ZERO; 3], &ZERO),
                Some([outputs[i]; 3])
            );
            let bytes = outputs[i].map(|v| (v * 255.).round() as usize);
            assert_eq!(bytes, [16 + i, 32 + 2 * i, 64 + 3 * i, 128 + i]);
        }
    }
}

#[test]
fn sparse_last_color_output_does_not_alias_target_zero() {
    let ps = Program::parse_for_level(MRT_LAST, 0, 0xa000).unwrap();
    assert!(ps.outputs.values[..7].iter().all(Option::is_none));
    assert!(ps.outputs.values[7].is_some());
    assert!(ps.pixel_expression(&ZERO).is_none());
    assert!(ps.affine(&[ZERO; 3], &ZERO).is_none());
    let out = ps.run(&ZERO, &ZERO);
    assert_eq!(ps.output_colors(0, &[ZERO; 3], &ZERO), None);
    assert_eq!(ps.output_colors(7, &[ZERO; 3], &ZERO), Some([out[7]; 3]));
    assert_eq!(out[7].map(|v| (v * 255.).round() as u8), [1, 2, 3, 4]);
    assert_eq!(out[0], [0.; 4]);
}

#[test]
fn color_output_signatures_and_writes_stop_at_slot_seven() {
    let signature = &[0x20, 7, 0, 3, 7, 15];
    let decl = &[0x3000065, 0x1020f2, 7];
    let write = &[0x8000036, 0x1020f2, 7];
    // Move the entire signature, declaration and write one past the limit.
    let past = change_word(MRT_LAST, signature, 1, 8);
    let past = change_word(&past, &[0x20, 8, 0, 3, 7, 15], 4, 8);
    let past = change_word(&past, decl, 2, 8);
    let past = change_word(&past, write, 2, 8);
    for invalid in [
        past,
        change_word(MRT_LAST, signature, 1, 6),
        change_word(MRT_LAST, decl, 2, 8),
        change_word(MRT_LAST, write, 2, 8),
        change_word(MRT_PIXEL, write, 2, 6),        // missing o7
        change_word(MRT_PIXEL, write, 1, 0x102072), // missing o7.w
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
}

#[test]
fn embedded_constants_are_private_to_each_shader() {
    let vs = Program::parse_for_level(ICB_VERTEX, 1, 0xa000).unwrap();
    let gs = Program::parse_for_level(ICB_GEOMETRY, 2, 0xa000).unwrap();
    let mut blob = ICB_PIXEL.to_vec();
    let ps = Program::parse_for_level(&blob, 0, 0xa000).unwrap();
    blob.fill(0);
    assert!(gs.inputs.links(&vs.outputs, false));
    assert!(ps.inputs.links(&gs.outputs, true));
    let vertices = [0, 1, 2, 3].map(|i| {
        let mut v = ZERO;
        v[0] = [(i & 1) as f32 * 0.25, (i >> 1) as f32 * 0.25, 0., 1.];
        let out = vs.run_vertex(&v, &ZERO, &[], |_, _| unreachable!());
        assert_eq!(out[1][0], [3., 0., 2., 1.][i]);
        assert_eq!(out[1][1], [19., 29., 21., 27.][i]);
        out
    });
    let mut calls = 0;
    gs.run_geometry(
        &vertices[..3],
        0,
        &ZERO,
        &[],
        |_, _| unreachable!(),
        |triangle| {
            calls += 1;
            for v in triangle {
                assert_eq!(v[1][2], 32.);
            }
            Some(())
        },
    )
    .unwrap();
    assert_eq!(calls, 1);
    let inputs = [0., 1., 2., 3.].map(|x| {
        let mut input = ZERO;
        input[0][0] = x;
        input[1][2] = 32.;
        input
    });
    for (start, terms) in [
        (0, [8., 115., 114., 25.]),
        (4, [128., 47., 46., 156.]),
        (7, [156., 0., 0., 0.]),
        (65536, [0.; 4]),
    ] {
        let mut cb = ZERO;
        cb[0][0] = f32::from_bits(start);
        let out = ps.run_quad(&inputs, &cb, |_, _| unreachable!());
        for i in 0..4 {
            assert!((out[i][0][2] * 255. - 32. - terms[i]).abs() < 0.00002);
        }
    }
}

#[test]
fn compute_embedded_constants_keep_raw_bits() {
    let mut blob = ICB_COMPUTE.to_vec();
    let cs = Compute::parse_for_level(&blob, 0xa000).unwrap();
    blob.fill(0);
    let keys = [
        0x7fc00123, 0x80000000, 0xffffffff, 0x13579bdf, 0x01234567, 0xff800000, 0x80000001,
        0x76543210,
    ];
    let bias = [3, 5, 7, 11, 13, 17, 19, 23];
    let input: [u32; 24] = core::array::from_fn(|i| (i as u32).wrapping_mul(0x90080071));
    let mut out = [0xabad1dea; 26];
    cs.dispatch([3, 1], &[], [&input], &mut out[1..25]).unwrap();
    for i in 0..24 {
        assert_eq!(
            out[i + 1],
            (input[i] ^ keys[i % 8]).wrapping_add(bias[(i + 3) % 8])
        );
    }
    assert_eq!([out[0], out[25]], [0xabad1dea; 2]);
}

#[test]
fn embedded_constants_validate_the_block_and_selectors() {
    for blob in [ICB_PIXEL, ICB_COMPUTE] {
        let rejects = |bytes: &[u8]| {
            if blob == ICB_PIXEL {
                assert!(Program::parse(bytes, 0).is_none());
            } else {
                assert!(Compute::parse(bytes).is_err());
            }
        };
        let header = [0x1835, 34];
        for words in [0, 1, 2, 3, 33, 16390, u32::MAX] {
            rejects(&change_word(blob, &header, 1, words));
        }
        rejects(&change_word(blob, &header, 0, 0x2035)); // unsupported custom data
        for location in [0, 1, 2] {
            let modified = edit_shader(blob, |code| {
                let at = code.iter().position(|&w| w == 0x1835).unwrap();
                let table = code[at..at + 34].to_vec();
                match location {
                    0 => {
                        code.drain(at..at + 34);
                    }
                    1 => {
                        code.splice(at..at, table);
                    }
                    _ => {
                        code.drain(at..at + 34);
                        let ret = code.len() - 1;
                        code.splice(ret..ret, table);
                    }
                }
            });
            rejects(&modified);
        }
        rejects(&edit_shader(blob, |code| code.truncate(12)));
    }
    let test = [0x90903a, 0x10000a, 0];
    for invalid in [
        change_word(ICB_PIXEL, &test, 1, 0x10003a), // unwritten component
        change_word(ICB_PIXEL, &test, 1, 0x10100a), // input selector
        change_word(ICB_PIXEL, &test, 2, 1),
        change_word(ICB_PIXEL, &[0x90902a, 0x10000a, 0], 2, u32::MAX),
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
    let read = [0x90900a, 0x10001a, 0];
    for invalid in [
        change_word(ICB_COMPUTE, &read, 1, 0x10003a),
        change_word(ICB_COMPUTE, &read, 2, 1),
    ] {
        assert!(Compute::parse(&invalid).is_err());
    }
}

#[test]
fn embedded_array_indices_stop_before_the_first_instruction_literal() {
    let shader = |rows: usize, base: u32, relative: bool| {
        edit_shader(ICB_VERTEX, |code| {
            let at = code.iter().position(|&w| w == 0x1835).unwrap();
            let mut table = vec![0; 2 + 4 * rows];
            table[..2].copy_from_slice(&[0x1835, (2 + 4 * rows) as u32]);
            table[2 + 4 * (rows - 1)..][..2].copy_from_slice(&[0x7fc01234, 0x80000001]);
            code.splice(at..at + 18, table);
            let mov = code.iter().position(|&w| w == 0x909046).unwrap() - 3;
            if relative {
                code.splice(
                    mov..mov + 6,
                    [0x07000036, 0x102032, 1, 0xd09046, base, 0x10000a, 0],
                );
            } else {
                code.splice(mov..mov + 6, [0x05000036, 0x102032, 1, 0x109046, base]);
            }
        })
    };
    let fixed = Program::parse(&shader(4096, 4095, false), 1).unwrap();
    let indexed = Program::parse(&shader(4096, 4094, true), 1).unwrap();
    let read = |p: &Program, x| {
        let mut v = ZERO;
        v[0][0] = x;
        p.run(&v, &ZERO)[1].map(f32::to_bits)
    };
    let last = [0x7fc01234, 0x80000001, 7f32.to_bits(), 1f32.to_bits()];
    assert_eq!(read(&fixed, 0.), last);
    assert_eq!(read(&indexed, 0.25), last);
    // The following MUL has a nonzero literal at index 4096 in the pool.
    assert_eq!(&read(&indexed, 0.5)[..2], &[0, 0]);
    for invalid in [
        shader(4097, 0, false),
        shader(4096, 4096, true),
        shader(4096, 4096, false),
    ] {
        assert!(Program::parse(&invalid, 1).is_none());
    }
}

#[test]
fn compute_embedded_constants_allow_fixed_and_base_plus_relative_indices() {
    let shader = |base| {
        edit_shader(ICB_COMPUTE, |code| {
            let xor = code.iter().position(|&w| w == 0x08000057).unwrap();
            code[xor] = 0x07000057;
            code.splice(xor + 5..xor + 8, [0x10900a, 7]);
            let add = code.iter().position(|&w| w == 0x90901a).unwrap() - 5;
            code[add] = 0x0900001e;
            code.splice(add + 5..add + 8, [0xd0901a, base, 0x10001a, 0]);
        })
    };
    let cs = Compute::parse(&shader(1)).unwrap();
    let mut output = [0; 8];
    cs.dispatch([1, 1], &[], [&[0; 8]], &mut output).unwrap();
    assert_eq!(
        output,
        [13, 17, 19, 23, 0, 5, 7, 11].map(|n| 0x76543210 + n)
    );
    assert!(Compute::parse(&shader(8)).is_err());
}

#[test]
fn indexed_constants_select_matrix_rows_and_geometry_colors() {
    let vs = Program::parse_for_level(DYN_VERTEX, 1, 0xa000).unwrap();
    let gs = Program::parse_for_level(DYN_GEOMETRY, 2, 0xa000).unwrap();
    assert!(gs.inputs.links(&vs.outputs, false));
    let matrices: [_; 16] = core::array::from_fn(|i| [1., 2., 3., i as f32]);
    let palette: [_; 9] = core::array::from_fn(|i| [i as f32, 3., 0., 1.]);
    let rows: [_; 5] = core::array::from_fn(|i| [0., (i * 17) as f32, 0., 0.]);
    let mut constants = program::ConstantBuffers::default();
    constants[5] = &matrices;
    constants[6] = &palette;
    constants[13] = &rows;
    let vertices = [0, 1, 2, 3].map(|i| {
        let mut v = ZERO;
        let x = (i & 1) as f32 / 4.;
        let y = (i >> 1) as f32 / 4.;
        v[0] = [x, y, 0.5, 1.];
        let out = vs.run_vertex(&v, &constants, &[], |_, _| unreachable!());
        assert_eq!(
            out[0],
            core::array::from_fn(|r| x + y * 2. + 1.5 + (4 * i + r) as f32)
        );
        assert_eq!(out[1], palette[1 + i]);
        out
    });
    let mut draws = 0;
    gs.run_geometry(
        &vertices[1..],
        0,
        &constants,
        &[],
        |_, _| unreachable!(),
        |out| {
            draws += 1;
            for (i, v) in out.iter().enumerate() {
                assert_eq!(v[0], vertices[i + 1][0]);
                assert_eq!(v[1][2], 3. + rows[i + 2][1]);
            }
            Some(())
        },
    )
    .unwrap();
    assert_eq!(draws, 1);
}

#[test]
fn indexed_constant_reads_and_predicates_are_per_lane() {
    let ps = Program::parse_for_level(DYN_PIXEL, 0, 0xa000).unwrap();
    let mut data = vec![[0.; 4]; 4096];
    data[0][1] = 37.;
    data[4094][1] = 41.;
    data[4095][1] = 61.;
    let input = [0, 1, 2, 3].map(|i| {
        let mut v = ZERO;
        v[0][0] = i as f32;
        v[1][2] = 10.;
        v
    });
    for (base, expected) in [(4094, [41., 61., 0., 0.]), (u32::MAX, [0., 37., 0., 0.])] {
        let mut terms = [[0.; 4]; 9];
        terms[0][0] = f32::from_bits(base);
        for i in 0..4 {
            terms[i + 1][2] = i as f32;
            terms[i + 1][3] = f32::from_bits((i & 1) as u32);
        }
        let mut constants = program::ConstantBuffers::default();
        constants[6] = &terms;
        constants[13] = &data;
        let out = ps.run_quad(&input, &constants, |_, _| unreachable!());
        for i in 0..4 {
            let blue = 10. + expected[i] - i as f32 + 97. * (i & 1) as f32;
            assert!((out[i][0][2] * 255. - blue).abs() < 0.00002);
        }
    }
}

#[test]
fn indexed_constants_require_a_matching_declaration_and_initialized_index() {
    let decl = [0x04000859, 0x208e46, 13, 4096];
    let fetch = [0x420801a, 13, 0x10001a, 0];
    let predicate = [0x620803a, 6, 1, 0x10000a, 0];
    let row = [0x6208e46, 5, 3, 0x10001a, 0];
    assert!(Program::parse(&change_word(DYN_PIXEL, &decl, 3, 0), 0).is_some());
    for bad in [
        change_word(DYN_PIXEL, &decl, 0, 0x04000059), // immediate only
        change_word(DYN_PIXEL, &decl, 0, 0x04001059),
        change_word(DYN_PIXEL, &fetch, 1, 14),
        change_word(DYN_PIXEL, &fetch, 1, 12),
        change_word(DYN_PIXEL, &fetch, 2, 0x10101a), // input
        change_word(DYN_PIXEL, &fetch, 2, 0x10003a), // unwritten w
        change_word(DYN_PIXEL, &fetch, 3, 1),
        change_word(DYN_PIXEL, &predicate, 0, 0x6a0803a), // relative slot
        change_word(DYN_PIXEL, &predicate, 2, 9),
        change_word(DYN_PIXEL, &predicate, 3, 0x100006), // vector
        change_word(DYN_PIXEL, &predicate, 4, u32::MAX),
    ] {
        assert!(Program::parse(&bad, 0).is_none());
    }
    for bad in [
        change_word(DYN_VERTEX, &row, 2, 16),
        change_word(DYN_VERTEX, &row, 2, u32::MAX),
        change_word(DYN_VERTEX, &row, 3, 0x10002a),
    ] {
        assert!(Program::parse(&bad, 1).is_none());
    }
}

#[test]
fn relative_indices_cannot_select_another_constant_buffer() {
    let ps = Program::parse(DYN_PIXEL, 0).unwrap();
    let mut constants = program::ConstantBuffers::default();
    let mut terms = [[0.; 4]; 9];
    terms[0][1] = f32::from_bits(4095);
    terms[1][2] = 8.;
    constants[6] = &terms;
    constants[7] = &[[31.; 4]];
    let mut input = ZERO;
    input[1][2] = 32.;
    let out = ps.run(&input, &constants)[0];
    assert!((out[2] * 255. - 32.).abs() < 0.00001);
}

#[test]
fn indexed_constant_predicates_propagate_varying_control_flow() {
    let shader = edit_shader(DYN_PIXEL, |code| {
        // Replace the ADD inside the varying IF with ddx r0.y, r0.y.
        let branch = code.iter().position(|&w| w == 0x0604001f).unwrap();
        let body = branch + 6;
        code.splice(body..body + 7, [0x0500000b, 0x100022, 0, 0x10001a, 0]);
    });
    assert!(Program::parse(&shader, 0).is_none());
    // Change the selector to a uniform register while preserving the
    // varying derivative operand. The same branch is now legal.
    let uniform = edit_shader(&shader, |code| {
        let branch = code.iter().position(|&w| w == 0x0604001f).unwrap();
        code.splice(branch..branch, [0x05000036, 0x100012, 0, 0x4001, 2]);
    });
    assert!(Program::parse(&uniform, 0).is_some());
}

#[test]
fn scalar_texture_bias_uses_the_selected_vector_in_each_lane() {
    let shader = edit_shader(BIASED, |code| {
        let decl = code.iter().position(|&w| w == 0x04000059).unwrap();
        code[decl] = 0x04000859;
        code[decl + 3] = 4;
        let sample = code.iter().position(|&w| w == 0x0c00004a).unwrap();
        code[sample] = 0x0d00004a;
        code.splice(sample + 9..sample + 12, [0x420800a, 0, 0x10003a, 31]);
        // Use the last temporary and last component as the relative index.
        code.splice(
            sample..sample,
            [0x02000068, 32, 0x0500001c, 0x100082, 31, 0x10100a, 1],
        );
    });
    let ps = Program::parse(&shader, 0).unwrap();
    let input = [0., 1., 3., 4.].map(|x| {
        let mut v = ZERO;
        v[1][0] = x;
        v
    });
    let cb = [[0.5; 4], [-1.; 4], [1.; 4], [2.; 4]];
    let out = ps.run_quad(&input, &cb, |_, read| {
        let TextureRead::Sample {
            lod: Lod::Gradients { bias, .. },
            ..
        } = read
        else {
            unreachable!()
        };
        [bias; 4]
    });
    assert_eq!(out.map(|lane| lane[0][0]), [0.5, -1., 2., 0.]);
}

#[test]
fn graphics_constant_buffers_link_at_feature_level_10() {
    let vs = Program::parse_for_level(CBG_VERTEX, 1, 0xa000).unwrap();
    let gs = Program::parse_for_level(CBG_GEOMETRY, 2, 0xa000).unwrap();
    let ps = Program::parse_for_level(CBG_PIXEL, 0, 0xa000).unwrap();
    assert!(gs.inputs.links(&vs.outputs, false));
    assert!(ps.inputs.links(&gs.outputs, true));
}

#[test]
fn graphics_constants_validate_each_declaration_and_read() {
    let decl = [0x04000059, 0x208e46, 13, 4096];
    let last = [0x20801a, 13, 4095];
    let predicate = [0x20802a, 7, 8];
    let sizes = Program::parse(CBG_PIXEL, 0).unwrap().constant_vectors;
    assert_eq!(sizes[7], 9);
    assert_eq!(sizes[11], 0);
    assert_eq!(sizes[13], 4096);
    let unknown = change_word(CBG_PIXEL, &decl, 3, 0);
    assert_eq!(Program::parse(&unknown, 0).unwrap().constant_vectors, sizes);
    for invalid in [
        change_word(&unknown, &last, 2, 4096),
        change_word(&unknown, &[0x04000059, 0x208e46, 7, 9], 2, 13),
        change_word(CBG_PIXEL, &decl, 2, 12), // duplicate
        change_word(CBG_PIXEL, &decl, 2, 14),
        change_word(CBG_PIXEL, &decl, 3, 4097),
        change_word(CBG_PIXEL, &decl, 3, 4095),
        change_word(CBG_PIXEL, &last, 1, 11),
        change_word(CBG_PIXEL, &last, 1, u32::MAX),
        change_word(CBG_PIXEL, &last, 2, 4096),
        change_word(CBG_PIXEL, &last, 2, u32::MAX),
        change_word(CBG_PIXEL, &predicate, 1, 6),
        change_word(CBG_PIXEL, &predicate, 2, 9),
        omit(CBG_PIXEL, &decl),
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
}

#[test]
fn graphics_constants_preserve_partial_bindings_and_scalar_predicates() {
    let shader = Program::parse(CBG_PIXEL, 0).unwrap();
    let mut constants = program::ConstantBuffers::default();
    let mut input = ZERO;
    input[1][2] = 3.;
    let check = |cb: &program::ConstantBuffers<'_>, expected: f32| {
        let color = shader.run(&input, cb)[0];
        assert!((color[2] * 255. - expected).abs() < 0.00002);
    };
    let mut gate = [[0.; 4]; 9];
    gate[8][2] = f32::from_bits(1);
    let mut local = [[0.; 4]; 5];
    local[4][0] = 11.;
    let mut last = vec![[0.; 4]; 4096];
    last[0][2] = 13.;
    last[4095][1] = 19.;
    check(&constants, 3.);
    constants[7] = &gate;
    constants[12] = &local;
    constants[13] = &last;
    check(&constants, 147.);
    constants[13] = &last[..1];
    check(&constants, 128.);
    constants[7] = &gate[..8];
    check(&constants, 27.);
    constants[12] = &local[..4];
    check(&constants, 16.);
}

#[test]
fn graphics_fast_paths_and_texture_bias_read_the_last_constant() {
    // Relocate these single-constant shaders from b0[0] to b13[4095].
    let relocate = |blob: &[u8], operand| {
        let blob = change_word(blob, &[0x04000059, 0x208e46, 0, 1], 2, 13);
        let blob = change_word(&blob, &[0x04000059, 0x208e46, 13, 1], 3, 4096);
        let blob = change_word(&blob, &[operand, 0, 0], 1, 13);
        let blob = change_word(&blob, &[operand, 13, 0], 2, 4095);
        Program::parse(&blob, 0).unwrap()
    };
    let pixel = relocate(PS, 0x208e46);
    let texture = relocate(TEX, 0x208e46);
    let biased = relocate(BIASED, 0x20800a);
    let mut v = ZERO;
    v[1] = [0.25, 0.5, 0.75, 1.];
    let mut data = vec![[0.; 4]; 4096];
    for tint in [[1.; 4], [0.5, 2., 1., 1.]] {
        data[4095] = tint;
        let mut constants = program::ConstantBuffers::default();
        constants[13] = &data;
        let colors = pixel.affine(&[v; 3], &constants).unwrap();
        assert_eq!(colors, [pixel.run(&v, &constants)[0]; 3]);
        assert_eq!(colors[0][0], 0.75 * tint[0]);
        assert_eq!(
            texture.texture_input(&[v; 3], &constants).is_some(),
            tint == [1.; 4]
        );
        assert!(texture.pixel_expression(&constants).is_some());
        assert_eq!(
            texture.run_quad(&[v; 4], &constants, |_, _| [1.; 4])[0][0],
            tint
        );
        let out = biased.run_quad(&[v; 4], &constants, |_, read| {
            let TextureRead::Sample {
                lod: Lod::Gradients { bias, .. },
                ..
            } = read
            else {
                unreachable!()
            };
            [bias; 4]
        });
        assert_eq!(out[0][0], [tint[0]; 4]);
    }
}

#[test]
fn long_programs_use_high_temporaries_in_all_graphics_stages() {
    let vs = Program::parse_for_level(WIDE_VERTEX, 1, 0xa000).unwrap();
    let gs = Program::parse_for_level(WIDE_GEOMETRY, 2, 0xa000).unwrap();
    let ps = Program::parse_for_level(WIDE_PIXEL, 0, 0xa000).unwrap();
    assert!(gs.inputs.links(&vs.outputs, false));
    assert!(ps.inputs.links(&gs.outputs, true));
    // The pixel expression shortcut may fall back on the full interpreter.
    assert!(ps.pixel_expression(&ZERO).is_none());
    let mut v = ZERO;
    v[0] = [11u32, 13, 3, 7].map(f32::from_bits);
    let vertex = vs.run(&v, &ZERO);
    let words = vertex[1].map(f32::to_bits);
    let mut input = ZERO;
    input[0] = [11.5, 13.5, 0., 1.];
    let blue = ps.run(&input, &ZERO)[0][2];
    let xor = words.into_iter().fold(0, |a, b| a ^ b);
    assert!((blue * 255. - (xor & 255) as f32).abs() < 0.0001);
    v[0] = vertex[1];
    let twice = vs.run(&v, &ZERO)[1].map(f32::to_bits);
    let mut emitted = 0;
    gs.run_geometry(
        &[vertex],
        0,
        &ZERO,
        &[],
        |_, _| unreachable!(),
        |out| {
            assert_eq!(out[0][1].map(f32::to_bits), twice);
            emitted += 1;
            Some(())
        },
    )
    .unwrap();
    assert_eq!(emitted, 1);
}

#[test]
fn late_switch_selects_each_quad_lane_after_hundreds_of_literals() {
    let ps = Program::parse_for_level(WIDE_LOOP, 0, 0xa000).unwrap();
    // Relocate this fixture's two temporaries, including the loop counter,
    // BREAKC condition and SWITCH selector, to the end of the file.
    let high = edit_shader(WIDE_LOOP, |code| {
        let at = code.iter().position(|&w| w == 0x02000068).unwrap();
        assert_eq!(code[at + 1], 2);
        code[at + 1] = 32;
        for i in at + 2..code.len() - 1 {
            if code[i] & !0xfff == 0x100000 {
                assert!(code[i + 1] < 2);
                code[i + 1] += 30;
            }
        }
    });
    let relocated = Program::parse(&high, 0).unwrap();
    let mut arms = 0;
    for x in (0..64).step_by(4) {
        let quad = core::array::from_fn(|i| {
            let mut input = ZERO;
            input[0][0] = (x + i) as f32;
            input
        });
        let result = ps.run_quad(&quad, &ZERO, |_, _| unreachable!());
        assert_eq!(
            result,
            relocated.run_quad(&quad, &ZERO, |_, _| unreachable!())
        );
        for (i, pixel) in result.iter().enumerate() {
            let mut s = (x + i) as u32;
            for _ in 0..2 {
                for j in 0..90 {
                    s = s.wrapping_mul(1664525).wrapping_add(1013904223 + j);
                    s ^= s >> 11;
                }
                arms |= 1 << (s & 3);
                s = match s & 3 {
                    0 => s.wrapping_add(13),
                    1 => s ^ 29,
                    2 => s.wrapping_sub(11),
                    _ => s.wrapping_add(41),
                };
            }
            assert!((pixel[0][2] * 255. - (s & 255) as f32).abs() < 0.0001);
        }
    }
    assert_eq!(arms, 15);
    let duplicate = change_word(WIDE_LOOP, &[0x03000006, 0x4001, 2], 2, 1);
    assert!(Program::parse(&duplicate, 0).is_none());
}

#[test]
fn long_shader_limits_preserve_the_last_register_and_literal() {
    // Replace the body after dcl_temps. Each MOV supplies a distinct word.
    let shader = |temps: u32, reg: u32, length: usize| {
        edit_shader(WIDE_VERTEX, |code| {
            let at = code.iter().position(|&w| w == 0x02000068).unwrap();
            code.truncate(at + 1);
            code.push(temps);
            for i in 0..length - 2 {
                code.extend([0x05000036, 0x100012, reg, 0x4001, 0x7fc00000 + i as u32]);
            }
            for output in 0..2 {
                code.extend([0x05000036, 0x1020f2, output, 0x100006, reg]);
            }
            code.push(0x0100003e);
        })
    };
    let vs = Program::parse(&shader(32, 31, 4096), 1).unwrap();
    assert_eq!(
        vs.run(&ZERO, &ZERO)[1].map(f32::to_bits),
        [0x7fc00000 + 4093; 4]
    );
    for invalid in [
        shader(32, 31, 4097),
        shader(32, 32, 4),
        shader(33, 31, 4),
        shader(31, 31, 4),
    ] {
        assert!(Program::parse(&invalid, 1).is_none());
    }
    let too_few = change_word(WIDE_PIXEL, &[0x02000068, 8], 1, 7);
    assert!(Program::parse(&too_few, 0).is_none());
}

#[test]
fn flat_fields_keep_integer_words_through_geometry_and_pixel_shading() {
    let vs = Program::parse_for_level(FLAT_VERTEX, 1, 0xa000).unwrap();
    let gs = Program::parse_for_level(FLAT_GEOMETRY, 2, 0xa000).unwrap();
    let ps = Program::parse_for_level(FLAT_PIXEL, 0, 0xa000).unwrap();
    let mixed = Program::parse_for_level(FLAT_MIXED, 0, 0xa000).unwrap();
    assert!(gs.inputs.links(&vs.outputs, false));
    assert!(ps.inputs.links(&gs.outputs, true));
    assert!(mixed.inputs.links(&vs.outputs, false));
    assert!(!mixed.inputs.links(&gs.outputs, true));
    assert!(!ps.perspective_inputs_only());
    let triangle = [0, 1, 2].map(|id| {
        let v = vs.run(&vs.vertex_inputs(id, 0), &ZERO);
        assert_eq!(v[1][0].to_bits(), 0x7fc00101 + id);
        assert_eq!(v[1][1].to_bits() as i32, -2 - id as i32);
        assert_eq!(v[1][2], 7. + id as f32);
        v
    });
    let mut draws = 0;
    gs.run_geometry(
        &triangle,
        0,
        &ZERO,
        &[],
        |_, _| unreachable!(),
        |out| {
            draws += 1;
            for (i, v) in out.iter().enumerate() {
                let id = ((i + 1) % 3) as u32;
                assert_eq!(v[1][0].to_bits(), 0x7fc00101 + id);
                assert_eq!(v[1][1].to_bits() as i32, -6 - id as i32);
                assert!((ps.run(v, &ZERO)[0][2] * 255. - (17 + 6 * id) as f32).abs() < 0.00001);
            }
            Some(())
        },
    )
    .unwrap();
    assert_eq!(draws, 1);
}

#[test]
fn flat_fields_share_a_register_with_a_rasterizer_generated_id() {
    let ps = Program::parse(FLAT_MIXED, 0).unwrap();
    let id = ps.inputs.primitive.unwrap();
    assert_eq!((id.reg, id.lane), (1, 3));
    let mut quad = [ZERO; 4];
    for (i, v) in quad.iter_mut().enumerate() {
        v[1] = [
            f32::from_bits(0x7fc00101),
            f32::from_bits((-2i32) as u32),
            7.,
            0.,
        ];
        v[2][0] = i as f32;
    }
    id.broadcast(&mut quad, 2);
    let out = ps.run_quad(&quad, &ZERO, |_, _| unreachable!());
    for (i, p) in out.iter().enumerate() {
        assert!((p[0][2] * 255. - (77 + i) as f32).abs() < 0.00001);
    }
    assert!(Program::parse_for_level(FLAT_SAMPLE, 0, 0xa000).is_none());
    assert!(Program::parse(FLAT_SAMPLE, 0).unwrap().sample_frequency());
}

#[test]
fn flat_replication_preserves_bit_patterns_and_smooth_neighbors() {
    let ps = Program::parse(FLAT_MIXED, 0).unwrap();
    assert_eq!(ps.inputs.flat, 1 << 1);
    let mut triangle = [ZERO; 3];
    let words = [0x7f800001, u32::MAX, 0x80000000, 0];
    triangle[0][1] = words.map(f32::from_bits);
    for (i, v) in triangle.iter_mut().enumerate() {
        v[0][0] = i as f32;
        v[2][0] = i as f32 + 2.;
    }
    ps.inputs.apply_flat(&mut triangle);
    for (i, v) in triangle.iter().enumerate() {
        assert_eq!(v[1].map(f32::to_bits), words);
        assert_eq!(v[0][0], i as f32);
        assert_eq!(v[2][0], i as f32 + 2.);
    }
}

#[test]
fn flat_fields_require_matching_component_types_and_register_modes() {
    let vs = Program::parse(FLAT_VERTEX, 1).unwrap();
    let changed = change_word(FLAT_PIXEL, &[0, 0, 1, 1, 0x101], 2, 2);
    assert!(
        !Program::parse(&changed, 0)
            .unwrap()
            .inputs
            .links(&vs.outputs, false)
    );
    let bad = change_word(FLAT_VERTEX, &[0, 0, 2, 1, 0xd02], 2, 4);
    assert!(Program::parse(&bad, 1).is_none());
    let mut linear = FLAT_PIXEL.to_vec();
    for operand in [0x101012, 0x101022, 0x101042] {
        linear = change_word(&linear, &[0x3000862, operand, 1], 0, 0x3001062);
        assert!(Program::parse(&linear, 0).is_none());
    }
    // Both integer signatures converted to float can use linear interpolation.
    let float = change_word(&linear, &[0, 0, 1, 1, 0x101], 2, 3);
    assert!(Program::parse(&float, 0).is_none());
    let float = change_word(&float, &[0, 0, 2, 1, 0x202], 2, 3);
    assert!(Program::parse(&float, 0).is_some());

    // The same float fields must remain flat beside SV_PrimitiveID.
    let mut mixed = change_word(FLAT_MIXED, &[0, 0, 1, 1, 0x101], 2, 3);
    mixed = change_word(&mixed, &[0, 0, 2, 1, 0x202], 2, 3);
    assert!(Program::parse(&mixed, 0).is_some());
    for operand in [0x101012, 0x101022, 0x101042] {
        mixed = change_word(&mixed, &[0x3000862, operand, 1], 0, 0x3001062);
    }
    assert!(Program::parse(&mixed, 0).is_none());
}

#[test]
fn compact_varyings_link_and_execute_across_stages() {
    let vs = Program::parse_for_level(CV_VERTEX, 1, 0xa000).unwrap();
    let gs = Program::parse_for_level(CV_GEOMETRY, 2, 0xa000).unwrap();
    let ps = Program::parse_for_level(CV_PIXEL, 0, 0xa000).unwrap();
    let partial = Program::parse_for_level(CV_PARTIAL, 0, 0xa000).unwrap();
    assert!(gs.inputs.links(&vs.outputs, false));
    assert!(ps.inputs.links(&vs.outputs, false));
    assert!(ps.inputs.links(&gs.outputs, true));
    assert!(partial.inputs.links(&gs.outputs, true));
    assert_eq!(ps.screen_linear, 1 << 3);
    let triangle = [(0., 0.), (8., 0.), (0., 8.)].map(|(x, y)| {
        let mut v = ZERO;
        v[0] = [(x + 2.5) / 32., (y + 2.5) / 32., 0., 1.];
        let out = vs.run(&v, &ZERO);
        assert_eq!(out[1], [x, y, 3., 5.]);
        assert_eq!(out[2], [y, x, 11., 13.]);
        assert_eq!(ps.run(&out, &ZERO)[0][2], (68. + 2. * x + 3. * y) / 256.);
        assert_eq!(partial.run(&out, &ZERO)[0][2], (18. + y) / 256.);
        out
    });
    let mut draws = 0;
    gs.run_geometry(
        &triangle,
        0,
        &ZERO,
        &[],
        |_, _| unreachable!(),
        |p| {
            draws += 1;
            for (src, out) in triangle.iter().zip(p) {
                let [x, y, _, _] = src[1];
                assert_eq!(out[1], [x + 1., y + 2., 6., 9.]);
                assert_eq!(out[2], [y, x, 12., 15.]);
                assert_eq!(ps.run(&out, &ZERO)[0][2], (86. + 2. * x + 3. * y) / 256.);
            }
            Some(())
        },
    )
    .unwrap();
    assert_eq!(draws, 1);
}

#[test]
fn compact_semantics_keep_their_own_names_indices_and_stream_ranges() {
    let vs = Program::parse(CV_VERTEX, 1).unwrap();
    let field = |s: &[u8], index| {
        let mut name = [0; 32];
        name[..s.len()].copy_from_slice(s);
        vs.outputs.stream_field(name, index)
    };
    assert_eq!(field(b"COLOR", 0), Some((1, 0, 3)));
    assert_eq!(field(b"WEIGHT", 0), Some((1, 3, 1)));
    assert_eq!(field(b"TEXCOORD", 0), Some((2, 0, 2)));
    assert_eq!(field(b"TEXCOORD", 1), Some((2, 2, 2)));
    assert_eq!(field(b"TEXCOORD", 2), None);
    assert_eq!(field(b"EDGE", 0), Some((3, 0, 2)));
    // A changed index on only the upper pair must break linkage.
    let upper = &[1, 0, 3, 2, 0xc0c];
    let wrong = change_word(CV_PIXEL, upper, 0, 2);
    assert!(
        !Program::parse(&wrong, 0)
            .unwrap()
            .inputs
            .links(&vs.outputs, false)
    );
    let duplicate = change_word(CV_PIXEL, upper, 0, 0);
    assert!(Program::parse(&duplicate, 0).is_none());
}

#[test]
fn compact_stream_fields_cannot_spill_into_neighbors() {
    let vs = Program::parse(CV_VERTEX, 1).unwrap();
    let entry = |name: &'static [u8], index, start, count| packing::Entry {
        stream: 0,
        name: name.as_ptr(),
        index,
        start,
        count,
        slot: 0,
    };
    // SAFETY: all field names below are terminated static strings.
    let resolve = |entries: &[packing::Entry]| unsafe {
        packing::Declaration::resolve(&vs.outputs, entries, &[], true)
    };
    for bad in [
        entry(b"COLOR\0", 0, 2, 2),
        entry(b"WEIGHT\0", 0, 1, 1),
        entry(b"TEXCOORD\0", 0, 0, 3),
        entry(b"TEXCOORD\0", 1, 1, 2),
    ] {
        assert!(resolve(&[bad]).is_none());
    }
    let decl = resolve(&[
        entry(b"texcoord\0", 1, 1, 1),
        entry(b"WEIGHT\0", 0, 0, 1),
        entry(b"COLOR\0", 0, 2, 1),
    ])
    .unwrap();
    assert!(decl.passthrough);
    let mut bytes = [0u8; 12];
    let mut filled = 0;
    let mut writer = packing::Writer {
        decl: &decl,
        targets: [Some((&mut bytes, &mut filled)), None, None, None],
    };
    let vertex = vs.run(&ZERO, &ZERO);
    assert!(!writer.primitive(&[vertex; 2]));
    assert!(writer.primitive(&[vertex]));
    assert_eq!(filled, 12);
    assert_eq!(
        bytes.as_slice(),
        [13.0f32, 5., 3.].map(f32::to_le_bytes).as_flattened()
    );
}

#[test]
fn compact_varyings_reject_malformed_masks_and_inconsistent_interpolation() {
    for blob in [
        change_word(CV_PIXEL, &[0, 0, 3, 1, 0x707], 4, 0x705),
        change_word(CV_PIXEL, &[0, 0, 3, 1, 0x808], 4, 0x804),
        change_word(CV_PIXEL, &[0, 0, 3, 1, 0x808], 2, 1),
        change_word(CV_PIXEL, &[0x3001062, 0x101082, 1], 0, 0x3002062),
        change_word(CV_PIXEL, &[0x3001062, 0x101082, 1], 1, 0x101012),
        change_word(CV_PIXEL, &[0x3002062, 0x101032, 3], 1, 0x101072),
    ] {
        assert!(Program::parse(&blob, 0).is_none());
    }
    let gs = change_word(CV_GEOMETRY, &[0x201032, 3, 3], 0, 0x2010f2);
    assert!(Program::parse(&gs, 2).is_none());
    let vs = change_word(CV_VERTEX, &[0x102032, 3], 0, 0x1020f2);
    assert!(Program::parse(&vs, 1).is_none());
}

#[test]
fn typed_buffer_declarations_work_across_graphics_stages() {
    for (blob, stage, mask) in [
        (TB_FLOAT, 1, 1u128 << 125),
        (TB_SINT, 1, 1 << 126),
        (TB_UINT, 1, 1 << 127),
        (TB_GEOMETRY, 2, 1 << 126),
        (TB_PIXEL, 0, 7 << 125),
    ] {
        let p = Program::parse_for_level(blob, stage, 0xa000).unwrap();
        assert_eq!((p.buffers, p.textures), (mask, 0));
    }
}

#[test]
fn shader_model_5_typed_buffer_extensions() {
    for (blob, ty) in [(TB_FLOAT, 0x5555), (TB_UINT, 0x4444), (TB_SINT, 0x3333)] {
        let dim = 0x80000042;
        let returns = (ty << 6) | 3;
        let mut sm5 = edit_shader(blob, |code| {
            code[0] = 0x10050;
            let mut at = 2;
            while at < code.len() {
                let op = code[at];
                let len = (op >> 24 & 127) as usize;
                assert_ne!(len, 0);
                if op & 0x7ff == 45 {
                    code[at] |= 1 << 31;
                    code[at] += 2 << 24;
                    code.splice(at + 1..at + 1, [dim, returns]);
                    at += 2;
                }
                at += len;
            }
        });
        let part = sm5.windows(4).position(|w| w == b"SHDR").unwrap();
        sm5[part..part + 4].copy_from_slice(b"SHEX");
        assert!(Program::parse_for_level(&sm5, 1, 0xb000).is_some());
        assert!(Program::parse_for_level(&sm5, 1, 0xa100).is_none());
        let ext = [dim, returns];
        for bad in [
            change_word(&sm5, &ext, 0, dim | (1 << 11)), // structured stride
            change_word(&sm5, &ext, 0, 0x800000c2),      // Texture2D
            change_word(&sm5, &ext, 0, 0x80000001),      // offset instead of dimension
            change_word(&sm5, &ext, 1, returns ^ 64),    // inconsistent lanes
            change_word(
                &sm5,
                &ext,
                1,
                if ty == 0x5555 { 0x111103 } else { 0x155543 },
            ),
        ] {
            assert!(Program::parse_for_level(&bad, 1, 0xb000).is_none());
        }
    }
}

#[test]
fn word_views_keep_lane_bits_and_bound_each_record() {
    use vertex::BufferLayout;
    let bits = [
        0x7fc01234u32,
        0x80000000,
        0xff800000,
        42,
        0x12345678,
        0xffff_ffff,
    ];
    let bytes: Vec<_> = bits.into_iter().flat_map(u32::to_le_bytes).collect();
    for kind in [BufferKind::Float, BufferKind::Uint, BufferKind::Sint] {
        assert!(BufferLayout::untyped(kind).is_none());
    }
    let raw = ShaderBuffer {
        layout: BufferLayout::untyped(BufferKind::Raw).unwrap(),
        data: &bytes[..16],
    };
    let records = ShaderBuffer {
        layout: BufferLayout::untyped(BufferKind::Structured(12)).unwrap(),
        data: &bytes,
    };
    assert_eq!(raw.load(8, 0).map(f32::to_bits), [bits[2], 42, 0, 0]);
    assert_eq!(
        records.load(0, 4).map(f32::to_bits),
        [bits[1], bits[2], 0, 0]
    );
    assert_eq!(
        records.load(1, 0).map(f32::to_bits),
        [42, bits[4], bits[5], 0]
    );
    for offset in [1, 16, u32::MAX - 3, u32::MAX] {
        assert_eq!(raw.load(offset, 0), [0.; 4]);
        assert_eq!(records.load(0, offset), [0.; 4]);
    }
    for i in [2, 0x40000000, u32::MAX] {
        assert_eq!(records.load(i, 0), [0.; 4]);
    }
    assert!(records.layout.range(bytes.len(), 1, 2).is_none());
    assert!(records.layout.range(usize::MAX, u32::MAX, 2).is_none());
    assert_eq!(vertex::structure_stride(2048), Some(2048));
    for n in [0, 3, 5, 2049, 2052, u32::MAX] {
        assert_eq!(vertex::structure_stride(n), None);
    }
}

#[test]
fn sm5_word_addresses_follow_temporaries_and_validate_declarations() {
    use vertex::BufferLayout;
    let mut input = [ZERO; 4];
    for (i, p) in input.iter_mut().enumerate() {
        p[0] = [(3 - i) as f32 + 0.5, i as f32 + 0.5, 0., 1.];
    }
    let bytes: Vec<_> = (1..=12u32).flat_map(u32::to_le_bytes).collect();
    let parse = |b: &[u8]| Program::parse_for_level(b, 0, 0xb000);
    for raw in [true, false] {
        let mut blob = edit_shader(POSITION_XY, |code| {
            code.truncate(9);
            code[0] = 0x50;
            if raw {
                code.splice(2..2, [0x030000a1, 0x107000, 127]);
            } else {
                code.splice(2..2, [0x040000a2, 0x107000, 127, 24]);
            }
            // FTOU r0.z, v0.y. Shift raw byte addresses into r0.w.
            code.extend([0x02000068, 1, 0x0500001c, 0x100042, 0, 0x10101a, 0]);
            if raw {
                code.extend([
                    0x07000029, 0x100082, 0, 0x10002a, 0, 0x4001, 4, 0x890000a5, 0x800002c2,
                    0x199983, 0x1020f2, 0, 0x10003a, 0,
                ]);
            } else {
                code.extend([
                    0x8b0000a7, 0x8000c302, 0x199983, 0x1020f2, 0, 0x10002a, 0, 0x4001, 8,
                ]);
            }
            code.extend([0x107c66, 127, 0x0100003e]);
        });
        let part = blob.windows(4).position(|w| w == b"SHDR").unwrap();
        blob[part..part + 4].copy_from_slice(b"SHEX");
        let p = parse(&blob).unwrap();
        assert!(Program::parse_for_level(&blob, 0, 0xa100).is_none());
        let layout = if raw {
            BufferLayout::Raw
        } else {
            BufferLayout::Structured(24)
        };
        let mut buffers = [None; program::GRAPHICS_SLOTS];
        buffers[127] = Some(ShaderBuffer {
            layout,
            data: &bytes,
        });
        assert!(p.accepts_buffer(127, layout.kind()));
        assert!(!p.accepts_buffer(127, BufferKind::Structured(16)));
        let lookup = p.screen_load(&buffers).unwrap();
        assert_eq!(lookup.axis, 1);
        let reference = p.run_pixel(&input, &ZERO, &buffers, |_, _| unreachable!(), |_, _| None);
        for i in 0..4 {
            let start = if raw { i * 4 + 1 } else { i * 6 + 3 };
            let expected = if start > 12 {
                [0; 4]
            } else {
                [start + 2, start + 1, start, start + 3]
            };
            assert_eq!(
                reference.registers[i as usize][0].map(f32::to_bits),
                expected
            );
            assert_eq!(lookup.load(i).map(f32::to_bits), expected);
        }
        let dim = if raw { 0x800002c2 } else { 0x8000c302 };
        let ext = [dim, 0x199983];
        for bad in [
            change_word(&blob, &ext, 0, dim + 2048),
            change_word(&blob, &ext, 1, 0x155543),
            change_word(&blob, &[0x107c66, 127], 1, 128),
            change_word(&blob, &[0x107c66, 127], 0, 0x11ec66),
            change_word(&blob, &[0x107000, 127], 1, 126),
        ] {
            assert!(parse(&bad).is_none());
        }
        if !raw {
            for stride in [0, 22, 32, 2052] {
                assert!(parse(&change_word(&blob, &[0x107000, 127, 24], 2, stride)).is_none());
            }
        }
    }
}

#[test]
fn screen_load_tracks_the_address_component_and_resource_swizzle() {
    // Reuse the SDK position signature. Route each axis through r0.z,
    // read a typed buffer with LD and swap the red and blue lanes.
    let mut buffers = [None; program::GRAPHICS_SLOTS];
    buffers[5] = ShaderBuffer::new(28, &[9, 8, 7, 6, 5, 4, 3, 2, 1, 0, 9, 8], 1, 2);
    let mut input = [ZERO; 4];
    for (i, p) in input.iter_mut().enumerate() {
        p[0] = [i as f32 + 0.5, (3 - i) as f32 + 0.5, 0., 1.];
    }
    for axis in 0..2 {
        let blob = edit_shader(POSITION_XY, |code| {
            code.truncate(9);
            code.splice(2..2, [0x04000858, 0x107000, 5, 0x5555]);
            code.extend([
                0x02000068,
                1,
                0x0500001c,
                0x100042,
                0,
                0x10100a | (axis << 4),
                0,
                0x0700002d,
                0x1020f2,
                0,
                0x100aa6,
                0,
                0x107c66,
                5,
                0x0100003e,
            ]);
        });
        let ps = Program::parse(&blob, 0).unwrap();
        let lookup = ps.screen_load(&buffers).unwrap();
        assert_eq!(lookup.axis, axis as usize);
        let reference = ps.run_pixel(&input, &ZERO, &buffers, |_, _| unreachable!(), |_, _| None);
        for (i, lane) in input.iter().enumerate() {
            assert_eq!(
                lookup.load(lane[0][lookup.axis] as u32),
                reference.registers[i][0]
            );
        }
        let offset = edit_shader(&blob, |code| {
            let at = code.iter().position(|&x| x == 0x0700002d).unwrap();
            code.splice(at..at, [0x0700001e, 0x100042, 0, 0x10002a, 0, 0x4001, 1]);
        });
        assert!(
            Program::parse(&offset, 0)
                .unwrap()
                .screen_load(&buffers)
                .is_none()
        );
    }
}

#[test]
fn typed_buffer_bounds_are_relative_to_the_view() {
    let data = [99, 99, 0, 0x3c, 0, 0xc0, 0, 0x44, 99];
    let view = ShaderBuffer::new(54, &data, 1, 2).unwrap();
    assert_eq!(view.load(0, 0), [1., 0., 0., 1.]);
    assert_eq!(view.load(1, 0), [-2., 0., 0., 1.]);
    for i in [2, 3, u32::MAX] {
        assert_eq!(view.load(i, 0), [0., 0., 0., 1.]);
    }
    for (first, count) in [(0, 0), (2, 3), (4, 1), (u32::MAX, 1), (2, u32::MAX - 1)] {
        assert!(ShaderBuffer::new(54, &data, first, count).is_none());
    }
    assert!(ShaderBuffer::new(39, &data, 0, 1).is_none());
}

#[test]
fn typed_buffer_return_types_must_match_each_slot() {
    let ps = Program::parse(TB_PIXEL, 0).unwrap();
    for (slot, formats) in [(125, [2, 28, 54]), (126, [4, 38, 64]), (127, [3, 25, 62])] {
        for format in formats {
            let view = ShaderBuffer::new(format, &[0; 16], 0, 1).unwrap();
            for other in 124..=127 {
                assert_eq!(ps.accepts_buffer(other, view.kind()), slot == other);
            }
        }
    }
    let uint = change_word(FETCH, &[0x107000, 127, 0x5555], 2, 0x4444);
    let vs = Program::parse(&uint, 1).unwrap();
    assert!(vs.accepts_buffer(127, BufferKind::Uint));
    assert!(!vs.accepts_buffer(127, BufferKind::Float));
    for bad in [
        change_word(TB_PIXEL, &[0x107000, 126, 0x3333], 2, 0x3334),
        change_word(TB_PIXEL, &[0x107000, 127, 0x4444], 1, 126),
        change_word(TB_PIXEL, &[0x04000858, 0x107000, 127], 0, 0x04001858),
    ] {
        assert!(Program::parse(&bad, 0).is_none());
    }
}

#[test]
fn dependent_pixel_buffer_loads_use_each_lanes_index() {
    let ps = Program::parse(TB_PIXEL, 0).unwrap();
    let mut buffers = [None; 128];
    buffers[125] = ShaderBuffer::new(61, &[99, 64, 128, 255], 1, 2);
    buffers[126] = ShaderBuffer::new(38, &[0xf0, 255, 7, 0, 32, 0, 8, 0], 0, 2);
    buffers[127] = ShaderBuffer::new(62, &[99, 0, 1, 2, 1], 1, 3);
    let mut input = [ZERO; 4];
    for (i, pixel) in input.iter_mut().enumerate() {
        pixel[0][0] = 10.5 + i as f32;
    }
    let out = ps.run_pixel(&input, &ZERO, &buffers, |_, _| unreachable!(), |_, _| None);
    for (lane, blue) in out.registers.iter().zip([48., 160., 0., 48.]) {
        assert!((lane[0][2] * 255. - blue).abs() < 0.0001);
        assert_eq!(lane[0][3], 1.);
    }
    buffers[127] = None;
    let out = ps.run_pixel(&input, &ZERO, &buffers, |_, _| unreachable!(), |_, _| None);
    assert!(
        out.registers
            .iter()
            .all(|lane| (lane[0][2] * 255. - 48.).abs() < 0.0001)
    );
}

#[test]
fn integer_vertex_inputs_keep_register_bits_until_the_shader_converts_them() {
    let words = [0xff7f0180, 0x7fff8000, 0x7f800123, u32::MAX];
    let mut input = ZERO;
    input[0] = words.map(f32::from_bits);
    for code in [VI_UINT, VI_SINT] {
        let vs = Program::parse_for_level(code, 1, 0xa000).unwrap();
        let out = vs.run_vertex(&input, &ZERO, &[], |_, _| unreachable!());
        assert_eq!(out[1].map(f32::to_bits), words);
    }

    let mixed = Program::parse_for_level(VI_MIXED, 1, 0xa000).unwrap();
    input[0] = [(-16i32) as u32, 16, 0, 1].map(f32::from_bits);
    input[1] = [2, (-2i32) as u32, 0, 1].map(f32::from_bits);
    input[2] = [1, 0, 0, 1].map(f32::from_bits);
    input[3] = [255, 0, 0, 255].map(f32::from_bits);
    let out = mixed.run_vertex(&input, &ZERO, &[], |_, _| unreachable!());
    assert_eq!(out[0], [-0.875, 0.875, 1., 1.]);
    assert_eq!(out[1], [1., 0., 0., 1.]);
}

#[test]
fn integer_signatures_validate_component_types_and_register_masks() {
    let sint2 = &[0x68, 0, 0, 2, 0, 0x303];
    let uint = &[0x78, 0, 0, 1, 2, 0x101];
    for invalid in [
        change_word(VI_MIXED, sint2, 3, 0),
        change_word(VI_MIXED, uint, 3, 4),
        change_word(VI_MIXED, sint2, 5, 0x305),
        change_word(VI_MIXED, uint, 4, 1),
        change_word(VI_MIXED, &[0x0300005f, 0x101032, 0], 1, 0x101072),
        change_word(VI_MIXED, &[0x0300005f, 0x101012, 2], 1, 0x101032),
    ] {
        assert!(Program::parse(&invalid, 1).is_none());
    }
}

#[test]
fn vertex_fetch_uses_the_instance_record_and_the_attribute_width() {
    let vs = Program::parse(VF_VERTEX, 1).unwrap();
    let mut layout = input::Attributes::default();
    let snorm = vertex::Format::from_dxgi(51).unwrap();
    layout.insert(0, snorm, 7, 2, 1, 2).unwrap();
    let attr = layout.entries[0].unwrap();
    let mut stream = [0; 14];
    stream[8..10].copy_from_slice(&[0x80, 0x7f]);
    stream[12..14].copy_from_slice(&[0x7f, 0x81]);
    for (instance, sign) in [(0, -1.), (1, -1.), (2, 1.), (3, 1.), (4, 0.)] {
        let address = attr.address(2, 4, 77, 1, instance).unwrap();
        let mut input = ZERO;
        input[0] = attr.format.fetch(&stream, address);
        let out = vs.run_vertex(&input, &ZERO, &[], |_, _| unreachable!());
        assert_eq!(out[1], [sign, -sign, 0., 1.]);
    }
}

#[test]
fn vertex_input_declarations_respect_short_float_signatures() {
    let vs = Program::parse_for_level(VF_SHORT, 1, 0xa000).unwrap();
    let mut input = ZERO;
    input[..4].copy_from_slice(&[
        [0.25, 0.5, 0.75, 4.],
        [-0.5, 0.25, 3., 4.],
        [1., 2., 3., 4.],
        [0.5, 1., 0., 1.],
    ]);
    let out = vs.run_vertex(&input, &ZERO, &[], |_, _| unreachable!());
    assert_eq!(out[0], [-0.25, 0.75, 0.75, 1.]);
    assert_eq!(out[1], input[3]);
    for bad in [
        change_word(VF_SHORT, &[0x0300005f, 0x101072, 0], 1, 0x1010f2),
        change_word(VF_SHORT, &[0x0300005f, 0x101032, 1], 1, 0x101072),
        change_word(VF_SHORT, &[0x0300005f, 0x101012, 2], 1, 0x101032),
        change_word(VF_SHORT, &[0x10100a, 2], 0, 0x10101a),
    ] {
        assert!(Program::parse(&bad, 1).is_none());
    }
}

#[test]
fn texture_filter_modes() {
    let modes = [0, 1, 4, 5, 0x10, 0x11, 0x14, 0x15];
    for bits in 0..=0x1ff {
        assert_eq!(
            filter::supported(bits),
            modes.contains(&(bits & !filter::COMPARISON))
        );
    }
    assert!(!filter::supported(u32::MAX));
    assert_eq!(filter::DEFAULT, 0x15);
    for bits in modes {
        let min = matches!(bits, 0x10 | 0x11 | 0x14 | 0x15);
        let mag = matches!(bits, 4 | 5 | 0x14 | 0x15);
        assert_eq!(filter::needs_lod(bits, 1), min != mag);
        assert!(filter::needs_lod(bits, 2));
        for (lod, linear) in [(-1., mag), (0., mag), (0.25, min), (8., min)] {
            let one = filter::select(bits, lod, 1);
            assert_eq!((one.linear, one.base, one.fraction), (linear, 0, 0.));
        }
    }
}

#[test]
fn mip_blend_is_independent_of_spatial_filter() {
    for bits in [4, 0x10] {
        let min = bits == 0x10;
        let point = filter::select(bits, 0.75, 2);
        assert_eq!((point.linear, point.base, point.fraction), (min, 1, 0.));
        let blend = filter::select(bits | 1, 0.75, 2);
        assert_eq!((blend.linear, blend.base, blend.fraction), (min, 0, 0.75));
        let end = filter::select(bits | 1, 12., 3);
        assert_eq!((end.linear, end.base, end.fraction), (min, 2, 0.));
    }
}

#[test]
fn mip_selection_rounds_to_fixed_point_before_filtering() {
    // One ULP of derivative error around a half level must give the
    // same weight on each pixel of a quad.
    for lod in [1.5 - f32::EPSILON, 1.5, 1.5 + f32::EPSILON] {
        assert_eq!(filter::select(0, lod, 4).base, 2);
        let blend = filter::select(1, lod, 4);
        assert_eq!((blend.base, blend.fraction), (1, 0.5));
    }
    // Even ties at 126.5 and 127.5 units. Rounding can carry to the
    // next mip, including the last level where no further read is valid.
    for (units, expected) in [(126.5, 126.), (127.5, 128.), (128.5, 128.)] {
        let blend = filter::select(1, units / 256., 2);
        assert_eq!((blend.base, blend.fraction), (0, expected / 256.));
    }
    let end = filter::select(1, 2. - 1. / 1024., 3);
    assert_eq!((end.base, end.fraction), (2, 0.));
}

#[test]
fn texture_address_modes_and_signed_offsets() {
    // At a texel center a point sample selects the offset texel. Fold
    // an integer index by repeated reflection as an independent oracle.
    assert!(!address::supported(0));
    assert!(!address::supported(6));
    assert!(!address::supported(u32::MAX));
    for size in [1i32, 2, 3, 7, 16, 31] {
        for i in -3 * size..3 * size {
            let u = (i as f32 + 0.5) / size as f32;
            for shift in -8i8..=7 {
                let t = i + i32::from(shift);
                let mut reflected = t;
                while !(0..size).contains(&reflected) {
                    reflected = if reflected < 0 {
                        -reflected - 1
                    } else {
                        2 * size - reflected - 1
                    };
                }
                let once = if t < 0 { -t - 1 } else { t };
                let expected = [
                    Some(t.rem_euclid(size)),
                    Some(reflected),
                    Some(t.clamp(0, size - 1)),
                    (0..size).contains(&t).then_some(t),
                    Some(once.min(size - 1)),
                ];
                for (idx, tap) in expected.into_iter().enumerate() {
                    let mode = (idx + 1) as u32;
                    assert!(address::supported(mode));
                    assert_eq!(
                        address::coordinate(u, size as u32, mode, false, shift).0,
                        tap.map(|n| n as usize),
                        "mode {mode}, size {size}, texel {i}, offset {shift}"
                    );
                }
            }
        }
    }
}

#[test]
fn linear_texture_edges_resolve_each_tap() {
    use address::coordinate;
    assert_eq!(coordinate(0., 8, 1, true, 0), (Some(7), Some(0), 0.5));
    assert_eq!(coordinate(0., 8, 2, true, 0), (Some(0), Some(0), 0.5));
    assert_eq!(coordinate(1., 8, 2, true, 0), (Some(7), Some(7), 0.5));
    assert_eq!(coordinate(-1., 8, 2, true, 0), (Some(7), Some(7), 0.5));
    assert_eq!(coordinate(1., 8, 4, true, 0), (Some(7), None, 0.5));
    assert_eq!(coordinate(-0.25, 8, 4, true, 2), (None, Some(0), 0.5));
    assert_eq!(coordinate(-1.25, 8, 5, true, 0), (Some(7), Some(7), 0.5));
    assert_eq!(coordinate(-1.25, 8, 2, true, 0), (Some(5), Some(6), 0.5));
}

#[test]
fn extreme_texture_coordinates_stay_bounded() {
    for size in [1, 3, 8192] {
        for u in [f32::MAX, -f32::MAX, 16777216., -16777216.] {
            assert_eq!(
                address::coordinate(u, size, 2, true, 0),
                (Some(0), Some(0), 0.5)
            );
            assert_eq!(
                address::coordinate(u, size, 5, false, 0).0,
                Some(size as usize - 1)
            );
            for offset in [-8, 7] {
                let (left, right, _) = address::coordinate(u, size, 4, true, offset);
                assert_eq!((left, right), (None, None));
            }
        }
    }
}

#[test]
fn sample_uses_uv_and_mul() {
    let p = Program::parse(TEX, 0).unwrap();
    assert_eq!(p.textures, 1);
    let mut input = ZERO;
    input[1] = [0.25, 0.75, 0., 0.];
    let mut cb = ZERO;
    cb[0] = [1., 0.5, 0.25, 1.];
    let result = p.run_quad(&[input; 4], &cb, |slot, read| {
        let TextureRead::Sample {
            face: 0,
            reference: None,
            slice: 0.,
            sampler,
            uv,
            lod,
            offset: [0, 0, 0],
        } = read
        else {
            panic!()
        };
        let Lod::Gradients { dx, dy, bias: 0. } = lod else {
            panic!()
        };
        assert_eq!((slot, sampler), (0, 0));
        assert_eq!([dx, dy], [[0.; 3]; 2]);
        [uv[0], uv[1], 1., 1.]
    });
    assert_eq!(result[0][0], [0.25, 0.375, 0.25, 1.]);
    assert_eq!(p.run(&input, &cb)[0], [0.; 4]);
}

#[test]
fn explicit_level_and_second_output() {
    let p = Program::parse(LAYERED, 0).unwrap();
    let mut cb = ZERO;
    cb[0] = [0.5, 0.25, 0., 1.];
    cb[1][0] = 2.5;
    let out = p.run_quad(&[ZERO; 4], &cb, |_, read| {
        let TextureRead::Sample { lod, .. } = read else {
            panic!()
        };
        assert!(matches!(lod, Lod::Explicit(2.5)));
        [0.5; 4]
    });
    assert_eq!(out[0][0], [0.25, 0.125, 0., 0.5]);
    assert_eq!(out[0][1], cb[0]);
}

#[test]
fn independent_pixel_samples() {
    let shader = Program::parse(COMBINED, 0).unwrap();
    assert_eq!(shader.textures, 3u128 << 126);
    let mut constants = ZERO;
    constants[0] = [0.5; 4];
    let mut input = ZERO;
    input[1] = [0.125, 0.75, 0., 0.];
    let mut neighbor = ZERO;
    neighbor[1] = [0.25, 0.5, 0., 0.];
    let out = shader.run_quad(
        &[input, neighbor, input, neighbor],
        &constants,
        |slot, read| {
            let TextureRead::Sample {
                face: 0,
                reference: None,
                slice: 0.,
                sampler,
                uv,
                lod,
                offset: [0, 0, 0],
            } = read
            else {
                panic!()
            };
            let Lod::Gradients { dx, dy, bias: 0. } = lod else {
                panic!()
            };
            assert_eq!(dy, [0.; 3]);
            match (slot, sampler) {
                (126, 15) => {
                    assert!([[0.125, 0.75], [0.25, 0.5]].contains(&uv));
                    assert_eq!(dx, [0.125, -0.25, 0.]);
                    [1., 0., 0., 1.]
                }
                (127, 14) => {
                    assert!([[0.75, 0.125], [0.5, 0.25]].contains(&uv));
                    assert_eq!(dx, [-0.25, 0.125, 0.]);
                    [0., 1., 0., 0.5]
                }
                _ => panic!(),
            }
        },
    );
    assert_eq!(out[0][0], [0.5, 1., 0., 1.]);
}

#[test]
fn sampled_quad_keeps_helper_lanes_and_shader_math() {
    let shader = Program::parse(COMBINED, 0).unwrap();
    let mut cb = ZERO;
    cb[0] = [0.5; 4];
    let mut v = ZERO;
    v[1] = [0.75, 0.25, 0., 0.];
    let vertices = [v; 3];
    assert!(shader.pixel_expression(&cb).is_some());
    let mut reads = shader.sample_inputs(&vertices);
    let mut ids = [usize::MAX; 2];
    for (pc, (slot, sampler, coords, offset)) in reads.by_ref() {
        let i = slot - 126;
        ids[i] = pc;
        assert_eq!(sampler, 15 - i);
        assert_eq!(coords, [[[0.75, 0.25], [0.25, 0.75]][i]; 3]);
        assert_eq!(offset, [0, 0]);
    }
    assert!(ids.iter().all(|&pc| pc < 32));
    let calls = core::cell::Cell::new(0);
    let result = shader.run_sampled_quad(
        &[v; 4],
        &cb,
        |_, _| {
            calls.set(calls.get() + 1);
            [0., 0., 1., 0.]
        },
        |pc, pixel| {
            if pixel == 1 {
                return None;
            }
            Some(if pc == ids[0] {
                [1., 0., 0., 1.]
            } else {
                [0., 1., 0., 0.5]
            })
        },
    );
    assert_eq!(calls.get(), 2);
    assert_eq!(result.registers[1][0], [0., 0., 1.5, 0.]);
    for i in [0, 2, 3] {
        assert_eq!(result.registers[i][0], [0.5, 1., 0., 1.]);
    }
    let bias = Program::parse(VARYINGBIAS, 0).unwrap();
    assert!(bias.sample_inputs(&vertices).next().is_none());
    assert!(bias.pixel_expression(&cb).is_none());
}

#[test]
fn validate_pixel_sample_slots() {
    for bad in [
        change_word(COMBINED, &[0x04001858, 0x107000, 127], 2, 128),
        change_word(COMBINED, &[0x04001858, 0x107000, 127], 2, 126),
        change_word(COMBINED, &[0x0300005a, 0x106000, 15], 2, 14),
        change_word(COMBINED, &[0x0300005a, 0x106000, 15], 2, 16),
        change_word(COMBINED, &[0x107e46, 127, 0x106000, 14], 1, 125),
        change_word(COMBINED, &[0x107e46, 127, 0x106000, 14], 3, 13),
    ] {
        assert!(Program::parse(&bad, 0).is_none());
    }
    // Sample the second texture at coordinates from the first read.
    let bytes = change_word(COMBINED, &[0x101516, 1, 0x107e46, 127], 0, 0x100516);
    assert!(Program::parse(&bytes, 0).is_none()); // r1 uninitialized
    let bytes = change_word(&bytes, &[0x100516, 1, 0x107e46, 127], 1, 0);
    assert!(Program::parse(&bytes, 0).is_some());
}

#[test]
fn computed_coordinates_use_the_current_instruction_inputs() {
    let input = [[0.25, 0.5], [0.5, 0.5], [0.25, 0.75], [0.5, 0.75]].map(|[x, y]| {
        let mut lane = ZERO;
        lane[1] = [x, y, 0., 0.];
        lane
    });
    let mut cb = ZERO;
    cb[0] = [-2., 4., 1., -1.];
    for (blob, expected) in [
        (SCALED, [[-0.5, 0.], [0., 1.]]),
        (CURVED, [[-0.375, 0.], [0., 1.25]]),
        (LOOKUP, [[0., 0.25], [0.5, 0.]]),
    ] {
        let shader = Program::parse(blob, 0).unwrap();
        let out = shader.run_quad(&input, &cb, |slot, read| {
            let TextureRead::Sample {
                face: 0,
                reference: None,
                slice: 0.,
                sampler,
                uv: [u, v],
                lod,
                offset: [0, 0, 0],
            } = read
            else {
                panic!()
            };
            let Lod::Gradients { dx, dy, bias: 0. } = lod else {
                panic!()
            };
            if slot == 126 {
                assert_eq!(sampler, 15);
                assert_eq!([dx, dy], [[0.25, 0., 0.], [0., 0.25, 0.]]);
                return [v * 2., u, 0., 1.];
            }
            assert_eq!((slot, sampler), (127, 14));
            assert_eq!([dx, dy], expected.map(|[x, y]| [x, y, 0.]));
            [u, v, 0., 1.]
        });
        for (src, dst) in input.iter().zip(out) {
            let [x, y, _, _] = src[1];
            let xy = if blob == SCALED {
                [1. - 2. * x, 4. * y - 1.]
            } else if blob == CURVED {
                [1. - 2. * x * x, 4. * y * y - 1.]
            } else {
                [y * 2., x]
            };
            assert_eq!(dst[0][..2], xy);
        }
    }
}

#[test]
fn explicit_gradients_are_separate_from_the_sample_address() {
    let input = [[0.5, 0.5], [0.25, 0.75], [0.75, 0.125], [0.5, 0.375]].map(|[x, y]| {
        let mut lane = ZERO;
        lane[1] = [x, y, 0., 0.];
        lane
    });
    let mut cb = ZERO;
    cb[0] = [2., 3., 4., 5.];
    let shader = Program::parse(DIRECTED, 0).unwrap();
    let out = shader.run_quad(&input, &cb, |slot, read| {
        let TextureRead::Sample {
            face: 0,
            reference: None,
            slice: 0.,
            sampler,
            uv: [u, v],
            lod,
            offset: [0, 0, 0],
        } = read
        else {
            panic!()
        };
        let Lod::Gradients { dx, dy, bias: 0. } = lod else {
            panic!()
        };
        assert_eq!((slot, sampler), (127, 14));
        assert_eq!(dx, [-0.5, 0.75, 0.]);
        assert_eq!(dy, [1., -1.875, 0.]);
        [u, v, 0., 1.]
    });
    for (src, dst) in input.iter().zip(out) {
        assert_eq!(dst[0][..2], src[1][..2]);
    }
    let shader = Program::parse(PER_PIXEL, 0).unwrap();
    let out = shader.run_quad(&input, &cb, |slot, read| {
        let TextureRead::Sample {
            uv: [u, v], lod, ..
        } = read
        else {
            panic!()
        };
        if slot == 126 {
            return [0., 0., u + v, 1.];
        }
        let Lod::Gradients { dx, dy, bias: 0. } = lod else {
            panic!()
        };
        assert_eq!(dx, [u + v, u + v, 0.]);
        assert_eq!(dy, [2., 3., 0.]);
        [dx[0]; 4]
    });
    assert_eq!(out.map(|r| r[0][0]), [1., 1., 0.875, 0.875]);
}

#[test]
fn validate_derivative_sources() {
    for bytes in [
        change_word(DIRECTED, &[0x0500000b, 0x100032], 1, 0x100012),
        change_word(DIRECTED, &[0x0500000c, 0x1000c2], 2, 1),
        change_word(DIRECTED, &[0x100046, 0, 0x100ae6, 0], 3, 1),
        change_word(PER_PIXEL, &[0x100006, 0, 0x208046], 0, 0x100046),
        change_word(PER_PIXEL, &[0x100006, 0, 0x208046, 0, 0], 4, 1),
    ] {
        assert!(Program::parse(&bytes, 0).is_none());
    }
}

#[test]
fn bias_is_per_pixel_and_does_not_change_gradients() {
    let shader = Program::parse(VARYINGBIAS, 0).unwrap();
    let mut cb = ZERO;
    cb[0][0] = -4.;
    let input = [0.125, 0.375, 0.625, 0.875].map(|u| {
        let mut lane = ZERO;
        lane[1] = [u, 0.25, 0., 0.];
        lane
    });
    let out = shader.run_quad(&input, &cb, |slot, read| {
        let TextureRead::Sample {
            face: 0,
            reference: None,
            slice: 0.,
            sampler,
            uv,
            offset,
            lod: Lod::Gradients { dx, dy, bias },
        } = read
        else {
            panic!()
        };
        assert_eq!((slot, sampler, offset), (127, 14, [-8, 7, 0]));
        assert_eq!((dx, dy), ([0.25, 0., 0.], [0.5, 0., 0.]));
        assert_eq!(bias, -4. * uv[0]);
        [bias; 4]
    });
    assert_eq!(out.map(|lane| lane[0][0]), [-0.5, -1.5, -2.5, -3.5]);
}

#[test]
fn signed_texture_offsets() {
    for (blob, expected) in [
        (OFFSETSAMPLE, [7, -8]),
        (OFFSETLEVEL, [3, -2]),
        (OFFSETGRAD, [-3, 2]),
    ] {
        let shader = Program::parse(blob, 0).unwrap();
        let out = shader.run_quad(&[ZERO; 4], &ZERO, |_, read| {
            let TextureRead::Sample { offset, .. } = read else {
                panic!()
            };
            assert_eq!(offset, [expected[0], expected[1], 0]);
            [1.; 4]
        });
        assert_eq!(out[0][0], [1.; 4]);
    }
    let shader = Program::parse(OFFSETLOAD, 0).unwrap();
    let mut cb = ZERO;
    cb[0] = [2, 1, 0, 1].map(f32::from_bits);
    let out = shader.run_quad(&[ZERO; 4], &cb, |slot, read| {
        let TextureRead::Load(addr) = read else {
            panic!()
        };
        assert_eq!((slot, addr), (127, [u32::MAX, 3, 0, 1]));
        [1.; 4]
    });
    assert_eq!(out[0][0], [1.; 4]);
}

#[test]
fn split_pixel_outputs_require_all_four_components() {
    let shader = Program::parse(SPLIT_CHANNELS, 0).unwrap();
    let mut cb = ZERO;
    cb[0] = [1., 2., 3., 4.];
    assert!(shader.pixel_expression(&cb).is_some());
    let values = shader.run_quad(&[ZERO; 4], &cb, |slot, _| {
        if slot == 126 {
            [1., 2., 3., 4.]
        } else {
            [5., 6., 7., 8.]
        }
    });
    for pixel in values {
        assert_eq!(pixel[0], [-5., 9., -3., 23.]);
    }
    // Remove x from the first MAD or w from the second. RET must
    // reject either incomplete output even with two writes to o0.
    for (from, to) in [(0x102052, 0x102042), (0x1020a2, 0x102022)] {
        let missing = change_word(SPLIT_CHANNELS, &[from, 0], 0, to);
        assert!(Program::parse(&missing, 0).is_none());
    }
}

#[test]
fn reject_invalid_texture_extensions_and_bias() {
    for bad in [
        change_word(OFFSETSAMPLE, &[0x8a000045, 0x10e01], 1, 0x10e02), // unknown type
        change_word(OFFSETSAMPLE, &[0x8a000045, 0x10e01], 1, 0x80010e01), // chained
        change_word(OFFSETSAMPLE, &[0x8a000045, 0x10e01], 1, 0x30e01), // W in 2D
        change_word(OFFSETSAMPLE, &[0x8a000045, 0x10e01], 0, 0x89000045),
        change_word(OFFSETSAMPLE, &[0x8a000045, 0x10e01], 0, 0x8a000036),
        change_word(VARYINGBIAS, &[0x106000, 14, 0x10000a], 2, 0x10001a), // r0.y unset
        change_word(BIASED, &[0x106000, 14, 0x20800a], 2, 0x208006),      // nonscalar
    ] {
        assert!(Program::parse(&bad, 0).is_none());
    }
    let buffer = change_word(SHIFTEDLOAD, &[0x04001858, 0x107000, 0], 0, 0x04000858);
    assert!(Program::parse(&buffer, 1).is_none());
    let vertex_bias = change_word(SHIFTEDLEVEL, &[0x8e000048, 0x1e401], 0, 0x8e00004a);
    assert!(Program::parse(&vertex_bias, 1).is_none());
}

#[test]
fn shader_model_5_texture_extensions() {
    // Keep the existing signed offset. Add the Texture2D and float4
    // extension tokens used by the SDK's SM5 indexable sample.
    let mut blob = edit_shader(OFFSETSAMPLE, |code| {
        code[0] = 0x50;
        let at = code.iter().position(|&w| w == 0x8a000045).unwrap();
        code[at] = 0x8c000045;
        code[at + 1] |= 1 << 31;
        code.splice(at + 2..at + 2, [0x800000c2, 0x00155543]);
    });
    let part = blob.windows(4).position(|w| w == b"SHDR").unwrap();
    blob[part..part + 4].copy_from_slice(b"SHEX");
    assert!(Program::parse_for_level(&blob, 0, 0xb000).is_some());
    for level in [0xa000, 0xa100] {
        assert!(Program::parse_for_level(&blob, 0, level).is_none());
    }
    let ext = [0x800000c2, 0x00155543];
    for bad in [
        change_word(&blob, &ext, 0, 0x80000142), // Texture3D
        change_word(&blob, &ext, 0, 0x80000001), // repeated offset
        change_word(&blob, &ext, 1, 0x00111103), // uint4
        change_word(&blob, &ext, 1, 0x80155543), // unterminated chain
        change_word(&blob, &[0x04001858, 0x107000], 0, 0x04001058), // 1D declaration
    ] {
        assert!(Program::parse_for_level(&bad, 0, 0xb000).is_none());
    }
}

#[test]
fn computed_uv_requires_both_components() {
    for bad in [
        change_word(SCALED, &[0x0b000032, 0x100032], 1, 0x100012),
        change_word(CURVED, &[0x07000038, 0x100032], 1, 0x100022),
        change_word(LOOKUP, &[0x09000045, 0x100032], 1, 0x100012),
        change_word(LOOKUP, &[0x100046, 0, 0x107e46], 0, 0x100086),
    ] {
        assert!(Program::parse(&bad, 0).is_none());
    }
}

#[test]
fn reject_invalid_operands() {
    let mut damaged = PS.to_vec();
    // In this fixture, the final multiply reads cb0[0] just before RET.
    let len = damaged.len();
    damaged[len - 8..len - 4].copy_from_slice(&7u32.to_le_bytes());
    assert!(Program::parse(&damaged, 0).is_none());
}

#[test]
fn simple_texture_preserves_slots_and_rejects_nonwhite_tint() {
    let ps = Program::parse(TEX, 0).unwrap();
    let mut constants = ZERO;
    constants[0] = [1.; 4];
    let uv = [[0., 1.], [1., 0.], [0.5, 0.25]];
    let corners = uv.map(|[u, v]| {
        let mut r = ZERO;
        r[1] = [u, v, 1., 1.];
        r
    });
    assert_eq!(ps.texture_input(&corners, &constants), Some((0, 0, uv)));
    constants[0][2] = 0.5;
    assert!(ps.texture_input(&corners, &constants).is_none());
    let draw = ps.texture_draw(&corners, &constants).unwrap();
    assert_eq!((draw.slot, draw.sampler, draw.coords), (0, 0, uv));
    assert_eq!(draw.tint, Some([constants[0]; 3]));
    assert!(
        Program::parse(PS, 0)
            .unwrap()
            .texture_input(&corners, &constants)
            .is_none()
    );
}

#[test]
fn frame_samples_keep_their_own_slots_and_coordinates() {
    let vertices = [[0., 1.], [1., 0.], [0.25, 0.5]].map(|[s, t]| {
        let mut v = ZERO;
        v[1] = [s, t, 0., 1.];
        v
    });
    let dual = Program::parse_for_level(include_bytes!(env!("DEADOS_DUAL_PS")), 0, 0xa000).unwrap();
    let pair = Program::parse_for_level(include_bytes!(env!("DEADOS_PAIR_PS")), 0, 0xb000).unwrap();
    for (ps, multiply, other) in [(&dual, true, (5, 3)), (&pair, false, (4, 2))] {
        assert!(ps.texture_input(&vertices, &ZERO).is_none());
        let d = ps.texture_draw(&vertices, &ZERO).unwrap();
        let second = d.second.unwrap();
        assert!(
            second.op
                == if multiply {
                    program::SampleOp::Multiply
                } else {
                    program::SampleOp::Add
                }
        );
        let mut views = [
            (d.slot, d.sampler, d.coords),
            (second.slot, second.sampler, second.coords),
        ];
        views.sort_by_key(|v| v.0);
        let xy = [[0., 1.], [1., 0.], [0.25, 0.5]];
        assert_eq!(views[0], (3, 2, xy));
        let coords = if multiply {
            xy.map(|[s, t]| [t, s])
        } else {
            xy
        };
        assert_eq!(views[1], (other.0, other.1, coords));
    }
}

#[test]
fn frame_sample_products_keep_both_multiplications_in_order() {
    use program::SampleOp::{TintFirst, TintProduct};
    let colors = [[0., 1., 0.25, 1.], [1., 0., 0.75, 0.5], [0.5; 4]];
    let vertices = colors.map(|color| {
        let mut v = ZERO;
        v[1] = color;
        v
    });
    let first = include_bytes!(env!("DEADOS_FIRST40")).as_slice();
    let product = include_bytes!(env!("DEADOS_PRODUCT40")).as_slice();
    for (bytes, level, order) in [
        (first, 0xa000, TintFirst),
        (product, 0xa000, TintProduct),
        (
            include_bytes!(env!("DEADOS_FIRST50")).as_slice(),
            0xb000,
            TintFirst,
        ),
        (
            include_bytes!(env!("DEADOS_PRODUCT50")).as_slice(),
            0xb000,
            TintProduct,
        ),
    ] {
        let ps = Program::parse_for_level(bytes, 0, level).unwrap();
        let draw = ps.texture_draw(&vertices, &ZERO).unwrap();
        let second = draw.second.unwrap();
        assert!(second.op == order);
        assert_eq!((draw.slot, draw.sampler), (3, 2));
        if level == 0xa000 {
            assert_eq!(draw.tint, Some(colors.map(|[_, _, z, w]| [z, w, z, w])));
            assert_eq!((second.slot, second.sampler), (5, 3));
            assert_eq!(second.coords, colors.map(|[x, y, _, _]| [y, x]));
        } else {
            assert_eq!(draw.tint, Some([[0.75, 0.25, 0.5, 0.25]; 3]));
            assert_eq!((second.slot, second.sampler), (4, 2));
            assert_eq!(second.coords, draw.coords);
        }
    }

    // Move the tint to r1 after both samples. Its entire binding must
    // become first, including its transposed UV and different sampler.
    let mul = [0x07000038, 0x001000f2, 0, 0x00100e46, 0, 0x00100e46, 1];
    let out = [0x07000038, 0x001020f2, 0, 0x00100e46, 0, 0x00101ee6, 1];
    let transpose = change_word(product, &out, 5, 0x00100e46);
    let transpose = change_word(&transpose, &mul, 3, 0x00101ee6);
    let transpose = change_word(&transpose, &[0x001000f2, 0, 0x00101ee6, 0], 3, 1);
    let swapped = change_word(&transpose, &[0x001000f2, 0, 0x00101ee6], 1, 1);
    let lower = |code: &[u8]| {
        let ps = Program::parse_for_level(code, 0, 0xa000).expect("well-formed SM4 program");
        ps.texture_draw(&vertices, &ZERO)
    };
    let draw = lower(&swapped).unwrap();
    let second = draw.second.unwrap();
    assert!(second.op == TintFirst);
    assert_eq!(
        (draw.slot, draw.sampler, second.slot, second.sampler),
        (5, 3, 3, 2)
    );
    assert_eq!(draw.coords, colors.map(|[x, y, _, _]| [y, x]));
    // Replacing r0 with r1*tint destroys r0 before the final product.
    assert!(lower(&transpose).is_none());
    assert!(lower(&change_word(product, &mul, 5, 0x00100006)).is_none());
    assert!(lower(&change_word(product, &mul, 0, 0x07002038)).is_none());
    // A masked multiply leaves alpha from the first lookup in r0.
    assert!(lower(&change_word(product, &mul, 1, 0x00100072)).is_none());
}

#[test]
fn frame_products_preserve_two_varyings_and_exact_uniform_shifts() {
    let product =
        Program::parse_for_level(include_bytes!(env!("DEADOS_PRODUCT")), 0, 0xa000).unwrap();
    let square =
        Program::parse_for_level(include_bytes!(env!("DEADOS_SQUARE")), 0, 0xb000).unwrap();
    let input = |rgba| {
        let mut v = ZERO;
        v[1] = rgba;
        v
    };
    let vertices = [[0., 1., 0.25, 1.], [1., 0., 0.75, 0.5], [0.5; 4]].map(input);
    let mut constants = ZERO;
    constants[1] = [1., 0., 0.5, 0.25];
    for ps in [&product, &square] {
        assert!(ps.affine(&vertices, &constants).is_none());
        let (first, factor) = ps.frame_colors(None, &vertices, &constants).unwrap();
        let second = factor.unwrap();
        for t in [0., 0.25, 0.5, 0.75, 1.] {
            let at = |v: [[f32; 4]; 3]| {
                core::array::from_fn::<_, 4, _>(|i| v[0][i] * (1. - t) + v[1][i] * t)
            };
            let (a, b) = (at(first), at(second));
            let interpolated = input(at(vertices.map(|v| v[1])));
            let fragment = ps.run(&interpolated, &constants)[0];
            assert_eq!(core::array::from_fn::<_, 4, _>(|i| a[i] * b[i]), fragment);
        }
    }
    for value in [0.3, 2., f32::NAN, f32::INFINITY] {
        constants[1][0] = value;
        assert!(square.frame_colors(None, &vertices, &constants).is_none());
    }
    assert!(product.frame_colors(Some(1), &vertices, &ZERO).is_none());
    let sampled = Program::parse(TEX, 0).unwrap();
    assert!(sampled.frame_colors(None, &vertices, &ZERO).is_none());
}

#[test]
fn execute_constants_and_swizzle() {
    let vertex = Program::parse(VS, 1).unwrap();
    let pixel = Program::parse(PS, 0).unwrap();
    let mut input = ZERO;
    input[0] = [0.25, 0.75, 0., 1.];
    input[1] = [0.125, 0.25, 0.5, 1.];
    let mut constants = ZERO;
    constants[0] = [2., -2., 1., 1.];
    constants[1] = [-1., 1., 0., 0.];
    let out = vertex.run(&input, &constants);
    assert_eq!(out[vertex.position], [-0.5, -0.5, 0., 1.]);
    constants[0] = [0.5, 1., 1., 1.];
    assert_eq!(pixel.run(&out, &constants)[0], [0.25, 0.25, 0.125, 1.]);
    let vertices = [out, input, ZERO];
    let colors = pixel.affine(&vertices, &constants).unwrap();
    assert_eq!(colors, vertices.map(|v| pixel.run(&v, &constants)[0]));
    assert_eq!(pixel.output_colors(0, &vertices, &constants), Some(colors));
    constants[0][0] = 0.3;
    // A nonbinary uniform factor can still multiply an interpolated
    // input if both are sent separately to the fragment program.
    let (a, b) = pixel.frame_colors(None, &vertices, &constants).unwrap();
    let b = b.unwrap();
    for i in 0..3 {
        assert_eq!(
            core::array::from_fn::<_, 4, _>(|k| a[i][k] * b[i][k]),
            pixel.run(&vertices[i], &constants)[0]
        );
    }
    assert_eq!(pixel.output_colors(0, &vertices, &constants), None);
    let sampled = Program::parse(TEX, 0).unwrap();
    assert_eq!(sampled.output_colors(0, &vertices, &ZERO), None);
    assert!(pixel.affine(&vertices, &constants).is_none());
    assert!(sampled.affine(&vertices, &ZERO).is_none());
}

fn change_word(blob: &[u8], pattern: &[u32], word: usize, value: u32) -> Vec<u8> {
    let pattern: Vec<_> = pattern.iter().flat_map(|w| w.to_le_bytes()).collect();
    let at = blob
        .windows(pattern.len())
        .position(|w| w == pattern)
        .unwrap()
        + word * 4;
    let mut changed = blob.to_vec();
    changed[at..at + 4].copy_from_slice(&value.to_le_bytes());
    changed
}

#[test]
fn comparison_sampling_uses_reference_and_location() {
    let ps = Program::parse_for_level(SHADOW_CMP, 0, 0xa000).unwrap();
    assert_eq!((ps.comparison_samplers, ps.comparison_textures), (4, 64));
    let mut cb = ZERO;
    cb[0] = [0.25, 0.75, 0.5, 0.];
    let output = ps.run_quad(&[ZERO; 4], &cb, |slot, read| {
        assert_eq!(slot, 6);
        let TextureRead::Sample {
            sampler: 2,
            uv: [0.25, 0.75],
            reference: Some(0.5),
            lod: Lod::Gradients { dx, dy, bias: 0. },
            offset: [0, 0, 0],
            ..
        } = read
        else {
            panic!()
        };
        assert_eq!((dx, dy), ([0.; 3], [0.; 3]));
        [0.75, 0., 0., 0.]
    });
    assert_eq!(output[0][0], [0.75; 4]);
    let shifted = Program::parse(SHADOW_OFFSET, 0).unwrap();
    shifted.run_quad(&[ZERO; 4], &cb, |slot, read| {
        assert_eq!(slot, 6);
        assert!(matches!(
            read,
            TextureRead::Sample {
                reference: Some(0.5),
                lod: Lod::Explicit(0.),
                offset: [1, 0, 0],
                ..
            }
        ));
        [0.; 4]
    });
}

#[test]
fn reject_bad_comparison_operands() {
    for bad in [
        change_word(SHADOW_CMP, &[0x300085a, 0x106000, 2], 0, 0x300005a),
        change_word(SHADOW_CMP, &[0x107006, 6], 0, 0x107e46),
        change_word(SHADOW_CMP, &[0x20802a, 0, 0], 0, 0x208e46),
        change_word(SHADOW_LINEAR, &[0x300005a, 0x106000, 0], 0, 0x300085a),
    ] {
        assert!(Program::parse(&bad, 0).is_none());
    }
    let implicit = change_word(SHADOW_VS, &[0xc000047, 0x100012], 0, 0xc000046);
    assert!(Program::parse(&implicit, 1).is_none());
}

#[test]
fn pixel_position_tracks_declaration_location_and_frequency() {
    let vs = Program::parse(VS, 1).unwrap();
    // An unused SV_Position in ISGN does not request position generation.
    assert!(
        Program::parse(CENTROID_COLOR, 0)
            .unwrap()
            .pixel_position
            .is_none()
    );
    for (blob, location, per_sample, model_41) in [
        (PIXEL_POSITION, 0, false, false),
        (POSITION_XY, 0, false, false),
        (POSITION_DELTA, 0, false, false),
        (CENTROID_POSITION, 1, false, false),
        (SAMPLE_POSITION, 2, true, true),
        (MIXED_POSITION, 0, true, true),
    ] {
        assert_eq!(
            Program::parse_for_level(blob, 0, 0xa000).is_none(),
            model_41
        );
        let ps = Program::parse_for_level(blob, 0, 0xa100).unwrap();
        assert!(ps.inputs.links(&vs.outputs, false));
        assert_eq!(ps.pixel_position, Some(0));
        assert_eq!(ps.screen_linear, 1);
        assert_eq!(ps.interpolation_point(0, 0, 1, 2), location);
        assert_eq!(ps.sample_frequency(), per_sample);
    }
}

#[test]
fn reject_inconsistent_pixel_position_declarations() {
    let decl = &[0x04002064, 0x1010f2, 0, 1];
    let signature = &[0, 1, 3, 0, 0xf0f];
    for changed in [
        change_word(PIXEL_POSITION, signature, 0, 1),
        change_word(PIXEL_POSITION, signature, 1, 0),
        change_word(PIXEL_POSITION, signature, 2, 1),
        change_word(PIXEL_POSITION, &[u32::from_le_bytes(*b"SV_P")], 0, 0),
        change_word(PIXEL_POSITION, decl, 0, 0x04001064),
        change_word(PIXEL_POSITION, decl, 0, 0x04003864),
        change_word(PIXEL_POSITION, decl, 1, 0x101002),
        change_word(PIXEL_POSITION, decl, 1, 0x101032),
        change_word(PIXEL_POSITION, decl, 2, 1),
        change_word(PIXEL_POSITION, decl, 3, 5),
        change_word(POSITION_XY, &[0x101446, 0], 0, 0x101e46),
    ] {
        assert!(Program::parse(&changed, 0).is_none());
    }
}

#[test]
fn centroid_location_and_perspective_are_independent() {
    let vs = Program::parse(VS, 1).unwrap();
    for (blob, location, linear) in [
        (CENTROID_COLOR, 1, false),
        (CENTROID_LINEAR, 1, true),
        (CENTROID_GRADIENT, 1, false),
        (PIXEL_LINEAR, 0, true),
    ] {
        let ps = Program::parse_for_level(blob, 0, 0xa000).unwrap();
        assert!(ps.inputs.links(&vs.outputs, false));
        assert!(!ps.sample_frequency());
        assert_eq!(ps.interpolation_point(0, 0, 1, 2), 0);
        assert_eq!(ps.interpolation_point(1, 0, 1, 2), location);
        assert_eq!(ps.screen_linear, if linear { 2 } else { 0 });
    }
    let mixed = Program::parse(CENTROID_MIXED, 0).unwrap();
    assert!(mixed.sample_frequency());
    assert_eq!(mixed.interpolation_point(1, 0, 1, 2), 1);
    let mask = Program::parse(CENTROID_MASK, 0).unwrap();
    assert!(mask.outputs.coverage && !mask.sample_frequency());
    assert_eq!(mask.interpolation_point(1, 0, 1, 2), 1);
    let sample = Program::parse(SAMPLE_LINEAR, 0).unwrap();
    assert_eq!(sample.interpolation_point(1, 0, 1, 2), 2);
}

#[test]
fn distinguish_flat_and_invalid_centroid_declarations() {
    let decl = &[0x03001862, 0x1010f2, 1];
    let flat = change_word(CENTROID_COLOR, decl, 0, 0x03000862);
    let ps = Program::parse(&flat, 0).unwrap();
    assert_eq!(ps.inputs.flat, 1 << 1);
    assert_eq!(ps.centroid_varyings, 0);
    assert!(!ps.perspective_inputs_only());
    for changed in [
        change_word(CENTROID_COLOR, decl, 0, 0x03000062),
        change_word(CENTROID_COLOR, decl, 0, 0x03003062),
        change_word(CENTROID_COLOR, decl, 0, 0x03003862),
        change_word(CENTROID_COLOR, decl, 1, 0x101012),
        change_word(CENTROID_COLOR, decl, 2, 0),
    ] {
        assert!(Program::parse(&changed, 0).is_none());
    }
}

#[test]
fn facing_is_flat_and_independent_of_sample_index() {
    let vs = Program::parse(VS, 1).unwrap();
    for (blob, reg, model_41) in [
        (FACE_COLOR, 0, false),
        (FACE_BITS, 0, false),
        (FACE_TINT, 2, false),
        (FACE_SAMPLE, 0, true),
        (FACE_MASK, 0, true),
    ] {
        assert_eq!(
            Program::parse_for_level(blob, 0, 0xa000).is_none(),
            model_41
        );
        let ps = Program::parse_for_level(blob, 0, 0xa100).unwrap();
        assert!(ps.inputs.links(&vs.outputs, false));
        assert!(!ps.perspective_inputs_only());
        assert_eq!(ps.sample_frequency(), blob == FACE_SAMPLE);
        let front = ps.inputs.front.unwrap();
        assert_eq!((front.reg, front.lane), (reg, 0));
        let mut input = [ZERO; 4];
        if let Some(sample) = ps.inputs.sample {
            assert_eq!((sample.reg, sample.lane), (0, 1));
            sample.broadcast(&mut input, 3);
        }
        for (bits, r, b, coverage) in [(u32::MAX, 1., 0., 10), (0, 0., 1., 5)] {
            front.broadcast(&mut input, bits);
            for lane in &mut input {
                lane[1] = [1., 0.5, 0., 1.];
                assert_eq!(front.read(lane), bits);
            }
            let result = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
            let expected = match blob {
                FACE_COLOR => [r, 0., b, 1.],
                FACE_TINT => [r, 0.5, b, 1.],
                FACE_SAMPLE => [r, 0.75, b, 1.],
                FACE_MASK => {
                    assert_eq!(result.coverage, [coverage; 4]);
                    [1., 1., 0., 1.]
                }
                _ => [r; 4],
            };
            for pixel in result.registers {
                assert_eq!(pixel[0], expected);
            }
        }
    }
}

#[test]
fn vertex_conditional_move_and_signed_conversion_use_raw_bits() {
    // Replace MAD and MOV with MOVC and ITOF using the same operands.
    let words = change_word(VS, &[0x0b000032, 0x1020f2, 0], 0, 0x0b000037);
    let words = change_word(&words, &[0x05000036, 0x1020f2, 1], 0, 0x0500002b);
    let vs = Program::parse(&words, 1).unwrap();
    let mut cb = ZERO;
    cb[0] = [1., f32::from_bits(0xffc01234), -0., 4.];
    cb[1] = [5., 6., 7., 8.];
    let mut input = ZERO;
    input[0] = [0., -0., f32::NAN, f32::from_bits(1)];
    input[1] = [0, -1, 2, i32::MIN].map(|v| f32::from_bits(v as u32));
    let result = vs.run(&input, &cb);
    assert_eq!(
        result[0].map(f32::to_bits),
        [5f32.to_bits(), 0xffc01234, 0x80000000, 4f32.to_bits()]
    );
    assert_eq!(result[1], [0., -1., 2., i32::MIN as f32]);
}

#[test]
fn reject_inconsistent_facing_declarations() {
    let signature = &[0, 9, 1, 0, 0x101];
    let decl = &[0x04000863, 0x101012, 0, 9];
    for changed in [
        change_word(FACE_COLOR, signature, 0, 1),
        change_word(FACE_COLOR, signature, 1, 10),
        change_word(FACE_COLOR, signature, 2, 3),
        change_word(FACE_COLOR, signature, 4, 0x303),
        change_word(FACE_COLOR, &[u32::from_le_bytes(*b"SV_I")], 0, 0),
        change_word(FACE_COLOR, decl, 0, 0x04001063),
        change_word(FACE_COLOR, decl, 1, 0x101022),
        change_word(FACE_COLOR, decl, 2, 1),
        change_word(FACE_COLOR, decl, 3, 10),
        change_word(FACE_COLOR, &[0x101006, 0], 0, 0x101556),
        change_word(FACE_SAMPLE, &[10, 1, 0, 0x202], 3, 0x101),
        change_word(FACE_SAMPLE, decl, 3, 10),
        change_word(FACE_MASK, &[0x08000037, 0xf001, 0x10100a], 2, 0x101006),
    ] {
        assert!(Program::parse(&changed, 0).is_none());
    }
}

#[test]
fn sample_frequency_is_selected_by_index_or_interpolation() {
    let vs = Program::parse(VS, 1).unwrap();
    assert!(!Program::parse(PS, 0).unwrap().sample_frequency());
    for (blob, reg, varying, linear) in [
        (SAMPLE_NUMBER, Some(0), 0, 0),
        (SAMPLE_MIXED, Some(2), 0, 0),
        (SAMPLE_COLOR, None, 2, 0),
        (SAMPLE_LINEAR, None, 2, 2),
    ] {
        assert!(Program::parse_for_level(blob, 0, 0xa000).is_none());
        let ps = Program::parse_for_level(blob, 0, 0xa100).unwrap();
        assert!(ps.sample_frequency() && ps.inputs.links(&vs.outputs, false));
        assert_eq!(ps.inputs.sample.map(|c| c.reg), reg);
        assert_eq!((ps.sample_varyings, ps.screen_linear), (varying, linear));
    }
    let ps = Program::parse(SAMPLE_NUMBER, 0).unwrap();
    let mut input = [ZERO; 4];
    ps.inputs.sample.unwrap().broadcast(&mut input, 3);
    for pixel in ps.run_quad(&input, &ZERO, |_, _| unreachable!()) {
        assert_eq!(pixel[0], [0.1875, 0., 0., 1.]);
    }
}

#[test]
fn reject_inconsistent_sample_declarations() {
    let signature = &[10, 1, 0, 0x101];
    let decl = &[0x04000863, 0x101012, 0, 10];
    for changed in [
        change_word(SAMPLE_NUMBER, signature, 1, 3),
        change_word(SAMPLE_NUMBER, signature, 3, 0x303),
        change_word(SAMPLE_NUMBER, decl, 0, 0x04001063),
        change_word(SAMPLE_NUMBER, decl, 1, 0x101022),
        change_word(SAMPLE_NUMBER, decl, 2, 1),
        change_word(SAMPLE_NUMBER, decl, 3, 5),
        change_word(SAMPLE_NUMBER, &[0x10100a, 0], 0, 0x10101a),
        change_word(SAMPLE_NUMBER, &[0x41, 0x21], 0, 0x40),
        change_word(SAMPLE_COLOR, &[0x41, 15], 0, 0x40),
        change_word(SAMPLE_COLOR, &[0x03003062, 0x1010f2, 1], 0, 0x03004062),
    ] {
        assert!(Program::parse(&changed, 0).is_none());
    }
}

#[test]
fn nested_branches_restore_the_parent_lanes_and_rejoin_for_derivatives() {
    let ps = Program::parse_for_level(BRANCH_NESTED, 0, 0xa000).unwrap();
    assert!(ps.pixel_expression(&ZERO).is_none());
    let mut input = [ZERO; 4];
    for (i, lane) in input.iter_mut().enumerate() {
        lane[0] = [10.5 + (i % 2) as f32, 10.5 + (i / 2) as f32, 0., 1.];
    }
    let out = ps.run_quad(&input, &ZERO, |_, _| unreachable!());
    assert_eq!(
        out.map(|p| p[0]),
        [
            [1., 0., 0., 1.],
            [0., 0., 1., 1.],
            [0., 1., 0., 1.],
            [1., 1., 0., 1.],
        ]
    );
    let ps = Program::parse(BRANCH_GRADIENT, 0).unwrap();
    for (i, pixel) in ps
        .run_quad(&input, &ZERO, |_, _| unreachable!())
        .iter()
        .enumerate()
    {
        assert_eq!(pixel[0], [1., (i % 2) as f32, 0., 1.]);
    }
    let ps = Program::parse(BRANCH_ZERO, 0).unwrap();
    for bits in [0, 1, 0x80000000, u32::MAX] {
        let mut cb = ZERO;
        cb[0][0] = f32::from_bits(bits);
        let color = if bits == 0 {
            [1., 0., 0., 1.]
        } else {
            [0., 0., 1., 1.]
        };
        assert_eq!(
            ps.run_quad(&input, &cb, |_, _| unreachable!())
                .map(|p| p[0]),
            [color; 4]
        );
    }
}

#[test]
fn inactive_branches_skip_texture_reads_discard_and_scalar_writes() {
    let ps = Program::parse(BRANCH_TEXTURE, 0).unwrap();
    let mut input = [ZERO; 4];
    for (i, lane) in input.iter_mut().enumerate() {
        lane[1][0] = i as f32 * 0.125;
        lane[0] = [12.5 + (i % 2) as f32, 10.5 + (i / 2) as f32, 0., 1.];
    }
    let reads = std::cell::Cell::new(0);
    let out = ps.run_quad(&input, &ZERO, |slot, read| {
        assert_eq!(slot, 4);
        let TextureRead::Sample { uv, .. } = read else {
            panic!()
        };
        assert!(uv[0] >= 0.1875);
        reads.set(reads.get() + 1);
        [0., 1., 0., 1.]
    });
    assert_eq!(reads.get(), 2);
    assert_eq!(out[0][0], [1., 0., 1., 1.]);
    assert_eq!(out[2][0], [0., 1., 0., 1.]);
    let ps = Program::parse(BRANCH_DEPTH, 0).unwrap();
    let out = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
    assert_eq!(out.discarded, [true, false, false, false]);
    assert_eq!(out.depth, [0.125, 0.75, 0.125, 0.75]);
    assert!(Program::parse_for_level(BRANCH_SAMPLE, 0, 0xa000).is_none());
    let ps = Program::parse(BRANCH_SAMPLE, 0).unwrap();
    for i in 0..4 {
        ps.inputs.sample.unwrap().broadcast(&mut input, i);
        let out = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
        assert_eq!(out.coverage, [if i % 2 == 0 { 1 } else { 8 }; 4]);
    }
}

#[test]
fn branches_select_vertex_channels_and_geometry_emission() {
    let vs = Program::parse_for_level(BRANCH_VERTEX, 1, 0xa000).unwrap();
    let mut input = ZERO;
    for r in [0.25, 0.5] {
        input[1] = [r, 0.125, 0.75, 1.];
        let out = vs.run_vertex(&input, &ZERO, &[], |_, _| unreachable!());
        assert_eq!(
            out[1],
            if r < 0.5 {
                input[1]
            } else {
                [0.75, 0.125, r, 1.]
            }
        );
    }
    let gs = Program::parse_for_level(BRANCH_GEOMETRY, 2, 0xa000).unwrap();
    for id in [0, 1, u32::MAX] {
        let mut emitted = 0;
        gs.triangles(&[input; 3], id, &ZERO, |triangle| {
            assert_eq!(triangle, [input; 3]);
            emitted += 1;
            Some(())
        })
        .unwrap();
        assert_eq!(emitted, u32::from(id != 0));
    }
}

// The stripped SDK fixtures end in SHDR or SHEX. Keep the token count, chunk size
// and container length consistent when testing other instruction sequences.
fn edit_shader(blob: &[u8], edit: impl FnOnce(&mut Vec<u32>)) -> Vec<u8> {
    let start = blob
        .windows(4)
        .position(|w| w == b"SHDR" || w == b"SHEX")
        .unwrap()
        + 8;
    let mut code: Vec<_> = blob[start..]
        .chunks_exact(4)
        .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
        .collect();
    assert_eq!(code[1] as usize, code.len());
    edit(&mut code);
    code[1] = code.len() as u32;
    let mut data = blob[..start].to_vec();
    data[start - 4..].copy_from_slice(&(code[1] * 4).to_le_bytes());
    data.extend(code.into_iter().flat_map(u32::to_le_bytes));
    let size = data.len() as u32;
    data[24..28].copy_from_slice(&size.to_le_bytes());
    data
}

fn omit(blob: &[u8], words: &[u32]) -> Vec<u8> {
    edit_shader(blob, |code| {
        let at = code.windows(words.len()).position(|w| w == words).unwrap();
        code.drain(at..at + words.len());
    })
}

// FXC emits IF, output writes, RET, ENDIF. These fixtures don't modify
// the predicate in that arm. Move the writes before a single RETC to
// exercise the equivalent scalar opcode in the host interpreter.
fn conditional_return(blob: &[u8]) -> Vec<u8> {
    edit_shader(blob, |code| {
        let mut start = 2;
        while code[start] & 0x7ff != 31 {
            start += ((code[start] >> 24) & 127) as usize;
        }
        let length = (code[start] >> 24) as usize;
        let end = code
            .windows(2)
            .position(|w| w == [0x0100003e, 0x01000015])
            .unwrap();
        code[start] = (code[start] & !0x7ff) | 63;
        code[start..end].rotate_left(length);
        code.drain(end..end + 2);
    })
}

#[test]
fn switches_choose_one_label_per_lane_before_writing_the_selector() {
    let mut input = [ZERO; 4];
    for (p, x) in input.iter_mut().zip([10.5, 11.5, 13.5, 14.5]) {
        p[0] = [x, 10.5, 0., 1.];
    }
    let draw = |blob: &[u8], input: &[program::Registers; 4]| {
        let ps = Program::parse_for_level(blob, 0, 0xa000).unwrap();
        ps.run_quad(input, &ZERO, |_, _| unreachable!())
            .map(|p| p[0])
    };
    assert_eq!(
        draw(SWITCH_COLOR, &input),
        [
            [0., 0.25, 0., 1.],
            [0.25, 0.25, 0., 1.],
            [0.25, 0.25, 0., 1.],
            [1., 0.25, 0., 1.],
        ]
    );
    for (p, xy) in input
        .iter_mut()
        .zip([[10.5, 11.5], [10.5, 12.5], [11.5, 10.5], [12.5, 11.5]])
    {
        p[0] = [xy[0], xy[1], 0., 1.];
    }
    assert_eq!(
        draw(SWITCH_NESTED, &input),
        [
            [0., 1., 0., 1.],
            [1., 1., 0., 1.],
            [0., 0., 1., 1.],
            [0., 1., 1., 1.],
        ]
    );
    let clip = Program::parse(SWITCH_CLIP, 0).unwrap();
    let result = clip.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
    assert_eq!(result.depth, [0.25, 0.25, 0.5, 0.75]);
    assert_eq!(result.discarded, [false, false, true, false]);
}

#[test]
fn switch_default_can_come_first_share_a_body_or_be_absent() {
    let edit_default = |mode| {
        edit_shader(SWITCH_BITS, |code| {
            let start = code.iter().position(|&w| w == 0x0400004c).unwrap();
            let fallback = code.iter().position(|&w| w == 0x0100000a).unwrap();
            let end = code.iter().position(|&w| w == 0x01000017).unwrap();
            let default: Vec<_> = code.drain(fallback..end).collect();
            match mode {
                0 => {
                    code.splice(start + 4..start + 4, default);
                }
                1 => code.insert(start + 4, 0x0100000a),
                2 => {
                    // Initialize the temporary before a switch without DEFAULT.
                    code.splice(start..start, default[1..default.len() - 1].iter().copied());
                }
                _ => {}
            }
        })
    };
    let red = [1., 0., 0., 1.];
    let blue = [0., 0., 1., 1.];
    for (blob, fallback) in [
        (SWITCH_BITS, blue),
        (&edit_default(0), blue),
        (&edit_default(1), red),
        (&edit_default(2), blue),
    ] {
        let ps = Program::parse(blob, 0).unwrap();
        for (word, expected) in [
            (0, red),
            (1, fallback),
            (0x80000000, [0., 1., 0., 1.]),
            (u32::MAX, [1., 1., 0., 1.]),
        ] {
            let mut cb = ZERO;
            cb[0][0] = f32::from_bits(word);
            assert_eq!(ps.run(&ZERO, &cb)[0], expected);
        }
    }
    assert!(Program::parse(&edit_default(3), 0).is_none());
}

#[test]
fn switch_texture_fetches_and_sample_outputs_are_case_local() {
    let ps = Program::parse(SWITCH_TEXTURE, 0).unwrap();
    let mut input = [ZERO; 4];
    for (i, p) in input.iter_mut().enumerate() {
        p[1][0] = (i as f32 + 0.5) / 8.;
    }
    let reads = std::cell::Cell::new(0);
    let out = ps.run_quad(&input, &ZERO, |slot, read| {
        assert_eq!(slot, 4);
        let TextureRead::Sample { uv, .. } = read else {
            panic!()
        };
        reads.set(reads.get() + 1);
        [uv[0], 0., 0., 1.]
    });
    assert_eq!(reads.get(), 2);
    assert_eq!(
        out.map(|p| p[0]),
        [
            [0., 1., 1., 1.],
            [0.1875, 0., 0., 1.],
            [1., 1., 0., 1.],
            [0.4375, 0., 0., 1.],
        ]
    );
    assert!(Program::parse_for_level(SWITCH_SAMPLE, 0, 0xa000).is_none());
    let ps = Program::parse(SWITCH_SAMPLE, 0).unwrap();
    for (i, mask) in [9, 2, 0, 9].into_iter().enumerate() {
        ps.inputs.sample.unwrap().broadcast(&mut input, i as u32);
        let result = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
        assert_eq!(result.coverage, [mask; 4]);
        let mut color = [0., 0., 0., 1.];
        color[i % 3] = 1.;
        assert_eq!(result.registers[0][0], color);
    }
}

#[test]
fn break_targets_the_innermost_loop_or_switch() {
    let mut input = [ZERO; 4];
    for (p, xy) in input
        .iter_mut()
        .zip([[10.5, 10.5], [11.5, 10.5], [14.5, 11.5], [15.5, 12.5]])
    {
        p[0] = [xy[0], xy[1], 0., 1.];
    }
    let ps = Program::parse(SWITCH_LOOP, 0).unwrap();
    let colors = ps
        .run_quad(&input, &ZERO, |_, _| unreachable!())
        .map(|p| p[0]);
    assert_eq!(
        colors,
        [
            [0., 0.875, 0., 1.],
            [1., 0., 0., 1.],
            [1., 0., 0., 1.],
            [0., 0.5, 0., 1.],
        ]
    );
    let ps = Program::parse(SWITCH_LOOP_INSIDE, 0).unwrap();
    let colors = ps
        .run_quad(&input, &ZERO, |_, _| unreachable!())
        .map(|p| p[0][0]);
    assert_eq!(colors, [0.25, 0.5, 1., 0.]);

    // A draw-dependent case that resets the loop counter can defeat the bound.
    let reset = edit_shader(SWITCH_LOOP, |code| {
        let at = code.iter().position(|&w| w == 0x0100000a).unwrap() + 1;
        code.splice(at..at, [0x05000036, 0x100042, 0, 0x4001, 0]);
    });
    assert!(Program::parse(&reset, 0).is_none());
    // A constant selector always picks case 11, so DEFAULT is unreachable.
    let fixed = edit_shader(&reset, |code| {
        let at = code.iter().position(|&w| w == 0x0300004c).unwrap();
        code[at + 1] = 0x4001;
        code[at + 2] = 11;
    });
    let ps = Program::parse(&fixed, 0).unwrap();
    assert_eq!(ps.run(&ZERO, &ZERO)[0], [0., 1., 0., 1.]);
}

#[test]
fn scalar_shift_counts_use_five_bits_and_preserve_signedness() {
    // All four components share the count from y, after swizzling the value.
    for op in [41, 42, 85] {
        let blob = change_word(BW_VECTOR, &[0x0900002a], 0, 0x09000000 | op);
        let ps = Program::parse_for_level(&blob, 0, 0xa000).unwrap();
        for count in (0..64).chain([0x80000000, 0xffffffe4, u32::MAX]) {
            let mut cb = ZERO;
            cb[0] = [0x80000001, count, 0x7fc01234, 0xff800001].map(f32::from_bits);
            let expected = [0xff800001u32, 0x7fc01234, count, 0x80000001].map(|x| {
                let n = count & 31;
                match op {
                    41 => x << n,
                    42 => ((x as i32) >> n) as u32,
                    _ => x >> n,
                }
            });
            assert_eq!(
                ps.run(&ZERO, &cb)[0].map(f32::to_bits),
                expected,
                "{op} {count}"
            );
        }
        let vector = change_word(&blob, &[0x20801a], 0, 0x208e46);
        assert!(Program::parse(&vector, 0).is_none());
    }
}

#[test]
fn bitwise_operations_keep_components_and_overlapping_sources() {
    // Return the four words before the probe extracts a byte from each.
    let raw = edit_shader(BW_LOGIC, |code| {
        let at = code.iter().position(|&w| w == 0x08000055).unwrap();
        code.splice(at..code.len() - 1, [0x05000036, 0x1020f2, 0, 0x100e46, 0]);
    });
    let ps = Program::parse(&raw, 0).unwrap();
    let mut cb = ZERO;
    for (x, y) in [
        (0, u32::MAX),
        (0x80000001, 0x7fc01234),
        (0x12345678, 0xabcdef01),
    ] {
        cb[0] = [x, y, 0, 0].map(f32::from_bits);
        assert_eq!(
            ps.run(&ZERO, &cb)[0].map(f32::to_bits),
            [x & y, x | y, !x, x ^ y]
        );
    }

    // MOV r0, cb0[0]. ISHR r0.xw, r0.wzyx, r0.x. MOV o0, r0.
    let masked = edit_shader(BW_SHIFT, |code| {
        let at = code.iter().position(|&w| w == 0x0900002a).unwrap();
        code.splice(
            at..code.len() - 1,
            [
                0x06000036, 0x1000f2, 0, 0x208e46, 0, 0, 0x0700002a, 0x100092, 0, 0x1001b6, 0,
                0x10000a, 0, 0x05000036, 0x1020f2, 0, 0x100e46, 0,
            ],
        );
    });
    cb[0] = [33, 1, 0x7fc00001, 0x80000002].map(f32::from_bits);
    let ps = Program::parse(&masked, 0).unwrap();
    assert_eq!(
        ps.run(&ZERO, &cb)[0].map(f32::to_bits),
        [0xc0000001, 1, 0x7fc00001, 16]
    );
}

#[test]
fn bitwise_loop_updates_must_reach_a_static_exit() {
    let ps = Program::parse(BW_LOOP, 0).unwrap();
    assert_eq!(ps.run(&ZERO, &ZERO)[0], [0.5, 0.5, 0., 0.]);
    let update = &[0x0700002a, 0x100042, 0, 0x10002a, 0, 0x4001, 1];
    // Replace the update of -16 and the exit value. Each update must
    // terminate after exactly one iteration with the supplied target.
    for (op, rhs, target) in [
        (1, 15, 0),
        (41, 2, 0xffffffc0),
        (59, 0, 15),
        (60, 3, 0xfffffff3),
        (85, 4, 0x0fffffff),
        (87, 0xff, 0xffffff0f),
    ] {
        let blob = change_word(BW_LOOP, &[0x4001, 0xffffffff], 1, target);
        let blob = edit_shader(&blob, |code| {
            let at = code
                .windows(update.len())
                .position(|w| w == update)
                .unwrap();
            if op == 59 {
                code[at] = 0x0500003b;
                code.drain(at + 5..at + 7);
            } else {
                code[at] = 0x07000000 | op;
                code[at + 6] = rhs;
            }
        });
        let ps = Program::parse(&blob, 0).unwrap();
        assert_eq!(ps.run(&ZERO, &ZERO)[0], [0.125, 0.125, 0., 0.]);
    }
    // A masked count of zero stalls. A logical shift can never reach -1.
    let stalled = change_word(BW_LOOP, update, 6, 32);
    let logical = change_word(BW_LOOP, update, 0, 0x07000055);
    let variable = edit_shader(BW_LOOP, |code| {
        let at = code
            .windows(update.len())
            .position(|w| w == update)
            .unwrap();
        code[at + 5..at + 7].copy_from_slice(&[0x10100a, 1]);
    });
    for invalid in [stalled, logical, variable] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
}

#[test]
fn bitwise_coverage_outputs_are_scalar() {
    assert!(Program::parse_for_level(BW_SAMPLE, 0, 0xa000).is_none());
    let write = &[0x06000057, 0xf001, 0x10000a, 0, 0x4001, 10];
    for op in [42, 59, 60, 87] {
        let blob = edit_shader(BW_SAMPLE, |code| {
            let at = code.windows(write.len()).position(|w| w == write).unwrap();
            if op == 59 {
                code[at] = 0x0400003b;
                code.drain(at + 4..at + 6);
            } else {
                code[at] = 0x06000000 | op;
            }
        });
        let ps = Program::parse(&blob, 0).unwrap();
        for i in [0, 1, 2, 3, 31] {
            let mut input = [ZERO; 4];
            ps.inputs.sample.unwrap().broadcast(&mut input, i);
            let out = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
            let bit = 1u32 << i;
            let expected = match op {
                42 => ((bit as i32) >> 10) as u32,
                59 => !bit,
                60 => bit | 10,
                _ => bit ^ 10,
            };
            assert_eq!(out.coverage, [expected; 4]);
        }
    }
    for invalid in [
        change_word(BW_SAMPLE, write, 2, 0x100006),
        change_word(BW_SAMPLE, write, 0, 0x06002057),
        change_word(BW_SAMPLE, write, 0, 0x05000057),
        change_word(BW_VECTOR, &[0x0900002a], 0, 0x0900202a),
        change_word(BW_LOGIC, &[0x0600003b], 0, 0x0600203b),
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
}

// The probe converts one byte at a time to UNORM. Read the underlying
// registers in the host tests, including any overwritten source lanes.
fn integer_words(blob: &[u8]) -> Program {
    let code = edit_shader(blob, |code| {
        let at = code.iter().position(|&w| w == 0x08000055).unwrap();
        code.splice(at..code.len() - 1, [0x05000036, 0x1020f2, 0, 0x100e46, 0]);
    });
    Program::parse_for_level(&code, 0, 0xa000).unwrap()
}

#[test]
fn integer_arithmetic_wraps_and_compares_raw_words() {
    let products = integer_words(IM_PRODUCTS);
    let bounds = integer_words(IM_BOUNDS);
    let divide = integer_words(IM_DIVIDE);
    let values = [0u32, 1, 3, 0x7fc00001, 0x7fffffff, 0x80000000, 0xffffffff];
    for x in values {
        for y in values {
            let z = 0xfc001234;
            let mut cb = ZERO;
            cb[0] = [x, y, z, 0].map(f32::from_bits);
            let run = |ps: &Program| ps.run(&ZERO, &cb)[0].map(f32::to_bits);
            let xy = x.wrapping_mul(y);
            assert_eq!(
                run(&products),
                [
                    xy,
                    x.wrapping_mul(z).wrapping_add(y),
                    z.wrapping_sub(xy),
                    x.wrapping_neg()
                ]
            );
            let (a, b) = (x as i32, y as i32);
            assert_eq!(
                run(&bounds),
                [a.min(b) as u32, a.max(b) as u32, x.min(y), x.max(y)]
            );
            assert_eq!(
                run(&divide),
                [
                    x.checked_div(y).unwrap_or(u32::MAX),
                    x.checked_rem(y).unwrap_or(u32::MAX),
                    y.checked_div(x).unwrap_or(u32::MAX),
                    y.checked_rem(x).unwrap_or(u32::MAX)
                ]
            );
        }
    }
}

fn graphics_pair(op: u32, discard: Option<usize>) -> Vec<u8> {
    edit_shader(IM_DIVIDE, |code| {
        // Load both source registers and write the results back over them.
        // The reversed swizzles must see the original values in both lanes.
        let at = code.iter().position(|&w| w == 0x0b00004e).unwrap();
        let length = if discard.is_some() { 8 } else { 9 };
        let mut body = vec![
            0x06000036,
            0x100032,
            0,
            0x208046,
            0,
            0,
            0x06000036,
            0x100032,
            1,
            0x2080e6,
            0,
            0,
            (length << 24) | op,
        ];
        for i in 0..2 {
            if Some(i) == discard {
                body.push(0xd000);
            } else {
                body.extend([0x100032, i as u32]);
            }
        }
        body.extend([
            0x100016, 0, 0x100016, 1, 0x05000036, 0x102032, 0, 0x100046, 0, 0x05000036, 0x1020c2,
            0, 0x100406, 1,
        ]);
        code.splice(at..code.len() - 1, body);
    })
}

#[test]
fn graphics_pairs_preserve_both_sources_and_null_results() {
    for op in [38, 81, 78] {
        for discard in [None, Some(0), Some(1)] {
            let code = graphics_pair(op, discard);
            let ps = Program::parse(&code, 0).unwrap();
            for [x, y, z, w] in [
                [0x80000000u32, 0xffffffff, 0xffffffff, 0xffffffff],
                [23, 0xfffffff9, 0, 7],
                [0x7fffffff, 0x10001, 0x80000000, 0x10001],
            ] {
                let mut cb = ZERO;
                cb[0] = [x, y, z, w].map(f32::from_bits);
                let mut expected = [x, y, z, w];
                for (i, (a, b)) in [(y, w), (x, z)].into_iter().enumerate() {
                    let product = if op == 38 {
                        (a as i32 as i128) * (b as i32 as i128)
                    } else {
                        i128::from(a) * i128::from(b)
                    };
                    let (first, second) = if op == 78 {
                        (
                            a.checked_div(b).unwrap_or(u32::MAX),
                            a.checked_rem(b).unwrap_or(u32::MAX),
                        )
                    } else {
                        ((product >> 32) as u32, product as u32)
                    };
                    if discard != Some(0) {
                        expected[i] = first;
                    }
                    if discard != Some(1) {
                        expected[i + 2] = second;
                    }
                }
                assert_eq!(
                    ps.run(&ZERO, &cb)[0].map(f32::to_bits),
                    expected,
                    "{op} {discard:?}"
                );
            }
        }
    }
}

#[test]
fn integer_mad_negates_before_wrapping_and_controls_coverage() {
    let mut cb = ZERO;
    cb[0] = [3, 5, 7, 0].map(f32::from_bits);
    let mad = |op, modifier| {
        edit_shader(IM_PRODUCTS, |code| {
            let at = code.iter().position(|&w| w == 0x0c000023).unwrap();
            code[at] = 0x0c000000u32 | op;
            if let Some(token) = modifier {
                code[at] += 0x03000000;
                for i in [9, 6, 3] {
                    code[at + i] |= 0x80000000;
                    code.insert(at + i + 1, token);
                }
            }
        })
    };
    let signed = integer_words(&mad(35, Some(0x41)));
    let unsigned = integer_words(&mad(82, None));
    assert_eq!(signed.run(&ZERO, &cb)[0][1].to_bits(), 16);
    assert_eq!(unsigned.run(&ZERO, &cb)[0][1].to_bits(), 26);
    for invalid in [mad(35, Some(0x81)), mad(82, Some(0x41))] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
    assert!(Program::parse_for_level(IM_SAMPLE, 0, 0xa000).is_none());
    let ps = Program::parse(IM_SAMPLE, 0).unwrap();
    let mut input = [ZERO; 4];
    for i in 0..4 {
        ps.inputs.sample.unwrap().broadcast(&mut input, i);
        let out = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
        assert_eq!(out.coverage, [3 * i + 1; 4]);
    }
}

#[test]
fn division_can_write_coverage_in_either_slot() {
    for remainder in [false, true] {
        let code = edit_shader(IM_SAMPLE, |code| {
            let at = code.iter().position(|&w| w == 0x08000023).unwrap();
            let targets = if remainder {
                [0x100012, 0, 0xf001]
            } else {
                [0xf001, 0x100012, 0]
            };
            code[at] = 0x0800004e;
            code.splice(
                at + 1..at + 8,
                targets.into_iter().chain([0x10100a, 0, 0x4001, 3]),
            );
        });
        let ps = Program::parse(&code, 0).unwrap();
        let mut input = [ZERO; 4];
        for i in [0, 2, 3, 7] {
            ps.inputs.sample.unwrap().broadcast(&mut input, i);
            let out = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
            assert_eq!(out.coverage, [if remainder { i % 3 } else { i / 3 }; 4]);
        }
    }
}

#[test]
fn second_integer_result_can_bound_a_loop() {
    let ps = Program::parse(IM_LOOP, 0).unwrap();
    assert_eq!(ps.run(&ZERO, &ZERO)[0], [0.5, 0.5, 0., 0.]);
    // Start at 10 and stop when the remainder is 1. Division by three
    // terminates on the first update, division by two gets stuck at zero.
    let remainder = |d| {
        edit_shader(IM_LOOP, |code| {
            let temps = code.iter().position(|&w| w == 0x02000068).unwrap();
            code[temps + 1] = 2;
            let at = code.iter().position(|&w| w == 0x07000021).unwrap();
            code[at - 2] = 10;
            code[at] = 0x07000020;
            code[at + 6] = 1;
            let at = code.iter().position(|&w| w == 0x08000026).unwrap();
            code[at + 7] = d;
            code.splice(at..at + 2, [0x0900004e, 0x100042, 1]); // UDIV r1.z, r0.z
        })
    };
    let ps = Program::parse(&remainder(3), 0).unwrap();
    assert_eq!(ps.run(&ZERO, &ZERO)[0], [0.125, 0.125, 0., 0.]);
    assert!(Program::parse(&remainder(2), 0).is_none());
}

#[test]
fn graphics_pairs_validate_destinations_and_masks() {
    let pair = &[0x0b00004e, 0x100032, 0, 0x100032, 1];
    let both_null = edit_shader(IM_DIVIDE, |code| {
        let at = code.iter().position(|&w| w == pair[0]).unwrap();
        code.splice(at..at + 5, [0x0900004e, 0xd000, 0xd000]);
    });
    for invalid in [
        both_null,
        change_word(IM_DIVIDE, pair, 4, 0), // duplicate destination
        change_word(IM_DIVIDE, pair, 4, 2), // undeclared temporary
        change_word(IM_DIVIDE, pair, 3, 0x100072), // different masks
        change_word(IM_DIVIDE, pair, 3, 0x100002), // empty mask
        change_word(IM_DIVIDE, pair, 0, 0x0b00204e), // saturation
        change_word(IM_VECTOR, &[0x0a000026], 0, 0x09000026),
        change_word(IM_SAMPLE, &[0x08000023, 0xf001, 0x10100a], 2, 0x101006),
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
}

#[test]
fn geometry_resource_declarations_and_stage_limits() {
    let gs = Program::parse_for_level(GT_LEVEL, 2, 0xa000).unwrap();
    assert_eq!((gs.textures, gs.samplers), (1 << 127, 1 << 15));
    let gs = Program::parse_for_level(GT_BUFFER, 2, 0xa000).unwrap();
    assert_eq!((gs.textures, gs.buffers), (0, 1 << 127));
    let gs = Program::parse(GT_ARRAY, 2).unwrap();
    assert!(gs.accepts_texture(13, TextureKind::Array, 1));
    assert!(!gs.accepts_texture(13, TextureKind::Flat, 1));
    let gs = Program::parse(GT_SHADOW, 2).unwrap();
    assert_eq!(
        (gs.comparison_textures, gs.comparison_samplers),
        (1 << 6, 1 << 2)
    );
    assert!(Program::parse_for_level(GT_MS, 2, 0xa000).is_none());
    let gs = Program::parse(GT_MS, 2).unwrap();
    assert!(!gs.accepts_texture(5, TextureKind::Flat, 1));
    assert!(gs.accepts_texture(5, TextureKind::Flat, 4));
}

fn float4_bytes(values: &[[f32; 4]]) -> Vec<u8> {
    values
        .iter()
        .flatten()
        .flat_map(|x| x.to_le_bytes())
        .collect()
}

#[test]
fn geometry_fetches_use_stage_bindings_and_per_vertex_lod() {
    let mut input = [ZERO; 3];
    for (i, v) in input.iter_mut().enumerate() {
        v[0] = [i as f32, 0., 0., 1.];
        v[1][3] = i as f32 + 0.5;
    }
    let table = float4_bytes(&[[1.; 4], [2.; 4]]);
    let mut buffers = [None; 128];
    buffers[127] = ShaderBuffer::new(2, &table, 0, 2);
    let run = |blob: &[u8], buffers: &[Option<ShaderBuffer<'_>>]| {
        let gs = Program::parse(blob, 2).unwrap();
        let mut colors = None;
        gs.run_geometry(
            &input,
            0,
            &ZERO,
            buffers,
            |slot, read| match (slot, read) {
                (127, TextureRead::Load([1, 0, 0, 1])) => [3.; 4],
                (13, TextureRead::Load([0, 0, 1, 0])) => [4.; 4],
                (127, TextureRead::Dimensions(1)) => [8., 4., 1., 3.],
                (5, TextureRead::LoadSample([11, 11, 0], 2)) => [0.25, 0.375, 0., 1.],
                (5, TextureRead::Samples) => [4., 0., 0., 0.],
                (
                    127,
                    TextureRead::Sample {
                        face: 0,
                        sampler: 15,
                        reference: None,
                        uv: [1.25, 0.25],
                        slice: 0.,
                        offset: [0, 0, 0],
                        lod: Lod::Explicit(level),
                    },
                ) => [level; 4],
                (
                    6,
                    TextureRead::Sample {
                        face: 0,
                        sampler: 2,
                        reference: Some(0.125),
                        uv: [0.25, 0.25],
                        slice: 0.,
                        offset: [0, 0, 0],
                        lod: Lod::Explicit(0.),
                    },
                ) => [0.75, 0., 0., 0.],
                _ => panic!("unexpected geometry resource read at t{slot}"),
            },
            |triangle| {
                assert_eq!(triangle.map(|r| r[0]), input.map(|r| r[0]));
                assert!(colors.replace(triangle.map(|r| r[1])).is_none());
                Some(())
            },
        )
        .unwrap();
        colors.unwrap()
    };
    assert_eq!(run(GT_LEVEL, &[]), [[0.5; 4], [1.5; 4], [2.5; 4]]);
    assert_eq!(run(GT_LOAD, &[]), [[3.; 4]; 3]);
    assert_eq!(run(GT_ARRAY, &[]), [[4.; 4]; 3]);
    assert_eq!(run(GT_INFO, &[]), [[2., 1., 0.75, 1.]; 3]);
    assert_eq!(run(GT_SHADOW, &[]), [[0.75; 4]; 3]);
    assert_eq!(run(GT_MS, &[]), [[0.25, 0.375, 0.5, 1.]; 3]);
    assert_eq!(run(GT_BUFFER, &buffers), [[2.; 4]; 3]);
    buffers[127] = ShaderBuffer::new(2, &table, 0, 1);
    assert_eq!(run(GT_BUFFER, &buffers), [[0.; 4]; 3]);
    assert_eq!(run(GT_BUFFER, &[]), [[0.; 4]; 3]);
}

#[test]
fn geometry_rejects_bad_resources_and_implicit_gradients() {
    let lod = &[0x20103a, 0, 1];
    let implicit = omit(GT_LEVEL, lod);
    for bad in [
        change_word(GT_LEVEL, &[0x4001858, 0x107000, 127], 2, 128),
        change_word(GT_LEVEL, &[0x107e46, 127], 1, 126),
        change_word(GT_LEVEL, &[0x0300005a, 0x106000, 15], 2, 16),
        change_word(GT_LEVEL, &[0x106000, 15, 0x20103a], 1, 14),
        change_word(GT_LEVEL, lod, 1, 3), // vertex outside this triangle
        change_word(GT_LEVEL, lod, 2, 2), // undeclared input
        change_word(&implicit, &[0x0f000048], 0, 0x0c000045), // SAMPLE
        change_word(GT_LEVEL, &[0x0f000048], 0, 0x0f00004a), // SAMPLE_B
        change_word(GT_SHADOW, &[0x0e000047], 0, 0x0e000046), // SAMPLE_C
        change_word(GT_SHADOW, &[0x0300085a], 0, 0x0300005a), // ordinary sampler
        change_word(GT_MS, &[0x04002058], 0, 0x04001858), // single sample
        change_word(GT_BUFFER, &[0x04000858], 0, 0x04000058),
    ] {
        assert!(Program::parse(&bad, 2).is_none());
    }
}

// Replace just the first vertex's color computation. The other two EMITs
// still run FXC's original ADD, DIV and MOV with a reused temporary.
fn geometry_color(words: &[u32]) -> Vec<u8> {
    edit_shader(GA_DIVIDE, |code| {
        let start = code.iter().position(|&w| w == 0x0b000000).unwrap();
        let end = code.iter().position(|&w| w == 0x01000013).unwrap();
        code.splice(start..end, words.iter().copied());
    })
}

fn emitted_color(blob: &[u8], color: [f32; 4]) -> [f32; 4] {
    let gs = Program::parse_for_level(blob, 2, 0xa000).unwrap();
    let mut input = [ZERO; 3];
    input[0][1] = color;
    let mut first = None;
    gs.triangles(&input, 0, &ZERO, |tri| {
        assert!(first.replace(tri[0][1]).is_none());
        assert_eq!(tri[1][1], [0.25, 0.5, 0.75, 1.]);
        Some(())
    })
    .unwrap();
    first.unwrap()
}

#[test]
fn geometry_division_flushes_signed_denormals_and_saturates_last() {
    // DIV o1, v[0][1], l(-denorm,2,denorm,-2)
    let div = geometry_color(&[
        0x0b00000e,
        0x1020f2,
        1,
        0x201e46,
        0,
        1,
        0x4002,
        0x80000001,
        2f32.to_bits(),
        1,
        (-2f32).to_bits(),
    ]);
    let input = [1., -f32::MIN_POSITIVE, f32::from_bits(1), -0.5];
    let out = emitted_color(&div, input);
    assert_eq!(out[0], f32::NEG_INFINITY);
    assert_eq!(out[1].to_bits(), (-0.0f32).to_bits());
    assert!(out[2].is_nan());
    assert_eq!(out[3], 0.25);
    let sat = change_word(&div, &[0x0b00000e], 0, 0x0b00200e);
    assert_eq!(emitted_color(&sat, input), [0., 0., 0., 0.25]);
}

#[test]
fn geometry_masked_writes_must_cover_every_emitted_vertex() {
    // MOV_sat o1.xy, |v[0][1]| followed by an exact MOV of zw.
    let mov = [0x07002036, 0x102032, 1, 0x80201e46, 0x81, 0, 1];
    let tail = [0x06000036, 0x1020c2, 1, 0x201e46, 0, 1];
    let split = geometry_color(&[&mov[..], &tail[..]].concat());
    let input = [-0.5, 4., -0., f32::from_bits(0xffc01234)];
    assert_eq!(
        emitted_color(&split, input).map(f32::to_bits),
        [0.5f32.to_bits(), 1f32.to_bits(), 0x80000000, 0xffc01234]
    );
    assert!(Program::parse(&geometry_color(&mov), 2).is_none());
    // The following EMIT cannot inherit w from the first one.
    let missing = change_word(&split, &[0x05000036, 0x1020f2, 1], 1, 0x102072);
    assert!(Program::parse(&missing, 2).is_none());
}

#[test]
fn geometry_conversions_keep_integer_and_float_modifiers_distinct() {
    let unary = |op: u32, modifier| {
        geometry_color(&[0x07000000 | op, 0x1020f2, 1, 0x80201e46, modifier, 0, 1])
    };
    let input = [-1.75, 3.75, f32::INFINITY, f32::NAN];
    assert_eq!(
        emitted_color(&unary(27, 0xc1), input).map(f32::to_bits),
        [u32::MAX, (-3i32) as u32, i32::MIN as u32, 0]
    );
    assert_eq!(
        emitted_color(&unary(28, 0x81), input).map(f32::to_bits),
        [1, 3, u32::MAX, 0]
    );
    let words = [1, u32::MAX, i32::MIN as u32, 0].map(f32::from_bits);
    assert_eq!(
        emitted_color(&unary(43, 0x41), words),
        [-1., 1., i32::MIN as f32, 0.]
    );
    let unsigned = geometry_color(&[0x06000056, 0x1020f2, 1, 0x201e46, 0, 1]);
    assert_eq!(
        emitted_color(&unsigned, words),
        [1., u32::MAX as f32, 2147483648., 0.]
    );
    for invalid in [
        unary(43, 0x81),
        unary(86, 0x41),
        unary(27 | 0x2000, 0x41),
        unary(28 | 0x2000, 0x81),
    ] {
        assert!(Program::parse(&invalid, 2).is_none());
    }
}

#[test]
fn non_linear_pixel_math_bypasses_draw_shortcuts() {
    let sat = |blob| change_word(blob, &[0x08000038, 0x1020f2], 0, 0x08002038);
    let texture = Program::parse(&sat(TEX), 0).unwrap();
    let mut cb = ZERO;
    cb[0] = [1.; 4];
    assert!(texture.texture_input(&[ZERO; 3], &cb).is_none());
    assert!(texture.pixel_expression(&cb).is_none());

    let pixel = Program::parse(&sat(PS), 0).unwrap();
    let mut input = ZERO;
    input[1] = [4., -2., 0.25, 1.];
    assert!(pixel.affine(&[input; 3], &cb).is_none());
    assert_eq!(pixel.run(&input, &cb)[0], [0.25, 0., 1., 1.]);
    let abs = edit_shader(PS, |code| {
        let at = code.iter().position(|&w| w == 0x08000038).unwrap();
        code[at] = 0x09000038;
        code[at + 3] |= 0x80000000;
        code.insert(at + 4, 0x81);
    });
    let pixel = Program::parse(&abs, 0).unwrap();
    assert!(pixel.affine(&[input; 3], &cb).is_none());
    assert_eq!(pixel.run(&input, &cb)[0], [0.25, 2., 4., 1.]);
}

#[test]
fn loop_proof_clamps_saturated_initial_counter() {
    let init = &[0x08000036, 0x100032, 0, 0x4002, 0, 0, 0, 0];
    let signed = change_word(LOOP_COLOR, init, 5, i32::MIN as u32);
    assert!(Program::parse(&signed, 0).is_none());
    let zero = change_word(&signed, &init[..4], 0, 0x08002036);
    let mut input = ZERO;
    input[0][0] = 20.;
    assert_eq!(
        Program::parse(&zero, 0).unwrap().run(&input, &ZERO)[0][0],
        1.
    );
}

fn transcendental_shader(blob: &[u8]) -> Program {
    Program::parse_for_level(blob, 0, 0xa000).unwrap()
}

fn evaluate_math(ps: &Program, values: [f32; 4]) -> [f32; 4] {
    let mut cb = ZERO;
    cb[0] = values;
    ps.run(&ZERO, &cb)[0]
}

#[test]
fn exp_and_log_meet_the_shader_error_limits() {
    let exp = transcendental_shader(TR_EXP);
    let log = transcendental_shader(TR_LOG);
    let limit = 1.0 / 2097152.0;
    for exponent in -126..128 {
        for step in (0..64).step_by(4) {
            let inputs = core::array::from_fn(|i| exponent as f32 + (step + i) as f32 / 64.);
            let powers = evaluate_math(&exp, inputs);
            // Cover the complete mantissa interval in every normal binade.
            let values = core::array::from_fn(|i| {
                f32::from_bits(((exponent + 127) as u32) << 23 | ((step + i) as u32) << 17)
            });
            let logs = evaluate_math(&log, values);
            for i in 0..4 {
                let x = f64::from(inputs[i]).exp2();
                assert!(
                    (f64::from(powers[i]) - x).abs() <= limit * x,
                    "EXP {}",
                    inputs[i]
                );
                let y = f64::from(values[i]).log2();
                assert!(
                    (f64::from(logs[i]) - y).abs() <= limit * y.abs().max(1.),
                    "LOG {}",
                    values[i]
                );
            }
        }
    }
    let near = [0x3f7fffff, 0x3f800001, 0x3fffffff, 0x7f7fffff].map(f32::from_bits);
    for (x, y) in near.into_iter().zip(evaluate_math(&log, near)) {
        let expected = f64::from(x).log2();
        assert!((f64::from(y) - expected).abs() <= limit * expected.abs().max(1.));
    }
    let edge = evaluate_math(&exp, [-127., -126., f32::from_bits(0x42ffffff), 128.]);
    assert_eq!(
        edge,
        [
            0.,
            f32::MIN_POSITIVE,
            // The x86 host's binary32 exp2 is one ULP high here.
            f64::from(f32::from_bits(0x42ffffff)).exp2() as f32,
            f32::INFINITY
        ]
    );
}

#[test]
fn sincos_reduces_angles_and_preserves_output_order() {
    let sin = transcendental_shader(TR_SIN);
    let cos = transcendental_shader(TR_COS);
    let pair = transcendental_shader(TR_PAIR);
    let check = |angles: [f32; 4]| {
        let s = evaluate_math(&sin, angles);
        let c = evaluate_math(&cos, angles);
        let mixed = evaluate_math(&pair, angles);
        for i in 0..4 {
            let angle = f64::from(angles[i]);
            // The x86 host loses phase on large arguments. Every binary32
            // value at or above 2^47 is an integer multiple of 2^24.
            // Reduce those values in turns before using the host library.
            #[cfg(target_arch = "x86")]
            let angle = if angle.abs() >= (1u64 << 47) as f64 {
                // floor(2^152 / (2*pi)) mod 2^128. Rounding down one
                // step costs less than 2^-24 turns even at f32::MAX.
                const STEP: u128 = 0xdb93_9105_4a7f_09d5_f47d_4d37_7036_d8a5;
                let units = (angle.abs() / 16_777_216.) as u128;
                let phase = STEP.wrapping_mul(units) as f64;
                (phase * (core::f64::consts::TAU / 2f64.powi(128))).copysign(angle)
            } else {
                angle
            };
            let (a, b) = angle.sin_cos();
            assert!((f64::from(s[i]) - a).abs() <= 0.0008, "sin {}", angles[i]);
            assert!((f64::from(c[i]) - b).abs() <= 0.0008, "cos {}", angles[i]);
            assert_eq!(mixed[3 - i], s[i] * 0.25 + c[i] * 0.5);
        }
    };
    for block in -1024..1024 {
        check(core::array::from_fn(|i| {
            (block * 4 + i as i32) as f32 * core::f32::consts::PI * (100. / 4096.)
        }));
    }
    // Also check large finite arguments outside the required accuracy interval.
    for e in 1..255 {
        let bits = e << 23;
        check([bits, bits | 0x7fffff, bits | 0x80555555, bits | 0x80000001].map(f32::from_bits));
    }
}

#[test]
fn transcendental_special_values_and_compute_results() {
    let exp = transcendental_shader(TR_EXP);
    let log = transcendental_shader(TR_LOG);
    let sin = transcendental_shader(TR_SIN);
    let cos = transcendental_shader(TR_COS);
    let zero = [0, 0x80000000, 1, 0x807fffff].map(f32::from_bits);
    assert_eq!(evaluate_math(&exp, zero), [1.; 4]);
    assert_eq!(evaluate_math(&log, zero), [f32::NEG_INFINITY; 4]);
    assert_eq!(
        evaluate_math(&sin, zero).map(f32::to_bits),
        [0, 0x80000000, 0, 0x80000000]
    );
    assert_eq!(evaluate_math(&cos, zero), [1.; 4]);
    let special = [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, -f32::NAN];
    let powers = evaluate_math(&exp, special);
    assert_eq!(powers[0], f32::INFINITY);
    assert_eq!(powers[1].to_bits(), 0);
    assert!(powers[2..].iter().all(|v| v.is_nan()));
    let logs = evaluate_math(&log, [f32::INFINITY, f32::NEG_INFINITY, -1., f32::NAN]);
    assert_eq!(logs[0], f32::INFINITY);
    assert!(logs[1..].iter().all(|v| v.is_nan()));
    for ps in [&sin, &cos] {
        assert!(evaluate_math(ps, special).iter().all(|v| v.is_nan()));
    }
    let cs = Compute::parse(TR_COMPUTE).unwrap();
    for x in zero
        .into_iter()
        .chain(special)
        .chain([-125.75, 0.75, 2., 123.5, f32::MAX])
    {
        let mut out = [0; 4];
        cs.dispatch([1, 1], &[], [&[x.to_bits(); 4][..]], &mut out)
            .unwrap();
        let expected = [&exp, &log, &sin, &cos].map(|ps| evaluate_math(ps, [x; 4])[0]);
        for (word, value) in out.into_iter().zip(expected) {
            if value.is_nan() {
                assert!(f32::from_bits(word).is_nan())
            } else {
                assert_eq!(word, value.to_bits())
            }
        }
    }
}

#[test]
fn saturate_applies_to_both_trig_outputs_and_single_results() {
    let pair = change_word(TR_PAIR, &[0x0800004d], 0, 0x0800204d);
    let ps = transcendental_shader(&pair);
    let mixed = evaluate_math(&ps, [f32::NAN, -2., 2., -1.]);
    assert!((mixed[0] - 0.5 * 1f32.cos()).abs() < 0.0008);
    assert!((mixed[1] - 0.25 * 2f32.sin()).abs() < 0.0008);
    assert_eq!(&mixed[2..], &[0., 0.]);
    let exp = change_word(TR_EXP, &[0x06000019], 0, 0x06002019);
    assert_eq!(
        evaluate_math(&transcendental_shader(&exp), [f32::NAN, 128., -2., 1.]),
        [0., 1., 0.25, 1.]
    );
    let mods = evaluate_math(&transcendental_shader(TR_MODS), [-2., -4., -0.75, 1.]);
    assert_eq!(&mods[..2], &[0.25, 1.]);
    assert!((mods[2] - 0.75f32.sin()).abs() < 0.0008);
    assert!((mods[3] - 1f32.cos()).abs() < 0.0008);

    let sat = change_word(TR_COMPUTE, &[0x0700004d], 0, 0x0700204d);
    let sat = change_word(&sat, &[0x05000019], 0, 0x05002019);
    let sat = change_word(&sat, &[0x0500002f], 0, 0x0500202f);
    let input = [2f32, 0.25, -2., 0.].map(f32::to_bits);
    let mut out = [u32::MAX; 4];
    Compute::parse(&sat)
        .unwrap()
        .dispatch([1, 1], &[], [&input[..]], &mut out)
        .unwrap();
    assert_eq!(out, [1f32.to_bits(), 0, 0, 0]);
}

#[test]
fn validate_transcendental_operands_and_results() {
    let dual = &[0x0800004d, 0x1000f2, 0, 0x1000f2, 1];
    let null = edit_shader(TR_SIN, |code| {
        let at = code.iter().position(|&w| w == 0x0700004d).unwrap();
        code.splice(at..at + 3, [0x0600004d, 0xd000]);
    });
    for invalid in [
        null,
        change_word(TR_PAIR, dual, 4, 0),
        change_word(TR_PAIR, dual, 3, 0x100072),
        change_word(TR_PAIR, dual, 4, 2),
        change_word(TR_SIN, &[0x0700004d], 0, 0x0600004d),
        change_word(TR_LOG, &[0x0600002f], 0, 0x0604002f),
        change_word(TR_MODS, &[0x8020800a, 0xc1], 1, 0x141),
        change_word(
            TR_DEPTH,
            &[0x0500004d, 0xc001, 0xd000, 0x10100a],
            3,
            0x101006,
        ),
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
    assert!(Program::parse_for_level(TR_SAMPLE, 0, 0xa000).is_none());
    let dual = &[0x0700004d, 0x100012, 0, 0x100012, 2, 0x10002a, 0];
    for invalid in [
        change_word(TR_COMPUTE, dual, 4, 0),
        change_word(TR_COMPUTE, dual, 3, 0x100032),
        change_word(TR_COMPUTE, dual, 5, 0x10003a),
    ] {
        assert!(Compute::parse(&invalid).is_err());
    }
}

fn raw_comparisons(blob: &[u8]) -> Program {
    // Replace the probe's final color conversion with MOV. Every true
    // comparison must set all 32 bits, including the sign bit.
    let raw = edit_shader(blob, |code| {
        let at = code.iter().position(|&w| w == 0x0a000001).unwrap();
        code.splice(at..at + 10, [0x05000036, 0x1020f2, 0, 0x100e46, 0]);
    });
    Program::parse_for_level(&raw, 0, 0xa000).unwrap()
}

#[test]
fn integer_comparisons_preserve_all_source_and_mask_bits() {
    let ps = raw_comparisons(IC_PAIRS);
    let words = [
        0,
        1,
        0x007fffff,
        0x01000000,
        0x01000001,
        0x7fc00001,
        0x7fc00002,
        0x7fffffff,
        0x80000000,
        0xfffffffe,
        u32::MAX,
    ];
    let mut cb = ZERO;
    for x in words {
        for y in words {
            cb[0] = [x, y, 0, 0].map(f32::from_bits);
            let expected = [x == y, x != y, (x as i32) < y as i32, x < y]
                .map(|pass| if pass { u32::MAX } else { 0 });
            assert_eq!(
                ps.run(&ZERO, &cb)[0].map(f32::to_bits),
                expected,
                "{x:#x}, {y:#x}"
            );
        }
    }
    cb[0] = [0x80000000, 1, 2, 0].map(f32::from_bits);
    let ps = Program::parse(IC_VECTOR, 0).unwrap();
    assert_eq!(ps.run(&ZERO, &cb)[0], [0.25, 0.75, 0.75, 0.25]);
}

#[test]
fn integer_comparisons_bound_loops_using_the_same_words_as_execution() {
    let ps = Program::parse(IC_LOOP, 0).unwrap();
    assert_eq!(ps.run(&ZERO, &ZERO)[0], [0.5, 0.5, 0., 0.]);
    // Replace IEQ/BREAKC_NZ with a continuation predicate and BREAKC_Z.
    // The initial -2 is already greater than 2 when interpreted as unsigned.
    for (op, start, sum) in [(39, -2i32, 0.5), (34, -2, 0.5), (79, -2, 0.), (79, 0, 0.25)] {
        let blob = change_word(IC_LOOP, &[0x4001, 0xfffffffe], 1, start as u32);
        let blob = change_word(&blob, &[0x07000020], 0, 0x07000000 | op);
        let blob = change_word(&blob, &[0x03040003], 0, 0x03000003);
        let ps = Program::parse(&blob, 0).unwrap();
        assert_eq!(ps.run(&ZERO, &ZERO)[0], [sum, sum, 0., 0.]);
    }
    // A counter that steps past the target, or a varying target, cannot
    // prove a finite exit within the interpreter's step budget.
    let skip = change_word(IC_LOOP, &[0x10002a, 0, 0x4001, 1], 3, 3);
    let varying = edit_shader(IC_LOOP, |code| {
        let at = code.iter().position(|&w| w == 0x07000020).unwrap();
        code[at + 5..at + 7].copy_from_slice(&[0x10100a, 1]);
    });
    assert!(Program::parse(&skip, 0).is_none());
    assert!(Program::parse(&varying, 0).is_none());
}

#[test]
fn integer_comparisons_reject_modifiers_and_bad_operands() {
    for op in [32, 34, 39, 79] {
        let op = 0x09000000 | op;
        let sat = change_word(IC_PAIRS, &[op], 0, op | 0x2000);
        let abs = edit_shader(IC_PAIRS, |code| {
            let at = code.iter().position(|&w| w == op).unwrap();
            code[at] += 0x01000000;
            code[at + 3] |= 0x80000000;
            code.insert(at + 4, 0x81);
        });
        assert!(Program::parse(&sat, 0).is_none());
        assert!(Program::parse(&abs, 0).is_none());
    }
    for invalid in [
        change_word(IC_VECTOR, &[0x0900004f], 0, 0x0800004f),
        change_word(IC_SAMPLE, &[0x06000027, 0xf001, 0x10100a], 2, 0x101006),
        change_word(IC_SAMPLE, &[0x07000020, 0x100012, 0, 0x10100a], 3, 0x10101a),
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
}

#[test]
fn float_comparisons_return_exact_bit_masks() {
    let ps = raw_comparisons(CMP_PAIRS);
    let t = u32::MAX;
    let equal = [t, 0, 0, t];
    let less = [0, t, t, 0];
    let greater = [0, t, 0, t];
    let unordered = [0, t, 0, 0];
    for (x, y, expected) in [
        (1., 1., equal),
        (-0., 0., equal),
        (
            f32::from_bits(0x007fffff),
            f32::from_bits(0x807fffff),
            equal,
        ),
        (f32::MIN_POSITIVE, f32::from_bits(1), greater),
        (-f32::MIN_POSITIVE, -0., less),
        (1., f32::from_bits(0x3f800001), less),
        (f32::INFINITY, f32::INFINITY, equal),
        (f32::NEG_INFINITY, f32::INFINITY, less),
        (f32::INFINITY, f32::MAX, greater),
        (f32::NAN, 0., unordered),
        (0., -f32::NAN, unordered),
        (f32::NAN, f32::NAN, unordered),
    ] {
        let mut cb = ZERO;
        cb[0] = [x, y, 0., 0.];
        assert_eq!(ps.run(&ZERO, &cb)[0].map(f32::to_bits), expected);
    }
}

#[test]
fn comparisons_read_swizzles_before_writing_and_keep_source_bits() {
    // MOV r0, cb0[0]; EQ r0.xz, r0.yxwz, r0.xyzw; MOV o0, r0.
    let masked = edit_shader(CMP_VECTOR, |code| {
        let at = code.iter().position(|&w| w == 0x0b000018).unwrap();
        let ret = code.len() - 1;
        code.splice(
            at..ret,
            [
                0x06000036, 0x1000f2, 0, 0x208e46, 0, 0, 0x07000018, 0x100052, 0, 0x100b16, 0,
                0x100e46, 0, 0x05000036, 0x1020f2, 0, 0x100e46, 0,
            ],
        );
    });
    let mut cb = ZERO;
    cb[0] = [0x80000000, 1, 0xffc01234, 0xffc01234].map(f32::from_bits);
    let t = u32::MAX;
    for (op, x, z) in [
        (24, t, 0),
        (57, 0, t), // Subnormal and -0 compare equal. NaNs do not.
        (32, 0, t),
        (39, t, 0), // Integer equality compares every bit.
        (33, t, t),
        (34, 0, 0), // Signed 1 is greater than INT_MIN.
        (80, 0, t),
        (79, t, 0), // Unsigned 1 is less than 0x80000000.
    ] {
        let blob = change_word(&masked, &[0x07000018, 0x100052], 0, 0x07000000 | op);
        let ps = Program::parse(&blob, 0).unwrap();
        assert_eq!(
            ps.run(&ZERO, &cb)[0].map(f32::to_bits),
            [x, 1, z, 0xffc01234]
        );
    }
}

#[test]
fn float_comparisons_select_modified_values() {
    let mut cb = ZERO;
    let ps = Program::parse(CMP_VECTOR, 0).unwrap();
    cb[0] = [-1., -2., 2., 1.];
    assert_eq!(ps.run(&ZERO, &cb)[0], [0.25, 0.5, 0.5, 0.25]);

    // Keep the comparison mask and select between |cb0| and -|cb0.wzyx|.
    let select = edit_shader(CMP_VECTOR, |code| {
        let at = code.iter().position(|&w| w == 0x0f000037).unwrap();
        code[at] = 0x0d000037;
        code.splice(
            at + 5..at + 15,
            [0x80208e46, 0x81, 0, 0, 0x802081b6, 0xc1, 0, 0],
        );
    });
    let ps = Program::parse(&select, 0).unwrap();
    assert_eq!(ps.run(&ZERO, &cb)[0], [1., 2., -2., -1.]);
    let sat = change_word(&select, &[0x0d000037], 0, 0x0d002037);
    assert_eq!(
        Program::parse(&sat, 0).unwrap().run(&ZERO, &cb)[0],
        [1., 1., 0., 0.]
    );
    let invalid = edit_shader(&select, |code| {
        let at = code.iter().position(|&w| w == 0x0d000037).unwrap();
        code[at] = 0x0e000037;
        code[at + 3] |= 0x80000000;
        code.insert(at + 4, 0x41); // A MOVC predicate cannot be negated.
    });
    assert!(Program::parse(&invalid, 0).is_none());
}

#[test]
fn comparisons_control_branches_discard_depth_and_coverage() {
    let mut input = [[0.1875, 0.1875], [0.25, -0.25], [0., -0.], [1., 2.]].map(|xy| {
        let mut r = ZERO;
        r[1][..2].copy_from_slice(&xy);
        r
    });
    let gate = Program::parse(CMP_GATE, 0).unwrap();
    let colors = gate.run_quad(&input, &ZERO, |_, _| unreachable!());
    assert_eq!(colors.map(|r| r[0][0]), [1., 1., 1., 0.]);
    let ps = Program::parse(CMP_CLIP, 0).unwrap();
    let out = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
    assert_eq!(out.discarded, [false, true, false, true]);
    assert_eq!(out.depth[0], 0.75);
    assert_eq!(out.depth[2], 0.25);
    for sample in [CMP_SAMPLE, IC_SAMPLE] {
        assert!(Program::parse_for_level(sample, 0, 0xa000).is_none());
        let ps = Program::parse(sample, 0).unwrap();
        for i in 0..4 {
            ps.inputs.sample.unwrap().broadcast(&mut input, i);
            let out = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
            assert_eq!(out.coverage, [if i == 2 { 0 } else { u32::MAX }; 4]);
        }
    }
}

#[test]
fn compared_values_select_vertices_and_geometry_outputs() {
    let vs = Program::parse_for_level(CMP_VERTEX, 1, 0xa000).unwrap();
    let mut input = ZERO;
    input[1] = [1., 1., 1., 1.];
    assert_eq!(
        vs.run_vertex(&input, &ZERO, &[], |_, _| unreachable!())[1],
        [1., 0.5, 0.75, 1.]
    );
    let vertices = [[0., 0., 0., 1.], [1., 0., 0., 1.], [0., 0.5, 0., 1.]].map(|color| {
        let mut v = ZERO;
        v[1] = color;
        v
    });
    let red = [1., 0., 0., 1.];
    let half_red = [0.5, 0., 0., 1.];
    let green = [0., 1., 0., 1.];
    let black = [0., 0., 0., 1.];
    // Each vertex compares y against x. A false result swaps red and green.
    for (op, expected) in [
        (24, [red, green, half_red]),
        (29, [red, green, red]),
        (49, [black, red, half_red]),
        (57, [black, red, red]),
    ] {
        let blob = edit_shader(CMP_GEOMETRY, |code| {
            for word in code.iter_mut().filter(|w| **w == 0x09000018) {
                *word = 0x09000000 | op;
            }
        });
        let gs = Program::parse_for_level(&blob, 2, 0xa000).unwrap();
        let mut colors = None;
        gs.triangles(&vertices, 0, &ZERO, |v| {
            colors = Some(v.map(|r| r[1]));
            Some(())
        })
        .unwrap();
        assert_eq!(colors, Some(expected));
    }
}

#[test]
fn reject_invalid_float_comparison_controls_and_operands() {
    for invalid in [
        change_word(CMP_PAIRS, &[0x09000018], 0, 0x09002018), // EQ_sat
        change_word(CMP_PAIRS, &[0x09000039], 0, 0x09002039), // NE_sat
        change_word(CMP_PAIRS, &[0x0900001d], 0, 0x0900201d), // GE_sat
        change_word(CMP_PAIRS, &[0x09000031], 0, 0x09002031), // LT_sat
        change_word(CMP_GATE, &[0x8010101a, 0xc1], 1, 0x800000c1),
        change_word(CMP_GATE, &[0x8010101a, 0xc1], 0, 0x8010102a), // undeclared z
        change_word(CMP_TEXTURE, &[0x0b000048, 0x1000f2], 1, 0x1000b2), // undefined z
        change_word(CMP_VECTOR, &[0x0b000018], 0, 0x0a000018),
        change_word(CMP_SAMPLE, &[0x06000039, 0xf001, 0x10000a], 2, 0x100006), // nonscalar
        change_word(CMP_SAMPLE, &[0x06000039, 0xf001], 1, 0xc001),             // undeclared depth
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
    let invalid = change_word(
        CMP_GEOMETRY,
        &[0x0d000037, 0x1000f2, 0, 0x100006],
        3,
        0x100556,
    );
    assert!(Program::parse(&invalid, 2).is_none());
}

#[test]
fn fractional_results_are_nonnegative_and_strictly_below_one() {
    // Drop the input modifier and swizzle to compare with the compute shader.
    let plain = edit_shader(FRAC_MIRROR, |code| {
        let at = code.iter().position(|&w| w == 0x0700001a).unwrap();
        code[at] = 0x0600001a;
        code.splice(at + 3..at + 5, [0x208e46]);
    });
    let ps = Program::parse_for_level(&plain, 0, 0xa000).unwrap();
    let cs = Compute::parse(FRACTIONS).unwrap();
    let mut cb = ZERO;
    for (x, expected) in [
        (0., 0.),
        (-0., 0.),
        (f32::from_bits(1), 0.),
        (f32::from_bits(0x807fffff), 0.),
        (f32::MIN_POSITIVE, f32::MIN_POSITIVE),
        (-f32::MIN_POSITIVE, f32::from_bits(0x3f7fffff)),
        (f32::from_bits(0xb3000000), f32::from_bits(0x3f7fffff)),
        (f32::from_bits(0xb4000000), f32::from_bits(0x3f7ffffe)),
        (-1.25, 0.75),
        (2.125, 0.125),
        (-8388607.5, 0.5),
        (-8388608., 0.),
        (f32::MAX, 0.),
        (f32::MIN, 0.),
    ] {
        cb[0] = [x; 4];
        let input = cb[0].map(f32::to_bits);
        let mut out = [0; 4];
        cs.dispatch([1, 1], &[], [&input[..]], &mut out).unwrap();
        assert_eq!(out, [expected.to_bits(); 4]);
        assert_eq!(ps.run(&ZERO, &cb)[0].map(f32::to_bits), out);
    }
    cb[0] = [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, -f32::NAN];
    assert!(ps.run(&ZERO, &cb)[0].iter().all(|v| v.is_nan()));
    let sat = change_word(&plain, &[0x0600001a], 0, 0x0600201a);
    assert_eq!(Program::parse(&sat, 0).unwrap().run(&ZERO, &cb)[0], [0.; 4]);
    let sat = change_word(FRACTIONS, &[0x0500001a], 0, 0x0500201a);
    let mut out = [1; 4];
    Compute::parse(&sat)
        .unwrap()
        .dispatch([1, 1], &[], [&cb[0].map(f32::to_bits)[..]], &mut out)
        .unwrap();
    assert_eq!(out, [0; 4]);
}

#[test]
fn fraction_swizzles_masks_and_signed_rounding_modifiers() {
    let mut cb = ZERO;
    cb[0] = [-0.25, 0.875, -1.375, 2.];
    let ps = Program::parse(FRAC_MIRROR, 0).unwrap();
    assert_eq!(ps.run(&ZERO, &cb)[0], [0., 0.625, 0.125, 0.75]);
    let mut input = ZERO;
    input[1] = [1.; 4];
    let vs = Program::parse(FRAC_VERTEX, 1).unwrap();
    assert_eq!(
        vs.run_vertex(&input, &ZERO, &[], |_, _| unreachable!())[1],
        [0.75, 0.5, 0.25, 0.125]
    );
    input[1] = [-1.25, 0.25, 0., -0.5];
    let gs = Program::parse(FRAC_GEOMETRY, 2).unwrap();
    let mut colors = None;
    gs.triangles(&[input; 3], 0, &ZERO, |v| {
        colors = Some(v.map(|r| r[1]));
        Some(())
    })
    .unwrap();
    assert_eq!(colors, Some([[1., 2., 1., 1.]; 3]));

    cb[0] = [1.5, -0.25, 0.125, -1.75];
    let ps = Program::parse(FRAC_MODES, 0).unwrap();
    assert_eq!(ps.run(&ZERO, &cb)[0], [0.75, 0.375, 0.625, 0.375]);
    let mut sat = FRAC_MODES.to_vec();
    for op in 64..=67 {
        sat = change_word(&sat, &[0x06000000 | op], 0, 0x06002000 | op);
    }
    assert_eq!(
        Program::parse(&sat, 0).unwrap().run(&ZERO, &cb)[0],
        [0.625, 0.5, 0.625, 0.5]
    );
}

#[test]
fn fractional_texture_coordinates_depth_and_samples() {
    let mut input = [0.125, 0.375, 0.625, 0.875].map(|u| {
        let mut p = ZERO;
        p[1] = [u, 0.5, 0., 1.];
        p
    });
    let ps = Program::parse(FRAC_TEXTURE, 0).unwrap();
    let colors = ps.run_quad(&input, &ZERO, |slot, read| {
        assert_eq!(slot, 4);
        let TextureRead::Sample { uv, .. } = read else {
            panic!()
        };
        assert_eq!(uv[1], 0.5);
        [uv[0]; 4]
    });
    assert_eq!(colors.map(|p| p[0][0]), [0.75, 0.25, 0.75, 0.25]);
    let ps = Program::parse(FRAC_DEPTH, 0).unwrap();
    input[0][1][0] = 0.0625;
    input[1][1][0] = 0.1875;
    let out = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
    assert_eq!(out.depth, [0.75, 0.25, 0.5, 0.5]);
    assert!(Program::parse_for_level(FRAC_SAMPLE, 0, 0xa000).is_none());
    let ps = Program::parse(FRAC_SAMPLE, 0).unwrap();
    for (i, v) in [0., 0.625, 0.25, 0.875].into_iter().enumerate() {
        ps.inputs.sample.unwrap().broadcast(&mut input, i as u32);
        let out = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
        assert_eq!(out.registers.map(|r| r[0]), [[v, 0., 0., 1.]; 4]);
    }
}

#[test]
fn reject_invalid_rounding_operands_and_controls() {
    for invalid in [
        change_word(
            FRAC_TEXTURE,
            &[0x0500001a, 0x100032, 0, 0x100046],
            3,
            0x100086,
        ), // r0.z undefined
        change_word(FRAC_MIRROR, &[0x802081b6, 0xc1], 1, 0x800000c1),
        change_word(FRAC_DEPTH, &[0x0400001a, 0xc001, 0x10000a], 2, 0x100006),
        change_word(FRAC_MODES, &[0x06000040, 0x100012], 0, 0x06040040),
        change_word(FRAC_MODES, &[0x06000041, 0x100022], 1, 0x100012), // r0.y undefined
        change_word(FRAC_MODES, &[0x06000042, 0x100042], 0, 0x05000042),
        change_word(FRAC_MODES, &[0x06000043, 0x100082], 0, 0x07000043),
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
    assert!(Compute::parse(&change_word(FRACTIONS, &[0x0500001a], 0, 0x0504001a)).is_err());
}

#[test]
fn square_roots_handle_signed_zero_denormals_and_nonfinite_operands() {
    // Use identical register masks and reverse swizzles for both instructions.
    let shader = |word| {
        let bytes = change_word(ROOT_INVERSE, &[0x06000044, 0x1020f2], 0, word);
        Program::parse_for_level(&bytes, 0, 0xa000).unwrap()
    };
    let sqrt = shader(0x0600004b);
    let rsq = shader(0x06000044);
    let mut cb = ZERO;
    cb[0] = [0., -0., f32::from_bits(1), f32::from_bits(0x807fffff)];
    assert_eq!(
        sqrt.run(&ZERO, &cb)[0].map(f32::to_bits),
        [-0f32, 0., -0., 0.].map(f32::to_bits)
    );
    let inf = f32::INFINITY;
    assert_eq!(rsq.run(&ZERO, &cb)[0], [-inf, inf, -inf, inf]);
    cb[0] = [f32::NAN, -1., -inf, inf];
    for (p, expected) in [(&sqrt, inf), (&rsq, 0.)] {
        let result = p.run(&ZERO, &cb)[0];
        assert_eq!(result[0].to_bits(), expected.to_bits());
        assert!(result[1..].iter().all(|v| v.is_nan()));
    }
    assert_eq!(shader(0x0600204b).run(&ZERO, &cb)[0], [1., 0., 0., 0.]);
    cb[0] = [0., -0., 0.25, 16.];
    assert_eq!(shader(0x06002044).run(&ZERO, &cb)[0], [0.25, 1., 0., 1.]);

    // Compare with double precision across the positive normal exponent range.
    for exponent in 1..255 {
        for fraction in [0, 1, 0x345678, 0x7fffff] {
            let x = f32::from_bits((exponent << 23) | fraction);
            cb[0] = [x; 4];
            let root = f64::from(x).sqrt();
            let a = sqrt.run(&ZERO, &cb)[0][0];
            let b = rsq.run(&ZERO, &cb)[0][0];
            assert!(a.to_bits().abs_diff((root as f32).to_bits()) <= 1);
            assert!((f64::from(b) * root - 1.).abs() <= 2f64.powi(-21));
        }
    }
}

#[test]
fn roots_normalize_vectors_and_preserve_unwritten_components() {
    let ps = Program::parse(ROOT_NORMAL, 0).unwrap();
    let mut input = ZERO;
    input[1] = [3., 4., 0., 0.];
    assert_eq!(ps.run(&input, &ZERO)[0], [0.6, 0.8, 5., 1.]);
    let vs = Program::parse(ROOT_VERTEX, 1).unwrap();
    assert_eq!(
        vs.run_vertex(&input, &ZERO, &[], |_, _| unreachable!())[1],
        [2.5; 4]
    );
    let gs = Program::parse(ROOT_GEOMETRY, 2).unwrap();
    let mut colors = None;
    gs.triangles(&[input; 3], 0, &ZERO, |v| {
        colors = Some(v.map(|r| r[1]));
        Some(())
    })
    .unwrap();
    assert_eq!(colors, Some([[0.6, 0.8, 0., 0.]; 3]));

    let ps = Program::parse(ROOT_TEXTURE, 0).unwrap();
    let color = ps.run_quad(&[input; 4], &ZERO, |slot, _| {
        assert_eq!(slot, 4);
        [0.125, 0., 1., 0.25]
    });
    assert_eq!(color.map(|p| p[0]), [[0.5, 0.125, 0.5, 1.]; 4]);
    let ps = Program::parse(ROOT_DEPTH, 0).unwrap();
    let quad = [0., 0.0625, 0.25, 1.].map(|x| {
        let mut v = ZERO;
        v[1][0] = x;
        v
    });
    let out = ps.run_sampled_quad(&quad, &ZERO, |_, _| unreachable!(), |_, _| None);
    assert_eq!(out.depth, [0., 0.25, 0.5, 1.]);
    assert!(Program::parse_for_level(ROOT_SAMPLE, 0, 0xa000).is_none());
}

#[test]
fn root_clamps_honor_modifiers_and_min_max_nan_rules() {
    let mut cb = ZERO;
    cb[0] = [-4., -1., 64., f32::NAN];
    let ps = Program::parse(ROOT_CLAMP, 0).unwrap();
    assert_eq!(ps.run(&ZERO, &cb)[0], [0.5, 0.75, 0.25, 0.25]);
    cb[0] = [-0.015625, -0.25, -0.0625, -4.];
    let ps = Program::parse(ROOT_SIGNED, 0).unwrap();
    assert_eq!(ps.run(&ZERO, &cb)[0], [0.5, 0.25, 1., 0.125]);

    for op in [51, 52] {
        let blob = edit_shader(ROOT_CLAMP, |code| {
            let start = code.iter().position(|&w| w == 0x07000044).unwrap();
            let ret = code.len() - 1;
            code.splice(
                start..ret,
                [
                    0x0b000000 | op,
                    0x1020f2,
                    0,
                    0x208e46,
                    0,
                    0,
                    0x4002,
                    2f32.to_bits(),
                    f32::NAN.to_bits(),
                    f32::NAN.to_bits(),
                    0,
                ],
            );
        });
        cb[0] = [f32::NAN, -1., f32::NAN, f32::from_bits(0x80000001)];
        let out = Program::parse(&blob, 0).unwrap().run(&ZERO, &cb)[0];
        assert_eq!(out[..2], [2., -1.]);
        assert!(out[2].is_nan());
        let zero = if op == 51 { 0x80000000 } else { 0 };
        assert_eq!(out[3].to_bits(), zero);

        let sat = change_word(&blob, &[0x0b000000 | op], 0, 0x0b002000 | op);
        assert_eq!(
            Program::parse(&sat, 0).unwrap().run(&ZERO, &cb)[0],
            [1., 0., 0., 0.]
        );
        let reverse = change_word(&blob, &[0x4002, 2f32.to_bits()], 4, 0x80000000);
        cb[0][3] = 0.;
        let out = Program::parse(&reverse, 0).unwrap().run(&ZERO, &cb)[0];
        assert_eq!(out[3].to_bits(), zero);
    }
}

#[test]
fn compute_roots_use_the_same_signed_zero_and_source_modifiers() {
    let cs = Compute::parse(ROOTS).unwrap();
    let input = [-0f32, 0.25, -16., -4.].map(f32::to_bits);
    let mut out = [0; 4];
    cs.dispatch([1, 1], &[], [&input[..]], &mut out).unwrap();
    assert_eq!(out, [-0f32, 0.5, 0.25, -0.5].map(f32::to_bits));
    let input = [f32::from_bits(1), f32::INFINITY, -0., 0.].map(f32::to_bits);
    cs.dispatch([1, 1], &[], [&input[..]], &mut out).unwrap();
    assert_eq!(
        out,
        [0f32, f32::INFINITY, f32::INFINITY, f32::INFINITY].map(f32::to_bits)
    );
    let sat = change_word(ROOTS, &[0x0500004b, 0x100032], 0, 0x0500204b);
    let sat = change_word(&sat, &[0x06000044, 0x100042], 0, 0x06002044);
    let input = [4f32, -1., -0.25, -4.].map(f32::to_bits);
    Compute::parse(&sat)
        .unwrap()
        .dispatch([1, 1], &[], [&input[..]], &mut out)
        .unwrap();
    assert_eq!(out, [1f32, 0., 1., -0.5].map(f32::to_bits));
}

#[test]
fn reject_invalid_root_and_min_max_operands() {
    for invalid in [
        change_word(
            ROOT_NORMAL,
            &[0x05000044, 0x100022, 0, 0x10000a],
            3,
            0x10001a,
        ), // r0.y undefined
        change_word(ROOT_DEPTH, &[0x0400004b, 0xc001, 0x10100a], 2, 0x101006), // nonscalar depth
        change_word(ROOT_SIGNED, &[0x80208396, 0x41], 1, 0x141),
        change_word(ROOT_INVERSE, &[0x06000044], 0, 0x06040044), // predicate flag
        change_word(ROOT_CLAMP, &[0x0a000034], 0, 0x0a00004b),   // extra source
        change_word(ROOT_CLAMP, &[0x07000044], 0, 0x07000033),   // missing source
        change_word(ROOT_TEXTURE, &[0x0500004b, 0x102052], 1, 0x102002), // empty mask
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
    for invalid in [
        change_word(
            ROOTS,
            &[0x06000044, 0x100042, 1, 0x8010002a, 0x81],
            4,
            0x80000081,
        ),
        change_word(ROOTS, &[0x0500004b, 0x100032, 1, 0x100046, 0], 4, 1),
    ] {
        assert!(Compute::parse(&invalid).is_err());
    }
}

#[test]
fn dots_reduce_swizzled_vectors_before_applying_the_write_mask() {
    let ps = Program::parse_for_level(DOT_COLOR, 0, 0xa000).unwrap();
    let mut input = ZERO;
    input[1] = [2., 4., 8., 16.];
    assert_eq!(ps.run(&input, &ZERO)[0], [2., 6.25, 5., 1.]);
    input[1][2] = f32::NAN;
    let color = ps.run(&input, &ZERO)[0];
    assert_eq!(color[..2], [2., 6.25]);
    assert!(color[2].is_nan());

    // Write xz last. Neither y nor w may be overwritten by the broadcast.
    let masked = edit_shader(DOT_COLOR, |code| {
        let start = code.iter().position(|&w| w == 0x0a00000f).unwrap();
        let mut dp2: Vec<_> = code.drain(start..start + 10).collect();
        dp2[1] = 0x102052;
        let dp4 = code.iter().position(|&w| w == 0x0a000011).unwrap();
        code.drain(dp4..dp4 + 10);
        let ret = code.len() - 1;
        code.splice(ret..ret, dp2);
    });
    let ps = Program::parse(&masked, 0).unwrap();
    assert_eq!(ps.run(&input, &ZERO)[0], [2., 6.25, 2., 1.]);

    let vs = Program::parse_for_level(DOT_VERTEX, 1, 0xa000).unwrap();
    assert_eq!(
        vs.run_vertex(&input, &ZERO, &[], |_, _| unreachable!())[1],
        [4.; 4]
    );
    let ps = Program::parse(DOT_DEPTH, 0).unwrap();
    let out = ps.run_sampled_quad(&[input; 4], &ZERO, |_, _| unreachable!(), |_, _| None);
    assert_eq!(out.depth, [4.; 4]);
    let gs = Program::parse_for_level(DOT_GEOMETRY, 2, 0xa000).unwrap();
    let vertices = [1., 2., 3.].map(|x| {
        let mut v = ZERO;
        v[1] = [x, 0., 0., 1.];
        v
    });
    let mut result = None;
    gs.triangles(&vertices, 0, &ZERO, |v| {
        result = Some(v.map(|r| r[1]));
        Some(())
    })
    .unwrap();
    assert_eq!(result, Some([[0.375; 4], [0.625; 4], [0.875; 4]]));
}

#[test]
fn dot_writes_preserve_aliased_sources_and_require_complete_emitted_vertices() {
    // Replace the texture shader's scalar reduction and packing with
    // dp3 r1.xz, r1.xyzx, weights followed by mov o0, r1.xwzy.
    let alias = edit_shader(DOT_TEXTURE, |code| {
        let at = code.iter().position(|&w| w == 0x0a000010).unwrap();
        code[at + 1] = 0x100052;
        code[at + 2] = 1;
        let ret = code.len() - 1;
        code.splice(at + 10..ret, [0x05000036, 0x1020f2, 0, 0x1006c6, 1]);
    });
    let ps = Program::parse(&alias, 0).unwrap();
    let out = ps.run_quad(&[ZERO; 4], &ZERO, |_, _| [0.5, 1., 0.5, 0.25]);
    assert_eq!(out.map(|r| r[0]), [[0.5625, 0.25, 0.5625, 1.]; 4]);

    // Split the first geometry vertex's color between two DP4 instructions.
    let split = |complete| {
        edit_shader(DOT_GEOMETRY, |code| {
            let at = code.iter().position(|&w| w == 0x0b000011).unwrap();
            code[at + 1] = 0x102052; // o1.xz
            code[at + 2] = 1;
            let mut second = code[at..at + 11].to_vec();
            second[1] = if complete { 0x1020a2 } else { 0x102022 };
            second[3] = 0x201006; // v[0][1].xxxx
            code.splice(at + 11..at + 16, second);
        })
    };
    assert!(Program::parse(&split(false), 2).is_none());
    let gs = Program::parse(&split(true), 2).unwrap();
    let mut vertex = ZERO;
    vertex[1] = [1., 0., 0., 1.];
    let mut first = None;
    gs.triangles(&[vertex; 3], 0, &ZERO, |v| {
        first = Some(v[0][1]);
        Some(())
    })
    .unwrap();
    assert_eq!(first, Some([0.375, 0.75, 0.375, 0.75]));
}

#[test]
fn dots_apply_modifiers_to_inputs_and_saturate_only_the_sum() {
    let ps = Program::parse(DOT_LIGHTING, 0).unwrap();
    let mut cb = ZERO;
    for (weights, expected) in [
        ([-0.25, -0.5, 0.5, -1.], [0.375, 0.375, 0., 1.]),
        ([0.75, 2., 0., -3.], [0.5, 1., 1., 1.]),
        ([f32::NAN, 0., 0., 1.], [0., 0.5, 0., 1.]),
        ([f32::NEG_INFINITY, 0., 0., 0.], [1., 0., 1., 1.]),
    ] {
        cb[0] = weights;
        assert_eq!(ps.run(&ZERO, &cb)[0], expected);
    }
    // Modifier on src1, with a swizzle and the same register as src0.
    let other = edit_shader(DOT_COLOR, |code| {
        let at = code.iter().position(|&w| w == 0x0a00000f).unwrap();
        code[at] = 0x0800000f;
        code.splice(at + 5..at + 10, [0x80101016, 0xc1, 1]);
    });
    let mut input = ZERO;
    input[1] = [-2., -3., 0., 1.];
    assert_eq!(
        Program::parse(&other, 0).unwrap().run(&input, &ZERO)[0][0],
        12.
    );
    let ps = Program::parse(DOT_COLOR, 0).unwrap();
    input[1] = [-f32::MIN_POSITIVE, -f32::from_bits(1), 0., 1.];
    assert_eq!(ps.run(&input, &ZERO)[0][0].to_bits(), (-0f32).to_bits());
}

#[test]
fn dots_read_sampled_texels_and_per_sample_temporaries() {
    let ps = Program::parse(DOT_TEXTURE, 0).unwrap();
    let mut input = [ZERO; 4];
    let result = ps.run_quad(&input, &ZERO, |slot, _| {
        assert_eq!(slot, 4);
        [0.5, 1., 0.5, 0.25]
    });
    assert_eq!(result.map(|p| p[0]), [[0.5625, 0.25, 0.5625, 1.]; 4]);
    assert!(Program::parse_for_level(DOT_SAMPLE, 0, 0xa000).is_none());
    let ps = Program::parse(DOT_SAMPLE, 0).unwrap();
    for i in 0..4 {
        ps.inputs.sample.unwrap().broadcast(&mut input, i);
        let result = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
        assert_eq!(
            result.registers.map(|r| r[0]),
            [[i as f32 * 0.25 + 0.125, 0., 0., 1.]; 4]
        );
    }
}

#[test]
fn reject_invalid_dot_operands_and_controls() {
    let dp2 = &[0x0a00000f, 0x102012, 0, 0x100046];
    let abs = &[0x80208246, 0x81];
    for invalid in [
        change_word(DOT_SAMPLE, dp2, 3, 0x100086), // r0.z is undefined
        change_word(DOT_TEXTURE, &[0x0b000048, 0x1000f2], 1, 0x1000b2), // DP3 needs r1.z
        change_word(DOT_DEPTH, &[0x101346, 1], 0, 0x101246), // undeclared v1.z
        change_word(DOT_DEPTH, &[0x1010b2, 1], 0, 0x101002), // empty input
        change_word(DOT_LIGHTING, abs, 1, 0x80000081), // chained extension
        change_word(DOT_LIGHTING, abs, 1, 0x101),
        change_word(DOT_COLOR, &[0x0a00000f], 0, 0x0a00400f), // reserved bit
        change_word(DOT_COLOR, &[0x05000036], 0, 0x05004036), // reserved bit
        change_word(DOT_COLOR, &[0x0a000011], 0, 0x09000011), // truncated literal
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
    assert!(Program::parse(&change_word(DOT_VERTEX, &[0x1010b2, 1], 0, 0x101032), 1).is_none());
}

#[test]
fn switch_selectors_truncate_saturate_and_preserve_raw_bits() {
    // Use the conversion from the position shader and read its result
    // directly to check values outside the switch's ordinary case range.
    let conversion = edit_shader(SWITCH_COLOR, |code| {
        let at = code.iter().position(|&w| w == 0x0300004c).unwrap();
        let mov = code.iter().position(|&w| w == 0x08000036).unwrap();
        code.drain(at..mov);
        let write = code.iter().position(|&w| w == 0x1020c2).unwrap();
        code[write] = 0x1020e2;
    });
    let signed = change_word(&conversion, &[0x0500001c, 0x100012], 0, 0x0500001b);
    let unsigned = Program::parse(&conversion, 0).unwrap();
    let signed = Program::parse(&signed, 0).unwrap();
    for (x, i, u) in [
        (-1.75, -1, 0),
        (2.75, 2, 2),
        (-0., 0, 0),
        (f32::NAN, 0, 0),
        (f32::INFINITY, i32::MAX, u32::MAX),
        (f32::NEG_INFINITY, i32::MIN, 0),
        (2147483648., i32::MAX, 0x80000000),
    ] {
        let mut input = ZERO;
        input[0][0] = x;
        assert_eq!(signed.run(&input, &ZERO)[0][0].to_bits(), i as u32);
        assert_eq!(unsigned.run(&input, &ZERO)[0][0].to_bits(), u);
    }
    let vs = Program::parse(SWITCH_VERTEX, 1).unwrap();
    for (r, expected) in [
        (0., [0., 0.5, 0.25, 1.]),
        (1., [0.25, 0.5, 1., 1.]),
        (-0., [0.; 4]),
    ] {
        let mut input = ZERO;
        input[1] = [r, 0.5, 0.25, 1.];
        assert_eq!(
            vs.run_vertex(&input, &ZERO, &[], |_, _| unreachable!())[1],
            expected
        );
    }
    let gs = Program::parse(SWITCH_GEOMETRY, 2).unwrap();
    for id in 0..4 {
        let mut count = 0;
        gs.triangles(&[ZERO; 3], id, &ZERO, |_| {
            count += 1;
            Some(())
        })
        .unwrap();
        assert_eq!(count, u32::from(id == 1 || id == 3));
    }
}

#[test]
fn reject_invalid_switch_labels_flow_and_partial_writes() {
    let switch = &[0x0400004c, 0x20800a, 0, 0];
    let first = &[0x03000006, 0x4001, 0];
    for invalid in [
        change_word(SWITCH_BITS, switch, 0, 0x0404004c), // predicate flag
        change_word(SWITCH_BITS, switch, 1, 0x208e46),   // vector selector
        change_word(SWITCH_BITS, first, 1, 0x10000a),    // nonliteral label
        change_word(SWITCH_BITS, first, 2, 0x80000000),  // duplicate CASE
        change_word(SWITCH_BITS, &[0x08000036, 0x100072], 1, 0x100032), // z undefined
        omit(SWITCH_BITS, switch),                       // orphan CASE
        omit(SWITCH_BITS, first),                        // code before the first label
        omit(SWITCH_BITS, &[0x01000002]),                // nonempty fallthrough
        omit(SWITCH_BITS, &[0x01000017]),                // missing ENDSWITCH
        change_word(SWITCH_BITS, &[0x01000017], 0, 0x01000015),
        change_word(SWITCH_BITS, &[0x01000002], 0, 0x01000007), // no enclosing loop
        edit_shader(SWITCH_BITS, |code| {
            let at = code.iter().position(|&w| w == 0x0100000a).unwrap();
            code.insert(at, 0x0100000a); // duplicate DEFAULT
        }),
        // Derivatives on temporary registers are invalid in varying cases.
        edit_shader(SWITCH_COLOR, |code| {
            let at = code.iter().position(|&w| w == 0x05000036).unwrap();
            code[at] = 0x0500000b;
            code[at + 3] = 0x10000a;
        }),
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
}

#[test]
fn loop_break_continue_and_return_are_per_lane() {
    let mut input = [ZERO; 4];
    for (i, p) in input.iter_mut().enumerate() {
        p[0] = [10.5 + (i % 2) as f32, 10.5 + (i / 2) as f32, 0., 1.];
    }
    let draw = |blob: &[u8]| {
        Program::parse_for_level(blob, 0, 0xa000)
            .unwrap()
            .run_quad(&input, &ZERO, |_, _| unreachable!())
            .map(|p| p[0])
    };
    assert_eq!(
        draw(LOOP_COLOR),
        [
            [0.25, 0.25, 0., 1.],
            [0.5, 0.25, 0., 1.],
            [0.25, 0.25, 0., 1.],
            [0.5, 0.25, 0., 1.],
        ]
    );
    assert_eq!(draw(LOOP_SKIP).map(|p| p[1]), [0.75, 0.5, 0.75, 0.5]);
    assert_eq!(draw(LOOP_NESTED).map(|p| p[1]), [0.375, 0.75, 0.375, 0.75]);
    // The bottom left pixel has already broken out when the bottom
    // right returns. It still has to execute the code after ENDLOOP.
    assert_eq!(
        draw(LOOP_RETURN),
        [
            [1., 0., 0., 1.],
            [1., 0., 0., 1.],
            [0., 1., 0., 1.],
            [1., 0., 0., 1.],
        ]
    );

    // FXC emits IF/BREAK/ENDIF and IF/increment/CONTINUE/ENDIF.
    // Test the scalar BREAKC and CONTINUEC variants of these exits.
    for nz in [true, false] {
        let flag = if nz { 0x40000 } else { 0 };
        let early = edit_shader(LOOP_COLOR, |code| {
            let at = code.iter().position(|&w| w == 0x0304001f).unwrap();
            code.splice(at..at + 5, [0x03000003 | flag, 0x10002a, 0]);
        });
        let skip = edit_shader(LOOP_SKIP, |code| {
            let at = code.iter().position(|&w| w == 0x0304001f).unwrap();
            let end = code.iter().position(|&w| w == 0x01000016).unwrap();
            // Advance the counter before either path can repeat.
            let step = code.drain(end - 7..end).collect::<Vec<_>>();
            let add = code.iter().position(|&w| w == 0x01000015).unwrap() + 1;
            code.splice(
                at..add,
                step.into_iter().chain([0x03000008 | flag, 0x10002a, 0]),
            );
        });
        assert_eq!(
            draw(&early).map(|p| p[0]),
            if nz { [0.25, 0.5, 0.25, 0.5] } else { [0.; 4] }
        );
        assert_eq!(
            draw(&skip).map(|p| p[1]),
            if nz {
                [0.75, 0.5, 0.75, 0.5]
            } else {
                [0.25, 0.5, 0.25, 0.5]
            }
        );
    }
}

#[test]
fn loop_texture_reads_and_sample_iterations_stop_at_each_exit() {
    let ps = Program::parse(LOOP_TEXTURE, 0).unwrap();
    let mut input = [ZERO; 4];
    for (i, p) in input.iter_mut().enumerate() {
        p[1][0] = (i as f32 + 0.5) * 0.125;
    }
    let reads = std::cell::Cell::new([0; 4]);
    let out = ps.run_quad(&input, &ZERO, |slot, read| {
        assert_eq!(slot, 4);
        let TextureRead::Sample { uv, .. } = read else {
            panic!()
        };
        let mut counts = reads.get();
        counts[(uv[0] * 4.) as usize] += 1;
        reads.set(counts);
        [uv[0], 0., 0., 1.]
    });
    assert_eq!(reads.get(), [4, 3, 2, 1]);
    assert_eq!(out.map(|p| p[0][0]), [0.125, 0.375, 0.625, 0.875]);
    assert!(Program::parse_for_level(LOOP_SAMPLE, 0, 0xa000).is_none());
    let ps = Program::parse(LOOP_SAMPLE, 0).unwrap();
    for i in 0..4 {
        ps.inputs.sample.unwrap().broadcast(&mut input, i);
        let out = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
        assert_eq!(out.coverage, [1 << i; 4]);
        assert_eq!(out.registers[0][0], [i as f32 / 4., 0., 0., 1.]);
    }
}

#[test]
fn counted_vertex_and_geometry_loops_bound_each_indirect_read() {
    let mut inputs = [ZERO; 3];
    for (i, p) in inputs.iter_mut().enumerate() {
        p[0] = [i as f32, 0., 0., 1.];
        p[1] = [0.25, 0.5, 0.75, 1.];
    }
    let vs = Program::parse(LOOP_VERTEX, 1).unwrap();
    let out = vs.run_vertex(&inputs[0], &ZERO, &[], |_, _| unreachable!());
    assert_eq!(out[1], [0.125, 0.25, 0.375, 0.5]);
    let gs = Program::parse(LOOP_GEOMETRY, 2).unwrap();
    let mut emitted = 0;
    gs.triangles(&inputs, 0, &ZERO, |tri| {
        assert_eq!(tri, inputs);
        emitted += 1;
        Some(())
    })
    .unwrap();
    assert_eq!(emitted, 1);

    // Check emission and relative indexing independently. Raising the
    // output limit cannot make a fourth input vertex valid.
    let max = &[0x0200005e, 3];
    let longer = change_word(
        LOOP_GEOMETRY,
        &[0x07000021, 0x100022, 0, 0x10000a, 0, 0x4001, 3],
        6,
        4,
    );
    for invalid in [
        change_word(LOOP_GEOMETRY, max, 1, 2),
        change_word(&longer, max, 1, 4),
        change_word(LOOP_GEOMETRY, &[0xa01e46, 0x10000a, 0], 1, 0x10002a),
        change_word(LOOP_GEOMETRY, &[0xa01e46, 0x10000a, 0], 1, 0x10100a),
    ] {
        assert!(Program::parse(&invalid, 2).is_none());
    }
}

#[test]
fn validate_loop_structure_progress_and_step_budget() {
    // The vertex program has five instructions outside the repeated
    // body and five per pass, including the final exit check.
    let bound = &[0x07000021, 0x100022, 1, 0x10000a, 1, 0x4001, 4];
    assert!(Program::parse(&change_word(LOOP_VERTEX, bound, 6, 817), 1).is_some());
    assert!(Program::parse(&change_word(LOOP_VERTEX, bound, 6, 818), 1).is_none());
    let step = &[0x0700001e, 0x100022, 0, 0x10001a, 0, 0x4001, 1];
    let conditional = &[0x03040003, 0x10002a, 0];
    for invalid in [
        change_word(LOOP_COLOR, step, 6, 0),
        // A varying break cannot be the only bound.
        omit(LOOP_COLOR, conditional),
        // One continue path leaves the counter unchanged.
        omit(LOOP_SKIP, &[0x05000036, 0x100022, 0, 0x10002a, 0]),
        change_word(LOOP_COLOR, &[0x01000030], 0, 0x01000002),
        change_word(LOOP_COLOR, &[0x01000030], 0, 0x01000007),
        change_word(LOOP_COLOR, &[0x01000030], 0, 0x01000016),
        change_word(LOOP_COLOR, &[0x01000015], 0, 0x01000016),
        change_word(LOOP_COLOR, &[0x01000016], 0, 0x01000015),
        omit(LOOP_COLOR, &[0x01000016]),
        change_word(LOOP_COLOR, conditional, 0, 0x03040803),
        change_word(LOOP_COLOR, conditional, 1, 0x1000e6),
        // DERIV_RTX cannot consume a temporary inside the loop.
        change_word(LOOP_COLOR, &[0x0500002b, 0x100042], 0, 0x0500000b),
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
}

#[test]
fn loop_outputs_must_be_written_on_every_break_path() {
    // Change the two returns into exits from a single loop. The
    // post-loop RET sees different colors depending on the break.
    let exits = edit_shader(RETURN_ZERO, |code| {
        let start = code.iter().position(|&w| w == 0x0400001f).unwrap();
        code.insert(start, 0x01000030);
        let ret = code.iter().position(|&w| w == 0x0100003e).unwrap();
        code[ret] = 0x01000002;
        let last = code.len() - 1;
        code.splice(last..last, [0x01000002, 0x01000016]);
    });
    let ps = Program::parse(&exits, 0).unwrap();
    let mut cb = ZERO;
    assert_eq!(ps.run(&ZERO, &cb)[0], [1., 0., 0., 1.]);
    cb[0][0] = 1.;
    assert_eq!(ps.run(&ZERO, &cb)[0], [0., 0., 1., 1.]);
    for color in [[0x3f800000, 0, 0], [0, 0, 0x3f800000]] {
        let missing = omit(
            &exits,
            &[
                0x08000036, 0x1020f2, 0, 0x4002, color[0], color[1], color[2], 0x3f800000,
            ],
        );
        assert!(Program::parse(&missing, 0).is_none());
    }
    // Implicit gradients of loop-computed coordinates are unsupported.
    let implicit = edit_shader(LOOP_TEXTURE, |code| {
        let at = code.iter().position(|&w| w == 0x0b000048).unwrap();
        code[at] = 0x09000045;
        code.drain(at + 9..at + 11);
    });
    assert!(Program::parse(&implicit, 0).is_none());
}

#[test]
fn loop_counters_preserve_integer_bits_and_wrap() {
    // Start the signed count at -1. It must increment to zero and
    // execute an extra pass before the normal four iterations.
    let init = &[0x08000036, 0x100032, 0, 0x4002, 0, 0, 0, 0];
    let signed = change_word(LOOP_COLOR, init, 5, u32::MAX);
    let mut input = ZERO;
    input[0][0] = 20.;
    let ps = Program::parse(&signed, 0).unwrap();
    assert_eq!(ps.run(&input, &ZERO)[0][0], 1.25);
    let unsigned = change_word(&signed, &[0x07000021, 0x100042], 0, 0x07000050);
    let ps = Program::parse(&unsigned, 0).unwrap();
    assert_eq!(ps.run(&input, &ZERO)[0][0], 0.);
}

#[test]
fn nested_returns_stay_inactive_across_else_and_endif() {
    let ps = Program::parse(RETURN_NESTED, 0).unwrap();
    let mut input = [ZERO; 4];
    // Two pixels exit from opposite arms and the bottom row executes
    // ddx on the original input, including the returned neighbors.
    for (i, p) in input.iter_mut().enumerate() {
        p[0] = [12.5 + (i % 2) as f32, 10.5 + (i / 2) as f32, 0., 1.];
    }
    let pixels = ps.run_quad(&input, &ZERO, |_, _| unreachable!());
    assert_eq!(
        pixels.map(|p| p[0]),
        [
            [1., 0., 0., 1.],
            [1., 1., 0., 1.],
            [0., 0., 1., 1.],
            [0., 0., 1., 1.]
        ]
    );
    // Once an invocation has returned, later discard and depth writes
    // must not change its result.
    for blob in [RETURN_DEPTH, &conditional_return(RETURN_DEPTH)] {
        let ps = Program::parse(blob, 0).unwrap();
        let out = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
        assert_eq!(out.discarded, [true, false, false, false]);
        assert_eq!(out.depth, [0.125, 0.75, 0.125, 0.75]);
    }
    for blob in [RETURN_SAMPLE, &conditional_return(RETURN_SAMPLE)] {
        let ps = Program::parse(blob, 0).unwrap();
        for i in 0..4 {
            ps.inputs.sample.unwrap().broadcast(&mut input, i);
            let out = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
            assert_eq!(out.coverage, [if i % 2 == 0 { 1 } else { 8 }; 4]);
        }
    }
}

#[test]
fn conditional_returns_use_raw_bits_and_skip_texture_fetches() {
    for blob in [RETURN_ZERO, &conditional_return(RETURN_ZERO)] {
        let ps = Program::parse(blob, 0).unwrap();
        for bits in [0, 1, 0x80000000, u32::MAX] {
            let mut cb = ZERO;
            cb[0][0] = f32::from_bits(bits);
            let expected = if bits == 0 {
                [1., 0., 0., 1.]
            } else {
                [0., 0., 1., 1.]
            };
            assert_eq!(ps.run(&ZERO, &cb)[0], expected);
        }
    }
    for blob in [RETURN_TEXTURE, &conditional_return(RETURN_TEXTURE)] {
        let ps = Program::parse(blob, 0).unwrap();
        assert!(ps.sample_inputs(&[ZERO; 3]).next().is_none());
        let mut input = [ZERO; 4];
        for (i, p) in input.iter_mut().enumerate() {
            p[1][0] = i as f32 * 0.125;
        }
        let reads = std::cell::Cell::new(0);
        let out = ps.run_quad(&input, &ZERO, |slot, read| {
            assert_eq!(slot, 4);
            let TextureRead::Sample { uv, .. } = read else {
                panic!()
            };
            assert!(uv[0] >= 0.1875);
            reads.set(reads.get() + 1);
            [0., 1., 0., 1.]
        });
        assert_eq!(reads.get(), 2);
        assert_eq!(out[0][0], [1., 0., 1., 1.]);
        assert_eq!(out[3][0], [0., 1., 0., 1.]);
    }
}

#[test]
fn vertex_and_geometry_returns_preserve_outputs_and_emission_limits() {
    let mut input = ZERO;
    for blob in [RETURN_VERTEX, &conditional_return(RETURN_VERTEX)] {
        let vs = Program::parse(blob, 1).unwrap();
        for r in [0.25, 0.5] {
            input[1] = [r, 0.125, 0.75, 1.];
            let out = vs.run_vertex(&input, &ZERO, &[], |_, _| unreachable!());
            assert_eq!(
                out[1],
                if r < 0.5 {
                    input[1]
                } else {
                    [0.75, 0.125, r, 1.]
                }
            );
        }
    }
    // Both paths emit three vertices, but no invocation emits six.
    let split = edit_shader(RETURN_GEOMETRY, |code| {
        let ret = code.iter().position(|&w| w == 0x0100003e).unwrap();
        let emit = code[ret + 2..code.len() - 1].to_vec();
        code.splice(ret..ret, emit);
    });
    let too_many = omit(&split, &[0x0100003e]);
    assert!(Program::parse(&too_many, 2).is_none());
    for blob in [
        RETURN_GEOMETRY,
        &conditional_return(RETURN_GEOMETRY),
        &split,
    ] {
        let gs = Program::parse(blob, 2).unwrap();
        for id in [0, 1, u32::MAX] {
            let mut emitted = 0;
            gs.triangles(&[input; 3], id, &ZERO, |tri| {
                assert_eq!(tri, [input; 3]);
                emitted += 1;
                Some(())
            })
            .unwrap();
            assert_eq!(emitted, u32::from(id != 0 || blob == split));
        }
    }
}

#[test]
fn validate_each_exit_and_only_merge_paths_that_continue() {
    for blob in [RETURN_DEPTH, &conditional_return(RETURN_DEPTH)] {
        let missing = omit(blob, &[0x04000036, 0xc001, 0x4001, 0x3f400000]);
        assert!(Program::parse(&missing, 0).is_none());
    }
    for blob in [RETURN_SAMPLE, &conditional_return(RETURN_SAMPLE)] {
        let missing = omit(blob, &[0x04000036, 0xf001, 0x4001, 8]);
        assert!(Program::parse(&missing, 0).is_none());
    }
    for blob in [RETURN_VERTEX, &conditional_return(RETURN_VERTEX)] {
        let missing = omit(blob, &[0x05000036, 0x1020f2, 1, 0x101e46, 1]);
        assert!(Program::parse(&missing, 1).is_none());
    }
    let retc = conditional_return(RETURN_ZERO);
    let condition = &[0x0400003f, 0x20800a, 0, 0];
    for invalid in [
        change_word(&retc, condition, 0, 0x0400083f), // unknown flags
        change_word(&retc, condition, 1, 0x208e46),   // vector predicate
        change_word(&retc, condition, 3, 1),          // undeclared constant
        change_word(&retc, &[0x08000036, 0x1020f2], 1, 0x102032), // partial output
        change_word(RETURN_ZERO, &[0x0100003e], 0, 0x0104003e),
        change_word(RETURN_DEPTH, &[0x0304001f, 0x10000a, 0], 0, 0x0304003f), // no outputs yet
        edit_shader(&retc, |code| code.truncate(code.len() - 9)),             // terminal RETC
    ] {
        assert!(Program::parse(&invalid, 0).is_none());
    }
    // IF_Z writes red and returns. Only ELSE defines r0, so that
    // register is available after ENDIF only with the early return.
    let live = edit_shader(RETURN_ZERO, |code| {
        let first = code.iter().position(|&w| w == 0x0400001f).unwrap();
        code.splice(first..first, [0x02000068, 1]); // dcl_temps 1
        let endif = code.iter().position(|&w| w == 0x01000015).unwrap();
        code[endif] = 0x01000012; // ELSE
        code[endif + 2] = 0x1000f2; // mov r0, blue
        let last = code.len() - 1;
        code.splice(
            last..last,
            [0x01000015, 0x05000036, 0x1020f2, 0, 0x100e46, 0],
        );
    });
    let ps = Program::parse(&live, 0).unwrap();
    let mut cb = ZERO;
    assert_eq!(ps.run(&ZERO, &cb)[0], [1., 0., 0., 1.]);
    cb[0][0] = 1.;
    assert_eq!(ps.run(&ZERO, &cb)[0], [0., 0., 1., 1.]);
    assert!(Program::parse(&omit(&live, &[0x0100003e]), 0).is_none());
}

#[test]
fn varying_returns_restrict_derivatives_until_the_end_of_main() {
    // All lanes have initialized r0.x, but some exit before the derivative.
    let temp = change_word(
        RETURN_NESTED,
        &[0x0500000b, 0x102042, 0, 0x10100a],
        3,
        0x10000a,
    );
    assert!(Program::parse(&temp, 0).is_none());
    for blob in [RETURN_TEXTURE, &conditional_return(RETURN_TEXTURE)] {
        let temp = change_word(blob, &[0x09000045, 0x1020f2, 0, 0x101046, 1], 3, 0x100006);
        let temp = change_word(&temp, &[0x09000045, 0x1020f2, 0, 0x100006, 1], 4, 0);
        assert!(Program::parse(&temp, 0).is_none());
    }
    // A uniform RETC does not restrict subsequent derivatives.
    let uniform = edit_shader(&conditional_return(RETURN_ZERO), |code| {
        let mov = code.iter().position(|&w| w == 0x08000036).unwrap();
        code.splice(mov..mov, [0x02000068, 1]); // dcl_temps 1
        let blue = code.len() - 9;
        code[blue + 1] = 0x1000f2;
        let last = code.len() - 1;
        code.splice(last..last, [0x0500000b, 0x1020f2, 0, 0x100e46, 0]);
    });
    let ps = Program::parse(&uniform, 0).unwrap();
    assert_eq!(ps.run(&ZERO, &ZERO)[0], [1., 0., 0., 1.]);
    let mut cb = ZERO;
    cb[0][0] = 1.;
    assert_eq!(ps.run(&ZERO, &cb)[0], [0.; 4]);
}

#[test]
fn reject_unbalanced_branches_and_partial_writes() {
    let condition = &[0x0400001f, 0x20800a, 0, 0];
    for changed in [
        change_word(BRANCH_ZERO, condition, 0, 0x0400081f),
        change_word(BRANCH_ZERO, condition, 1, 0x208e46),
        change_word(BRANCH_ZERO, condition, 3, 1),
        change_word(BRANCH_ZERO, &[0x01000012], 0, 0x01000015),
        change_word(BRANCH_ZERO, &[0x01000015], 0, 0x01000012),
        change_word(BRANCH_ZERO, &[0x01000015], 0, 0x0100003e),
        // Only one path defines both components read after ENDIF.
        change_word(BRANCH_ZERO, &[0x08000036, 0x100032], 1, 0x100012),
        change_word(
            BRANCH_ZERO,
            &[0x01000012, 0x08000036, 0x100032],
            2,
            0x100022,
        ),
        change_word(
            BRANCH_TEXTURE,
            &[0x01000012, 0x08000036, 0x1020f2],
            2,
            0x1000f2,
        ),
    ] {
        assert!(Program::parse(&changed, 0).is_none());
    }

    // A one-sided definition of oDepth or oMask cannot reach RET.
    assert!(
        Program::parse(
            &omit(BRANCH_DEPTH, &[0x04000036, 0xc001, 0x4001, 0x3f400000]),
            0
        )
        .is_none()
    );
    assert!(Program::parse(&omit(BRANCH_SAMPLE, &[0x04000036, 0xf001, 0x4001, 8]), 0).is_none());
    assert!(Program::parse(&omit(BRANCH_GRADIENT, &[0x01000015]), 0).is_none());
    // A missing ELSE must retain the incoming state on the false path.
    let no_else = omit(
        BRANCH_GRADIENT,
        &[0x01000012, 0x05000036, 0x100022, 0, 0x4001, 0x3f800000],
    );
    assert!(Program::parse(&no_else, 0).is_none());
    let no_if = omit(BRANCH_GEOMETRY, &[0x0204001f, 0xb001]);
    assert!(Program::parse(&no_if, 2).is_none());
    assert!(Program::parse(&omit(&no_if, &[0x01000015]), 2).is_some());
}

#[test]
fn derivatives_inside_varying_branches_require_a_direct_source() {
    // Replace the first arm's MOV with DERIV_RTX of the position input
    // or of the already initialized temporary holding the condition.
    let mov = &[0x05000036, 0x100022, 0, 0x4001, 0];
    let shader = change_word(BRANCH_GRADIENT, mov, 0, 0x0500000b);
    let deriv = &[0x0500000b, 0x100022, 0, 0x4001, 0];
    assert!(Program::parse(&change_word(&shader, deriv, 3, 0x10100a), 0).is_some());
    assert!(Program::parse(&change_word(&shader, deriv, 3, 0x10000a), 0).is_none());
}

#[test]
fn discard_uses_raw_scalar_bits_and_keeps_helper_lanes() {
    let ps = Program::parse_for_level(DISCARD_ZERO, 0, 0xa000).unwrap();
    assert!(ps.may_discard && ps.pixel_expression(&ZERO).is_none());
    let mut cb = ZERO;
    for bits in [0, 1, 0x80000000, u32::MAX] {
        cb[0][0] = f32::from_bits(bits);
        let out = ps.run_sampled_quad(&[ZERO; 4], &cb, |_, _| unreachable!(), |_, _| None);
        assert_eq!(out.discarded, [bits == 0; 4]);
    }
    let ps = Program::parse(DISCARD_ALL, 0).unwrap();
    let out = ps.run_sampled_quad(&[ZERO; 4], &ZERO, |_, _| unreachable!(), |_, _| None);
    assert_eq!(out.discarded, [true; 4]);

    // Both clips reject the lower left. Only the first rejects the upper
    // left, which must still supply X and Y derivatives to the quad.
    let mut input = [ZERO; 4];
    for (i, lane) in input.iter_mut().enumerate() {
        lane[0] = [10.5 + (i % 2) as f32, 13.5 + (i / 2) as f32, 0., 1.];
    }
    let ps = Program::parse(DISCARD_GRADIENT, 0).unwrap();
    let out = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
    assert_eq!(out.discarded, [true, false, true, true]);
    assert_eq!(out.registers[1][0], [1., 1., 0., 1.]);
    let ps = Program::parse(DISCARD_ONLY, 0).unwrap();
    assert!(ps.may_discard && ps.outputs.values.iter().all(Option::is_none));
}

#[test]
fn clip_rejects_negative_components_and_preserves_cutoff_equality() {
    let mut input = [ZERO; 4];
    let mut cb = ZERO;
    cb[0] = [0.5, 0.5, 0., 0.];
    let ps = Program::parse(ALPHA_CLIP, 0).unwrap();
    let alpha = [0., 0.5, 1., f32::NAN];
    let out = ps.run_sampled_quad(
        &input,
        &cb,
        |_, _| unreachable!(),
        |_, lane| Some([1., 0., 0., alpha[lane]]),
    );
    assert_eq!(out.discarded, [true, false, false, false]);
    assert_eq!(out.registers[1][0], [1., 0., 0., 0.5]);
    let ps = Program::parse(VECTOR_CLIP, 0).unwrap();
    input[0][1] = [0.25, 1., 0., 0.];
    input[1][1] = [1., 0.25, 0., 0.];
    input[2][1] = [0.5; 4];
    input[3][1] = [f32::NAN, 1., 0., 0.];
    let out = ps.run_sampled_quad(&input, &cb, |_, _| unreachable!(), |_, _| None);
    assert_eq!(out.discarded, [true, true, false, false]);
    let ps = Program::parse(DISCARD_GE, 0).unwrap();
    cb[0][1] = 0.;
    for (i, x) in [-1., -0., f32::from_bits(0x80000001), f32::NAN]
        .into_iter()
        .enumerate()
    {
        input[i][1][0] = x;
    }
    let out = ps.run_sampled_quad(&input, &cb, |_, _| unreachable!(), |_, _| None);
    assert_eq!(out.discarded, [false, true, true, false]);
}

#[test]
fn discard_is_independent_of_sample_depth_and_coverage() {
    assert!(Program::parse_for_level(DISCARD_SAMPLE, 0, 0xa000).is_none());
    let ps = Program::parse(DISCARD_SAMPLE, 0).unwrap();
    assert!(ps.may_discard && ps.sample_frequency() && ps.outputs.coverage && ps.outputs.depth);
    let mut cb = ZERO;
    cb[0] = [0.125, 0., 0., f32::from_bits(15)];
    let mut input = [ZERO; 4];
    for i in 0..4 {
        ps.inputs.sample.unwrap().broadcast(&mut input, i);
        let out = ps.run_sampled_quad(&input, &cb, |_, _| unreachable!(), |_, _| None);
        assert_eq!(out.discarded, [i & 1 != 0; 4]);
        assert_eq!(out.depth, [0.125; 4]);
        assert_eq!(out.coverage, [15; 4]);
    }
}

#[test]
fn reject_invalid_discard_flags_and_sources() {
    let scalar = &[0x0304000d, 0x10000a, 0];
    let constant = &[0x0400000d, 0x20800a, 0, 0];
    for changed in [
        change_word(DISCARD_ONLY, scalar, 0, 0x0300080d),
        change_word(DISCARD_ONLY, scalar, 0, 0x0404000d),
        change_word(DISCARD_ONLY, scalar, 1, 0x100006),
        change_word(DISCARD_ONLY, scalar, 1, 0x10001a),
        change_word(DISCARD_ONLY, scalar, 1, 0x10101a),
        change_word(DISCARD_ONLY, scalar, 2, 1),
        change_word(DISCARD_ZERO, constant, 1, 0x208e46),
        change_word(DISCARD_ZERO, constant, 2, 1),
        change_word(DISCARD_ZERO, constant, 3, 1),
        change_word(DISCARD_ALL, &[0x0304000d, 0x4001], 1, 0x4002),
    ] {
        assert!(Program::parse(&changed, 0).is_none());
    }
}

#[test]
fn depth_is_separate_from_color_and_coverage() {
    let mut cb = ZERO;
    for blob in [WRITE_DEPTH, COLOR_DEPTH, MASKED_DEPTH] {
        assert_eq!(
            Program::parse_for_level(blob, 0, 0xa000).is_none(),
            blob == MASKED_DEPTH
        );
        let ps = Program::parse_for_level(blob, 0, 0xa100).unwrap();
        assert!(ps.outputs.depth && !ps.sample_frequency());
        assert_eq!(ps.outputs.coverage, blob == MASKED_DEPTH);
        assert_eq!(ps.outputs.values[0].is_some(), blob != WRITE_DEPTH);
        assert!(ps.pixel_expression(&cb).is_none());
        assert!(ps.affine(&[ZERO; 3], &cb).is_none());
        for z in [-2., 0.125, 3., f32::INFINITY, f32::NAN] {
            cb[0] = [z, 0., 0., f32::from_bits(0x35)];
            let result = ps.run_sampled_quad(&[ZERO; 4], &cb, |_, _| unreachable!(), |_, _| None);
            // Only the output merger knows the viewport depth limits.
            assert_eq!(result.depth.map(f32::to_bits), [z.to_bits(); 4]);
            assert_eq!(
                result.coverage,
                [if blob == MASKED_DEPTH { 0x35 } else { u32::MAX }; 4]
            );
            for pixel in result.registers {
                match blob {
                    WRITE_DEPTH => assert_eq!(pixel, ZERO),
                    COLOR_DEPTH => assert_eq!(pixel[0], [1., 0., 0., 0.]),
                    _ => assert_eq!(pixel[0], [0., 1., 0., 0.]),
                }
            }
        }
    }
}

#[test]
fn depth_can_vary_by_pixel_and_sample() {
    let ps = Program::parse_for_level(RAMP_DEPTH, 0, 0xa000).unwrap();
    assert!(ps.outputs.depth && ps.pixel_position == Some(0));
    let mut cb = ZERO;
    cb[0] = [0., 0.125, -1.25, 0.];
    let mut input = [ZERO; 4];
    for (i, lane) in input.iter_mut().enumerate() {
        lane[0][0] = 10.5 + i as f32;
    }
    let result = ps.run_sampled_quad(&input, &cb, |_, _| unreachable!(), |_, _| None);
    assert_eq!(result.depth, [0.0625, 0.1875, 0.3125, 0.4375]);
    assert!(Program::parse_for_level(SAMPLE_DEPTH, 0, 0xa000).is_none());
    let ps = Program::parse(SAMPLE_DEPTH, 0).unwrap();
    assert!(ps.outputs.depth && ps.sample_frequency());
    for i in 0..4 {
        ps.inputs.sample.unwrap().broadcast(&mut input, i);
        let result = ps.run_sampled_quad(&input, &cb, |_, _| unreachable!(), |_, _| None);
        assert_eq!(result.depth, [i as f32 * 0.25; 4]);
    }
}

#[test]
fn reject_inconsistent_depth_signatures_and_writes() {
    let signature = &[0, 0, 3, u32::MAX, 0xe01];
    let decl = &[0x02000065, 0xc001];
    let write = &[0x05000036, 0xc001, 0x20800a];
    for changed in [
        change_word(WRITE_DEPTH, signature, 0, 1),
        change_word(WRITE_DEPTH, signature, 1, 1),
        change_word(WRITE_DEPTH, signature, 2, 1),
        change_word(WRITE_DEPTH, signature, 3, 0),
        change_word(WRITE_DEPTH, signature, 4, 0xc03),
        change_word(WRITE_DEPTH, &[u32::from_le_bytes(*b"SV_D")], 0, 0),
        change_word(WRITE_DEPTH, decl, 1, 0xc000),
        change_word(WRITE_DEPTH, decl, 1, 0xf000),
        change_word(WRITE_DEPTH, write, 1, 0xf001),
        change_word(WRITE_DEPTH, write, 2, 0x208e46),
        change_word(MASKED_DEPTH, decl, 1, 0xf000),
        change_word(MASKED_DEPTH, write, 1, 0xf001),
        change_word(MASKED_DEPTH, &[0xf001, 0x20803a], 0, 0xc001),
    ] {
        assert!(Program::parse(&changed, 0).is_none());
    }
}

#[test]
fn coverage_is_an_independent_unsigned_output() {
    let mut cb = ZERO;
    for blob in [OUTPUT_COVERAGE, DEPTH_COVERAGE] {
        assert!(Program::parse_for_level(blob, 0, 0xa000).is_none());
        let ps = Program::parse_for_level(blob, 0, 0xa100).unwrap();
        assert!(ps.outputs.coverage && !ps.sample_frequency());
        assert_eq!(ps.outputs.values[0].is_some(), blob == OUTPUT_COVERAGE);
        assert!(ps.pixel_expression(&cb).is_none());
        for bits in [0, 1, 0xffff9696, u32::MAX] {
            cb[0][0] = f32::from_bits(bits);
            let result = ps.run_sampled_quad(&[ZERO; 4], &cb, |_, _| unreachable!(), |_, _| None);
            assert_eq!(result.coverage, [bits; 4]);
            if blob == OUTPUT_COVERAGE {
                for lane in result.registers {
                    assert_eq!(lane[0], [0., 1., 0., 0.]);
                }
            }
        }
    }
    let ps = Program::parse(SAMPLE_COVERAGE, 0).unwrap();
    assert!(ps.outputs.coverage && ps.sample_frequency());
    let mut input = [ZERO; 4];
    for i in 0..4 {
        ps.inputs.sample.unwrap().broadcast(&mut input, i);
        let result = ps.run_sampled_quad(&input, &ZERO, |_, _| unreachable!(), |_, _| None);
        assert_eq!(result.coverage, [0x44 >> i; 4]);
        assert_eq!(result.registers[0][0], [i as f32 * 0.25, 0., 1., 1.]);
    }
}

#[test]
fn coverage_selects_a_bit_without_changing_either_color() {
    let ps = Program::parse(SELECTED_COVERAGE, 0).unwrap();
    let mut cb = ZERO;
    cb[0][0] = f32::from_bits(0x80000006);
    for i in [0, 1, 2, 3, 31, 33] {
        let mut input = [ZERO; 4];
        ps.inputs.sample.unwrap().broadcast(&mut input, i);
        let result = ps.run_sampled_quad(&input, &cb, |_, _| unreachable!(), |_, _| None);
        assert_eq!(result.coverage, [0x80000006 & (1u32 << (i & 31)); 4]);
        for lane in result.registers {
            assert_eq!(lane[0], [1., 0., 0., 1.]);
            assert_eq!(lane[1], [0., 0., 1., 1.]);
        }
    }
}

#[test]
fn reject_inconsistent_coverage_signatures_and_writes() {
    assert!(Program::parse(INPUT_COVERAGE, 0).is_none());
    let signature = &[0, 0, 1, u32::MAX, 0xe01];
    let decl = &[0x02000065, 0xf000];
    let write = &[0x05000036, 0xf001, 0x20800a, 0, 0];
    // Replace the oMask write with a second valid color write.
    let mut missing = OUTPUT_COVERAGE.to_vec();
    for (i, value) in [0x102012, 0, 0x4001].into_iter().enumerate() {
        missing = change_word(&missing, &[0x05000036], i + 1, value);
    }
    for changed in [
        missing,
        change_word(OUTPUT_COVERAGE, signature, 0, 1),
        change_word(OUTPUT_COVERAGE, signature, 2, 3),
        change_word(OUTPUT_COVERAGE, signature, 3, 1),
        change_word(OUTPUT_COVERAGE, signature, 4, 0xc03),
        change_word(OUTPUT_COVERAGE, decl, 1, 0xf001),
        change_word(OUTPUT_COVERAGE, write, 1, 0xf000),
        change_word(OUTPUT_COVERAGE, write, 2, 0x208e46),
        change_word(OUTPUT_COVERAGE, &[0x41, 0x1a], 0, 0x40),
    ] {
        assert!(Program::parse(&changed, 0).is_none());
    }
}

#[test]
fn multisample_addresses_and_counts() {
    let ps = Program::parse_for_level(MS_READ, 0, 0xa000).unwrap();
    assert!(ps.accepts_texture(3, TextureKind::Flat, 4));
    assert!(!ps.accepts_texture(3, TextureKind::Flat, 2));
    assert!(!ps.accepts_texture(3, TextureKind::Array, 4));
    let outputs = ps.run_quad(&[ZERO; 4], &ZERO, |slot, read| {
        assert_eq!(slot, 3);
        assert!(matches!(read, TextureRead::LoadSample([11, 11, 0], 1)));
        [1., 2., 3., 4.]
    });
    assert_eq!(outputs[0][0], [3., 2., 1., 4.]);

    let ps = Program::parse(MS_OFFSET, 0).unwrap();
    assert!(!ps.accepts_texture(5, TextureKind::Flat, 1));
    assert!(ps.accepts_texture(5, TextureKind::Flat, 16));
    let mut cb = ZERO;
    cb[0] = [u32::MAX, 0, 7, 0].map(f32::from_bits);
    ps.run_quad(&[ZERO; 4], &cb, |slot, read| {
        assert_eq!(slot, 5);
        assert!(matches!(read, TextureRead::LoadSample([0, u32::MAX, 0], 7)));
        [0.; 4]
    });
    let ps = Program::parse(MS_INFO, 0).unwrap();
    let out = ps.run_quad(&[ZERO; 4], &ZERO, |slot, read| {
        assert_eq!(slot, 5);
        match read {
            TextureRead::Samples => [8., 0., 0., 0.],
            TextureRead::Dimensions(0) => [32., 16., 0., 1.],
            _ => panic!(),
        }
    });
    assert_eq!(out[0][0], [0.125, 0.0625, 0.03125, 1.]);
}

#[test]
fn depth_array_coordinates_keep_layer_separate_from_mip_sample_and_reference() {
    let mut cb = ZERO;
    cb[0] = [8, 7, 5, 1].map(f32::from_bits);
    let load = Program::parse(CASCADE_READ, 0).unwrap();
    load.run_quad(&[ZERO; 4], &cb, |slot, read| {
        assert_eq!(slot, 7);
        assert!(matches!(read, TextureRead::Load([8, 7, 5, 1])));
        [0.; 4]
    });
    let ms = Program::parse(CASCADE_MS, 0).unwrap();
    assert!(ms.accepts_texture(8, TextureKind::Array, 4));
    assert!(!ms.accepts_texture(8, TextureKind::Flat, 4));
    assert!(!ms.accepts_texture(8, TextureKind::Array, 1));
    ms.run_quad(&[ZERO; 4], &cb, |slot, read| {
        assert_eq!(slot, 8);
        assert!(matches!(read, TextureRead::LoadSample([8, 7, 5], 1)));
        [0.; 4]
    });
    cb[0] = [0.25, 0.75, 5., 0.125];
    let compare = Program::parse(CASCADE_CMP, 0).unwrap();
    compare.run_quad(&[ZERO; 4], &cb, |slot, read| {
        assert_eq!(slot, 7);
        assert!(matches!(
            read,
            TextureRead::Sample {
                uv: [0.25, 0.75],
                slice: 5.,
                reference: Some(0.125),
                ..
            }
        ));
        [0.; 4]
    });

    // Narrow the MOV writing the LD_MS address from xyz to xy.
    let missing_layer = change_word(CASCADE_MS, &[0x100072, 0, 0x208246], 0, 0x100032);
    assert!(Program::parse(&missing_layer, 0).is_none());
}

#[test]
fn reject_incompatible_multisample_declarations() {
    let declaration = [0x04042058, 0x107000, 3, 0x5555];
    for flags in [3, 4, 4 | (3 << 5), 4 | (32 << 5)] {
        let changed = change_word(MS_READ, &declaration, 0, 0x04000058 | (flags << 11));
        assert!(Program::parse(&changed, 0).is_none());
    }
    let bad_slot = change_word(MS_READ, &[0x107e46, 3, 0x4001, 1], 1, 128);
    assert!(Program::parse(&bad_slot, 0).is_none());
    let vector = change_word(MS_OFFSET, &[0x107e46, 5, 0x20802a], 2, 0x208e46);
    assert!(Program::parse(&vector, 0).is_none());
    let plain = change_word(MS_INFO, &[0x04002058, 0x107000, 5], 0, 0x04001858);
    assert!(Program::parse(&plain, 0).is_none());
    assert!(Program::parse_for_level(MS_VERTEX, 1, 0xa000).is_none());
}

#[test]
fn dense_unsigned_minimum_and_maximum_keep_the_high_bit() {
    let source = include_bytes!(env!("DEADOS_PACKED_RAW"));
    let add = [0x0700001e, 0x100022, 0, 0x10001a, 0, 0x4001, 1];
    let input = change_word(source, &add, 6, 0x80000000);
    for code in [83, 84] {
        let bytes = change_word(&input, &add[..6], 0, 0x07000000 | code);
        let cs = Compute::parse(&bytes).unwrap();
        let run = cs.dense_stream([256, 1], &[]).unwrap();
        assert!(run.second.is_none());
        let (slot, n, ops) = (run.first, run.count, run.ops);
        assert_eq!((slot, n, ops[0]), (0, 16384, [code, 0x80000000]));
        assert_eq!(ops[1], [0, 0]);
    }
}

#[test]
fn dense_unsigned_compute_stream() {
    for code in [CS, COMPUTE40] {
        let p = Compute::parse(code).unwrap();
        let cb: &[&[u32]] = &[&[17, 91, 0, 0]];
        let run = p.dense_stream([66, 1], cb).unwrap();
        assert!(run.second.is_none());
        let (slot, n, ops) = (run.first, run.count, run.ops);
        assert_eq!((slot, n), (0, 528));
        assert_eq!(&ops[..3], &[[82, 17], [30, 91], [343, 0]]);
        assert!(p.dense_stream([66, 2], cb).is_none());
        assert!(p.dense_stream([8193, 1], cb).is_none());
    }
}

#[test]
fn conditional_move_reuses_the_transformed_input_on_false() {
    let code = include_bytes!(env!("DEADOS_CHOOSE_INPUT"));
    let p = Compute::parse(code).unwrap();
    let run = p.dense_stream([63, 1], &[]).unwrap();
    assert_eq!((run.first, run.second, run.count), (0, Some(1), 504));
    let mask = !0x1234aaaau32;
    assert_eq!(
        &run.ops[..6],
        &[
            [30 | 1024, 17],
            [87 | 1024, mask],
            [79, 0x91234567],
            [60 | 512, 0],
            [87, mask],
            [0, 0]
        ]
    );
}

#[test]
fn conditional_move_selects_all_bits_after_an_unsigned_comparison() {
    let code = include_bytes!(env!("DEADOS_SELECT_WORDS"));
    let p = Compute::parse(code).unwrap();
    let run = p.dense_stream([63, 1], &[]).unwrap();
    assert_eq!((run.first, run.second, run.count), (0, Some(1), 504));
    assert_eq!(
        &run.ops[..5],
        &[
            [82 | 1024, 1234567],
            [79 | 512, 0],
            [1, 0x5555aaaa ^ 0x10203040],
            [87, 0x10203040],
            [0, 0]
        ]
    );
}

#[test]
fn complement_before_a_variable_shift_keeps_two_resident_views() {
    let code = include_bytes!(env!("DEADOS_INVERT_WORDS"));
    let p = Compute::parse(code).unwrap();
    let run = p.dense_stream([63, 1], &[]).unwrap();
    assert_eq!((run.first, run.second, run.count), (0, Some(1), 504));
    assert_eq!(&run.ops[..3], &[[87, u32::MAX], [85 | 512, 0], [0, 0]]);
}

#[test]
fn ordered_integer_comparisons_keep_a_transformed_right_input_on_the_right() {
    for (code, kind) in [
        (include_bytes!(env!("DEADOS_LESS_WORDS")).as_slice(), 79),
        (include_bytes!(env!("DEADOS_GE_WORDS")).as_slice(), 33),
    ] {
        let p = Compute::parse(code).unwrap();
        let run = p.dense_stream([63, 1], &[]).unwrap();
        assert_eq!((run.first, run.second, run.count), (0, Some(1), 504));
        assert_eq!(
            &run.ops[..4],
            &[
                [82 | 1024, 1234567],
                [kind | 512, 0],
                [1, 0xffaabbcc],
                [0, 0]
            ]
        );
    }
}

#[test]
fn subtraction_of_structured_views_stays_in_a_single_program() {
    let code = include_bytes!(env!("DEADOS_SUBTRACT_WORDS"));
    let p = Compute::parse(code).unwrap();
    let run = p.dense_stream([63, 1], &[]).unwrap();
    // FXC emits iadd r0.x, -r0.y, r0.x. The accumulator is t1.
    assert_eq!((run.first, run.second, run.count), (1, Some(0), 504));
    assert_eq!(
        &run.ops[..4],
        &[[82, u32::MAX], [30 | 512, 0], [87, 0x80000007], [0, 0]]
    );
    assert!(p.dense_stream([63, 2], &[]).is_none());
}

#[test]
fn signed_shift_and_clamp_stay_in_one_stream_program() {
    let code = include_bytes!(env!("DEADOS_SIGNED_WORDS"));
    let p = Compute::parse(code).unwrap();
    let run = p.dense_stream([63, 1], &[]).unwrap();
    assert_eq!((run.first, run.second, run.count), (0, Some(1), 504));
    assert_eq!(
        &run.ops[..4],
        &[
            [42 | 512, 0],
            [36, -617283i32 as u32],
            [37, 1234567],
            [0, 0]
        ]
    );
    assert!(p.dense_stream([63, 2], &[]).is_none());
}

#[test]
fn shift_counts_can_use_a_second_view_and_the_thread_index() {
    let code = include_bytes!(env!("DEADOS_SHIFT_WORDS"));
    let p = Compute::parse(code).unwrap();
    let run = p.dense_stream([63, 1], &[]).unwrap();
    assert_eq!((run.first, run.second, run.count), (0, Some(1), 504));
    assert_eq!(&run.ops[..3], &[[41 | 512, 0], [85 | 256, 0], [0, 0]]);
    assert!(p.dense_stream([63, 2], &[]).is_none());
}

#[test]
fn paired_stream_keeps_the_secondary_prefix_on_the_device() {
    let code = include_bytes!(env!("DEADOS_COMBINE_WORDS"));
    let p = Compute::parse(code).unwrap();
    let run = p.dense_stream([63, 1], &[]).unwrap();
    // FXC emits xor r0.x, r0.y, r0.x with t1 in r0.y.
    assert_eq!((run.first, run.second, run.count), (1, Some(0), 504));
    assert_eq!(
        &run.ops[..4],
        &[[30 | 1024, 17], [82, 3], [87 | 512, 0], [0, 0]]
    );
    assert!(p.dense_stream([63, 2], &[]).is_none());
}

#[test]
fn guarded_stream_uses_the_active_row_pitch() {
    let code = include_bytes!(env!("DEADOS_GUARDED"));
    let p = Compute::parse(code).unwrap();
    let cb: &[&[u32]] = &[&[37, 13, 0x81000011, 0]];
    let run = p.dense_stream([5, 4], cb).unwrap();
    assert!(run.second.is_none());
    let (slot, n, ops) = (run.first, run.count, run.ops);
    assert_eq!((slot, n), (0, 481));
    assert_eq!(&ops[..3], &[[87, 0x81000011], [338, 0], [0, 0]]);
    // Width greater than dispatched X leaves holes between rows.
    assert!(p.dense_stream([4, 4], cb).is_none());
    assert!(p.dense_stream([5, 4], &[&[37, 0, 1, 0]]).is_none());
    // SV_DispatchThreadID.x restarts on every row.
    let p = Compute::parse(include_bytes!(env!("DEADOS_CLIP_ROWS"))).unwrap();
    assert!(p.dense_stream([5, 4], cb).is_none());
    assert_eq!(p.dense_stream([5, 4], &[&[37, 1, 9, 0]]).unwrap().count, 37);
}

#[test]
fn compute_model_40() {
    assert!(Compute::parse(COMPUTE40).is_ok());
    assert!(Compute::parse_for_level(COMPUTE40, 0xa000).is_ok());
    assert!(Compute::parse_for_level(CS, 0xa000).is_err());
    assert!(Program::parse_for_level(TILES40, 1, 0xa000).is_some());
    assert!(Program::parse_for_level(TILES, 1, 0xa000).is_none());
    assert!(Program::parse_for_level(PIXEL40, 0, 0xa000).is_some());
    assert!(Program::parse_for_level(PS, 0, 0xa000).is_none());
    assert!(Program::parse(COMPUTE40, 0).is_none());
    assert!(Compute::parse(PIXEL40).is_err());
}

#[test]
fn block_regions_respect_partial_edges() {
    use subresource::block_bounds;
    for w in 1..=16 {
        for h in 1..=16 {
            for x in 0..w {
                for y in 0..h {
                    for r in x + 1..=w {
                        for b in y + 1..=h {
                            let complete = |lo: u32, hi: u32, limit: u32| {
                                let first = lo / 4;
                                let last = (hi - 1) / 4;
                                first * 4 == lo && ((last + 1) * 4).min(limit) == hi
                            };
                            assert_eq!(
                                block_bounds([x, y, r, b], [w, h]),
                                complete(x, r, w) && complete(y, b, h)
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn array_view_bounds() {
    use subresource::slices;
    assert_eq!(slices([0, u32::MAX], 512), Some([0, 512]));
    assert_eq!(slices([511, u32::MAX], 512), Some([511, 1]));
    for bad in [[0, 0], [512, 1], [511, 2], [1, u32::MAX - 1], [u32::MAX, 1]] {
        assert_eq!(slices(bad, 512), None);
    }
}

#[test]
fn view_conflicts_match_subresource_sets() {
    // Enumerate all partial views of the probe's four mips and five slices.
    let mut views = Vec::new();
    for first in 0..5 {
        for end in first + 1..=5 {
            for mip in 0..4 {
                for past in mip + 1..=4 {
                    let mut bits = 0u32;
                    for slice in first..end {
                        for i in mip..past {
                            bits |= 1 << (slice * 4 + i);
                        }
                    }
                    views.push(([mip, past - mip], [first, end - first], bits));
                }
            }
        }
    }
    for &(am, a, x) in &views {
        for &(bm, b, y) in &views {
            assert_eq!(subresource::overlap(am, a, bm, b), x & y != 0);
        }
    }
}

#[test]
fn array_slice_rounds_once_without_wrapping() {
    for n in [1usize, 2, 3, 5, 512] {
        assert_eq!(filter::array_slice(-9., n as u32), 0);
        assert_eq!(filter::array_slice(f32::MAX, n as u32), n - 1);
        for i in 0..n {
            let at = |f| filter::array_slice(i as f32 + f, n as u32);
            assert_eq!(at(0.25), i);
            assert_eq!(at(0.5), (i + i % 2).min(n - 1));
            assert_eq!(at(0.75), (i + 1).min(n - 1));
        }
    }
}

#[test]
fn array_addresses_preserve_layers_and_ignore_slice_gradients() {
    let grid = Program::parse(ARRAY_GRID, 1).unwrap();
    assert!(grid.is_array(13));
    for instance in 0..32 {
        let input = grid.vertex_inputs(0, instance);
        let out = grid.run_vertex(&input, &ZERO, &[], |slot, read| {
            assert_eq!(slot, 13);
            let TextureRead::Load(addr) = read else {
                panic!()
            };
            assert_eq!(addr, [instance % 8, 0, instance / 8, 0]);
            [1.; 4]
        });
        assert_eq!(out[1], [1.; 4]);
    }
    let p = Program::parse(ARRAY_UV, 0).unwrap();
    let mut cb = ZERO;
    cb[0] = [0., 0., 32., -0.5];
    let input = core::array::from_fn(|i| {
        let mut registers = ZERO;
        registers[1] = [(i % 2) as f32 / 8., (i / 2) as f32 / 4., 0., 0.];
        registers
    });
    let out = p.run_quad(&input, &cb, |slot, read| {
        let TextureRead::Sample {
            slice,
            lod: Lod::Gradients { dx, dy, .. },
            ..
        } = read
        else {
            panic!()
        };
        assert_eq!(slot, 13);
        assert_eq!(dx, [0.125, 0., 0.]);
        assert_eq!(dy, [0., 0.25, 0.]);
        [slice; 4]
    });
    assert_eq!(out.map(|r| r[0][0]), [-0.5, 3.5, -0.5, 3.5]);
}

#[test]
fn array_addresses_require_the_slice_component() {
    // Drop the MAD write to r0.z while keeping xy available.
    let bad = change_word(ARRAY_UV, &[0x0b000032, 0x100042], 1, 0x100012);
    assert!(Program::parse(&bad, 0).is_none());
    // Changing the view type to plain Texture2D removes this dependency.
    let flat = change_word(&bad, &[0x04004058, 0x107000, 13], 0, 0x04001858);
    assert!(!Program::parse(&flat, 0).unwrap().is_array(13));
    let bad = change_word(ARRAY_GRID, &[0x0700002d, 0x1000f2, 0, 0x100e46, 1], 4, 2);
    assert!(Program::parse(&bad, 1).is_none());
}

#[test]
fn dimensions_preserve_unsigned_mip_and_swizzle_count() {
    let query = Program::parse(DIMENSIONS, 0).unwrap();
    assert_eq!(query.textures, 1 << 127);
    for mip in [0, 1, 0x80000000, u32::MAX] {
        let mut constants = ZERO;
        constants[0] = [f32::from_bits(mip), 1., 2., 3.];
        let results = query.run_quad(&[ZERO; 4], &constants, |slot, read| {
            assert_eq!(slot, 127);
            assert!(matches!(read, TextureRead::Dimensions(i) if i == mip));
            [17., 5., 0., 4.]
        });
        for out in results {
            assert_eq!(out[0], [17., 10., 12., 12.]);
        }
    }

    let grid = Program::parse(DIMENSION_GRID, 1).unwrap();
    for instance in 0..32 {
        let input = grid.vertex_inputs(0, instance);
        let out = grid.run_vertex(&input, &ZERO, &[], |slot, read| {
            assert_eq!(slot, 11);
            assert!(matches!(read, TextureRead::Dimensions(i) if i == instance / 8));
            [8., 4., 0., 2.]
        });
        assert_eq!(out[1], [128. / 255., 192. / 255., 192. / 255., 1.]);
    }
}

#[test]
fn dimensions_reciprocate_extents_only() {
    // Replace the uint query and UTOF with RESINFO_rcpFloat and MOV.
    let reciprocal = change_word(DIMENSIONS, &[0x0800103d], 0, 0x0800083d);
    let blob = change_word(&reciprocal, &[0x05000056], 0, 0x05000036);
    let query = Program::parse(&blob, 0).unwrap();
    let mut constants = ZERO;
    constants[0] = [0., 1., 1., 1.];
    for (size, want) in [
        ([8., 4., 0., 3.], [0.125, 0.25, 3., 3.]),
        ([0., 0., 0., 3.], [f32::INFINITY, f32::INFINITY, 3., 3.]),
        ([0.; 4], [f32::INFINITY, f32::INFINITY, 0., 0.]),
    ] {
        let out = query.run_quad(&[ZERO; 4], &constants, |_, _| size);
        assert_eq!(out[0][0], want);
    }
}

#[test]
fn validate_dimension_operands() {
    let instruction = [0x0800103d, 0x100072, 0, 0x20800a, 0, 0, 0x107b46, 127];
    for (i, value) in [
        (0, 0x0800183d), // reserved return mode
        (0, 0x0800203d), // unrelated instruction flag
        (3, 0x208006),   // register swizzle instead of a scalar
        (5, 1),          // missing constant
        (6, 0x106b46),   // sampler operand
        (7, 126),        // undeclared texture
        (7, 128),
    ] {
        assert!(Program::parse(&change_word(DIMENSIONS, &instruction, i, value), 0).is_none());
    }
    for bad in [
        change_word(DIMENSION_GRID, &[0x04001858, 0x107000, 11], 0, 0x04000858),
        change_word(
            DIMENSION_GRID,
            &[0x0700103d, 0x100072, 2, 0x10002a],
            3,
            0x10003a,
        ),
    ] {
        assert!(Program::parse(&bad, 1).is_none());
    }
}

#[test]
fn vertex_ids_generate_positions_without_streams() {
    let tiles = Program::parse(TILES, 1).unwrap();
    let shifted = Program::parse(SHIFTED, 1).unwrap();
    for i in 0..32 {
        let x = (i % 8) as f32;
        let y = (i / 8) as f32;
        for v in [0u32, 1, 2, 3, 0x80000002, u32::MAX] {
            let origin = [-0.96875 + x / 4., 0.9375 - y / 2.];
            let px = origin[0] + (v & 1) as f32 * 0.1875;
            let py = origin[1] - ((v >> 1) & 1) as f32 * 0.375;
            let input = tiles.vertex_inputs(v, i);
            assert_eq!(input[0][0].to_bits(), v);
            let out = tiles.run(&input, &ZERO);
            assert_eq!(out[0], [px, py, 0., 1.]);
            assert_eq!(out[1], [1. - x / 8., 1. - y / 4., x / 4., 1.]);
            let mut input = shifted.vertex_inputs(v, i);
            assert_eq!(input[0][0].to_bits(), i);
            assert_eq!(input[2][0].to_bits(), v);
            input[1] = [0.03125, 0.125, 0.5, 0.25];
            let moved = shifted.run(&input, &ZERO);
            assert_eq!(moved[0], [px + 0.03125, py + 0.125, 0.5, 1.25]);
            assert_eq!(moved[1], out[1]);
        }
    }
}

#[test]
fn vertex_ids_validate_semantics_and_written_components() {
    let abs = change_word(TILES, &[0x80100ae6, 0x41], 1, 0x81);
    assert!(Program::parse(&abs, 1).is_some());
    for bad in [
        // Signature type, mask, system declaration, register and source lane.
        change_word(TILES, &[6, 1, 0, 0x101], 1, 3),
        change_word(TILES, &[6, 1, 0, 0x101], 3, 0x103),
        change_word(TILES, &[0x04000060, 0x101012, 0, 6], 3, 8),
        change_word(TILES, &[0x04000060, 0x101012, 1, 8], 2, 0),
        change_word(TILES, &[0x10100a, 0, 0x4001, 1], 0, 0x10101a),
        // Read an unwritten temp channel or leave output w unwritten.
        change_word(TILES, &[0x05000056, 0x100022, 0, 0x10000a], 3, 0x10001a),
        change_word(TILES, &[0x08000036, 0x1020c2, 0], 1, 0x102042),
        change_word(TILES, &[0x80100ae6, 0x41], 1, 0x101), // reserved modifier
    ] {
        assert!(Program::parse(&bad, 1).is_none());
    }
}

#[test]
fn vertex_loads_texture_coordinates_and_view_relative_mip() {
    let shader = Program::parse(TEXELS, 1).unwrap();
    assert_eq!(shader.textures, 1);
    assert_eq!(shader.buffers, 0);
    for mip in [0u32, 1, 2, u32::MAX] {
        let mut constants = ZERO;
        constants[0][3] = f32::from_bits(mip);
        for id in 0..32 {
            let input = shader.vertex_inputs(5, id);
            let out = shader.run_vertex(&input, &constants, &[], |slot, read| {
                let program::TextureRead::Load([x, y, 0, level]) = read else {
                    panic!()
                };
                assert_eq!((slot, x, y, level), (0, id % 8, id / 8, mip));
                [1., 2., 3., 4.]
            });
            assert_eq!(out[1], [3., 2., 1., 4.]);
        }
    }
}

#[test]
fn vertex_samples_named_texture_and_sampler_with_explicit_lod() {
    let shader = Program::parse(FILTERED, 1).unwrap();
    assert_eq!(shader.textures, 1 << 11);
    let mut constants = ZERO;
    constants[0] = [-0.125, 0.25, 0., 0.5];
    for id in 0..32 {
        let input = shader.vertex_inputs(5, id);
        let out = shader.run_vertex(&input, &constants, &[], |slot, read| {
            let program::TextureRead::Sample {
                face: 0,
                reference: None,
                slice: 0.,
                sampler,
                uv,
                lod: Lod::Explicit(lod),
                offset: [0, 0, 0],
            } = read
            else {
                panic!()
            };
            assert_eq!((slot, sampler, lod), (11, 15, 0.5));
            assert_eq!(
                uv,
                [
                    (id % 8) as f32 * 0.125 - 0.125,
                    (id / 8) as f32 * 0.25 + 0.25
                ]
            );
            [1., 2., 3., 4.]
        });
        assert_eq!(out[1], [3., 2., 1., 4.]);
    }
}

#[test]
fn vertex_lod_sources() {
    // Replace cb0[0].w with shorter scalar operands in the final SHDR chunk.
    let scalar = |token: u32, value: u32| {
        let mut bytes = change_word(FILTERED, &[0x0c000048, 0x1000f2], 0, 0x0b000048);
        let chunk = bytes.windows(4).position(|w| w == b"SHDR").unwrap();
        let at = bytes
            .windows(4)
            .position(|w| w == 0x20803au32.to_le_bytes())
            .unwrap();
        for (i, delta) in [(24, 4), (chunk + 4, 4), (chunk + 12, 1)] {
            let old = u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
            bytes[i..i + 4].copy_from_slice(&(old - delta).to_le_bytes());
        }
        bytes.splice(
            at..at + 12,
            [token, value].into_iter().flat_map(u32::to_le_bytes),
        );
        bytes
    };
    for (token, value, lod) in [
        (0x4001, 0.75f32.to_bits(), 0.75),
        (0x10001a, 1, 0.25),              // r1.y
        (0x10100a, 1, f32::from_bits(9)), // v1.x holds raw instance ID bits
    ] {
        let shader = Program::parse(&scalar(token, value), 1).unwrap();
        let input = shader.vertex_inputs(5, 9);
        let out = shader.run_vertex(&input, &ZERO, &[], |_, read| {
            let program::TextureRead::Sample {
                lod: Lod::Explicit(level),
                ..
            } = read
            else {
                panic!()
            };
            assert_eq!(level.to_bits(), lod.to_bits());
            [1.; 4]
        });
        assert_eq!(out[1], [1.; 4]);
    }
    // v1 has only x. r2 was never declared.
    assert!(Program::parse(&scalar(0x10101a, 1), 1).is_none());
    assert!(Program::parse(&scalar(0x10000a, 2), 1).is_none());
}

#[test]
fn validate_vertex_sample_operands() {
    for bad in [
        change_word(FILTERED, &[0x0300005a, 0x106000, 15], 2, 16),
        change_word(FILTERED, &[0x107e46, 11, 0x106000, 15], 3, 14),
        change_word(FILTERED, &[0x107e46, 11, 0x106000, 15], 1, 12),
        change_word(FILTERED, &[0x20803a, 0, 0], 2, 1),
        change_word(FILTERED, &[0x0c000048, 0x1000f2], 0, 0x0c000045),
    ] {
        assert!(Program::parse(&bad, 1).is_none());
    }
}

#[test]
fn validate_vertex_texture_addresses() {
    // A replicated x supplies all coordinates. Identity swizzle instead
    // needs y and w, which the scalar vertex ID does not provide.
    let replicated = change_word(FETCH, &[0x04000858, 0x107000, 125], 0, 0x04001858);
    assert!(Program::parse(&replicated, 1).is_some());
    for bad in [
        change_word(&replicated, &[0x101006, 0, 0x107e46], 0, 0x101e46),
        change_word(TEXELS, &[0x06000036, 0x1000c2, 1], 1, 0x100042),
        change_word(TEXELS, &[0x04001858, 0x107000, 0], 2, 128),
        change_word(TEXELS, &[0x04001858, 0x107000, 0], 0, 0x04002058),
        change_word(TEXELS, &[0x107e46, 0], 1, 1),
        change_word(TEXELS, &[0x0700002d, 0x1000f2], 0, 0x0400002d),
    ] {
        assert!(Program::parse(&bad, 1).is_none());
    }
    // A 2D read ignores the z lane. A partial write of just w suffices.
    let bytes = change_word(TEXELS, &[0x06000036, 0x1000c2, 1], 1, 0x100082);
    assert!(Program::parse(&bytes, 1).is_some());
}

#[test]
fn vertex_loads_compute_tables_by_id() {
    let cs = Compute::parse(PALETTE).unwrap();
    let vs = Program::parse(FETCH, 1).unwrap();
    assert_eq!(vs.buffers, 7u128 << 125);
    let corners = [
        [0., 0., 0., 0.],
        [0.1875, 0., 0., 0.],
        [0., -0.375, 0., 0.],
        [0.1875, -0.375, 0., 0.],
    ];
    for phase in 0..8 {
        let mut words = [0xabcdef01u32; 258];
        cs.dispatch([4, 1], &[&[phase, 0, 0, 0]], [&[]; 4], &mut words[1..257])
            .unwrap();
        assert_eq!([words[0], words[257]], [0xabcdef01; 2]);
        let records: [[f32; 4]; 64] = core::array::from_fn(|i| {
            core::array::from_fn(|c| f32::from_bits(words[1 + 4 * i + c]))
        });
        let mut buffers = [None; program::GRAPHICS_SLOTS];
        let corner_bytes = float4_bytes(&corners);
        let record_bytes = float4_bytes(&records);
        buffers[125] = ShaderBuffer::new(2, &corner_bytes, 0, 4);
        buffers[126] = ShaderBuffer::new(2, &record_bytes, 0, 32);
        buffers[127] = ShaderBuffer::new(2, &record_bytes, 32, 32);
        for i in 0..32u32 {
            let (x, y) = (i % 8, i / 8);
            for (v, corner) in corners.iter().enumerate() {
                let input = vs.vertex_inputs(v as u32, i);
                let out = vs.run_vertex(&input, &ZERO, &buffers, |_, _| unreachable!());
                assert_eq!(
                    out[0],
                    [
                        x as f32 / 4. - 0.96875 + corner[0],
                        0.9375 - y as f32 / 2. + corner[1],
                        0.,
                        1.
                    ]
                );
                assert_eq!(
                    out[1],
                    [
                        (x ^ y) as f32 / 8.,
                        y as f32 / 4.,
                        (x ^ phase) as f32 / 4.,
                        1.
                    ]
                );
            }
        }
        buffers[127] = ShaderBuffer::new(2, &record_bytes, 32, 13);
        for i in [13, 31, u32::MAX] {
            let input = vs.vertex_inputs(u32::MAX, i);
            let out = vs.run_vertex(&input, &ZERO, &buffers, |_, _| unreachable!());
            assert_eq!(out[1], [0.; 4]);
            if i == u32::MAX {
                assert_eq!(out[0], [0.; 4]);
            }
        }
    }
}

#[test]
fn validate_vertex_buffer_declarations_and_loads() {
    for bad in [
        change_word(FETCH, &[0x04000858, 0x107000, 125], 2, 128),
        change_word(FETCH, &[0x04000858, 0x107000, 125], 2, 126),
        change_word(FETCH, &[0x107000, 127, 0x5555], 2, 0x4445),
        change_word(FETCH, &[0x107e46, 127], 1, 124),
        change_word(FETCH, &[0x107e46, 127], 1, u32::MAX),
        change_word(FETCH, &[0x101006, 0, 0x107e46], 0, 0x101016),
        change_word(FETCH, &[0x107e46, 127], 0, 0x107e42),
    ] {
        assert!(Program::parse(&bad, 1).is_none());
    }
    let bytes = change_word(FETCH, &[0x107e46, 127], 0, 0x107006);
    let vs = Program::parse(&bytes, 1).unwrap();
    let mut buffers = [None; program::GRAPHICS_SLOTS];
    let bytes = float4_bytes(&[[1., 2., 3., 4.]]);
    buffers[127] = ShaderBuffer::new(2, &bytes, 0, 1);
    assert_eq!(
        vs.run_vertex(&ZERO, &ZERO, &buffers, |_, _| unreachable!())[1],
        [1.; 4]
    );
}

#[test]
fn primitive_id_is_generated_only_without_a_geometry_shader() {
    let vs = Program::parse(VS, 1).unwrap();
    let ps = Program::parse_for_level(PRIMITIVE_COLOR, 0, 0xa000).unwrap();
    assert!(ps.inputs.links(&vs.outputs, false));
    assert!(
        !ps.inputs
            .links(&Program::parse(GS, 2).unwrap().outputs, true)
    );
    assert!(!ps.sample_frequency() && !ps.perspective_inputs_only());
    let channel = ps.inputs.primitive.unwrap();
    assert_eq!((channel.reg, channel.lane), (0, 0));
    let mut input = [ZERO; 4];
    for id in [0, 5, 0x80000000, u32::MAX] {
        channel.broadcast(&mut input, id);
        for pixel in ps.run_quad(&input, &ZERO, |_, _| unreachable!()) {
            assert_eq!(pixel[0], [id as f32 / 16., 0., 0., 1.]);
        }
    }
    assert!(Program::parse_for_level(PRIMITIVE_SAMPLE, 0, 0xa000).is_none());
    let ps = Program::parse(PRIMITIVE_SAMPLE, 0).unwrap();
    assert!(ps.inputs.links(&vs.outputs, false) && ps.sample_frequency());
    ps.inputs.primitive.unwrap().broadcast(&mut input, 6);
    ps.inputs.sample.unwrap().broadcast(&mut input, 3);
    ps.inputs.front.unwrap().broadcast(&mut input, u32::MAX);
    for pixel in ps.run_quad(&input, &ZERO, |_, _| unreachable!()) {
        assert_eq!(pixel[0], [0.375, 0.75, 1., 1.]);
    }
}

#[test]
fn geometry_reads_vprim_and_exports_per_vertex_ids() {
    let gs = Program::parse_for_level(PRIMITIVE_STRIP, 2, 0xa000).unwrap();
    let ps = Program::parse_for_level(PRIMITIVE_OUTPUT, 0, 0xa000).unwrap();
    assert!(gs.inputs.vprim && gs.inputs.primitive.is_none());
    assert!(
        gs.inputs
            .links(&Program::parse(VS, 1).unwrap().outputs, false)
    );
    assert!(ps.inputs.links(&gs.outputs, true));
    // The stand-alone shader expects the ID in v0.x, not v1.x.
    assert!(
        !Program::parse(PRIMITIVE_COLOR, 0)
            .unwrap()
            .inputs
            .links(&gs.outputs, true)
    );
    let channel = gs.outputs.primitive.unwrap();
    assert_eq!((channel.reg, channel.lane), (1, 0));
    let mut name = [0; 32];
    let field = b"SV_PRIMITIVEID";
    name[..field.len()].copy_from_slice(field);
    assert_eq!(gs.outputs.stream_field(name, 0), Some((1, 0, 1)));
    assert_eq!(gs.outputs.stream_field(name, 1), None);
    let mut input = [ZERO; 3];
    input[0][1] = [1.; 4];
    for id in [0, 9, u32::MAX] {
        let mut ids = vec![];
        gs.triangles(&input, id, &ZERO, |v| {
            ids.push(v.map(|r| channel.read(&r)));
            Some(())
        })
        .unwrap();
        assert_eq!(ids, [[id, 7, 11], [7, 13, 11]]);
    }
}

#[test]
fn reject_inconsistent_primitive_id_declarations() {
    let signature = &[7, 1, u32::MAX, 0x101];
    let output = &[0x04000066, 0x102012, 1, 7];
    for changed in [
        change_word(PRIMITIVE_STRIP, signature, 0, 0),
        change_word(PRIMITIVE_STRIP, signature, 1, 3),
        change_word(PRIMITIVE_STRIP, signature, 2, 2),
        change_word(PRIMITIVE_STRIP, signature, 3, 0x303),
        change_word(PRIMITIVE_STRIP, &[0x0200005f, 0xb000], 1, 0xb001),
        change_word(PRIMITIVE_STRIP, &[0x102012, 1, 0xb001], 2, 0xb000),
        change_word(PRIMITIVE_STRIP, output, 0, 0x04000067),
        change_word(PRIMITIVE_STRIP, output, 1, 0x102022),
        change_word(PRIMITIVE_STRIP, output, 2, 0),
        change_word(PRIMITIVE_STRIP, output, 3, 5),
    ] {
        assert!(Program::parse(&changed, 2).is_none());
    }
    let decl = &[0x04000863, 0x101012, 0, 7];
    for changed in [
        change_word(PRIMITIVE_COLOR, &[0, 7, 1, 0, 0x101], 0, 1),
        change_word(PRIMITIVE_COLOR, &[0, 7, 1, 0, 0x101], 2, 3),
        change_word(PRIMITIVE_COLOR, decl, 0, 0x04000864),
        change_word(PRIMITIVE_COLOR, decl, 0, 0x04001063),
        change_word(PRIMITIVE_COLOR, decl, 1, 0x101022),
        change_word(PRIMITIVE_COLOR, decl, 2, 1),
        change_word(PRIMITIVE_COLOR, decl, 3, 9),
        change_word(PRIMITIVE_COLOR, &[0x10100a, 0], 0, 0x10101a),
    ] {
        assert!(Program::parse(&changed, 0).is_none());
    }
}

#[test]
fn geometry_assembles_complete_points_lines_and_triangles() {
    let mut inputs = [ZERO; 3];
    for (i, v) in inputs.iter_mut().enumerate() {
        v[0] = [i as f32, 0., 0., 1.];
        v[1] = [0.25, 0.5, 0.75, 1.];
    }
    let positions = |blob: &[u8], width| {
        let gs = Program::parse_for_level(blob, 2, 0xa000).unwrap();
        let mut out = vec![];
        gs.run_geometry(
            &inputs,
            0,
            &ZERO,
            &[],
            |_, _| unreachable!(),
            |vertices| {
                out.extend(vertices[..width].iter().map(|r| [r[0][0], r[0][1]]));
                Some(())
            },
        )
        .unwrap();
        out
    };
    assert_eq!(positions(GP_ENDS, 1), [[1., 0.], [0., 0.]]);
    assert_eq!(positions(GP_LOOP, 2), [[0., 0.], [1., 0.]]);
    assert_eq!(
        positions(GP_EXPAND, 3),
        [
            [0., 0.],
            [0.5, 0.],
            [0., -0.5],
            [0.5, 0.],
            [0.5, -0.5],
            [0., -0.5],
        ]
    );
    // Keep the shared endpoint of the first strip, discard the singleton after the last cut.
    assert_eq!(
        positions(GP_EDGES, 2),
        [[0., 0.], [1., 0.], [1., 0.], [2., 0.], [0., -0.5], [2., 0.],]
    );
    let cut = |blob| change_word(blob, &[0x01000013], 0, 0x01000014);
    assert_eq!(positions(&cut(GP_ENDS), 1), positions(GP_ENDS, 1));
    assert_eq!(
        positions(&cut(GP_EDGES), 2),
        [[1., 0.], [2., 0.], [0., -0.5], [2., 0.]]
    );
    let mut calls = 0;
    let gs = Program::parse(GP_ENDS, 2).unwrap();
    assert!(
        gs.run_geometry(
            &inputs,
            0,
            &ZERO,
            &[],
            |_, _| unreachable!(),
            |_| {
                calls += 1;
                None
            }
        )
        .is_none()
    );
    assert_eq!(calls, 1);
}

#[test]
fn geometry_input_counts_and_component_masks_bound_each_read() {
    let color = &[0x0400005f, 0x2010f2, 1, 1];
    let x = change_word(GP_EXPAND, color, 1, 0x201012);
    assert!(Program::parse(&x, 2).is_some());
    let bound = &[0x07000050, 0x100022, 0, 0x10000a, 0, 0x4001, 2];
    let longer = change_word(GP_LOOP, bound, 6, 3);
    for bad in [
        change_word(&longer, &[0x0200005e, 2], 1, 3), // third relative line vertex
        change_word(GP_ENDS, &[0x201e46, 1, 0], 1, 2),
        change_word(GP_EXPAND, &[0x20100a, 0, 1], 1, 1),
        change_word(GP_EXPAND, color, 2, 2), // inconsistent array sizes
        change_word(GP_ENDS, &[0x0100105d], 0, 0x0100185d), // all declarations disagree
        change_word(GP_EXPAND, color, 1, 0x201002), // empty mask
        change_word(&x, &[0x20100a, 0, 1], 0, 0x20101a), // undeclared y
        change_word(GP_LOOP, &[0x0400005f, 0x2010f2, 2, 1], 1, 0x201072), // indirect w
        change_word(GT_LEVEL, &[0x0400005f, 0x2010f2, 3, 1], 1, 0x201072), // scalar LOD
        change_word(GP_ENDS, &[0x0100105d], 0, 0x0100305d), // line array too short for adjacency
        change_word(GP_ENDS, &[0x0100085c], 0, 0x0100205c), // triangle list
        omit(GP_ENDS, &[0x0100105d]),
        omit(GP_ENDS, &[0x0100085c]),
    ] {
        assert!(Program::parse(&bad, 2).is_none());
    }
}

#[test]
fn geometry_adjacency_keeps_vertex_and_register_bounds_separate() {
    for (blob, count) in [
        (GJ_LINE, 4),
        (GJ_TRIANGLE, 6),
        (GJ_LOOP, 6),
        (GJ_FACE, 6),
        (GJ_ID, 6),
    ] {
        assert_eq!(
            Program::parse_for_level(blob, 2, 0xa000)
                .unwrap()
                .input_vertices,
            count
        );
    }
    // Take the last SAMPLE_L's scalar LOD from the sixth vertex.
    let adj = change_word(GT_LEVEL, &[0x0100185d], 0, 0x0100385d);
    let adj = change_word(&adj, &[0x05000061, 0x2010f2, 3, 0, 1], 2, 6);
    let adj = change_word(&adj, &[0x0400005f, 0x2010f2, 3, 1], 2, 6);
    let lod = change_word(&adj, &[0x20103a, 2, 1], 1, 5);
    let mut inputs = [ZERO; 6];
    inputs[5][1][3] = 2.5;
    let mut result = None;
    Program::parse(&lod, 2)
        .unwrap()
        .run_geometry(
            &inputs,
            0,
            &ZERO,
            &[],
            |_, read| match read {
                TextureRead::Sample {
                    lod: Lod::Explicit(level),
                    ..
                } => [level; 4],
                _ => unreachable!(),
            },
            |vertices| {
                result = Some(vertices.map(|v| v[1][0]));
                Some(())
            },
        )
        .unwrap();
    assert_eq!(result, Some([0., 0., 2.5]));
    let bound = &[0x07000050, 0x100022, 0, 0x10000a, 0, 0x4001, 6];
    let longer = change_word(GJ_LOOP, bound, 6, 7);
    for bad in [
        change_word(&adj, &[0x20103a, 2, 1], 1, 6),
        change_word(&longer, &[0x0200005e, 6], 1, 7),
        change_word(GJ_LINE, &[0x201e46, 3, 1], 1, 4),
        change_word(GJ_TRIANGLE, &[0x201e46, 5, 1], 1, 6),
        change_word(GJ_TRIANGLE, &[0x201e46, 5, 1], 2, 4),
        change_word(GJ_TRIANGLE, &[0x0100385d], 0, 0x0100305d),
        change_word(GJ_TRIANGLE, &[0x0100385d], 0, 0x0100205d),
    ] {
        assert!(Program::parse(&bad, 2).is_none());
    }
}

#[test]
fn geometry_reads_all_adjacent_vertices_directly_and_through_a_loop() {
    let mut inputs = [ZERO; 6];
    for (i, v) in inputs.iter_mut().enumerate() {
        v[0] = [i as f32, 0., 0., 1.];
        v[1] = [0., 1., i as f32, 1.];
    }
    for blob in [GJ_LINE, GJ_TRIANGLE, GJ_LOOP] {
        let gs = Program::parse(blob, 2).unwrap();
        let n = gs.input_vertices;
        let mut out = vec![];
        gs.run_geometry(
            &inputs,
            0,
            &ZERO,
            &[],
            |_, _| unreachable!(),
            |vertices| {
                out.push(vertices[0]);
                Some(())
            },
        )
        .unwrap();
        assert_eq!(out, &inputs[..n]);
        assert!(
            gs.run_geometry(
                &inputs[..n - 1],
                0,
                &ZERO,
                &[],
                |_, _| unreachable!(),
                |_| unreachable!()
            )
            .is_none()
        );
    }
}

#[test]
fn geometry_emit_cut_and_winding() {
    let mut input = [ZERO; 3];
    for (i, v) in input.iter_mut().enumerate() {
        v[0] = [1., 1., 0., 1.];
        v[1][0] = i as f32;
    }
    let mut cb = ZERO;
    cb[0] = [0.5, 0.5, 1., 1.];
    cb[1] = [-0.5, 0.5, 0., 0.];
    let mut out = vec![];
    Program::parse(GS, 2)
        .unwrap()
        .triangles(&input, 0, &cb, |v| {
            out.push(v);
            Some(())
        })
        .unwrap();
    assert_eq!(out.len(), 2);
    assert_eq!(out[0][0][0], [0., 1., 0., 1.]);
    assert_eq!(out[1][0][0], [1., 0., 0., 1.]);
    for t in out {
        assert_eq!(t.map(|v| v[1][0]), [0., 1., 2.]);
    }
    // Remove CUT, joining the emitted vertices into one strip.
    let at = GS
        .windows(4)
        .position(|w| w == 0x01000009u32.to_le_bytes())
        .unwrap();
    let mut strip = GS.to_vec();
    let code = GS.windows(4).position(|w| w == b"SHDR").unwrap();
    for (i, delta) in [(24, 4), (code + 4, 4), (code + 12, 1)] {
        let n = u32::from_le_bytes(GS[i..i + 4].try_into().unwrap());
        strip[i..i + 4].copy_from_slice(&(n - delta).to_le_bytes());
    }
    strip.drain(at..at + 4);
    let mut order = vec![];
    Program::parse(&strip, 2)
        .unwrap()
        .triangles(&input, 0, &cb, |t| {
            order.push(t.map(|v| v[1][0]));
            Some(())
        })
        .unwrap();
    assert_eq!(
        order,
        [[0., 1., 2.], [1., 0., 2.], [2., 0., 1.], [0., 2., 1.]]
    );
    for bad in [
        change_word(GS, &[0x0200005e, 6], 1, 5),
        change_word(GS, &[0x201e46, 0, 0], 1, 3),
        change_word(GS, &[0x0100285c], 0, 0x0100105c), // line list
    ] {
        assert!(Program::parse(&bad, 2).is_none());
    }
}

#[test]
fn layer_indices_come_from_strip_leading_vertices() {
    let gs = Program::parse_for_level(LAYER_STRIP, 2, 0xa000).unwrap();
    let ps = Program::parse_for_level(LAYER_COLOR, 0, 0xa000).unwrap();
    assert_eq!(gs.outputs.layer, Some(program::Channel { reg: 2, lane: 0 }));
    assert!(ps.inputs.links(&gs.outputs, true));
    let mut cb = ZERO;
    cb[0] = [7, u32::MAX, 0, 0].map(f32::from_bits);
    let mut layers = vec![];
    gs.triangles(&[ZERO; 3], 0, &cb, |v| {
        layers.push(v.map(|r| r[2][0].to_bits()));
        Some(())
    })
    .unwrap();
    assert_eq!(layers, [[7, u32::MAX, 53], [u32::MAX, 78, 53]]);
    let mut input = ZERO;
    input[1] = [1.; 4];
    input[2][0] = f32::from_bits(7);
    let pixels = ps.run_quad(&[input; 4], &ZERO, |_, _| unreachable!());
    assert_eq!(pixels[0][0], [0.875; 4]);
}

#[test]
fn viewport_and_layer_share_a_register_without_aliasing() {
    let gs = Program::parse(VP_STRIP, 2).unwrap();
    let ps = Program::parse(VP_MULTI, 0).unwrap();
    assert!(ps.inputs.links(&gs.outputs, true));
    assert!(
        !ps.inputs
            .links(&Program::parse(LAYER_STRIP, 2).unwrap().outputs, true)
    );
    let layer = gs.outputs.layer.unwrap();
    let viewport = gs.outputs.viewport.unwrap();
    assert_eq!(layer, program::Channel { reg: 2, lane: 0 });
    assert_eq!(viewport, program::Channel { reg: 2, lane: 1 });
    let mut name = [0; 32];
    let field = b"SV_VIEWPORTARRAYINDEX";
    name[..field.len()].copy_from_slice(field);
    assert_eq!(gs.outputs.stream_field(name, 0), Some((2, 1, 1)));
    let mut cb = ZERO;
    cb[0] = [16, 1, 2, 3].map(f32::from_bits);
    let mut indices = vec![];
    gs.triangles(&[ZERO; 3], 0, &cb, |v| {
        indices.push((viewport.read(&v[0]), layer.read(&v[0])));
        Some(())
    })
    .unwrap();
    assert_eq!(indices, [(16, 2), (1, 3)]);
    let mut input = [ZERO; 4];
    viewport.broadcast(&mut input, 16);
    layer.broadcast(&mut input, 2);
    for pixel in ps.run_quad(&input, &ZERO, |_, _| unreachable!()) {
        assert_eq!(pixel[0], [1., 0.125, 0., 1.]);
    }

    let gs = Program::parse_for_level(VP_TRIANGLE, 2, 0xa000).unwrap();
    let ps = Program::parse_for_level(VP_COLOR, 0, 0xa000).unwrap();
    assert!(ps.inputs.links(&gs.outputs, true));
    assert!(gs.outputs.layer.is_none());
    assert_eq!(
        gs.outputs.viewport,
        Some(program::Channel { reg: 1, lane: 0 })
    );
}

#[test]
fn reject_overlapping_or_incomplete_primitive_indices() {
    let signature = [5, 1, 2, 0xd02];
    let decl = [0x04000067, 0x102022, 2, 5];
    for bad in [
        change_word(VP_STRIP, &signature, 3, 0xe01),
        change_word(VP_STRIP, &signature, 3, 0xc03),
        change_word(VP_STRIP, &decl, 1, 0x102012),
        change_word(VP_STRIP, &decl, 3, 4),
        change_word(VP_STRIP, &[0x102022, 2, 0x20801a], 0, 0x102012),
    ] {
        assert!(Program::parse(&bad, 2).is_none());
    }
    let decl = [0x04000864, 0x101022, 2, 5];
    for bad in [
        change_word(VP_MULTI, &decl, 0, 0x04001064),
        change_word(VP_MULTI, &decl, 1, 0x101012),
        change_word(VP_MULTI, &[0x10101a, 2], 0, 0x10102a),
    ] {
        assert!(Program::parse(&bad, 0).is_none());
    }
}

#[test]
fn reject_invalid_layer_declarations_and_writes() {
    let decl = [0x04000067, 0x102012, 2, 4];
    let write = [0x102012, 2, 0x20801a];
    // Replace the second vertex's layer write with a legal MOV to r0.
    let temp = change_word(LAYER_STRIP, &write, 0, 0x1000f2);
    let missing = change_word(&temp, &[0x1000f2, 2, 0x20801a], 1, 0);
    for bad in [
        change_word(LAYER_STRIP, &decl, 3, 5),
        change_word(LAYER_STRIP, &decl, 1, 0x1020f2),
        change_word(LAYER_STRIP, &write, 0, 0x102022),
        missing,
        change_word(LAYER_STRIP, &[4, 1, 2, 0xe01], 1, 3),
    ] {
        assert!(Program::parse(&bad, 2).is_none());
    }
    let input = [0x04000864, 0x101012, 2, 4];
    for bad in [
        change_word(LAYER_COLOR, &input, 0, 0x04001064),
        change_word(LAYER_COLOR, &input, 1, 0x101032),
        change_word(LAYER_COLOR, &input, 3, 5),
        change_word(LAYER_COLOR, &[0x10100a, 2], 0, 0x10101a),
    ] {
        assert!(Program::parse(&bad, 0).is_none());
    }
}

#[test]
fn compute_builds_interleaved_vertices_and_indices() {
    let p = Compute::parse(BARS).unwrap();
    for phase in 0..8u32 {
        let mut words = [0xabcdef01u32; 306];
        p.dispatch([8, 1], &[&[phase, 0, 0, 0]], [&[]; 4], &mut words[1..305])
            .unwrap();
        assert_eq!([words[0], words[305]], [0xabcdef01; 2]);
        let (vertices, indices) = words[1..305].split_at(256);
        for bar in 0..8usize {
            let b = bar as f32;
            let h = ((bar as u32 ^ phase) + 1) as f32;
            for lane in 0..4 {
                let x = 4. + 7. * b + 5. * (lane % 2) as f32;
                let y = if lane < 2 { 1. - h / 8. } else { 1. };
                let expected = [x / 64., y, 0., 1., 1. - b / 8., h / 8., b / 4., 1.];
                let pos = 32 * bar + 8 * lane;
                assert_eq!(vertices[pos..pos + 8], expected.map(f32::to_bits));
            }
            assert_eq!(
                indices[6 * bar..6 * bar + 6],
                [0, 1, 2, 2, 1, 3].map(|i| 4 * bar as u32 + i)
            );
        }
    }
}

#[test]
fn compute_rejects_signed_abs_and_malformed_multiply_destinations() {
    for bad in [
        change_word(BARS, &[0x8010000a, 0x41], 1, 0x81),
        change_word(BARS, &[0x07000026, 0xd000], 1, 0x100012),
    ] {
        assert!(Compute::parse(&bad).is_err());
    }
}

#[test]
fn return_guards_require_a_rectangle_and_no_later_barrier() {
    let code = include_bytes!(env!("DEADOS_CLIP_ROWS"));
    // Replace the union of exclusions with an intersection, or reverse
    // the branch sense. Both remain legal but no longer bound a rectangle
    // starting at the origin.
    for blob in [
        change_word(code, &[0x0700003c], 0, 0x07000001),
        change_word(code, &[0x0304001f], 0, 0x0300001f),
    ] {
        let p = Compute::parse(&blob).unwrap();
        assert!(p.dense_stream([3, 4], &[&[21, 1, 9, 0]]).is_none());
        let mut output = [52; 512];
        assert!(
            p.map_words(
                [3, 4],
                &[&[21, 13, 9, 0]],
                [&[5; 512]],
                &mut output,
                |_, _, _, _, _| panic!("irregular guard submitted")
            )
            .is_none()
        );
        assert_eq!(output, [52; 512]);
    }
    // Insert a group synchronization after the conditional return.
    let mut blob = code.to_vec();
    let section = blob.windows(4).position(|w| w == b"SHEX").unwrap();
    let at = blob
        .windows(8)
        .position(|w| w == [0x3e, 0, 0, 1, 0x15, 0, 0, 1])
        .unwrap()
        + 8;
    for (i, delta) in [(24, 4), (section + 4, 4), (section + 12, 1)] {
        let n = u32::from_le_bytes(blob[i..i + 4].try_into().unwrap());
        blob[i..i + 4].copy_from_slice(&(n + delta).to_le_bytes());
    }
    blob.splice(at..at, 0x010018beu32.to_le_bytes());
    assert!(Compute::parse(&blob).is_err());
}

#[test]
fn word_tiles_match_interpreter_and_discard_failed_prefixes() {
    let cb = [0xfffffff1, 37, 0, 0];
    let input: [u32; 514] = core::array::from_fn(|i| (i as u32).wrapping_mul(0xfacebeef));
    let sources = [&input[..], &[], &[], &[]];
    for code in [
        CS,
        COMPUTE40,
        include_bytes!(env!("DEADOS_BITS")).as_slice(),
    ] {
        let p = Compute::parse(code).unwrap();
        let mut expected = [77; 525];
        p.dispatch([65, 1], &[&cb], sources, &mut expected).unwrap();
        let mut output = [77; 525];
        let mut calls = 0;
        p.map_words(
            [65, 1],
            &[&cb],
            sources,
            &mut output,
            |base, ops, values, second, result| {
                assert!(second.is_none());
                assert_eq!(base, calls * 256);
                calls += 1;
                for (i, &word) in values.iter().enumerate() {
                    let mut value = word;
                    for &[op, rhs] in ops {
                        value = match op {
                            0 => break,
                            82 => value.wrapping_mul(rhs),
                            30 => value.wrapping_add(rhs),
                            343 => value ^ (base + i as u32),
                            1 => value & rhs,
                            60 => value | rhs,
                            41 => value.wrapping_shl(rhs),
                            85 => value.wrapping_shr(rhs),
                            286 => value.wrapping_add(base + i as u32),
                            _ => panic!("op {op}"),
                        };
                    }
                    result[i] = value;
                }
                Some(())
            },
        )
        .unwrap();
        assert_eq!(calls, 3);
        assert_eq!(expected, output);
        let saved = output;
        assert!(
            p.map_words(
                [65, 1],
                &[&cb],
                sources,
                &mut output,
                |base, _, _, _, result| {
                    result.fill(42);
                    (base < 256).then_some(())
                }
            )
            .is_none()
        );
        assert_eq!(output, saved);
        for groups in [[0, 1], [65536, 1], [8, 2]] {
            assert!(
                p.map_words(
                    groups,
                    &[&cb],
                    sources,
                    &mut output,
                    |_, _, _, _, _| panic!("invalid shape")
                )
                .is_none()
            );
        }
    }
    for code in [VECTORS, EXCHANGE, INTEGER, PROJECT] {
        let p = Compute::parse(code).unwrap();
        assert!(
            p.map_words(
                [1, 1],
                &[&cb],
                sources,
                &mut [0; 16],
                |_, _, _, _, _| panic!("unsupported")
            )
            .is_none()
        );
    }
}

#[test]
fn float_dispatch_keeps_output_atomic_on_special_values_and_failed_tiles() {
    for blob in [
        include_bytes!(env!("DEADOS_FLOATS")).as_slice(),
        include_bytes!(env!("DEADOS_FLOATS40")),
    ] {
        let p = Compute::parse(blob).unwrap();
        let cb = [1f32, 2., 3., 4.].map(f32::to_bits);
        let b = [0.5f32.to_bits(); 1088];
        for last in [
            1,
            f32::NAN.to_bits(),
            f32::INFINITY.to_bits(),
            1f32.to_bits(),
        ] {
            let mut a = [1f32.to_bits(); 1088];
            a[1087] = last;
            let mut data = [0xabad1dea; 1088];
            let mut count = 0;
            let result = p.map_words(
                [17, 1],
                &[&cb],
                [&a[..], &b[..]],
                &mut data,
                |_, ops, _, right, out| {
                    assert_eq!(ops[0], [696, 0]);
                    assert!(right.is_some());
                    out.fill(0);
                    count += 1;
                    (count < 8).then_some(())
                },
            );
            assert!(result.is_none());
            assert_eq!(count, if last == 1f32.to_bits() { 8 } else { 7 });
            assert_eq!(data, [0xabad1dea; 1088]);
        }
    }
}

#[test]
fn pair_columns_use_the_correct_views_and_reject_a_partial_dispatch() {
    let p = Compute::parse(include_bytes!(env!("DEADOS_PAIR"))).unwrap();
    let a: [u32; 1060] = core::array::from_fn(|i| (i as u32 + 1).wrapping_mul(0xfdce1175));
    let b: [u32; 1024] = core::array::from_fn(|i| (i as u32 + 9).wrapping_mul(0xa0707b01));
    let cb = [15, 89, 101, 0x80000000];
    let inputs = [&a[..], &b[..], &[], &[]];
    let mut expected = [0xbadbeef; 1076];
    let mut actual = expected;
    p.dispatch([17, 1], &[&cb], inputs, &mut expected).unwrap();
    let mut calls = 0;
    p.map_words(
        [17, 1],
        &[&cb],
        inputs,
        &mut actual,
        |base, ops, left, right, result| {
            let right = right.unwrap();
            calls += 1;
            for i in 0..256 {
                let mut value = left[i];
                for &[op, rhs] in ops {
                    value = match op {
                        0 => break,
                        594 => value.wrapping_mul(right[i]),
                        30 => value.wrapping_add(rhs),
                        343 => value ^ (base + i as u32),
                        _ => panic!("op {op}"),
                    };
                }
                result[i] = value;
            }
            Some(())
        },
    )
    .unwrap();
    assert_eq!(calls, 8);
    assert_eq!(actual, expected);
    calls = 0;
    assert!(
        p.map_words(
            [17, 1],
            &[&cb],
            inputs,
            &mut actual,
            |_, _, _, _, result| {
                calls += 1;
                result.fill(0x55555555);
                (calls < 8).then_some(())
            }
        )
        .is_none()
    );
    assert_eq!(calls, 8);
    assert_eq!(actual, expected);
}

#[test]
fn compute_threads_ranges_and_wrapping() {
    let p = Compute::parse(CS).unwrap();
    let mut cb = [0; 16];
    cb[0] = u32::MAX;
    cb[1] = 4;
    let mut result = [99; 10];
    p.dispatch([1, 1], &[&cb], [&[5, 3], &[], &[], &[]], &mut result)
        .unwrap();
    assert_eq!(result, [u32::MAX, 0, 6, 7, 0, 1, 2, 3, 99, 99]);
    p.dispatch([2, 1], &[&cb], [&[], &[], &[], &[]], &mut result)
        .unwrap();
    assert_eq!(result[9], 13);
    let saved = result;
    assert!(
        p.dispatch([65536, 1], &[&cb], [&[], &[], &[], &[]], &mut result)
            .is_none()
    );
    assert_eq!(result, saved);
}

#[test]
fn sm5_one_dimensional_instructions_match_their_declarations() {
    let code = include_bytes!(env!("DEADOS_STRIP_PS"));
    let ps = Program::parse_for_level(code, 0, 0xb000).unwrap();
    assert!(ps.accepts_texture(3, TextureKind::Line, 1));
    assert!(ps.accepts_texture(4, TextureKind::Flat, 1));
    let vertices = [0.125, 0.75, -0.25].map(|s| {
        let mut v = ZERO;
        v[1] = [s, s * 8192., 0., 1.];
        v
    });
    let read = ps.texture_draw(&vertices, &ZERO).unwrap();
    let other = read.second.unwrap();
    assert_eq!((read.slot, other.slot), (3, 4));
    assert_eq!(read.coords, vertices.map(|v| [v[1][0], 0.5]));
    assert_eq!(other.coords, vertices.map(|v| [v[1][0], v[1][1]]));
    let info = include_bytes!(env!("DEADOS_STRIP_VS"));
    let vs = Program::parse_for_level(info, 1, 0xb000).unwrap();
    assert!(vs.accepts_texture(3, TextureKind::Line, 1));

    // The sample, load and dimension queries repeat the texture kind.
    let line = 0x80000082;
    let flat = 0x800000c2;
    for (shader, stage, from, to) in [
        (code.as_slice(), 0, line, flat),
        (code.as_slice(), 0, flat, line),
        (info.as_slice(), 1, line, flat),
    ] {
        let bad = change_word(shader, &[from, 0x00155543], 0, to);
        assert!(Program::parse_for_level(&bad, stage, 0xb000).is_none());
    }
}

#[test]
fn direct_line_reads_ignore_the_other_coordinates() {
    let code = include_bytes!(env!("DEADOS_LINE_DIRECT"));
    let ps = Program::parse_for_level(code, 0, 0xa000).unwrap();
    let coords = [0.125, 0.75, -0.25];
    let vertices = coords.map(|s| {
        let mut v = ZERO;
        v[1] = [s * 8192., s, 0., 1.];
        v
    });
    let read = ps.texture_draw(&vertices, &ZERO).unwrap();
    assert_eq!((read.slot, read.sampler), (2, 0));
    assert_eq!(read.coords, coords.map(|s| [s, 0.5]));
    assert!(read.tint.is_none() && read.second.is_none());
}

#[test]
fn line_coordinates_and_array_derivatives() {
    let level = include_bytes!(env!("DEADOS_LINE_LEVEL"));
    let fetch = include_bytes!(env!("DEADOS_LINE_FETCH"));
    let auto = include_bytes!(env!("DEADOS_LINE_AUTO"));
    let vs = Program::parse_for_level(RGB_UV, 1, 0xa000).unwrap();
    let quad = [0, 1, 2, 3].map(|id| vs.run(&vs.vertex_inputs(id, 0), &ZERO));
    for (i, code) in [level.as_slice(), fetch.as_slice(), auto.as_slice()]
        .into_iter()
        .enumerate()
    {
        let ps = Program::parse_for_level(code, 0, 0xa000).unwrap();
        assert_eq!(ps.accepts_texture(2, TextureKind::Line, 1), i == 0);
        assert_eq!(ps.accepts_texture(2, TextureKind::LineArray, 1), i != 0);
        assert!(!ps.accepts_texture(2, TextureKind::Array, 1));
        assert!(!ps.accepts_texture(2, TextureKind::Flat, 1));
        assert_eq!(ps.sample_inputs(&[ZERO; 3]).count(), 0);
        let result = ps.run_quad(&quad, &ZERO, |slot, query| {
            assert_eq!(slot, 2);
            match (i, query) {
                (
                    0,
                    TextureRead::Sample {
                        uv: [_, 0.5],
                        slice: 0.,
                        lod: Lod::Explicit(0.),
                        ..
                    },
                ) => {}
                (1, TextureRead::Load([_, 0, 1, 0])) => {}
                (
                    2,
                    TextureRead::Sample {
                        uv: [_, 0.5],
                        lod:
                            Lod::Gradients {
                                dx: [1., 0., 0.],
                                dy: [0., 0., 0.],
                                ..
                            },
                        ..
                    },
                ) => {}
                _ => panic!("unexpected 1D read"),
            }
            [1.; 4]
        });
        assert_eq!(result[0][0], [1.; 4]);
    }
}

#[test]
fn compute_line_array_load_and_sample() {
    let cs = Compute::parse(include_bytes!(env!("DEADOS_LINE_CS"))).unwrap();
    assert_eq!(cs.textures[2], Some(TextureKind::LineArray));
    let mut result = [0; 12];
    cs.dispatch_images(
        [1, 1],
        &[],
        [&[]; program::INPUTS],
        &mut result,
        |slot, query| {
            assert_eq!(slot, 2);
            match query {
                TextureRead::Dimensions(1) => [4., 3., 0., 4.],
                TextureRead::Load([1, 0, 2, 1]) => [1.; 4],
                TextureRead::Sample {
                    uv: [0.375, 0.5],
                    slice: 1.,
                    lod:
                        Lod::Gradients {
                            dx: [0.25, 0., 0.],
                            dy: [0., 0., 0.],
                            ..
                        },
                    ..
                } => [0.; 4],
                _ => panic!("unexpected compute 1D read"),
            }
        },
    )
    .unwrap();
    assert_eq!(result, [4, 3, 4, 0, 255, 255, 255, 255, 0, 0, 0, 0]);
}

#[test]
fn volume_addresses_offsets_and_w_gradients() {
    let load = include_bytes!(env!("DEADOS_VOLUME_LOAD"));
    let grad = include_bytes!(env!("DEADOS_VOLUME_GRAD"));
    let auto = include_bytes!(env!("DEADOS_VOLUME_AUTO"));
    let vs = Program::parse_for_level(RGB_UV, 1, 0xa000).unwrap();
    let quad = [0, 1, 2, 3].map(|id| vs.run(&vs.vertex_inputs(id, 0), &ZERO));
    for (i, code) in [load.as_slice(), grad.as_slice(), auto.as_slice()]
        .into_iter()
        .enumerate()
    {
        let ps = Program::parse_for_level(code, 0, 0xa000).unwrap();
        assert!(ps.accepts_texture(2, TextureKind::Volume, 1));
        assert!(!ps.accepts_texture(2, TextureKind::Array, 1));
        assert!(!ps.accepts_texture(2, TextureKind::Flat, 1));
        assert_eq!(ps.sample_inputs(&[ZERO; 3]).count(), 0);
        let result = ps.run_quad(&quad, &ZERO, |slot, query| {
            assert_eq!(slot, 2);
            match (i, query) {
                (0, TextureRead::Load([_, 0, 2, 0])) => {}
                (
                    1,
                    TextureRead::Sample {
                        slice: 0.125,
                        offset: [0, 0, 1],
                        lod:
                            Lod::Gradients {
                                dx: [0., 0., 0.25],
                                dy: [0., 0., 0.],
                                ..
                            },
                        ..
                    },
                ) => {}
                (
                    2,
                    TextureRead::Sample {
                        lod:
                            Lod::Gradients {
                                dx: [0., 0., 1.],
                                dy: [0., 0., 0.],
                                ..
                            },
                        ..
                    },
                ) => {}
                _ => panic!("unexpected volume read"),
            }
            [1.; 4]
        });
        assert_eq!(result[0][0], [1.; 4]);
    }
    // Changing only the declaration cannot turn a W offset into an array index.
    for blob in [load.as_slice(), grad.as_slice()] {
        let array = change_word(blob, &[0x04002858, 0x107000, 2], 0, 0x04004058);
        assert!(Program::parse(&array, 0).is_none());
    }
}

#[test]
fn compute_volume_load_and_sample() {
    let cs = Compute::parse(include_bytes!(env!("DEADOS_VOLUME_CS"))).unwrap();
    assert_eq!(cs.textures[2], Some(TextureKind::Volume));
    let mut result = [0; 12];
    cs.dispatch_images(
        [1, 1],
        &[],
        [&[]; program::INPUTS],
        &mut result,
        |slot, query| {
            assert_eq!(slot, 2);
            match query {
                TextureRead::Dimensions(1) => [2., 1., 4., 4.],
                TextureRead::Load([1, 0, 2, 1]) => [1.; 4],
                TextureRead::Sample {
                    slice: 0.375,
                    lod:
                        Lod::Gradients {
                            dx: [0., 0., 0.25], ..
                        },
                    ..
                } => [0.; 4],
                _ => panic!("unexpected volume read"),
            }
        },
    )
    .unwrap();
    assert_eq!(result, [2, 1, 4, 4, 255, 255, 255, 255, 0, 0, 0, 0]);
}

#[test]
fn cube_graphics_declarations_and_direction_gradients() {
    use TextureKind::*;
    let vs = Program::parse_for_level(RGB_UV, 1, 0xa000).unwrap();
    let quad = [0, 1, 2, 3].map(|id| vs.run(&vs.vertex_inputs(id, 0), &ZERO));
    for (index, code) in [
        include_bytes!(env!("DEADOS_CUBE_LEVEL")).as_slice(),
        include_bytes!(env!("DEADOS_CUBE_GRAD")).as_slice(),
        include_bytes!(env!("DEADOS_CUBE_AUTO")).as_slice(),
    ]
    .into_iter()
    .enumerate()
    {
        let ps = Program::parse_for_level(code, 0, 0xa000).unwrap();
        assert!(ps.inputs.links(&vs.outputs, false));
        assert!(ps.accepts_texture(2, Cube, 1));
        assert!(!ps.accepts_texture(2, Array, 1));
        assert!(!ps.accepts_texture(2, Flat, 1));
        assert!(!ps.accepts_texture(2, Cube, 4));
        if index == 0 {
            continue;
        }
        let calls = core::cell::Cell::new(0);
        ps.run_quad(&quad, &ZERO, |slot, read| {
            let TextureRead::Sample {
                face,
                uv,
                lod: Lod::Gradients { dx, dy, bias },
                ..
            } = read
            else {
                panic!()
            };
            assert_eq!((slot, bias), (2, 0.));
            if index == 1 {
                assert_eq!(
                    (face, uv, dx, dy),
                    (0, [0.75, 0.25], [0.5, 0., 0.], [0., 0.5, 0.])
                );
            } else {
                // All four corners tie on Z. Each lane projects the same
                // differences onto its own face before selecting a mip.
                assert_eq!(face, if calls.get() % 2 == 0 { 4 } else { 5 });
                assert_eq!(dy, [0., 1., 0.]);
                assert_eq!(dx[0], 1.);
            }
            calls.set(calls.get() + 1);
            [1.; 4]
        });
        assert_eq!(calls.get(), 4);
    }
}

#[test]
fn cube_array_ranges_count_complete_cubes_from_any_face() {
    for total in [6, 11, 12, 17, 18, 510, 512] {
        for first in 0..=total {
            let available = (total - first) / 6;
            let range = |count| subresource::cube_faces([first, count], total);
            assert_eq!(
                range(u32::MAX),
                (available > 0).then_some([first, available * 6])
            );
            for count in [0, 1, 2, available, available + 1, u32::MAX - 1] {
                let expected = (1..=available).contains(&count).then(|| [first, count * 6]);
                assert_eq!(range(count), expected);
            }
        }
        assert_eq!(subresource::cube_faces([u32::MAX, 1], total), None);
    }
}

#[test]
fn cube_array_filters_never_cross_into_another_cube() {
    for cube in [0, 1, 2, 84] {
        for side in 0..6 {
            for u in [0., 0.125, 0.5, 0.875, 1.] {
                for v in [0., 0.125, 0.5, 0.875, 1.] {
                    for size in [1, 4, 7] {
                        let sample = |group| {
                            program::cube::filter(
                                group * 6 + side,
                                size,
                                [u, v],
                                true,
                                |slice, at| {
                                    assert_eq!(slice / 6, group);
                                    assert!(at < (size * size) as usize);
                                    [(slice % 6) as f32, at as f32, 0., 1.]
                                },
                            )
                        };
                        assert_eq!(sample(cube), sample(0));
                    }
                }
            }
        }
    }
}

#[test]
fn cube_array_shader_uses_w_but_only_differentiates_xyz() {
    let auto = include_bytes!(env!("DEADOS_CUBE_ARRAY_AUTO"));
    for code in [
        auto.as_slice(),
        include_bytes!(env!("DEADOS_CUBE_ARRAY_LEVEL")).as_slice(),
        include_bytes!(env!("DEADOS_CUBE_ARRAY_GRAD")).as_slice(),
    ] {
        assert!(Program::parse_for_level(code, 0, 0xa000).is_none());
        let ps = Program::parse_for_level(code, 0, 0xa100).unwrap();
        assert!(ps.accepts_texture(2, TextureKind::CubeArray, 1));
        for other in [TextureKind::Cube, TextureKind::Array, TextureKind::Flat] {
            assert!(!ps.accepts_texture(2, other, 1));
        }
    }
    // Redirect the array-index write to X, leaving W undefined.
    let bad = change_word(auto, &[0x09000032, 0x100082, 0], 1, 0x100012);
    assert!(Program::parse(&bad, 0).is_none());
    let single = change_word(&bad, &[0x04005058, 0x107000, 2], 0, 0x04003058);
    assert!(Program::parse(&single, 0).is_some());
    let old = change_word(
        include_bytes!(env!("DEADOS_CUBE_GRAD")),
        &[0x04003058, 0x107000, 2],
        0,
        0x04005058,
    );
    assert!(Program::parse(&old, 0).is_none());

    let ps = Program::parse(auto, 0).unwrap();
    let input = [0, 1, 2, 3].map(|i| {
        let mut r = ZERO;
        let x = (i % 2) as f32 + 0.5;
        let y = (i / 2) as f32 + 0.5;
        r[0] = [x, y, 0., 1.];
        r[1] = [x * 0.5, y * 0.5, 0., 1.];
        r
    });
    let out = ps.run_quad(&input, &ZERO, |_, op| {
        let TextureRead::Sample {
            face,
            slice,
            uv,
            lod: Lod::Gradients { dx, dy, .. },
            ..
        } = op
        else {
            panic!()
        };
        assert_eq!((face, dx, dy), (0, [0.25, 0., 0.], [0., 0.25, 0.]));
        [slice, uv[0], uv[1], 1.]
    });
    for (i, pixel) in out.iter().enumerate() {
        let (x, y) = ((i % 2) as f32, (i / 2) as f32);
        assert_eq!(pixel[0], [2. * x, 0.375 + 0.25 * x, 0.375 + 0.25 * y, 1.]);
    }
}

#[test]
fn cube_array_compute_shader_keeps_face_and_cube_separate() {
    let blob = include_bytes!(env!("DEADOS_CUBE_ARRAY_READ"));
    assert!(Compute::parse_for_level(blob, 0xa000).is_err());
    let old = change_word(
        include_bytes!(env!("DEADOS_CUBE_READ")),
        &[0x04003058, 0x107000, 2],
        0,
        0x04005058,
    );
    assert!(Compute::parse(&old).is_err());
    let cs = Compute::parse(blob).unwrap();
    assert_eq!(cs.textures[2], Some(TextureKind::CubeArray));
    let mut result = [0; 12];
    cs.dispatch_images(
        [1, 1],
        &[],
        [&[]; program::INPUTS],
        &mut result,
        |slot, op| {
            assert_eq!(slot, 2);
            match op {
                TextureRead::Dimensions(1) => [2., 2., 2., 3.],
                TextureRead::Sample {
                    face: 5,
                    slice: 0.,
                    lod: Lod::Explicit(1.),
                    ..
                } => [1.; 4],
                TextureRead::Sample {
                    face: 0,
                    slice: 1.,
                    lod: Lod::Gradients { dx, dy, .. },
                    ..
                } => {
                    assert_eq!((dx, dy), ([0.5, 0., 0.], [0., 0.5, 0.]));
                    [0., 1., 0., 1.]
                }
                _ => panic!(),
            }
        },
    )
    .unwrap();
    assert_eq!(result, [2, 2, 2, 3, 255, 255, 255, 255, 0, 255, 0, 255]);
}

#[test]
fn cube_rejects_loads_offsets_and_missing_z() {
    // Keep the instruction stream and change just the resource dimension.
    let cube = 0x04003058;
    for bad in [
        change_word(RGB_READ, &[0x04001858, 0x107000, 0], 0, cube),
        change_word(OFFSETSAMPLE, &[0x04001858, 0x107000, 127], 0, cube),
        change_word(OFFSETGRAD, &[0x04001858, 0x107000, 127], 0, cube),
    ] {
        assert!(Program::parse(&bad, 0).is_none());
    }
    let valid = change_word(ARRAY_UV, &[0x04004058, 0x107000, 13], 0, cube);
    assert!(Program::parse(&valid, 0).is_some());
    let missing = change_word(&valid, &[0x0b000032, 0x100042], 1, 0x100012);
    assert!(Program::parse(&missing, 0).is_none());

    let images = include_bytes!(env!("DEADOS_IMAGES40"));
    let load = change_word(images, &[0x04004058, 0x107000, 127], 0, cube);
    assert!(Compute::parse(&load).is_err());
}

#[test]
fn cube_compute_dimensions_and_gradients() {
    let cs = Compute::parse(include_bytes!(env!("DEADOS_CUBE_READ"))).unwrap();
    assert_eq!(cs.textures[2], Some(TextureKind::Cube));
    let mut result = [0; 12];
    cs.dispatch_images(
        [1, 1],
        &[],
        [&[]; program::INPUTS],
        &mut result,
        |slot, op| {
            assert_eq!(slot, 2);
            match op {
                TextureRead::Dimensions(1) => [2., 2., 0., 3.],
                TextureRead::Sample {
                    uv,
                    face,
                    lod: Lod::Explicit(level),
                    ..
                } => {
                    assert_eq!((uv, face, level), ([0.75, 0.75], 5, 1.));
                    [1.; 4]
                }
                TextureRead::Sample {
                    uv,
                    face,
                    lod: Lod::Gradients { dx, dy, .. },
                    ..
                } => {
                    assert_eq!(
                        (face, uv, dx, dy),
                        (0, [0.75, 0.25], [0.5, 0., 0.], [0., 0.5, 0.])
                    );
                    [0., 1., 0., 1.]
                }
                _ => panic!(),
            }
        },
    )
    .unwrap();
    assert_eq!(result, [2, 2, 3, 0, 255, 255, 255, 255, 0, 255, 0, 255]);
}

#[test]
fn compute_texture_instructions() {
    for blob in [
        include_bytes!(env!("DEADOS_IMAGES40")).as_slice(),
        include_bytes!(env!("DEADOS_IMAGES")).as_slice(),
    ] {
        let cs = Compute::parse(blob).unwrap();
        assert_eq!(cs.textures[0], Some(TextureKind::Flat));
        assert_eq!(cs.textures[127], Some(TextureKind::Array));
        assert!(cs.textures[1..127].iter().all(Option::is_none));
        let mut data = [u32::MAX; 4 * 2560];
        let mut calls = [0; 5];
        cs.dispatch_images(
            [4, 2],
            &[],
            [&[]; program::INPUTS],
            &mut data,
            |slot, op| match (slot, op) {
                (0, TextureRead::Load([x, y, 0, 0])) => {
                    calls[0] += 1;
                    assert!(x == u32::MAX || x < 31);
                    [x.wrapping_add(1) as f32 / 255., y as f32 / 255., 0., 1.]
                }
                (127, TextureRead::Dimensions(mip)) => {
                    calls[1] += 1;
                    [8., 4., 3., mip as f32]
                }
                (127, TextureRead::Load([x, y, z, m])) => {
                    calls[2] += 1;
                    [x, y, z, m].map(|i| i as f32 / 255.)
                }
                (
                    127,
                    TextureRead::Sample {
                        face: 0,
                        reference: None,
                        sampler: 15,
                        uv,
                        slice,
                        lod: Lod::Explicit(0.),
                        offset: [1, 0, 0],
                    },
                ) => {
                    calls[3] += 1;
                    [uv[0] * 8. / 255., uv[1] * 4. / 255., slice / 255., 1.]
                }
                (
                    127,
                    TextureRead::Sample {
                        face: 0,
                        reference: None,
                        sampler: 15,
                        uv,
                        slice,
                        lod: Lod::Gradients { dx, dy, bias },
                        offset: [1, 0, 0],
                    },
                ) => {
                    calls[4] += 1;
                    assert_eq!((dx, dy, bias), ([0.25, 0., 0.], [0., 0.5, 0.], 0.));
                    [uv[0] * 4. / 255., uv[1] * 2. / 255., slice / 255., 1.]
                }
                _ => panic!("unexpected texture operation"),
            },
        )
        .unwrap();
        assert_eq!(calls, [512; 5]);
        for i in 0..512 {
            let (x, y) = ((i % 32) as u32, (i / 32) as u32);
            for (part, expect) in [
                [0, y, x, 255],
                [8, 4, 3, y / 4],
                [x % 8, y % 4, x / 8, y / 4],
                [x % 8, y % 4, x / 8, 255],
                [x % 4, y % 2, x / 8, 255],
            ]
            .into_iter()
            .enumerate()
            {
                let start = (part * 512 + i) * 4;
                assert_eq!(data[start..start + 4], expect);
            }
        }
        assert!(
            cs.map_words([1, 1], &[], [&[]; 4], &mut data, |_, _, _, _, _| panic!(
                "buffer dispatch"
            ))
            .is_none()
        );
    }
}

#[test]
fn compute_texture_validation() {
    let blob = include_bytes!(env!("DEADOS_IMAGES"));
    for bad in [
        change_word(blob, &[0x106000, 15], 1, 16),
        change_word(blob, &[0x107000, 127, 0x5555], 1, 0),
        change_word(blob, &[0x107000, 127, 0x5555], 1, 128),
        change_word(blob, &[0x107000, 0, 0x5555], 2, 0x4444),
        change_word(blob, &[0x8800002d, 0x1e01], 1, 0x20001),
        change_word(blob, &[0x8c000048, 0x201], 1, 0x80000201),
        change_word(blob, &[0x107e46, 127, 0x106000, 15], 3, 1),
        change_word(blob, &[0x107e46, 127, 0x106000, 15], 1, 3),
        change_word(blob, &[0x700103d], 0, 0x700183d),
    ] {
        assert!(Compute::parse(&bad).is_err());
    }
}

#[test]
fn compute_validation() {
    assert!(Compute::parse(GS).is_err());
    assert!(Program::parse(CS, 2).is_none());
    for bad in [
        change_word(CS, &[0x0400009b, 8], 1, 769),
        change_word(CS, &[0x107000, 0, 4], 2, 6),
        change_word(CS, &[0x11e012, 0], 1, 1),
        change_word(CS, &[0x2000a, 0x4001, 0], 2, 4),
        change_word(CS, &[0x10000a, 0], 1, 1),
    ] {
        assert!(Compute::parse(&bad).is_err());
    }
    for i in 0..CS.len() {
        assert!(Compute::parse(&CS[..i]).is_err());
        let mut bytes = CS.to_vec();
        bytes[i] ^= 0xff;
        if let Ok(p) = Compute::parse(&bytes) {
            let _ = p.dispatch([1, 1], &[&[0; 16]], [&[1; 8], &[], &[], &[]], &mut [0; 8]);
        }
    }
}

#[test]
fn raw_exchange_groups_and_bounds() {
    let p = Compute::parse(EXCHANGE).unwrap();
    assert_eq!(p.inputs[0], Some(0));
    assert_eq!(p.output, Some(0));
    let mut cb = [0; 16];
    cb[0] = 19;
    let input: Vec<_> = (0..144u32).map(|v| v.wrapping_mul(0xfacedead)).collect();
    for distance in [0u32, 1, 7, 9, 31, u32::MAX] {
        cb[1] = distance;
        let mut out = [u32::MAX; 146];
        let mut expected = out;
        for base in [0usize, 8, 4 * 19, 4 * 19 + 8] {
            let at = |i: usize| base + i / 8 * 19 + i % 8;
            let source =
                core::array::from_fn::<_, 32, _>(|i| input.get(at(i)).copied().unwrap_or(0));
            let mut permutation = source;
            permutation.rotate_left((distance & 31) as usize);
            for (lane, &word) in permutation.iter().enumerate() {
                if let Some(dst) = expected.get_mut(at(lane)) {
                    *dst = word.wrapping_add(permutation[31 - lane] ^ at(31 - lane) as u32);
                }
            }
        }
        p.dispatch([2, 2], &[&cb], [&input, &[], &[], &[]], &mut out)
            .unwrap();
        assert_eq!(expected, out);
        p.dispatch([0, 2], &[&cb], [&[], &[], &[], &[]], &mut out)
            .unwrap();
        assert!(
            p.dispatch([65535, 65535], &[&cb], [&[], &[], &[], &[]], &mut out)
                .is_none()
        );
        assert_eq!(expected, out);
    }
}

#[test]
fn sm5_raw_dispatch_uses_the_same_word_operations_as_the_interpreter() {
    let code = include_bytes!(env!("DEADOS_RAW_CS50"));
    assert!(Compute::parse(code).is_err());
    let p = Compute::parse_for_level(code, 0xb000).unwrap();
    assert_eq!(p.inputs[2], Some(0));
    assert_eq!(p.output, Some(0));
    let input: [u32; 300] = core::array::from_fn(|i| (i as u32).wrapping_sub(75));
    let cb = [&[][..], &[71, 0xaaff3344][..]];
    let views = [&[][..], &[], &input];
    let mut output = [0x11223344; 321];
    p.dispatch([5, 1], &cb, views, &mut output).unwrap();
    for i in 0..320 {
        assert_eq!(
            output[i],
            input.get(i).copied().unwrap_or(0).wrapping_add(71) ^ 0xaaff3344
        );
    }
    assert_eq!(output[320], 0x11223344);
    let mut mapped = [0x11223344; 321];
    for reject_tail in [true, false] {
        let mut calls = 0;
        let result = p.map_words(
            [5, 1],
            &cb,
            views,
            &mut mapped,
            |base, ops, values, second, result| {
                assert_eq!(base, calls * 256);
                calls += 1;
                assert!(second.is_none());
                assert_eq!(&ops[..3], &[[30, 71], [87, 0xaaff3344], [0, 0]]);
                if reject_tail && base == 256 {
                    return None;
                }
                for (dst, v) in result.iter_mut().zip(values) {
                    *dst = v.wrapping_add(ops[0][1]) ^ ops[1][1];
                }
                Some(())
            },
        );
        assert_eq!(result.is_none(), reject_tail);
        assert_eq!(calls, 2);
        assert_eq!(
            mapped,
            if reject_tail {
                [0x11223344; 321]
            } else {
                output
            }
        );
    }
}

#[test]
fn sm5_precise_dispatch_rounds_before_adding_and_rejects_bad_masks() {
    let code = include_bytes!(env!("DEADOS_FLOAT_CS50"));
    let p = Compute::parse_for_level(code, 0xb000).unwrap();
    // FXC writes x for the address, then y for the loaded value,
    // product and sum. Reject masks that name an unwritten component.
    for (token, dest) in [
        (0x0608_0029, 0x100012),
        (0x8910_00a5, 0x8000_02c2),
        (0x0810_0038, 0x100022),
        (0x0810_0000, 0x100022),
        (0x0700_00a6, 0x11e012),
    ] {
        let invalid = change_word(code, &[token, dest], 0, token | (4 << 19));
        assert!(Compute::parse_for_level(&invalid, 0xb000).is_err());
    }
    let cb = [&[][..], &[0x3f7f_fffe, 0xbf80_0000][..]];
    let input = [0x3f80_0001; 319];
    let views = [&[][..], &[], &input];
    let mut output = [0x1122_3344; 321];
    p.dispatch([5, 1], &cb, views, &mut output).unwrap();
    assert_eq!(output[..319], [0; 319]);
    assert_eq!(output[319..], [0xc000_0000, 0x1122_3344]);
    let mut pending = [99; 321];
    let mut calls = 0;
    let result = p.map_words(
        [5, 1],
        &cb,
        views,
        &mut pending,
        |base, ops, values, second, result| {
            assert_eq!(base, calls * 256);
            calls += 1;
            assert_eq!(
                &ops[..4],
                &[[184, cb[1][0]], [128, cb[1][1]], [184, 0x4000_0000], [0, 0]]
            );
            assert!(second.is_none());
            assert_eq!(values[0], input[0]);
            result.fill(0);
            (base == 0).then_some(())
        },
    );
    assert_eq!(calls, 2);
    assert!(result.is_none());
    assert_eq!(pending, [99; 321]);
}

fn apply_exchange(
    ops: &[[u32; 2]; 8],
    values: &[u32; 256],
    second: Option<&[u32; 256]>,
    result: &mut [u32; 256],
) {
    assert!(second.is_none());
    assert_eq!(ops[1], [0, 0]);
    for (v, &source) in result.iter_mut().zip(values) {
        *v = match ops[0] {
            [87, k] => source ^ k,
            [30, k] => source.wrapping_add(k),
            _ => panic!(),
        };
    }
}

#[test]
fn sm5_structured_groups_exchange_neighbors_across_three_dimensions() {
    let code = include_bytes!(env!("DEADOS_PAIR_CS50"));
    let p = Compute::parse_for_level(code, 0xb000).unwrap();
    assert_eq!(p.inputs[2], Some(2));
    assert_eq!(p.output, Some(2));
    let group = [0x0400009b, 4, 2, 2];
    for (index, n) in [(1, 0), (1, 1), (2, 1024), (3, 65), (3, u32::MAX)] {
        assert!(Compute::parse_for_level(&change_word(code, &group, index, n), 0xb000).is_err());
    }
    let input: [u32; 246] = core::array::from_fn(|i| i as u32 * 17);
    let cb = [&[][..], &[33, 0x5a5a55aa][..]];
    let views = [&[][..], &[], &input];
    let mut output = [99; 256];
    // A group with two local planes must accelerate even when the
    // dispatch itself has just one group in Z.
    let mut trial = [99; 128];
    let mut calls = 0;
    p.map_words(
        [2, 2],
        &cb,
        views,
        &mut trial,
        |_, ops, values, second, result| {
            apply_exchange(ops, values, second, result);
            calls += 1;
            Some(())
        },
    )
    .expect("two local Z planes");
    assert_eq!(calls, 2);
    let mut inputs = [&[][..]; program::INPUTS];
    inputs[2] = &input;
    assert!(!p.valid_grid([65535; 3]));
    assert!(!p.valid_grid([1, 1, 65536]));
    assert!(p.valid_grid([65535, 65535, 0]));
    p.dispatch_grid(
        [2, 2, 2],
        &cb,
        inputs,
        &mut output[..252],
        |_, _| unreachable!(),
    )
    .unwrap();
    for i in 0..126 {
        let j = 2 * (i ^ 1);
        assert_eq!(
            output[i * 2],
            input.get(j + 1).copied().unwrap_or(0) ^ 0x5a5a55aa
        );
        assert_eq!(output[i * 2 + 1], input.get(j).copied().unwrap_or(0) + 33);
    }
    assert_eq!(&output[252..], &[99; 4]);
    assert_eq!(trial[..], output[..128]);
    let mut device = [99; 256];
    p.map_words(
        [2, 2, 2],
        &cb,
        views,
        &mut device[..252],
        |_, ops, values, second, result| {
            apply_exchange(ops, values, second, result);
            Some(())
        },
    )
    .unwrap();
    assert_eq!(device, output);
    for bad in [
        change_word(code, &[0x80004302, 0x199983], 0, 0x80008302),
        change_word(code, &[0x80004302, 0x199983], 1, 0x155543),
    ] {
        assert!(Compute::parse_for_level(&bad, 0xb000).is_err());
    }
}

#[test]
fn shared_word_tiles_respect_group_boundaries_and_discard_failed_planes() {
    let code = include_bytes!(env!("DEADOS_PAIR_CS50"));
    let exchange = [0x100022, 0, 0x2400a, 0x4001, 1];
    let input: [u32; 640] = core::array::from_fn(|i| (i as u32).wrapping_mul(0x7abcd51));
    let cb = [&[][..], &[33, 0x5a5a55aa][..]];
    let mut views = [&[][..]; program::INPUTS];
    views[2] = &input;
    // Cross both local Z planes and Y rows. Five groups in Z require a
    // short second packet for each component of the structured store.
    for mask in [1, 4, 8, 15, 16] {
        let blob = change_word(code, &exchange, 4, mask);
        let p = Compute::parse_for_level(&blob, 0xb000).unwrap();
        let mut out = [99; 640];
        for groups in [[3, 2, 2], [2, 3, 2], [65535; 3], [0, 2, 2]] {
            // The first two overlap rows or planes at the declared pitch.
            assert!(
                p.map_words(groups, &cb, views, &mut out, |_, _, _, _, _| panic!())
                    .is_none()
            );
        }
        let groups = [2, 2, 5];
        if mask == 16 {
            assert!(
                p.map_words(groups, &cb, views, &mut out, |_, _, _, _, _| panic!())
                    .is_none()
            );
            continue;
        }
        let mut expected = [99; 640];
        p.dispatch_grid(groups, &cb, views, &mut expected, |_, _| unreachable!())
            .unwrap();
        for fail in [true, false] {
            let mut calls = 0;
            let done = p.map_words(
                groups,
                &cb,
                views,
                &mut out,
                |base, ops, values, second, result| {
                    assert_eq!(base, 256 * (calls % 2));
                    calls += 1;
                    apply_exchange(ops, values, second, result);
                    (calls != 4 || !fail).then_some(())
                },
            );
            assert_eq!(calls, 4);
            assert_eq!(done.is_some(), !fail);
            if fail {
                assert_eq!(out, [99; 640]);
            } else {
                assert_eq!(out, expected);
            }
        }
    }
}

#[test]
fn raw_dispatch_needs_disjoint_aligned_stores() {
    let code = include_bytes!(env!("DEADOS_RAWMAP"));
    let input = [17; 80];
    let mut output = [0x12345678; 64];
    let views = [&input[..], &[], &[], &[]];
    let cb = [4, 17, 0, 0];
    // Change the byte bias of Store2, keeping the stride at 16.
    let pattern = [0x0700001e, 0x100012, 0, 0x10000a, 0, 0x4001, 4];
    for bias in [0, 4, 8, 2, 12, 16, 0xfffffffc] {
        let p = Compute::parse(&change_word(code, &pattern, 6, bias)).unwrap();
        let before = output;
        let mut submissions = 0;
        let mapped = p.map_words([1, 1], &[&cb], views, &mut output, |_, _, _, _, _| {
            submissions += 1;
            Some(())
        });
        if matches!(bias, 0 | 4 | 8) {
            assert!(mapped.is_some());
            assert_eq!(submissions, 2);
        } else {
            assert!(mapped.is_none());
            assert_eq!(submissions, 0);
            assert_eq!(output, before);
        }
    }
    // With a four-byte stride adjacent Store2 instructions overlap.
    let bytes = change_word(code, &[0x2000a, 0x4001, 4], 2, 2);
    let p = Compute::parse(&change_word(&bytes, &pattern, 6, 0)).unwrap();
    assert!(
        p.map_words([1, 1], &[&cb], views, &mut output, |_, _, _, _, _| panic!(
            "overlapping writes"
        ))
        .is_none()
    );
}

#[test]
fn raw_exchange_validation() {
    // The program accesses only the first word of each record. Wider
    // strides now preserve that value and leave the other fields unused.
    for stride in [8, 12, 16] {
        let bytes = change_word(EXCHANGE, &[0x11f000, 0, 4, 32], 2, stride);
        let mut cb = [0; 16];
        cb[0] = 8;
        let mut out = [0; 32];
        let input = core::array::from_fn::<_, 32, _>(|i| i as u32);
        Compute::parse(&bytes)
            .unwrap()
            .dispatch([1, 1], &[&cb], [&input, &[], &[], &[]], &mut out)
            .unwrap();
        assert_eq!(out, input);
    }
    for bad in [
        change_word(EXCHANGE, &[0x11f000, 0, 4, 32], 3, 31),
        change_word(EXCHANGE, &[0x11f000, 0, 4, 32], 2, 6),
        change_word(EXCHANGE, &[0x11f012, 0, 0x2400a], 2, 0x2000a),
        change_word(EXCHANGE, &[0x010018be], 0, 0x010008be),
        change_word(EXCHANGE, &[0x0400009b, 8, 4, 1], 2, u32::MAX),
        change_word(EXCHANGE, &[0x0400009b, 8, 4, 1], 3, 2),
        change_word(EXCHANGE, &[0x100022, 0], 0, 0x100002),
        change_word(EXCHANGE, &[0x10001a, 0], 0, 0x10003a),
        change_word(EXCHANGE, &[0x20032], 0, 0x20012),
    ] {
        assert!(Compute::parse(&bad).is_err());
    }
    // Increase the lane mask so a read can fall outside g0.
    let bad = change_word(EXCHANGE, &[0x4001, 31], 1, 63);
    let p = Compute::parse(&bad).unwrap();
    let mut dst = [99; 32];
    assert!(
        p.dispatch([1, 1], &[&[32; 16]], [&[], &[], &[], &[]], &mut dst)
            .is_none()
    );
    assert_eq!(dst, [99; 32]);
    for i in 0..EXCHANGE.len() {
        let mut bytes = EXCHANGE.to_vec();
        bytes[i] ^= 0xff;
        if let Ok(p) = Compute::parse(&bytes) {
            let _ = p.dispatch([1, 1], &[&[0; 16]], [&[], &[], &[], &[]], &mut [0; 32]);
        }
    }
}

fn integer_variant(op: u32, discard: Option<usize>) -> Vec<u8> {
    let mut code = change_word(INTEGER, &[0x0900004e], 0, 0x09000000 | op);
    if let Some(slot) = discard {
        // Replace a two-word temp with a one-word NULL operand. Shorten
        // SHEX and leave four bytes of padding before the next chunk.
        let chunk = code.windows(4).position(|s| s == b"SHEX").unwrap();
        let size = u32::from_le_bytes(code[chunk + 4..chunk + 8].try_into().unwrap());
        let token = (0x09000000 | op).to_le_bytes();
        let at = chunk
            + 16
            + code[chunk + 16..]
                .windows(4)
                .position(|s| s == token)
                .unwrap();
        let dest = at + 4 + slot * 8;
        code[at + 3] = 8;
        code[dest..dest + 4].copy_from_slice(&0xd000u32.to_le_bytes());
        code.copy_within(dest + 8..chunk + 8 + size as usize, dest + 4);
        code[chunk + 4..chunk + 8].copy_from_slice(&(size - 4).to_le_bytes());
        code[chunk + 12..chunk + 16].copy_from_slice(&(size / 4 - 1).to_le_bytes());
    }
    code
}

#[test]
fn integer_vector_and_dual_outputs() {
    for op in [38, 78, 81] {
        for discard in [None, Some(0), Some(1)] {
            let code = integer_variant(op, discard);
            let p = Compute::parse(&code).unwrap();
            let a = core::array::from_fn::<_, 64, _>(|i| {
                [0, 1, 0x80000000, u32::MAX, 0x7fffffff, 0xfedcba98, 42][i % 7]
            });
            let b = core::array::from_fn::<_, 64, _>(|i| (i as u32).wrapping_mul(0x9e3779b9));
            let mut dst = [99; 64];
            p.dispatch([1, 1], &[], [&a, &b, &[], &[]], &mut dst)
                .unwrap();
            for i in 0..64 {
                let j = (i & !3) | ((i + 1) & 3);
                let (q, r) = match op {
                    38 => (
                        ((a[i] as i32 as i64 * (b[i] & 15) as i64) >> 32) as u32,
                        a[j].wrapping_mul(b[j] & 15),
                    ),
                    81 => (
                        ((a[i] as u64 * (b[i] & 15) as u64) >> 32) as u32,
                        a[j].wrapping_mul(b[j] & 15),
                    ),
                    _ => (
                        a[i].checked_div(b[i] & 15).unwrap_or(u32::MAX),
                        a[j].checked_rem(b[j] & 15).unwrap_or(u32::MAX),
                    ),
                };
                let (x, y) = (a[i] as i32, b[i] as i32);
                let extra = if x < y {
                    (x.wrapping_shr(b[i]) ^ y.wrapping_neg()) as u32
                } else {
                    !(a[i].min(b[i]) ^ a[i ^ 3].max(b[i ^ 3]))
                };
                // With a discarded output the old source register survives.
                let q = if discard == Some(0) { a[i] } else { q };
                let r = if discard == Some(1) { b[j] & 15 } else { r };
                assert_eq!(
                    dst[i],
                    (q ^ r).wrapping_add(extra),
                    "opcode {op} discard {discard:?} word {i}"
                );
            }
        }
    }
}

#[test]
fn reject_invalid_dual_destinations() {
    let div = [0x0900004e, 0x1000f2, 0, 0x1000f2, 1];
    for (offset, value) in [(4, 0), (4, 5), (3, 0x100072), (3, 0x1020f2)] {
        assert!(Compute::parse(&change_word(INTEGER, &div, offset, value)).is_err());
    }
}

#[test]
fn vector_control_and_exchange() {
    let p = Compute::parse(VECTORS).unwrap();
    assert_eq!(p.inputs[..2], [Some(4), Some(4)]);
    assert!(p.inputs[2..].iter().all(Option::is_none));
    assert_eq!(p.output, Some(4));
    let a =
        core::array::from_fn::<_, 64, _>(|i| (i as u32).wrapping_mul(123456789) ^ (i / 4) as u32);
    let b = core::array::from_fn::<_, 64, _>(|i| 0xfffffffe - i as u32);
    let mut cb = [0; 16];
    for rounds in [0, 1, 7, 30] {
        cb[0] = rounds;
        let mut records = a;
        for (r, other) in records.chunks_exact_mut(4).zip(b.chunks_exact(4)) {
            for _ in 0..rounds + (r[3] & 3) {
                let add = r[0] & 1 != 0;
                if add {
                    r.rotate_left(1);
                } else {
                    r.rotate_right(1);
                }
                for (v, w) in r.iter_mut().zip(other) {
                    *v = if add { v.wrapping_add(*w) } else { *v ^ *w };
                }
            }
        }
        let mut dst = [99; 64];
        p.dispatch([1, 1], &[&cb], [&a, &b, &[], &[]], &mut dst)
            .unwrap();
        for i in 0..64 {
            assert_eq!(dst[i], records[i].wrapping_add(records[63 - i]));
        }
    }
}

#[test]
fn reject_invalid_vector_flow() {
    for bad in [
        change_word(VECTORS, &[0x01000012], 0, 0x01000016), // wrong close
        change_word(VECTORS, &[0x01000015], 0, 0x01000012), // second else
        change_word(VECTORS, &[0x01000030], 0, 0x01000015), // orphan endif
        change_word(VECTORS, &[0x01000012], 0, 0x010018be), // divergent sync
        change_word(VECTORS, &[0x107000, 1, 16], 1, 0),     // duplicate t0
        change_word(VECTORS, &[0x107000, 1, 16], 1, 4),     // slot beyond limit
        change_word(VECTORS, &[0x11f000, 0, 16], 2, 12),    // shared record too short
        change_word(VECTORS, &[0x11e000, 0, 16], 2, 8),     // output record too short
        change_word(VECTORS, &[0x1000f2, 3, 0x100396, 0], 0, 0x100072), // undefined w
        change_word(VECTORS, &[0x107e46, 1], 1, 2),         // undeclared t2
    ] {
        assert!(Compute::parse(&bad).is_err());
    }
}

#[test]
fn loop_budget_stops_nonterminating_lane() {
    // Replace breakc_nz with breakc_z. With a zero loop limit the
    // counter is always >= the limit and this loop cannot exit.
    let bytes = change_word(VECTORS, &[0x03040003], 0, 0x03000003);
    let p = Compute::parse(&bytes).unwrap();
    let mut dst = [42; 64];
    assert!(
        p.dispatch([1, 1], &[&[0; 16]], [&[]; program::INPUTS], &mut dst)
            .is_none()
    );
    assert_eq!(dst, [42; 64]);
}

#[test]
fn structured_field_offsets_and_last_slot() {
    // Read word 1 of a two-word record at t3 and write word 2 of
    // a three-word record at u0, leaving the other fields untouched.
    let bytes = change_word(CS, &[0x107000, 0, 4], 2, 8);
    let bytes = change_word(&bytes, &[0x107000, 0, 8], 1, 3);
    let bytes = change_word(&bytes, &[0x4001, 0, 0x107006, 0], 3, 3);
    let bytes = change_word(&bytes, &[0x4001, 0, 0x107006, 3], 1, 4);
    let bytes = change_word(&bytes, &[0x11e000, 0, 4], 2, 12);
    let bytes = change_word(&bytes, &[0x11e012, 0, 0x2000a, 0x4001, 0], 4, 8);
    let p = Compute::parse(&bytes).unwrap();
    let mut cb = [0; 16];
    cb[0] = 1;
    let mut dst = [77; 12];
    p.dispatch(
        [1, 1],
        &[&cb],
        [&[], &[], &[], &[100, 2, 100, 4, 100, 6]],
        &mut dst,
    )
    .unwrap();
    assert_eq!(dst, [77, 77, 2, 77, 77, 5, 77, 77, 4, 77, 77, 3]);
    let invalid = change_word(&bytes, &[0x4001, 4, 0x107006, 3], 1, 8);
    assert!(Compute::parse(&invalid).is_err());
}

#[test]
fn float_transform_tiles() {
    let shader = Compute::parse(TRANSFORM).unwrap();
    let mut constants = [0; 16];
    constants[8] = 11;
    let input = [0; 88 * 4];
    let mut output = [0xabababab; 88 * 4];
    shader
        .dispatch([2, 2], &[&constants], [&input, &[], &[], &[]], &mut output)
        .unwrap();
    // With zero scale and bias, each step rotates the four group and
    // local inputs and halves them. Eight steps return to the same order.
    for y in 0..8 {
        for x in 0..11 {
            let at = 4 * (11 * y + x);
            let expected = if x >= 8 {
                [0xabababab; 4]
            } else {
                [
                    ((x / 4) as f32 / 256.).to_bits(),
                    ((y / 4) as f32 / 256.).to_bits(),
                    0,
                    0,
                ]
            };
            assert_eq!(output[at..at + 4], expected);
        }
    }
    for bad in [
        change_word(TRANSFORM, &[0x21032], 0, 0x21012),
        change_word(TRANSFORM, &[0x22032], 0, 0x21032),
        change_word(TRANSFORM, &[0x22406], 0, 0x22f06),
        change_word(TRANSFORM, &[0x4002, 0x3f000000], 0, 0x4001),
    ] {
        assert!(matches!(
            Compute::parse(&bad),
            Err(program::ShaderError::Invalid)
        ));
    }
}

#[test]
fn numeric_conversions() {
    let p = Compute::parse(CONVERT).unwrap();
    let input = [
        0x7fc00000, 0x7fc00000, 0xffffffff, 0xffffffff, 0xc0700000, 0xc0700000, 0x1000001,
        0x1000003, 0x7f800000, 0x7f800000, 0x80000000, 0x80000000, 0xff800000, 0xff800000, 0, 1,
    ];
    let mut out = [0; 16];
    p.dispatch([1, 1], &[&[0; 16]], [&input, &[], &[], &[]], &mut out)
        .unwrap();
    assert_eq!(
        out,
        [
            0,
            0,
            0xbf800000,
            0x4f800000,
            (-3i32) as u32,
            0,
            0x4b800000,
            0x4b800002,
            0x7fffffff,
            0xffffffff,
            0xcf000000,
            0x4f000000,
            0x80000000,
            0,
            0,
            0x3f800000
        ]
    );
}

#[test]
fn compute_program_limits() {
    // Add independent MOVs to the six executable steps of the conversion shader.
    let extend = |n: usize, dest: u32| {
        let mut bytes = change_word(CONVERT, &[0x02000068, 2], 1, 16);
        let chunk = bytes.windows(4).position(|w| w == b"SHEX").unwrap();
        let at = bytes
            .windows(4)
            .position(|w| w == 0x080000a7u32.to_le_bytes())
            .unwrap();
        let mov = [0x05000036, 0x1000f2, dest, 0x4001, 123]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>();
        let extra = mov.repeat(n);
        for (i, delta) in [
            (24, extra.len()),
            (chunk + 4, extra.len()),
            (chunk + 12, extra.len() / 4),
        ] {
            let old = u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
            bytes[i..i + 4].copy_from_slice(&(old + delta as u32).to_le_bytes());
        }
        bytes.splice(at..at, extra);
        bytes
    };
    let p = Compute::parse(&extend(250, 15)).unwrap();
    let mut out = [55; 32];
    p.dispatch([1, 1], &[&[0; 16]], [&[]; 4], &mut out).unwrap();
    assert_eq!(out, [0; 32]);
    assert!(Compute::parse(&extend(251, 15)).is_err());
    assert!(Compute::parse(&extend(1, 16)).is_err());
}

#[test]
fn projection_constants_and_modifiers() {
    let p = Compute::parse(PROJECT).unwrap();
    let input = [-2f32, 3., -4., -0.25].map(f32::to_bits);
    let axes = [2f32, -1., 10., 10., 1., 2., 3., 4.].map(f32::to_bits);
    let weights = [0.5f32, 1., 2., 4.].map(f32::to_bits);
    let mut cb: [&[u32]; program::CBUFFERS] = [&[]; program::CBUFFERS];
    cb[0] = &axes;
    cb[1] = &weights;
    let mut out = [0; 4];
    let mut exposure = [0; 24];
    exposure[20] = 0.75f32.to_bits();
    cb[13] = &exposure;
    p.dispatch([1, 1], &cb, [&input, &[], &[], &[]], &mut out)
        .unwrap();
    assert_eq!(out, [7f32, 20., -7., 0.5].map(f32::to_bits));
    cb[13] = &exposure[..20];
    p.dispatch([1, 1], &cb, [&input, &[], &[], &[]], &mut out)
        .unwrap();
    assert_eq!(out[3], 0);
    // DP2 writes a scalar to every selected destination component.
    let bytes = change_word(PROJECT, &[0x0900000f, 0x100012], 1, 0x1000f2);
    let bytes = change_word(&bytes, &[0x0900000f, 0x1000f2, 1], 2, 0);
    let bytes = change_word(
        &bytes,
        &[0x11e0f2, 0, 0x2000a, 0x4001, 0, 0x100e46, 1],
        6,
        0,
    );
    let p = Compute::parse(&bytes).unwrap();
    p.dispatch([1, 1], &cb, [&input, &[], &[], &[]], &mut out)
        .unwrap();
    assert_eq!(out, [7f32.to_bits(); 4]);
}

#[test]
fn projection_validation() {
    let unknown = change_word(PROJECT, &[0x208e46, 13, 6], 2, 0);
    assert!(Compute::parse(&unknown).is_ok());
    for bad in [
        change_word(&unknown, &[0x20800a, 13, 5], 2, 4096),
        change_word(PROJECT, &[0x208e46, 13, 6], 1, 14),
        change_word(PROJECT, &[0x208e46, 13, 6], 1, 1),
        change_word(PROJECT, &[0x208e46, 13, 6], 2, 5),
        change_word(PROJECT, &[0x208e46, 13, 6], 2, 4097),
        change_word(PROJECT, &[0x20800a, 13, 5], 1, 2),
        change_word(PROJECT, &[0x80208046, 0x41], 1, 0x101),
        change_word(PROJECT, &[0x80100246, 0x81], 1, 0x80000081),
        change_word(PROJECT, &[0x080000a7, 0x1000f2], 0, 0x080020a7),
        change_word(PROJECT, &[0x080000a7, 0x1000f2], 1, 0x100072),
    ] {
        assert!(Compute::parse(&bad).is_err());
    }
    let bytes = change_word(PROJECT, &[0x208e46, 13, 6], 2, 4096);
    let bytes = change_word(&bytes, &[0x20800a, 13, 5], 2, 4095);
    let p = Compute::parse(&bytes).unwrap();
    let mut exposure = vec![0u32; 4096 * 4];
    exposure[4095 * 4] = 2f32.to_bits();
    let mut cb: [&[u32]; program::CBUFFERS] = [&[]; program::CBUFFERS];
    cb[13] = &exposure;
    let mut out = [0; 4];
    p.dispatch([1, 1], &cb, [&[]; 4], &mut out).unwrap();
    assert_eq!(out[3], 1f32.to_bits());
}

#[test]
fn rounding_modes_preserve_sign() {
    let p = Compute::parse(ROUNDING).unwrap();
    // Return the unscaled results before the graphics probe's UNORM encoding.
    let raw = edit_shader(FRAC_MODES, |code| {
        let mad = code.iter().position(|&w| w == 0x0f000032).unwrap();
        code.splice(mad..mad + 15, [0x05000036, 0x1020f2, 0, 0x100e46, 0]);
    });
    let ps = Program::parse(&raw, 0).unwrap();
    for x in [
        -8388608.,
        -3.5,
        -2.5,
        -1.75,
        -0.5,
        f32::from_bits(0xbf000001),
        f32::from_bits(0xbeffffff),
        -0.25,
        -0.,
        0.,
        0.25,
        0.5,
        f32::from_bits(0x3effffff),
        f32::from_bits(0x3f000001),
        1.75,
        2.5,
        3.5,
        8388607.5,
        8388608.,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ] {
        let input = [x.to_bits(); 4];
        let mut out = [0; 4];
        p.dispatch([1, 1], &[], [&input, &[], &[], &[]], &mut out)
            .unwrap();
        let mut cb = ZERO;
        cb[0] = [x; 4];
        assert_eq!(ps.run(&ZERO, &cb)[0].map(f32::to_bits), out);
        assert_eq!(
            out,
            [x.round_ties_even(), x.floor(), x.ceil(), x.trunc()].map(f32::to_bits)
        );
    }
}
