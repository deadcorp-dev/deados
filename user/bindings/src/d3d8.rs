//! x86 Direct3D 8 layouts from the published d3d8types.h and d3d8caps.h declarations.
use crate::Handle;
use core::mem::{align_of, offset_of, size_of};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PresentParameters {
    pub back_buffer_width: u32,
    pub back_buffer_height: u32,
    pub back_buffer_format: u32,
    pub back_buffer_count: u32,
    pub multi_sample_type: u32,
    pub swap_effect: u32,
    pub device_window: Handle,
    pub windowed: i32,
    pub enable_auto_depth_stencil: i32,
    pub auto_depth_stencil_format: u32,
    pub flags: u32,
    pub full_screen_refresh_rate: u32,
    pub full_screen_presentation_interval: u32,
}

#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct AdapterIdentifier {
    pub driver: [u8; 512],
    pub description: [u8; 512],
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
    pub size: u32,
    pub multi_sample_type: u32,
    pub width: u32,
    pub height: u32,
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
    pub max_pixel_shader_value: f32,
}

const _: () = {
    assert!(size_of::<PresentParameters>() == 52 && align_of::<PresentParameters>() == 4);
    assert!(offset_of!(PresentParameters, device_window) == 24);
    assert!(offset_of!(PresentParameters, full_screen_presentation_interval) == 48);
    assert!(size_of::<AdapterIdentifier>() == 1068 && align_of::<AdapterIdentifier>() == 4);
    assert!(offset_of!(AdapterIdentifier, driver_version) == 1024);
    assert!(offset_of!(AdapterIdentifier, device_identifier) == 1048);
    assert!(size_of::<SurfaceDesc>() == 32 && align_of::<SurfaceDesc>() == 4);
    assert!(offset_of!(SurfaceDesc, size) == 16);
    assert!(offset_of!(SurfaceDesc, multi_sample_type) == 20);
    assert!(size_of::<Caps>() == 212 && align_of::<Caps>() == 4);
    assert!(offset_of!(Caps, max_texture_width) == 88);
    assert!(offset_of!(Caps, max_pixel_shader_value) == 208);
};
