//! Slot order from the SDK d3d11.h and dxgi.h. The x64 ABI passes the
//! unused integer and pointer arguments in the same position. Keep floating
//! point parameters and return values in their own register class.
use super::*;
mod ten;
pub(super) use ten::{TEN_BUFFER_TABLE, TEN_TABLE, TEN_TEXTURE_TABLE};

unsafe extern "system" fn counter_info(d: *mut Device, _: *mut c_void) {
    unsafe {
        (*d).fault.store(INVALID, Ordering::Relaxed);
    }
}
unsafe extern "system" fn bad_lod(c: *mut Immediate, _: usize, _: f32) {
    unsafe { fault(c) }
}
unsafe extern "system" fn lod(c: *mut Immediate, _: usize) -> f32 {
    unsafe { fault(c) }
    f32::NAN
}
unsafe extern "system" fn bad2(c: *mut Immediate, _: usize) {
    unsafe { fault(c) }
}
unsafe extern "system" fn bad3(c: *mut Immediate, _: usize, _: usize) {
    unsafe { fault(c) }
}
unsafe extern "system" fn bad4(c: *mut Immediate, _: usize, _: usize, _: usize) {
    unsafe { fault(c) }
}
unsafe extern "system" fn bad6(
    c: *mut Immediate,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
) {
    unsafe { fault(c) }
}
unsafe extern "system" fn bad7(
    c: *mut Immediate,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
) {
    unsafe { fault(c) }
}
unsafe extern "system" fn bad8(
    c: *mut Immediate,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
) {
    unsafe { fault(c) }
}
unsafe extern "system" fn reject2(_: usize, out: *mut *mut c_void) -> i32 {
    if !out.is_null() {
        unsafe {
            out.write(ptr::null_mut());
        }
    }
    UNSUPPORTED
}
unsafe extern "system" fn reject3(_: usize, _: usize, out: *mut *mut c_void) -> i32 {
    if !out.is_null() {
        unsafe {
            out.write(ptr::null_mut());
        }
    }
    UNSUPPORTED
}
unsafe extern "system" fn reject4(_: usize, _: usize, _: usize, out: *mut *mut c_void) -> i32 {
    if !out.is_null() {
        unsafe {
            out.write(ptr::null_mut());
        }
    }
    UNSUPPORTED
}
unsafe extern "system" fn reject5(
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    out: *mut *mut c_void,
) -> i32 {
    if !out.is_null() {
        unsafe {
            out.write(ptr::null_mut());
        }
    }
    UNSUPPORTED
}
pub(super) unsafe extern "system" fn unsupported2(_: usize, _: usize) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn unsupported3(_: usize, _: usize, _: usize) -> i32 {
    UNSUPPORTED
}
pub(super) unsafe extern "system" fn unsupported4(_: usize, _: usize, _: usize, _: usize) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn unsupported10(
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
) -> i32 {
    UNSUPPORTED
}

pub(super) static DEVICE_TABLE: [Method; 43] = [
    Method(device_query as _),          // QueryInterface
    Method(add::<Device> as _),         // AddRef
    Method(release::<Device> as _),     // Release
    Method(buffer as _),                // CreateBuffer
    Method(reject4 as _),               // CreateTexture1D
    Method(texture as _),               // CreateTexture2D
    Method(reject4 as _),               // CreateTexture3D
    Method(create_view::<8> as _),      // CreateShaderResourceView
    Method(create_view::<128> as _),    // CreateUnorderedAccessView
    Method(create_view::<32> as _),     // CreateRenderTargetView
    Method(create_view::<64> as _),     // CreateDepthStencilView
    Method(layout as _),                // CreateInputLayout
    Method(shader::<1> as _),           // CreateVertexShader
    Method(shader::<2> as _),           // CreateGeometryShader
    Method(create_stream as _),         // CreateGeometryShaderWithStreamOutput
    Method(shader::<0> as _),           // CreatePixelShader
    Method(reject5 as _),               // CreateHullShader
    Method(reject5 as _),               // CreateDomainShader
    Method(shader::<5> as _),           // CreateComputeShader
    Method(reject2 as _),               // CreateClassLinkage
    Method(create_blend as _),          // CreateBlendState
    Method(create_depth_state as _),    // CreateDepthStencilState
    Method(reject3 as _),               // CreateRasterizerState
    Method(create_sampler as _),        // CreateSamplerState
    Method(create_query::<false> as _), // CreateQuery
    Method(create_query::<true> as _),  // CreatePredicate
    Method(reject3 as _),               // CreateCounter
    Method(reject3 as _),               // CreateDeferredContext
    Method(reject4 as _),               // OpenSharedResource
    Method(format_support as _),        // CheckFormatSupport
    Method(unsupported4 as _),          // CheckMultisampleQualityLevels
    Method(counter_info as _),          // CheckCounterInfo
    Method(unsupported10 as _),         // CheckCounter
    Method(feature as _),               // CheckFeatureSupport
    Method(unsupported4 as _),          // GetPrivateData
    Method(unsupported4 as _),          // SetPrivateData
    Method(unsupported3 as _),          // SetPrivateDataInterface
    Method(feature_level as _),         // GetFeatureLevel
    Method(flags as _),                 // GetCreationFlags
    Method(reason as _),                // GetDeviceRemovedReason
    Method(immediate as _),             // GetImmediateContext
    Method(unsupported2 as _),          // SetExceptionMode
    Method(zero as _),                  // GetExceptionMode
];

pub(super) static CONTEXT_TABLE: [Method; 115] = [
    Method(query::<Immediate> as _),     // QueryInterface
    Method(add::<Immediate> as _),       // AddRef
    Method(release::<Immediate> as _),   // Release
    Method(context_device as _),         // GetDevice
    Method(unsupported4 as _),           // GetPrivateData
    Method(unsupported4 as _),           // SetPrivateData
    Method(unsupported3 as _),           // SetPrivateDataInterface
    Method(set_constants::<1> as _),     // VSSetConstantBuffers
    Method(set_srv::<0> as _),           // PSSetShaderResources
    Method(set_shader::<0> as _),        // PSSetShader
    Method(set_samplers::<0> as _),      // PSSetSamplers
    Method(set_shader::<1> as _),        // VSSetShader
    Method(draw_indexed as _),           // DrawIndexed
    Method(draw as _),                   // Draw
    Method(map as _),                    // Map
    Method(unmap as _),                  // Unmap
    Method(set_constants::<0> as _),     // PSSetConstantBuffers
    Method(set_layout as _),             // IASetInputLayout
    Method(set_vertices as _),           // IASetVertexBuffers
    Method(set_indices as _),            // IASetIndexBuffer
    Method(draw_indexed_instanced as _), // DrawIndexedInstanced
    Method(draw_instanced as _),         // DrawInstanced
    Method(set_constants::<2> as _),     // GSSetConstantBuffers
    Method(set_shader::<2> as _),        // GSSetShader
    Method(set_topology as _),           // IASetPrimitiveTopology
    Method(set_srv::<1> as _),           // VSSetShaderResources
    Method(set_samplers::<1> as _),      // VSSetSamplers
    Method(begin_query as _),            // Begin
    Method(end_query as _),              // End
    Method(query_data as _),             // GetData
    Method(set_predication as _),        // SetPredication
    Method(bad4 as _),                   // GSSetShaderResources
    Method(bad4 as _),                   // GSSetSamplers
    Method(set_targets as _),            // OMSetRenderTargets
    Method(bad8 as _),                   // OMSetRenderTargetsAndUnorderedAccessViews
    Method(set_blend as _),              // OMSetBlendState
    Method(set_depth_state as _),        // OMSetDepthStencilState
    Method(set_streams as _),            // SOSetTargets
    Method(draw_auto as _),              // DrawAuto
    Method(bad3 as _),                   // DrawIndexedInstancedIndirect
    Method(bad3 as _),                   // DrawInstancedIndirect
    Method(dispatch_groups as _),        // Dispatch
    Method(bad3 as _),                   // DispatchIndirect
    Method(bad2 as _),                   // RSSetState
    Method(set_viewport as _),           // RSSetViewports
    Method(bad3 as _),                   // RSSetScissorRects
    Method(copy_region as _),            // CopySubresourceRegion
    Method(copy as _),                   // CopyResource
    Method(update as _),                 // UpdateSubresource
    Method(bad4 as _),                   // CopyStructureCount
    Method(clear_view as _),             // ClearRenderTargetView
    Method(bad3 as _),                   // ClearUnorderedAccessViewUint
    Method(bad3 as _),                   // ClearUnorderedAccessViewFloat
    Method(clear_depth as _),            // ClearDepthStencilView
    Method(generate as _),               // GenerateMips
    Method(bad_lod as _),                // SetResourceMinLOD
    Method(lod as _),                    // GetResourceMinLOD
    Method(bad6 as _),                   // ResolveSubresource
    Method(bad3 as _),                   // ExecuteCommandList
    Method(bad4 as _),                   // HSSetShaderResources
    Method(bad4 as _),                   // HSSetShader
    Method(bad4 as _),                   // HSSetSamplers
    Method(bad4 as _),                   // HSSetConstantBuffers
    Method(bad4 as _),                   // DSSetShaderResources
    Method(bad4 as _),                   // DSSetShader
    Method(bad4 as _),                   // DSSetSamplers
    Method(bad4 as _),                   // DSSetConstantBuffers
    Method(set_srv::<5> as _),           // CSSetShaderResources
    Method(set_uav as _),                // CSSetUnorderedAccessViews
    Method(set_shader::<5> as _),        // CSSetShader
    Method(set_samplers::<2> as _),      // CSSetSamplers
    Method(set_constants::<5> as _),     // CSSetConstantBuffers
    Method(get_constants::<1> as _),     // VSGetConstantBuffers
    Method(get_srv::<0> as _),           // PSGetShaderResources
    Method(get_shader::<0> as _),        // PSGetShader
    Method(get_samplers::<0> as _),      // PSGetSamplers
    Method(get_shader::<1> as _),        // VSGetShader
    Method(get_constants::<0> as _),     // PSGetConstantBuffers
    Method(get_layout as _),             // IAGetInputLayout
    Method(get_vertices as _),           // IAGetVertexBuffers
    Method(get_indices as _),            // IAGetIndexBuffer
    Method(get_constants::<2> as _),     // GSGetConstantBuffers
    Method(get_shader::<2> as _),        // GSGetShader
    Method(get_topology as _),           // IAGetPrimitiveTopology
    Method(get_srv::<1> as _),           // VSGetShaderResources
    Method(get_samplers::<1> as _),      // VSGetSamplers
    Method(get_predication as _),        // GetPredication
    Method(bad4 as _),                   // GSGetShaderResources
    Method(bad4 as _),                   // GSGetSamplers
    Method(get_targets as _),            // OMGetRenderTargets
    Method(bad7 as _),                   // OMGetRenderTargetsAndUnorderedAccessViews
    Method(get_blend as _),              // OMGetBlendState
    Method(get_depth_state as _),        // OMGetDepthStencilState
    Method(get_streams as _),            // SOGetTargets
    Method(bad2 as _),                   // RSGetState
    Method(bad4 as _),                   // RSGetViewports
    Method(bad4 as _),                   // RSGetScissorRects
    Method(bad4 as _),                   // HSGetShaderResources
    Method(bad4 as _),                   // HSGetShader
    Method(bad4 as _),                   // HSGetSamplers
    Method(bad4 as _),                   // HSGetConstantBuffers
    Method(bad4 as _),                   // DSGetShaderResources
    Method(bad4 as _),                   // DSGetShader
    Method(bad4 as _),                   // DSGetSamplers
    Method(bad4 as _),                   // DSGetConstantBuffers
    Method(get_srv::<5> as _),           // CSGetShaderResources
    Method(get_uav as _),                // CSGetUnorderedAccessViews
    Method(get_shader::<5> as _),        // CSGetShader
    Method(get_samplers::<2> as _),      // CSGetSamplers
    Method(get_constants::<5> as _),     // CSGetConstantBuffers
    Method(clear_state as _),            // ClearState
    Method(flush_commands as _),         // Flush
    Method(zero as _),                   // GetType
    Method(zero as _),                   // GetContextFlags
    Method(reject3 as _),                // FinishCommandList
];

pub(super) static RESOURCE_TABLE: [Method; 11] = [
    Method(query::<Resource> as _),   // QueryInterface
    Method(add::<Resource> as _),     // AddRef
    Method(release::<Resource> as _), // Release
    Method(resource_device as _),     // GetDevice
    Method(unsupported4 as _),        // GetPrivateData
    Method(unsupported4 as _),        // SetPrivateData
    Method(unsupported3 as _),        // SetPrivateDataInterface
    Method(dimension as _),           // GetType
    Method(set_priority as _),        // SetEvictionPriority
    Method(priority as _),            // GetEvictionPriority
    Method(description as _),         // GetDesc
];

pub(super) static SHADER_TABLE: [Method; 7] = [
    Method(query::<ShaderObject> as _),
    Method(add::<ShaderObject> as _),
    Method(release::<ShaderObject> as _),
    Method(shader_device as _),
    Method(unsupported4 as _),
    Method(unsupported4 as _),
    Method(unsupported3 as _),
];

pub(super) static STATE_TABLE: [Method; 9] = [
    Method(query::<State> as _),
    Method(add::<State> as _),
    Method(release::<State> as _),
    Method(state_device as _),
    Method(unsupported4 as _),
    Method(unsupported4 as _),
    Method(unsupported3 as _),
    Method(state_desc as _),
    Method(state_desc1 as _), // ID3D10BlendState1::GetDesc1
];

// SDK d3d10.h puts Begin, End and GetData on the asynchronous
// object. D3D11 moves those three methods to the immediate context.
pub(super) static QUERY_TABLE10: [Method; 12] = [
    Method(query::<QueryObject> as _),
    Method(add::<QueryObject> as _),
    Method(release::<QueryObject> as _),
    Method(query_device as _),
    Method(unsupported4 as _),
    Method(unsupported4 as _),
    Method(unsupported3 as _),
    Method(begin10 as _),
    Method(end10 as _),
    Method(data10 as _),
    Method(query_bytes as _),
    Method(query_desc as _),
];
pub(super) static QUERY_TABLE: [Method; 9] = [
    Method(query::<QueryObject> as _),
    Method(add::<QueryObject> as _),
    Method(release::<QueryObject> as _),
    Method(query_device as _),
    Method(unsupported4 as _),
    Method(unsupported4 as _),
    Method(unsupported3 as _),
    Method(query_bytes as _),
    Method(query_desc as _),
];

pub(super) static VIEW_TABLE: [Method; 10] = [
    Method(query::<View> as _),
    Method(add::<View> as _),
    Method(release::<View> as _),
    Method(view_device as _),
    Method(unsupported4 as _),
    Method(unsupported4 as _),
    Method(unsupported3 as _),
    Method(view_resource as _),
    Method(view_desc as _),
    Method(view_desc as _), // ID3D10ShaderResourceView1::GetDesc1
];

pub(super) static CHAIN_TABLE: [Method; 18] = [
    Method(query::<Chain> as _),   // QueryInterface
    Method(add::<Chain> as _),     // AddRef
    Method(release::<Chain> as _), // Release
    Method(unsupported4 as _),     // SetPrivateData
    Method(unsupported3 as _),     // SetPrivateDataInterface
    Method(unsupported4 as _),     // GetPrivateData
    Method(factory as _),          // GetParent
    Method(swap_device as _),      // GetDevice
    Method(present as _),          // Present
    Method(get_buffer as _),       // GetBuffer
    Method(unsupported3 as _),     // SetFullscreenState
    Method(unsupported3 as _),     // GetFullscreenState
    Method(swap_desc as _),        // GetDesc
    Method(resize as _),           // ResizeBuffers
    Method(unsupported2 as _),     // ResizeTarget
    Method(reject2 as _),          // GetContainingOutput
    Method(unsupported2 as _),     // GetFrameStatistics
    Method(unsupported2 as _),     // GetLastPresentCount
];
