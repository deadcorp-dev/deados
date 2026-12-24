//! d3d12.h COM slot order. Preserve 64-bit arguments on i386, floating
//! argument registers on AMD64 and the explicit structure result pointers
//! in the SDK C vtables. Unimplemented recording methods fail at Close.
use super::*;

macro_rules! table {
    ($($method:path),* $(,)?)=>{[
        Method(query as _),Method(add as _),Method(release as _),
        Method(get_data as _),Method(set_data as _),Method(set_interface as _),Method(set_name as _),
        $(Method($method as _)),*
    ]}
}

// The last argument of these factory calls is an optional output.
macro_rules! reject {
    ($name:ident,$($arg:ty),*)=>{
        unsafe extern "system" fn $name(_:*mut Device,$(_:$arg,)* out:Out)->i32{
            if !out.is_null(){unsafe{out.write(ptr::null_mut());}}
            UNSUPPORTED
        }
    }
}
reject!(reject3, usize, usize);
reject!(reject5, usize, usize, usize, usize);
reject!(placed, usize, u64, usize, u32, usize, usize);
unsafe extern "system" fn unavailable(_: *mut Header, _: usize) -> i32 {
    UNSUPPORTED
}
unsafe extern "system" fn unavailable2(_: *mut Header, _: usize, _: usize) -> i32 {
    UNSUPPORTED
}

macro_rules! device_error{
    ($name:ident,$($arg:ty),*)=>{
        unsafe extern "system" fn $name(d:*mut Device,$(_:$arg),*){
            let _guard=lock();
            unsafe{fail(d,UNSUPPORTED)}
        }
    }
}
device_error!(invalid7, usize, usize, usize, usize, usize, usize, usize);

pub(super) static SIGNATURE_TABLE: [Method; 8] = table!(parent);
pub(super) static ROOT_TABLE: [Method; 8] = table!(parent);
pub(super) static PIPELINE_TABLE: [Method; 9] = table!(parent, pipeline::cached);

pub(super) static DEVICE_TABLE: [Method; 44] = table!(
    nodes,
    commands::queue,
    commands::allocator,
    pipeline::pipeline,
    pipeline::compute,
    commands::list,
    feature,
    views::create,
    views::increment,
    pipeline::root,
    views::cbv,
    views::srv,
    views::uav,
    views::rtv,
    views::dsv,
    views::sampler,
    views::copy_ranges,
    views::copy_simple,
    resource::info,
    resource::custom,
    resource::create,
    reject3, // CreateHeap
    placed,
    reject5, // CreateReservedResource
    reject5, // CreateSharedHandle
    reject3, // OpenSharedHandle
    reject3, // OpenSharedHandleByName
    unavailable2,
    unavailable2, // residency
    fence::create,
    reason,
    resource::footprints,
    reject3, // CreateQueryHeap
    unavailable,
    indirect::create,
    invalid7, // GetResourceTiling
    luid,
);

macro_rules! queue_error{
    ($name:ident,$($arg:ty),*)=>{
        unsafe extern "system" fn $name(q:*mut Header,$(_:$arg),*){
            let _guard=lock();
            unsafe{fail((*q).owner,UNSUPPORTED)}
        }
    }
}
queue_error!(
    tiles, usize, usize, usize, usize, usize, usize, usize, usize, usize, usize
);
queue_error!(copy_tiles, usize, usize, usize, usize, usize, usize);
// Markers carry debugger metadata only. There is no attached profiler.
unsafe extern "system" fn marker(_: *mut Header, _: u32, _: *const u8, _: u32) {}
unsafe extern "system" fn end_event(_: *mut Header) {}

pub(super) static QUEUE_TABLE: [Method; 19] = table!(
    parent,
    tiles,
    copy_tiles,
    commands::execute,
    marker,
    marker,
    end_event,
    commands::signal,
    commands::wait,
    unavailable,
    unavailable2,
    commands::description
);
pub(super) static ALLOCATOR_TABLE: [Method; 9] = table!(parent, commands::recycle);
pub(super) static FENCE_TABLE: [Method; 11] =
    table!(parent, fence::value, fence::on_completion, fence::signal);
pub(super) static HEAP_TABLE: [Method; 11] =
    table!(parent, views::description, views::cpu, views::gpu);
pub(super) static RESOURCE_TABLE: [Method; 15] = table!(
    parent,
    resource::map,
    resource::unmap,
    resource::describe,
    resource::address,
    resource::subresource,
    resource::subresource,
    resource::heap
);
macro_rules! unsupported{
    ($name:ident,$($arg:ty),*)=>{
        unsafe extern "system" fn $name(l:*mut List,$(_:$arg),*){
            unsafe{commands::unsupported(l)}
        }
    }
}
unsupported!(no1, usize);
unsupported!(no2, usize, usize);
unsupported!(no3, usize, usize, usize);
unsupported!(no5, usize, usize, usize, usize, usize);
unsupported!(tile_copy, usize, usize, usize, usize, u64, u32);
unsupported!(root_address, u32, u64);
unsupported!(clear_view, u64, usize, usize, usize, u32, usize);
unsupported!(resolve_query, usize, u32, u32, u32, usize, u64);
unsupported!(predicate, usize, u64, u32);

pub(super) static LIST_TABLE: [Method; 60] = table!(
    parent,
    commands::kind,
    commands::close,
    commands::reset,
    graphics::clear_state,
    graphics::draw,
    graphics::indexed,
    commands::dispatch,
    commands::copy,
    commands::texture,
    commands::whole,
    tile_copy,
    no5,
    graphics::topology,
    graphics::viewports,
    graphics::scissors,
    graphics::blend_factor,
    graphics::stencil_ref,
    graphics::pipeline,
    commands::barriers,
    no1,
    graphics::heaps,
    graphics::root::<true>,
    graphics::root::<false>,
    graphics::table::<true>,
    graphics::table::<false>,
    graphics::constant::<true>,
    graphics::constant::<false>,
    graphics::constants::<true>,
    graphics::constants::<false>,
    graphics::constant_buffer::<true>,
    graphics::constant_buffer::<false>,
    graphics::buffer_address::<true, false>,
    graphics::buffer_address::<false, false>,
    graphics::buffer_address::<true, true>,
    root_address,
    graphics::indices,
    graphics::vertex_buffers,
    no3,
    graphics::targets,
    commands::clear_depth,
    commands::clear,
    clear_view,
    clear_view,
    no2,
    no3,
    no3,
    resolve_query,
    predicate,
    marker,
    marker,
    end_event,
    commands::indirect
);
