//! Direct3D 9 records from the published d3d9types.h and d3d9caps.h
//! interfaces. Every field keeps its SDK order and native pointer width.
use crate::Handle;
use core::mem::{align_of, offset_of, size_of};

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Matrix {
    pub m: [[f32; 4]; 4],
}

impl Matrix {
    pub const IDENTITY: Self = Self {
        m: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Viewport {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub min_z: f32,
    pub max_z: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DisplayMode {
    pub width: u32,
    pub height: u32,
    pub refresh_rate: u32,
    pub format: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DisplayModeEx {
    pub size: u32,
    pub mode: DisplayMode,
    pub scan_line_ordering: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DisplayModeFilter {
    pub size: u32,
    pub format: u32,
    pub scan_line_ordering: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PresentParameters {
    pub back_buffer_width: u32,
    pub back_buffer_height: u32,
    pub back_buffer_format: u32,
    pub back_buffer_count: u32,
    pub multi_sample_type: u32,
    pub multi_sample_quality: u32,
    pub swap_effect: u32,
    pub device_window: Handle,
    pub windowed: i32,
    pub enable_auto_depth_stencil: i32,
    pub auto_depth_stencil_format: u32,
    pub flags: u32,
    pub full_screen_refresh_rate: u32,
    pub presentation_interval: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CreationParameters {
    pub adapter_ordinal: u32,
    pub device_type: u32,
    pub focus_window: Handle,
    pub behavior_flags: u32,
}

// The x86 SDK packs D3DADAPTER_IDENTIFIER9 to four bytes.
#[repr(C)]
#[cfg_attr(target_arch = "x86", repr(packed(4)))]
#[derive(Clone, Copy)]
pub struct AdapterIdentifier {
    pub driver: [u8; 512],
    pub description: [u8; 512],
    pub device_name: [u8; 32],
    pub driver_version: i64,
    pub vendor_id: u32,
    pub device_id: u32,
    pub sub_sys_id: u32,
    pub revision: u32,
    pub device_identifier: [u8; 16],
    pub whql_level: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SurfaceDesc {
    pub format: u32,
    pub kind: u32,
    pub usage: u32,
    pub pool: u32,
    pub multi_sample_type: u32,
    pub multi_sample_quality: u32,
    pub width: u32,
    pub height: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct VertexElement {
    pub stream: u16,
    pub offset: u16,
    pub kind: u8,
    pub method: u8,
    pub usage: u8,
    pub index: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct IndexBufferDesc {
    pub format: u32,
    pub kind: u32,
    pub usage: u32,
    pub pool: u32,
    pub size: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VertexBufferDesc {
    pub format: u32,
    pub kind: u32,
    pub usage: u32,
    pub pool: u32,
    pub size: u32,
    pub fvf: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LockedRect {
    pub pitch: i32,
    pub bits: *mut u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GammaRamp {
    pub red: [u16; 256],
    pub green: [u16; 256],
    pub blue: [u16; 256],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ColorValue {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Light {
    pub kind: u32,
    pub diffuse: ColorValue,
    pub specular: ColorValue,
    pub ambient: ColorValue,
    pub position: [f32; 3],
    pub direction: [f32; 3],
    pub range: f32,
    pub falloff: f32,
    pub attenuation: [f32; 3],
    pub theta: f32,
    pub phi: f32,
}
const _: () = {
    assert!(core::mem::size_of::<Light>() == 104);
    assert!(core::mem::offset_of!(Light, direction) == 64);
    assert!(core::mem::align_of::<Light>() == 4);
    assert!(core::mem::offset_of!(Light, falloff) == 80);
    assert!(core::mem::offset_of!(Light, attenuation) == 84);
    assert!(core::mem::offset_of!(Light, theta) == 96);
    assert!(core::mem::offset_of!(Light, phi) == 100);
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Material {
    pub diffuse: ColorValue,
    pub ambient: ColorValue,
    pub specular: ColorValue,
    pub emissive: ColorValue,
    pub power: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VertexShaderCaps20 {
    pub caps: u32,
    pub dynamic_flow_control_depth: i32,
    pub num_temps: i32,
    pub static_flow_control_depth: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PixelShaderCaps20 {
    pub caps: u32,
    pub dynamic_flow_control_depth: i32,
    pub num_temps: i32,
    pub static_flow_control_depth: i32,
    pub num_instruction_slots: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Caps {
    pub device_type: u32,
    pub adapter_ordinal: u32,
    pub caps: u32,
    pub caps2: u32,
    pub caps3: u32,
    pub presentation_intervals: u32,
    pub cursor_caps: u32,
    pub dev_caps: u32,
    pub primitive_misc_caps: u32,
    pub raster_caps: u32,
    pub z_cmp_caps: u32,
    pub src_blend_caps: u32,
    pub dest_blend_caps: u32,
    pub alpha_cmp_caps: u32,
    pub shade_caps: u32,
    pub texture_caps: u32,
    pub texture_filter_caps: u32,
    pub cube_texture_filter_caps: u32,
    pub volume_texture_filter_caps: u32,
    pub texture_address_caps: u32,
    pub volume_texture_address_caps: u32,
    pub line_caps: u32,
    pub max_texture_width: u32,
    pub max_texture_height: u32,
    pub max_volume_extent: u32,
    pub max_texture_repeat: u32,
    pub max_texture_aspect_ratio: u32,
    pub max_anisotropy: u32,
    pub max_vertex_w: f32,
    pub guard_band_left: f32,
    pub guard_band_top: f32,
    pub guard_band_right: f32,
    pub guard_band_bottom: f32,
    pub extents_adjust: f32,
    pub stencil_caps: u32,
    pub fvf_caps: u32,
    pub texture_op_caps: u32,
    pub max_texture_blend_stages: u32,
    pub max_simultaneous_textures: u32,
    pub vertex_processing_caps: u32,
    pub max_active_lights: u32,
    pub max_user_clip_planes: u32,
    pub max_vertex_blend_matrices: u32,
    pub max_vertex_blend_matrix_index: u32,
    pub max_point_size: f32,
    pub max_primitive_count: u32,
    pub max_vertex_index: u32,
    pub max_streams: u32,
    pub max_stream_stride: u32,
    pub vertex_shader_version: u32,
    pub max_vertex_shader_const: u32,
    pub pixel_shader_version: u32,
    pub pixel_shader_1x_max_value: f32,
    pub dev_caps2: u32,
    pub max_npatch_tessellation_level: f32,
    pub reserved5: u32,
    pub master_adapter_ordinal: u32,
    pub adapter_ordinal_in_group: u32,
    pub number_of_adapters_in_group: u32,
    pub decl_types: u32,
    pub num_simultaneous_rts: u32,
    pub stretch_rect_filter_caps: u32,
    pub vs20_caps: VertexShaderCaps20,
    pub ps20_caps: PixelShaderCaps20,
    pub vertex_texture_filter_caps: u32,
    pub max_vshader_instructions_executed: u32,
    pub max_pshader_instructions_executed: u32,
    pub max_vertex_shader30_instruction_slots: u32,
    pub max_pixel_shader30_instruction_slots: u32,
}

const WIDE: bool = size_of::<usize>() == 8;
const _: () = {
    assert!(size_of::<Matrix>() == 64);
    assert!(size_of::<Viewport>() == 24);
    assert!(size_of::<DisplayMode>() == 16);
    assert!(size_of::<DisplayModeEx>() == 24);
    assert!(align_of::<DisplayModeEx>() == 4);
    assert!(offset_of!(DisplayModeEx, mode) == 4);
    assert!(offset_of!(DisplayModeEx, scan_line_ordering) == 20);
    assert!(size_of::<DisplayModeFilter>() == 12);
    assert!(offset_of!(DisplayModeFilter, format) == 4);
    assert!(offset_of!(DisplayModeFilter, scan_line_ordering) == 8);
    assert!(offset_of!(PresentParameters, swap_effect) == 24);
    assert!(offset_of!(PresentParameters, device_window) == if WIDE { 32 } else { 28 });
    assert!(offset_of!(PresentParameters, windowed) == if WIDE { 40 } else { 32 });
    assert!(offset_of!(PresentParameters, presentation_interval) == if WIDE { 60 } else { 52 });
    assert!(size_of::<PresentParameters>() == if WIDE { 64 } else { 56 });
    assert!(offset_of!(CreationParameters, focus_window) == 8);
    assert!(offset_of!(CreationParameters, behavior_flags) == if WIDE { 16 } else { 12 });
    assert!(size_of::<CreationParameters>() == if WIDE { 24 } else { 16 });
    assert!(offset_of!(AdapterIdentifier, device_name) == 1024);
    assert!(offset_of!(AdapterIdentifier, driver_version) == 1056);
    assert!(offset_of!(AdapterIdentifier, device_identifier) == 1080);
    assert!(offset_of!(AdapterIdentifier, whql_level) == 1096);
    assert!(size_of::<AdapterIdentifier>() == if WIDE { 1104 } else { 1100 });
    assert!(align_of::<AdapterIdentifier>() == if WIDE { 8 } else { 4 });
    assert!(size_of::<SurfaceDesc>() == 32);
    assert!(size_of::<VertexElement>() == 8);
    assert!(align_of::<VertexElement>() == 2);
    assert!(offset_of!(VertexElement, offset) == 2);
    assert!(offset_of!(VertexElement, kind) == 4);
    assert!(offset_of!(VertexElement, index) == 7);
    assert!(size_of::<IndexBufferDesc>() == 20);
    assert!(align_of::<IndexBufferDesc>() == 4);
    assert!(offset_of!(IndexBufferDesc, size) == 16);
    assert!(size_of::<VertexBufferDesc>() == 24);
    assert!(offset_of!(LockedRect, bits) == if WIDE { 8 } else { 4 });
    assert!(size_of::<LockedRect>() == if WIDE { 16 } else { 8 });
    assert!(size_of::<GammaRamp>() == 1536);
    assert!(size_of::<Material>() == 68);
    assert!(offset_of!(Caps, max_texture_width) == 88);
    assert!(offset_of!(Caps, max_vertex_w) == 112);
    assert!(offset_of!(Caps, max_simultaneous_textures) == 152);
    assert!(offset_of!(Caps, pixel_shader_version) == 204);
    assert!(offset_of!(Caps, num_simultaneous_rts) == 240);
    assert!(offset_of!(Caps, vs20_caps) == 248);
    assert!(offset_of!(Caps, ps20_caps) == 264);
    assert!(size_of::<Caps>() == 304);
};
