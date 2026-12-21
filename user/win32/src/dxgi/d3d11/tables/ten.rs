//! The D3D10 device owns both creation and immediate commands. Its
//! ID3D10Device1 extension appends three methods to the 98 base slots.
//! Slot order and signatures follow the SDK d3d10.h and d3d10_1.h.
use super::*;

unsafe extern "system" fn create_shader<const STAGE: usize>(
    d: *mut Device,
    code: *const u8,
    len: usize,
    out: *mut *mut ShaderObject,
) -> i32 {
    unsafe { shader::<STAGE>(d, code, len, ptr::null_mut(), out) }
}
unsafe extern "system" fn bind<const STAGE: usize>(d: *mut Device, s: *mut ShaderObject) {
    unsafe { set_shader::<STAGE>(&raw mut (*d).context, s, ptr::null(), 0) }
}
unsafe extern "system" fn bound<const STAGE: usize>(d: *mut Device, out: *mut *mut ShaderObject) {
    unsafe { get_shader::<STAGE>(&raw mut (*d).context, out, ptr::null_mut(), ptr::null_mut()) }
}
unsafe extern "system" fn constants<const STAGE: usize>(
    d: *mut Device,
    start: u32,
    count: u32,
    b: *const *mut Resource,
) {
    unsafe { set_constants::<STAGE>(&raw mut (*d).context, start, count, b) }
}
unsafe extern "system" fn read_constants<const STAGE: usize>(
    d: *mut Device,
    start: u32,
    count: u32,
    b: *mut *mut Resource,
) {
    unsafe { get_constants::<STAGE>(&raw mut (*d).context, start, count, b) }
}

macro_rules! context {
    ($name:ident($($arg:ident:$ty:ty),*) => $target:ident) => {
        unsafe extern "system" fn $name(d:*mut Device,$($arg:$ty),*) {
            unsafe {$target(&raw mut (*d).context,$($arg),*)}
        }
    };
}

context!(set_pred(q:*mut QueryObject,value:i32)=>set_predication);
context!(get_pred(q:*mut *mut QueryObject,value:*mut i32)=>get_predication);
context!(set_input(input:*mut ShaderObject)=>set_layout);
context!(get_input(out:*mut *mut ShaderObject)=>get_layout);
context!(vertices(start:u32,count:u32,b:*const *mut Resource,strides:*const u32,offsets:*const u32)=>set_vertices);
context!(read_vertices(start:u32,count:u32,b:*mut *mut Resource,strides:*mut u32,offsets:*mut u32)=>get_vertices);
context!(indices(b:*mut Resource,fmt:u32,offset:u32)=>set_indices);
context!(read_indices(b:*mut *mut Resource,fmt:*mut u32,offset:*mut u32)=>get_indices);
context!(topology(kind:u32)=>set_topology);
context!(read_topology(kind:*mut u32)=>get_topology);
context!(targets(count:u32,views:*const *mut View,depth:*mut View)=>set_targets);
context!(read_targets(count:u32,views:*mut *mut View,depth:*mut *mut View)=>get_targets);
context!(clear(v:*mut View,color:*const [f32;4])=>clear_view);
context!(draw10(count:u32,start:u32)=>draw);
context!(indexed(count:u32,start:u32,base:i32)=>draw_indexed);
context!(instances(count:u32,instances:u32,start:u32,first:u32)=>draw_instanced);
context!(indexed_instances(count:u32,instances:u32,start:u32,base:i32,first:u32)=>draw_indexed_instanced);
context!(copy10(dst:*mut Resource,src:*mut Resource)=>copy);
context!(region(dst:*mut Resource,di:u32,x:u32,y:u32,z:u32,src:*mut Resource,si:u32,area:*const Region)=>copy_region);
context!(upload(r:*mut Resource,index:u32,area:*const Region,src:*const u8,pitch:u32,slice:u32)=>update);
context!(reset()=>clear_state);
context!(flush10()=>flush_commands);
context!(set_rasterizer10(state:*mut State)=>set_rasterizer);
context!(get_rasterizer10(state:*mut *mut State)=>get_rasterizer);
context!(set_scissors10(count:u32,rects:*const crate::Rect)=>set_scissors);
context!(get_scissors10(count:*mut u32,rects:*mut crate::Rect)=>get_scissors);
context!(invalid3(a:usize,b:usize)=>bad3);
context!(invalid4(a:usize,b:usize,c:usize)=>bad4);
context!(resolve10(dst:*mut Resource,di:u32,src:*mut Resource,si:u32,format:u32)=>resolve_subresource);

context!(clear_depth10(v:*mut View,flags:u32,depth:f32,stencil:u8)=>clear_depth);
context!(mips(v:*mut View)=>generate);
context!(depth_state(state:*mut State,reference:u32)=>set_depth_state);
context!(read_depth(state:*mut *mut State,reference:*mut u32)=>get_depth_state);
context!(blend(state:*mut State,factor:*const [f32;4],mask:u32)=>set_blend);
context!(read_blend(state:*mut *mut State,factor:*mut [f32;4],mask:*mut u32)=>get_blend);

unsafe extern "system" fn samplers<const STAGE: usize>(
    d: *mut Device,
    start: u32,
    count: u32,
    states: *const *mut State,
) {
    unsafe { set_samplers::<STAGE>(&raw mut (*d).context, start, count, states) }
}
unsafe extern "system" fn read_samplers<const STAGE: usize>(
    d: *mut Device,
    start: u32,
    count: u32,
    out: *mut *mut State,
) {
    unsafe { get_samplers::<STAGE>(&raw mut (*d).context, start, count, out) }
}
unsafe extern "system" fn resources<const STAGE: usize>(
    d: *mut Device,
    start: u32,
    count: u32,
    views: *const *mut View,
) {
    unsafe { set_srv::<STAGE>(&raw mut (*d).context, start, count, views) }
}
unsafe extern "system" fn read_resources<const STAGE: usize>(
    d: *mut Device,
    start: u32,
    count: u32,
    out: *mut *mut View,
) {
    unsafe { get_srv::<STAGE>(&raw mut (*d).context, start, count, out) }
}

context!(bind_outputs(count:u32,buffers:*const *mut Resource,offsets:*const u32)=>set_streams);
context!(read_outputs(count:u32,buffers:*mut *mut Resource,offsets:*mut u32)=>get_streams10);
context!(auto10()=>draw_auto);

pub(in crate::dxgi::d3d11) static TEN_TABLE: [Method; 101] = [
    Method(query::<Device> as _),       // QueryInterface
    Method(add::<Device> as _),         // AddRef
    Method(release::<Device> as _),     // Release
    Method(constants::<1> as _),        // VSSetConstantBuffers
    Method(resources::<0> as _),        // PSSetShaderResources
    Method(bind::<0> as _),             // PSSetShader
    Method(samplers::<0> as _),         // PSSetSamplers
    Method(bind::<1> as _),             // VSSetShader
    Method(indexed as _),               // DrawIndexed
    Method(draw10 as _),                // Draw
    Method(constants::<0> as _),        // PSSetConstantBuffers
    Method(set_input as _),             // IASetInputLayout
    Method(vertices as _),              // IASetVertexBuffers
    Method(indices as _),               // IASetIndexBuffer
    Method(indexed_instances as _),     // DrawIndexedInstanced
    Method(instances as _),             // DrawInstanced
    Method(constants::<2> as _),        // GSSetConstantBuffers
    Method(bind::<2> as _),             // GSSetShader
    Method(topology as _),              // IASetPrimitiveTopology
    Method(resources::<1> as _),        // VSSetShaderResources
    Method(samplers::<1> as _),         // VSSetSamplers
    Method(set_pred as _),              // SetPredication
    Method(invalid4 as _),              // GSSetShaderResources
    Method(invalid4 as _),              // GSSetSamplers
    Method(targets as _),               // OMSetRenderTargets
    Method(blend as _),                 // OMSetBlendState
    Method(depth_state as _),           // OMSetDepthStencilState
    Method(bind_outputs as _),          // SOSetTargets
    Method(auto10 as _),                // DrawAuto
    Method(set_rasterizer10 as _),      // RSSetState
    Method(set_viewport10 as _),        // RSSetViewports
    Method(set_scissors10 as _),        // RSSetScissorRects
    Method(region as _),                // CopySubresourceRegion
    Method(copy10 as _),                // CopyResource
    Method(upload as _),                // UpdateSubresource
    Method(clear as _),                 // ClearRenderTargetView
    Method(clear_depth10 as _),         // ClearDepthStencilView
    Method(mips as _),                  // GenerateMips
    Method(resolve10 as _),             // ResolveSubresource
    Method(read_constants::<1> as _),   // VSGetConstantBuffers
    Method(read_resources::<0> as _),   // PSGetShaderResources
    Method(bound::<0> as _),            // PSGetShader
    Method(read_samplers::<0> as _),    // PSGetSamplers
    Method(bound::<1> as _),            // VSGetShader
    Method(read_constants::<0> as _),   // PSGetConstantBuffers
    Method(get_input as _),             // IAGetInputLayout
    Method(read_vertices as _),         // IAGetVertexBuffers
    Method(read_indices as _),          // IAGetIndexBuffer
    Method(read_constants::<2> as _),   // GSGetConstantBuffers
    Method(bound::<2> as _),            // GSGetShader
    Method(read_topology as _),         // IAGetPrimitiveTopology
    Method(read_resources::<1> as _),   // VSGetShaderResources
    Method(read_samplers::<1> as _),    // VSGetSamplers
    Method(get_pred as _),              // GetPredication
    Method(invalid4 as _),              // GSGetShaderResources
    Method(invalid4 as _),              // GSGetSamplers
    Method(read_targets as _),          // OMGetRenderTargets
    Method(read_blend as _),            // OMGetBlendState
    Method(read_depth as _),            // OMGetDepthStencilState
    Method(read_outputs as _),          // SOGetTargets
    Method(get_rasterizer10 as _),      // RSGetState
    Method(get_viewport10 as _),        // RSGetViewports
    Method(get_scissors10 as _),        // RSGetScissorRects
    Method(reason as _),                // GetDeviceRemovedReason
    Method(unsupported2 as _),          // SetExceptionMode
    Method(zero as _),                  // GetExceptionMode
    Method(unsupported4 as _),          // GetPrivateData
    Method(unsupported4 as _),          // SetPrivateData
    Method(unsupported3 as _),          // SetPrivateDataInterface
    Method(reset as _),                 // ClearState
    Method(flush10 as _),               // Flush
    Method(buffer10 as _),              // CreateBuffer
    Method(reject4 as _),               // CreateTexture1D
    Method(texture as _),               // CreateTexture2D
    Method(reject4 as _),               // CreateTexture3D
    Method(create_view::<8> as _),      // CreateShaderResourceView
    Method(create_view::<32> as _),     // CreateRenderTargetView
    Method(create_view::<64> as _),     // CreateDepthStencilView
    Method(layout as _),                // CreateInputLayout
    Method(create_shader::<1> as _),    // CreateVertexShader
    Method(create_shader::<2> as _),    // CreateGeometryShader
    Method(create_stream10 as _),       // CreateGeometryShaderWithStreamOutput
    Method(create_shader::<0> as _),    // CreatePixelShader
    Method(create_blend10 as _),        // CreateBlendState
    Method(create_depth_state as _),    // CreateDepthStencilState
    Method(create_rasterizer as _),     // CreateRasterizerState
    Method(create_sampler as _),        // CreateSamplerState
    Method(create_query::<false> as _), // CreateQuery
    Method(create_query::<true> as _),  // CreatePredicate
    Method(reject3 as _),               // CreateCounter
    Method(format_support as _),        // CheckFormatSupport
    Method(quality_levels as _),        // CheckMultisampleQualityLevels
    Method(counter_info as _),          // CheckCounterInfo
    Method(unsupported10 as _),         // CheckCounter
    Method(flags as _),                 // GetCreationFlags
    Method(reject4 as _),               // OpenSharedResource
    Method(invalid3 as _),              // SetTextFilterSize
    Method(invalid3 as _),              // GetTextFilterSize
    Method(create_view::<8> as _),      // CreateShaderResourceView1
    Method(create_blend as _),          // CreateBlendState1
    Method(feature_level as _),         // GetFeatureLevel
];

pub(in crate::dxgi::d3d11) static TEN_BUFFER_TABLE: [Method; 13] = [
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
    Method(map_buffer10 as _),        // Map
    Method(unmap_buffer10 as _),      // Unmap
    Method(buffer_desc10 as _),       // GetDesc
];

pub(in crate::dxgi::d3d11) static TEN_TEXTURE_TABLE: [Method; 13] = [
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
    Method(map_texture10 as _),       // Map
    Method(unmap_texture10 as _),     // Unmap
    Method(description as _),         // GetDesc
];
