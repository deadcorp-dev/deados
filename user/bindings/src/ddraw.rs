//! DirectDraw and legacy Direct3D records from SDK ddraw.h, d3dtypes.h and d3dcaps.h.
use core::mem::{offset_of, size_of};
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PixelFormat {
    pub size: u32,
    pub flags: u32,
    pub fourcc: u32,
    pub bits: u32,
    pub red: u32,
    pub green: u32,
    pub blue: u32,
    pub alpha: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SurfaceDesc {
    pub size: u32,
    pub flags: u32,
    pub height: u32,
    pub width: u32,
    pub pitch: i32,
    pub back_buffers: u32,
    pub refresh: u32,
    pub alpha_depth: u32,
    pub reserved: u32,
    pub surface: *mut u8,
    pub keys: [[u32; 2]; 4],
    pub format: PixelFormat,
    pub caps: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SurfaceDesc2 {
    pub size: u32,
    pub flags: u32,
    pub height: u32,
    pub width: u32,
    pub pitch: i32,
    pub back_buffers: u32,
    pub refresh: u32,
    pub alpha_depth: u32,
    pub reserved: u32,
    pub surface: *mut u8,
    pub keys: [[u32; 2]; 4],
    pub format: PixelFormat,
    pub caps: [u32; 4],
    pub texture_stage: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PrimitiveCaps {
    pub size: u32,
    pub misc: u32,
    pub raster: u32,
    pub z_cmp: u32,
    pub src_blend: u32,
    pub dest_blend: u32,
    pub alpha_cmp: u32,
    pub shade: u32,
    pub texture: u32,
    pub filter: u32,
    pub texture_blend: u32,
    pub address: u32,
    pub stipple_width: u32,
    pub stipple_height: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VertexBufferDesc7 {
    pub size: u32,
    pub caps: u32,
    pub fvf: u32,
    pub vertices: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PointerStride {
    pub data: *const u8,
    pub stride: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct StridedData {
    pub position: PointerStride,
    pub normal: PointerStride,
    pub diffuse: PointerStride,
    pub specular: PointerStride,
    pub texture: [PointerStride; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Light {
    pub size: u32,
    pub kind: u32,
    pub color: crate::d3d9::ColorValue,
    pub position: [f32; 3],
    pub direction: [f32; 3],
    pub range: f32,
    pub falloff: f32,
    pub attenuation: [f32; 3],
    pub theta: f32,
    pub phi: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Light2 {
    pub light: Light,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Material {
    pub size: u32,
    pub color: crate::d3d9::Material,
    pub texture: u32,
    pub ramp_size: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ExecuteBufferDesc {
    pub size: u32,
    pub flags: u32,
    pub caps: u32,
    pub buffer_size: u32,
    pub data: *mut u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ExecuteData {
    pub size: u32,
    pub vertex_offset: u32,
    pub vertex_count: u32,
    pub instruction_offset: u32,
    pub instruction_length: u32,
    pub homogeneous_offset: u32,
    pub status_flags: u32,
    pub status: u32,
    pub extent: [i32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Viewport {
    pub size: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub max_x: f32,
    pub max_y: f32,
    pub min_z: f32,
    pub max_z: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Viewport2 {
    pub size: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub clip_x: f32,
    pub clip_y: f32,
    pub clip_width: f32,
    pub clip_height: f32,
    pub min_z: f32,
    pub max_z: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DeviceDesc {
    pub size: u32,
    pub flags: u32,
    pub color_model: u32,
    pub caps: u32,
    pub transform: [u32; 2],
    pub clipping: i32,
    pub lighting: [u32; 4],
    pub lines: PrimitiveCaps,
    pub triangles: PrimitiveCaps,
    pub render_bits: u32,
    pub depth_bits: u32,
    pub max_buffer: u32,
    pub max_vertices: u32,
    pub min_width: u32,
    pub min_height: u32,
    pub max_width: u32,
    pub max_height: u32,
    pub stipple: [u32; 4],
    pub max_repeat: u32,
    pub max_aspect: u32,
    pub max_anisotropy: u32,
    pub guard_band: [f32; 4],
    pub extents_adjust: f32,
    pub stencil: u32,
    pub fvf: u32,
    pub texture_ops: u32,
    pub stages: u16,
    pub textures: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DeviceDesc7 {
    pub caps: u32,
    pub lines: PrimitiveCaps,
    pub triangles: PrimitiveCaps,
    pub render_bits: u32,
    pub depth_bits: u32,
    pub min_width: u32,
    pub min_height: u32,
    pub max_width: u32,
    pub max_height: u32,
    pub max_repeat: u32,
    pub max_aspect: u32,
    pub max_anisotropy: u32,
    pub guard_band: [f32; 4],
    pub extents_adjust: f32,
    pub stencil: u32,
    pub fvf: u32,
    pub texture_ops: u32,
    pub stages: u16,
    pub textures: u16,
    pub active_lights: u32,
    pub max_vertex_w: f32,
    pub guid: [u8; 16],
    pub clip_planes: u16,
    pub blend_matrices: u16,
    pub vertex_processing: u32,
    pub reserved: [u32; 4],
}

const _: () = {
    assert!(size_of::<PixelFormat>() == 32);
    let x86 = size_of::<usize>() == 4;
    assert!(size_of::<VertexBufferDesc7>() == 16);
    assert!(offset_of!(VertexBufferDesc7, fvf) == 8);
    assert!(offset_of!(VertexBufferDesc7, vertices) == 12);
    assert!(offset_of!(PointerStride, stride) == size_of::<usize>());
    assert!(size_of::<PointerStride>() == if x86 { 8 } else { 16 });
    assert!(offset_of!(StridedData, texture) == 4 * size_of::<PointerStride>());
    assert!(size_of::<StridedData>() == 12 * size_of::<PointerStride>());
    assert!(size_of::<PrimitiveCaps>() == 56);
    assert!(size_of::<Light>() == 76 && core::mem::align_of::<Light>() == 4);
    assert!(offset_of!(Light, color) == 8);
    assert!(offset_of!(Light, position) == 24);
    assert!(offset_of!(Light, direction) == 36);
    assert!(offset_of!(Light, range) == 48);
    assert!(offset_of!(Light, falloff) == 52);
    assert!(offset_of!(Light, attenuation) == 56);
    assert!(offset_of!(Light, theta) == 68);
    assert!(offset_of!(Light, phi) == 72);
    assert!(size_of::<Light2>() == 80 && core::mem::align_of::<Light2>() == 4);
    assert!(offset_of!(Light2, flags) == 76);
    assert!(size_of::<Material>() == 80);
    assert!(offset_of!(Material, color) == 4);
    assert!(offset_of!(Material, texture) == 72);
    assert!(offset_of!(DeviceDesc, min_width) == 172);
    assert!(offset_of!(DeviceDesc, max_repeat) == 204);
    assert!(size_of::<ExecuteBufferDesc>() == if x86 { 20 } else { 24 });
    assert!(offset_of!(ExecuteBufferDesc, data) == 16);
    assert!(size_of::<ExecuteData>() == 48);
    assert!(offset_of!(ExecuteData, instruction_offset) == 12);
    assert!(offset_of!(ExecuteData, status_flags) == 24);
    assert!(offset_of!(ExecuteData, extent) == 32);
    assert!(size_of::<Viewport>() == 44);
    assert!(offset_of!(Viewport, scale_x) == 20);
    assert!(offset_of!(Viewport, min_z) == 36);
    assert!(size_of::<Viewport2>() == 44);
    assert!(offset_of!(Viewport2, clip_x) == 20);
    assert!(offset_of!(Viewport2, min_z) == 36);
    assert!(size_of::<DeviceDesc>() == 252);
    assert!(offset_of!(DeviceDesc, triangles) == 100);
    assert!(offset_of!(DeviceDesc, stages) == 248);
    assert!(size_of::<DeviceDesc7>() == 236);
    assert!(offset_of!(DeviceDesc7, guid) == 196);
    assert!(size_of::<SurfaceDesc2>() == if x86 { 124 } else { 136 });
    assert!(offset_of!(SurfaceDesc2, surface) == if x86 { 36 } else { 40 });
    assert!(offset_of!(SurfaceDesc2, caps) == if x86 { 104 } else { 112 });
    assert!(size_of::<SurfaceDesc>() == if x86 { 108 } else { 120 });
    assert!(offset_of!(SurfaceDesc, surface) == if x86 { 36 } else { 40 });
    assert!(offset_of!(SurfaceDesc, format) == if x86 { 72 } else { 80 });
    assert!(offset_of!(SurfaceDesc, caps) == if x86 { 104 } else { 112 });
};
