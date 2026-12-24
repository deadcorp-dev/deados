//! Resource, descriptor and command records from the Windows SDK d3d12.h.
use core::mem::{align_of, offset_of, size_of};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct IndirectConstant {
    pub parameter: u32,
    pub offset: u32,
    pub count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union IndirectArgumentData {
    pub slot: u32,
    pub constant: IndirectConstant,
    pub parameter: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct IndirectArgumentDesc {
    pub kind: u32,
    pub data: IndirectArgumentData,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CommandSignatureDesc {
    pub stride: u32,
    pub count: u32,
    pub arguments: *const IndirectArgumentDesc,
    pub node_mask: u32,
}

const _: () = {
    let ptr = size_of::<usize>();
    assert!(size_of::<IndirectConstant>() == 12 && offset_of!(IndirectConstant, count) == 8);
    assert!(size_of::<IndirectArgumentDesc>() == 16 && align_of::<IndirectArgumentDesc>() == 4);
    assert!(offset_of!(IndirectArgumentDesc, data) == 4);
    assert!(size_of::<CommandSignatureDesc>() == if ptr == 8 { 24 } else { 16 });
    assert!(align_of::<CommandSignatureDesc>() == ptr);
    assert!(offset_of!(CommandSignatureDesc, arguments) == 8);
    assert!(offset_of!(CommandSignatureDesc, node_mask) == 8 + ptr);
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct QueueDesc {
    pub kind: u32,
    pub priority: i32,
    pub flags: u32,
    pub node_mask: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct HeapProperties {
    pub kind: u32,
    pub page: u32,
    pub pool: u32,
    pub creation: u32,
    pub visible: u32,
}

pub const RESOURCE_DIMENSION_TEXTURE1D: u32 = 2;
pub const RESOURCE_DIMENSION_TEXTURE2D: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ResourceDesc {
    pub dimension: u32,
    pub alignment: u64,
    pub width: u64,
    pub height: u32,
    pub depth: u16,
    pub levels: u16,
    pub format: u32,
    pub samples: u32,
    pub quality: u32,
    pub layout: u32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Range {
    pub begin: usize,
    pub end: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AllocationInfo {
    pub size: u64,
    pub alignment: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PlacedFootprint {
    pub offset: u64,
    pub format: u32,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub pitch: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Transition {
    pub resource: *mut core::ffi::c_void,
    pub subresource: u32,
    pub before: u32,
    pub after: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union BarrierData {
    pub transition: Transition,
    pub aliasing: [*mut core::ffi::c_void; 2],
    pub uav: *mut core::ffi::c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ResourceBarrier {
    pub kind: u32,
    pub flags: u32,
    pub data: BarrierData,
}

#[repr(C)]
pub struct Architecture {
    pub node: u32,
    pub tiled: i32,
    pub uma: i32,
    pub coherent: i32,
}

#[repr(C)]
pub struct FormatInfo {
    pub format: u32,
    pub planes: u8,
}

#[repr(C)]
pub struct QueuePriority {
    pub kind: u32,
    pub priority: u32,
    pub supported: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DescriptorHeapDesc {
    pub kind: u32,
    pub count: u32,
    pub flags: u32,
    pub node_mask: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union TextureLocation {
    pub footprint: PlacedFootprint,
    pub index: u32,
}

#[repr(C)]
pub struct TextureCopyLocation {
    pub resource: *mut core::ffi::c_void,
    pub kind: u32,
    pub location: TextureLocation,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CopyBox {
    pub left: u32,
    pub top: u32,
    pub front: u32,
    pub right: u32,
    pub bottom: u32,
    pub back: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Texture1dRtv {
    pub mip: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Texture2dRtv {
    pub mip: u32,
    pub plane: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct BufferRtv {
    pub first: u64,
    pub count: u32,
}

#[repr(C)]
pub union RenderTarget {
    pub texture1d: Texture1dRtv,
    pub texture2d: Texture2dRtv,
    pub buffer: BufferRtv,
    pub texture2d_array: [u32; 4],
}

#[repr(C)]
pub struct RenderTargetDesc {
    pub format: u32,
    pub dimension: u32,
    pub view: RenderTarget,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Texture1dSrv {
    pub mip: u32,
    pub levels: u32,
    pub min_lod: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Texture2dSrv {
    pub mip: u32,
    pub levels: u32,
    pub plane: u32,
    pub min_lod: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct BufferSrv {
    pub first: u64,
    pub count: u32,
    pub stride: u32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct BufferUav {
    pub first: u64,
    pub count: u32,
    pub stride: u32,
    pub counter_offset: u64,
    pub flags: u32,
}

#[repr(C)]
pub union UnorderedView {
    pub buffer: BufferUav,
}

#[repr(C)]
pub struct UnorderedAccessDesc {
    pub format: u32,
    pub dimension: u32,
    pub view: UnorderedView,
}

#[repr(C)]
pub union ShaderView {
    pub buffer: BufferSrv,
    pub texture1d: Texture1dSrv,
    pub texture2d: Texture2dSrv,
}

#[repr(C)]
pub struct ShaderResourceDesc {
    pub format: u32,
    pub dimension: u32,
    pub mapping: u32,
    pub view: ShaderView,
}

// D3D11_SAMPLER_DESC and D3D12_SAMPLER_DESC share this layout.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct SamplerDesc {
    pub filter: u32,
    pub address: [u32; 3],
    pub bias: f32,
    pub anisotropy: u32,
    pub comparison: u32,
    pub border: [f32; 4],
    pub min_lod: f32,
    pub max_lod: f32,
}

const _: () = {
    assert!(size_of::<ShaderResourceDesc>() == 40 && align_of::<ShaderResourceDesc>() == 8);
    assert!(offset_of!(ShaderResourceDesc, view) == 16);
    assert!(size_of::<BufferSrv>() == 24 && align_of::<BufferSrv>() == 8);
    assert!(offset_of!(BufferSrv, count) == 8 && offset_of!(BufferSrv, stride) == 12);
    assert!(offset_of!(BufferSrv, flags) == 16);
    assert!(size_of::<BufferUav>() == 32 && align_of::<BufferUav>() == 8);
    assert!(offset_of!(BufferUav, counter_offset) == 16 && offset_of!(BufferUav, flags) == 24);
    assert!(size_of::<UnorderedAccessDesc>() == 40 && offset_of!(UnorderedAccessDesc, view) == 8);
    assert!(size_of::<Texture1dSrv>() == 12 && offset_of!(Texture1dSrv, min_lod) == 8);
    assert!(size_of::<Texture2dSrv>() == 16 && offset_of!(Texture2dSrv, min_lod) == 12);
    assert!(size_of::<SamplerDesc>() == 52 && offset_of!(SamplerDesc, border) == 28);
};

#[repr(C)]
pub struct DepthStencilViewDesc {
    pub format: u32,
    pub dimension: u32,
    pub flags: u32,
    // Texture1D and Texture2D use the first word for MipSlice. Array views use three.
    pub view: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DepthStencilValue {
    pub depth: f32,
    pub stencil: u8,
}

#[repr(C)]
pub union ClearData {
    pub color: [f32; 4],
    pub depth_stencil: DepthStencilValue,
}

#[repr(C)]
pub struct ClearValue {
    pub format: u32,
    pub data: ClearData,
}

const _: () = {
    let native = size_of::<usize>();
    assert!(
        size_of::<DescriptorHeapDesc>() == 16 && offset_of!(DescriptorHeapDesc, node_mask) == 12
    );
    assert!(size_of::<TextureCopyLocation>() == if native == 8 { 48 } else { 40 });
    assert!(offset_of!(TextureCopyLocation, location) == if native == 8 { 16 } else { 8 });
    assert!(size_of::<CopyBox>() == 24 && offset_of!(CopyBox, right) == 12);
    assert!(size_of::<Texture1dRtv>() == 4 && offset_of!(Texture1dRtv, mip) == 0);
    assert!(size_of::<RenderTargetDesc>() == 24 && offset_of!(RenderTargetDesc, view) == 8);
    assert!(align_of::<RenderTargetDesc>() == 8 && offset_of!(Texture2dRtv, plane) == 4);
    assert!(size_of::<DepthStencilViewDesc>() == 24 && align_of::<DepthStencilViewDesc>() == 4);
    assert!(offset_of!(DepthStencilViewDesc, view) == 12);
    assert!(size_of::<DepthStencilValue>() == 8 && offset_of!(DepthStencilValue, stencil) == 4);
    assert!(size_of::<ClearValue>() == 20 && offset_of!(ClearValue, data) == 4);
    assert!(size_of::<QueueDesc>() == 16 && offset_of!(QueueDesc, node_mask) == 12);
    assert!(size_of::<HeapProperties>() == 20 && offset_of!(HeapProperties, creation) == 12);
    assert!(align_of::<ResourceDesc>() == 8 && size_of::<ResourceDesc>() == 56);
    assert!(offset_of!(ResourceDesc, alignment) == 8 && offset_of!(ResourceDesc, width) == 16);
    assert!(offset_of!(ResourceDesc, depth) == 28 && offset_of!(ResourceDesc, format) == 32);
    assert!(offset_of!(ResourceDesc, samples) == 36 && offset_of!(ResourceDesc, flags) == 48);
    assert!(size_of::<Range>() == 2 * native && offset_of!(Range, end) == native);
    assert!(size_of::<AllocationInfo>() == 16 && offset_of!(AllocationInfo, alignment) == 8);
    assert!(size_of::<PlacedFootprint>() == 32 && offset_of!(PlacedFootprint, pitch) == 24);
    assert!(
        offset_of!(Transition, before) == native + 4 && offset_of!(Transition, after) == native + 8
    );
    assert!(size_of::<ResourceBarrier>() == if native == 8 { 32 } else { 24 });
    assert!(offset_of!(ResourceBarrier, data) == 8);
    assert!(size_of::<Architecture>() == 16 && offset_of!(Architecture, coherent) == 12);
    assert!(size_of::<FormatInfo>() == 8 && offset_of!(FormatInfo, planes) == 4);
    assert!(size_of::<QueuePriority>() == 12 && offset_of!(QueuePriority, supported) == 8);
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ShaderBytecode {
    pub data: *const u8,
    pub length: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ComputePipelineDesc {
    pub root: *mut core::ffi::c_void,
    pub cs: ShaderBytecode,
    pub node_mask: u32,
    pub cached: ShaderBytecode,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct InputElement {
    pub name: *const u8,
    pub index: u32,
    pub format: u32,
    pub slot: u32,
    pub offset: u32,
    pub class: u32,
    pub step: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct InputLayout {
    pub elements: *const InputElement,
    pub count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct StreamOutput {
    pub entries: *const core::ffi::c_void,
    pub count: u32,
    pub strides: *const u32,
    pub stride_count: u32,
    pub stream: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct TargetBlend {
    pub blend: i32,
    pub logic: i32,
    pub color: [u32; 3],
    pub alpha: [u32; 3],
    pub operation: u32,
    pub write_mask: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Blend {
    pub coverage: i32,
    pub independent: i32,
    pub targets: [TargetBlend; 8],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rasterizer {
    pub fill: u32,
    pub cull: u32,
    pub ccw: i32,
    pub bias: i32,
    pub clamp: f32,
    pub slope: f32,
    pub depth_clip: i32,
    pub multisample: i32,
    pub antialiased_line: i32,
    pub forced_samples: u32,
    pub conservative: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DepthStencil {
    pub depth: i32,
    pub write: u32,
    pub compare: u32,
    pub stencil: i32,
    pub read_mask: u8,
    pub write_mask: u8,
    pub front: [u32; 4],
    pub back: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GraphicsPipelineDesc {
    pub root: *mut core::ffi::c_void,
    pub vs: ShaderBytecode,
    pub ps: ShaderBytecode,
    pub ds: ShaderBytecode,
    pub hs: ShaderBytecode,
    pub gs: ShaderBytecode,
    pub stream_output: StreamOutput,
    pub blend: Blend,
    pub sample_mask: u32,
    pub rasterizer: Rasterizer,
    pub depth_stencil: DepthStencil,
    pub input: InputLayout,
    pub strip_cut: u32,
    pub topology: u32,
    pub target_count: u32,
    pub formats: [u32; 8],
    pub depth_format: u32,
    pub samples: u32,
    pub quality: u32,
    pub node_mask: u32,
    pub cached: ShaderBytecode,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Viewport {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub min: f32,
    pub max: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ConstantBufferViewDesc {
    pub address: u64,
    pub size: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VertexBufferView {
    pub address: u64,
    pub size: u32,
    pub stride: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct IndexBufferView {
    pub address: u64,
    pub size: u32,
    pub format: u32,
}

const _: () = {
    let wide = size_of::<usize>() == 8;
    assert!(size_of::<InputElement>() == size_of::<usize>() + 24);
    assert!(offset_of!(InputElement, step) == size_of::<usize>() + 20);
    assert!(size_of::<Blend>() == 328 && offset_of!(Blend, targets) == 8);
    assert!(offset_of!(Blend, independent) == 4);
    assert!(size_of::<TargetBlend>() == 40 && offset_of!(TargetBlend, write_mask) == 36);
    assert!(size_of::<Rasterizer>() == 44 && offset_of!(Rasterizer, forced_samples) == 36);
    assert!(size_of::<DepthStencil>() == 52 && offset_of!(DepthStencil, front) == 20);
    assert!(size_of::<ComputePipelineDesc>() == if wide { 56 } else { 28 });
    assert!(align_of::<ComputePipelineDesc>() == align_of::<usize>());
    assert!(offset_of!(ComputePipelineDesc, cs) == size_of::<usize>());
    assert!(offset_of!(ComputePipelineDesc, cached) == if wide { 32 } else { 16 });
    assert!(offset_of!(ComputePipelineDesc, flags) == if wide { 48 } else { 24 });
    assert!(size_of::<GraphicsPipelineDesc>() == if wide { 656 } else { 572 });
    assert!(align_of::<GraphicsPipelineDesc>() == align_of::<usize>());
    assert!(offset_of!(GraphicsPipelineDesc, blend) == if wide { 120 } else { 64 });
    assert!(offset_of!(GraphicsPipelineDesc, input) == if wide { 552 } else { 492 });
    assert!(offset_of!(GraphicsPipelineDesc, target_count) == if wide { 576 } else { 508 });
    assert!(offset_of!(GraphicsPipelineDesc, formats) == if wide { 580 } else { 512 });
    assert!(offset_of!(GraphicsPipelineDesc, cached) == if wide { 632 } else { 560 });
    assert!(size_of::<Viewport>() == 24 && offset_of!(Viewport, min) == 16);
    assert!(size_of::<ConstantBufferViewDesc>() == 16 && align_of::<ConstantBufferViewDesc>() == 8);
    assert!(offset_of!(ConstantBufferViewDesc, size) == 8);
    assert!(size_of::<VertexBufferView>() == 16 && offset_of!(VertexBufferView, stride) == 12);
    assert!(size_of::<IndexBufferView>() == 16 && offset_of!(IndexBufferView, format) == 12);
};
