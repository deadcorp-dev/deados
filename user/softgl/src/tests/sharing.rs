use crate::{Context, SamplerValue};

struct Pair {
    active: Context,
    other: Context,
}

impl Pair {
    fn new() -> Self {
        Self {
            active: Context::new(8, 8),
            other: Context::new(0, 0),
        }
    }

    fn switch(&mut self) -> &mut Context {
        // SAFETY: only active is used between transfers of the same tables.
        unsafe { self.active.transfer_shared(&mut self.other, false) };
        core::mem::swap(&mut self.active, &mut self.other);
        &mut self.active
    }

    fn retire(mut self) -> Context {
        // SAFETY: this consumes the pair and drops the former owner.
        unsafe { self.active.transfer_shared(&mut self.other, true) };
        self.other
    }
}

#[test]
fn shared_contexts_keep_texture_selectors_and_parked_coordinate_buffers_local() {
    use crate::{Command::Enable, Surface};
    let mut group = Pair::new();
    let mut s = Surface::default();
    let a = &mut group.active;
    let mut vao = 0;
    a.gen_vertex_arrays(1, |_, name| vao = name);
    a.bind_vertex_array(vao);
    a.client_active_texture(0x84c7);
    a.active_texture(0x84c7);
    a.submit(&mut s, Enable(0xde1, true));
    a.environment(0x2300, 0x2200, SamplerValue::Integer(0x104));
    a.bind_buffer(0x8892, 5);
    a.buffer_data(0x8892, 4, 0x88e4, |b| {
        b.copy_from_slice(&0.75f32.to_ne_bytes())
    });
    a.pointer(0x8078, 1, 0x1406, 0, core::ptr::null());
    a.client(0x8078, true);
    a.bind_buffer(0x8892, 0);
    a.bind_vertex_array(0);
    assert!(!a.is_enabled(0x8078));

    let b = group.switch();
    assert_eq!(b.query(0x84e1).unwrap().0[0], 0x84c0);
    b.active_texture(0x84c7);
    assert!(!b.is_enabled(0xde1));
    assert_eq!(
        b.texture_environment(0x2300, 0x2200).unwrap().integers()[0],
        0x2100
    );
    b.delete_buffer(5);
    b.bind_buffer(0x8892, 5);
    b.buffer_data(0x8892, 4, 0x88e4, |bytes| bytes.fill(0));

    let a = group.switch();
    assert_eq!(a.query(0x84e1).unwrap().0[0], 0x84c7);
    assert!(a.is_enabled(0xde1));
    assert_eq!(
        a.texture_environment(0x2300, 0x2200).unwrap().integers()[0],
        0x104
    );
    a.bind_vertex_array(vao);
    assert!(a.is_enabled(0x8078));
    // SAFETY: the retained buffer has one complete float at byte offset zero.
    unsafe { a.element(&mut s, 0) };
    assert_eq!(a.float_values(0xb03).unwrap().0[..4], [0.75, 0., 0., 1.]);
    // SAFETY: there are no client pointers. The out-of-range buffer
    // fetch must preserve the previous current coordinate.
    unsafe { a.draw(&mut s, 0, 1, 1, None) };
    assert_eq!(a.take_error(), crate::INVALID_OPERATION);
    assert_eq!(a.float_values(0xb03).unwrap().0[0], 0.75);
    a.delete_vertex_arrays(1, |_| vao);
    assert_eq!(a.take_error(), 0);
    let mut b = group.retire();
    b.delete_buffer(5);
    assert!(b.can_join_group());
}

#[test]
fn shared_buffers_preserve_mappings_and_inactive_vertex_arrays() {
    let mut group = Pair::new();
    let a = &mut group.active;
    let mut vao = 0;
    a.gen_vertex_arrays(1, |_, name| vao = name);
    a.bind_vertex_array(vao);
    a.bind_buffer(0x8893, 5);
    a.buffer_data(0x8893, 4, 0x88e4, |b| b.copy_from_slice(b"data"));
    let address = a.map_buffer(0x8893, 0x88ba);
    assert!(!address.is_null());
    a.bind_vertex_array(0);

    let b = group.switch();
    assert!(!b.is_vertex_array(vao));
    b.bind_buffer(0x8892, 5);
    assert_eq!(b.buffer_pointer(0x8892, 0x88bd), Some(address));
    assert!(b.unmap_buffer(0x8892));
    b.delete_buffer(5);
    b.bind_buffer(0x8892, 5);
    b.buffer_data(0x8892, 7, 0x88e4, |b| b.fill(9));

    let a = group.switch();
    a.bind_vertex_array(vao);
    assert_eq!(a.buffer_parameter(0x8893, 0x8764), Some(4));
    a.buffer_sub_data(0x8893, 0, 4, |b| assert_eq!(b, b"data"));
    a.delete_vertex_arrays(1, |_| vao);
    assert_eq!(a.take_error(), 0);
    let mut b = group.retire();
    assert_eq!(b.buffer_parameter(0x8892, 0x8764), Some(7));
    b.delete_buffer(5);
    assert!(b.can_join_group());
}

#[test]
fn local_framebuffer_keeps_deleted_renderbuffer_and_texture_generations() {
    let mut group = Pair::new();
    let a = &mut group.active;
    let (mut fb, mut rb) = (0, 0);
    a.gen_framebuffers(1, |_, n| fb = n);
    a.bind_framebuffer(0x8d40, fb);
    a.bind_texture(0xde1, 8);
    a.image(0xde1, 0, 0x8058, [2, 2], 0, |_, _| [88; 4]);
    a.framebuffer_texture_2d(0x8d40, 0x8ce0, 0xde1, 8, 0);
    a.bind_texture(0xde1, 0);
    a.gen_renderbuffers(1, |_, n| rb = n);
    a.bind_renderbuffer(0x8d41, rb);
    a.renderbuffer_storage(0x8d41, 0x81a5, 2, 2);
    a.framebuffer_renderbuffer(0x8d40, 0x8d00, 0x8d41, rb);
    assert_eq!(a.framebuffer_status(0x8d40), 0x8cd5);

    let b = group.switch();
    assert!(!b.is_framebuffer(fb));
    b.bind_renderbuffer(0x8d41, rb);
    b.renderbuffer_storage(0x8d41, 0x81a5, 3, 3);
    b.delete_renderbuffers(1, |_| rb);
    b.delete_texture(8);
    b.bind_texture(0xde1, 8);
    b.gen_renderbuffers(1, |_, n| rb = n);
    b.bind_renderbuffer(0x8d41, rb);
    assert_eq!(b.renderbuffer_parameter(0x8d41, 0x8d42), Some(0));

    let a = group.switch();
    assert_eq!(a.framebuffer_status(0x8d40), 0x8cd5);
    assert_eq!(a.renderbuffer_parameter(0x8d41, 0x8d42), Some(3));
    a.bind_renderbuffer(0x8d41, 0);
    assert_eq!(a.framebuffer_status(0x8d40), 0x8cd5);
    assert_eq!(a.take_error(), 0);
    let mut b = group.retire();
    b.delete_renderbuffers(1, |_| rb);
    b.delete_texture(8);
    assert!(b.can_join_group());
}

#[test]
fn bound_sampler_and_texture_survive_deletion_and_name_reuse() {
    let mut group = Pair::new();
    let a = &mut group.active;
    a.bind_texture(0xde1, 9);
    a.image(0xde1, 0, 0x8058, [2, 2], 0, |_, _| [57; 4]);
    a.parameter(0xde1, 0x2801, 0x2601);
    let mut sampler = 0;
    a.gen_samplers(1, |_, n| sampler = n);
    a.sampler_parameter(sampler, 0x2801, SamplerValue::Number(0x2600 as f32));
    a.bind_sampler(0, sampler);
    a.bind_sampler(2, sampler);

    let b = group.switch();
    b.delete_sampler(sampler);
    b.delete_texture(9);
    b.bind_texture(0xde1, 9);
    b.image(0xde1, 0, 0x8058, [1, 1], 0, |_, _| [42; 4]);
    b.bind_texture(0xde1, 1);
    let a = group.switch();
    assert!(!a.is_sampler(sampler));
    let image = a.textures.list_texture(&[]).unwrap();
    assert!(!image.linear);
    assert_eq!(image.levels[0][0], [57; 4]);
    a.bind_sampler(0, 0);
    assert!(a.textures.list_texture(&[]).unwrap().linear);
    a.bind_texture(0xde1, 9);
    assert_eq!(a.texture_level(0xde1, 0, 0x1000), Some(1));
    assert_eq!(a.take_error(), 0);
    let mut b = group.retire();
    b.delete_texture(9);
    b.delete_texture(1);
    assert!(b.can_join_group());
}

#[test]
fn current_program_survives_table_compaction_and_releases_attached_shaders() {
    let mut group = Pair::new();
    let a = &mut group.active;
    let unused = a.programs.create(None).unwrap();
    let id = super::shader::link(
        &mut a.programs,
        "void main(){gl_Position=vec4(0.);}",
        "void main(){gl_FragColor=vec4(1.);}",
    );
    a.programs.select(id).unwrap();
    let b = group.switch();
    assert_eq!(b.programs.current_id(), 0);
    b.programs.delete(unused, false).unwrap();
    b.programs.delete(id, false).unwrap();
    assert!(b.programs.exists(id, false));
    let a = group.switch();
    assert_eq!(a.programs.current_id(), id);
    assert!(a.programs.active().is_some());
    let b = group.retire();
    assert!(!b.programs.exists(id, false));
    assert!(b.can_join_group());
}

#[test]
fn joining_an_initialized_context_drops_private_default_image_registrations() {
    let mut group = Pair::new();
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static RELEASED: AtomicU32 = AtomicU32::new(0);
    // Before wglShareLists both default textures have their own cache entry.
    let register = |ctx: &Context, id| {
        ctx.textures.list_texture(&[]).unwrap().retain_image(
            || Some(id),
            |n| {
                RELEASED.fetch_or(1 << n, Relaxed);
            },
        )
    };
    for (c, byte) in [(&mut group.active, 1u8), (&mut group.other, 2)] {
        c.image(0xde1, 0, 0x8058, [1, 1], 0, |_, _| [byte; 4]);
        assert_eq!(register(c, byte as u32), Some(byte as u32));
        assert!(c.can_join_group());
    }
    let b = group.switch();
    // Release both scarce registrations before requesting another one.
    assert_eq!(RELEASED.load(Relaxed), 6);
    assert_eq!(register(b, 3), Some(3));
    let a = group.switch();
    assert_eq!(a.textures.list_texture(&[]).unwrap().levels[0][0], [1; 4]);
    assert_eq!(register(a, 4), Some(4));
}

#[test]
fn pixel_bindings_are_local_and_retired_buffers_live_until_last_unbind() {
    let mut group = Pair::new();
    let a = &mut group.active;
    a.bind_buffer(0x88eb, 3);
    a.bind_buffer(0x88ec, 3);
    a.pixel_store(0xcf2, 7);
    a.buffer_data(0x88eb, 4, 0x88e1, |b| b.copy_from_slice(b"data"));
    let b = group.switch();
    assert_eq!(b.integer_values(0x88ed).unwrap().0[0], 0);
    assert_eq!(b.integer_values(0x88ef).unwrap().0[0], 0);
    assert_eq!(b.integer_values(0xcf2).unwrap().0[0], 0);
    b.delete_buffer(3);
    b.bind_buffer(0x88eb, 3);
    b.buffer_data(0x88eb, 8, 0x88e1, |b| b.fill(42));
    let a = group.switch();
    assert_eq!(a.integer_values(0xcf2).unwrap().0[0], 7);
    a.bind_buffer(0x88eb, 0);
    a.buffer_sub_data(0x88ec, 0, 4, |b| assert_eq!(b, b"data"));
    assert_eq!(a.take_error(), 0);
    a.bind_buffer(0x88ec, 0);
    let mut b = group.retire();
    assert_eq!(b.buffer_parameter(0x88eb, 0x8764), Some(8));
    b.delete_buffer(3);
    assert!(b.can_join_group());
}

#[test]
fn named_storage_survives_creator_retirement_and_retains_its_permissions() {
    use crate::{BufferTarget::Named, INVALID_OPERATION};
    const ARRAY: u32 = 0x8892;
    let mut group = Pair::new();
    let mut name = 0;
    let a = &mut group.active;
    a.create_buffers(1, |_, id| name = id);
    a.buffer_storage(Named(name), 65, 0xc3, |b| b.fill(11));
    let p = a.map_buffer_range(Named(name), 61, 4, 0xc3);
    assert!(!p.is_null());
    assert_eq!(a.query(0x8894).unwrap().0[0], 0);
    // SAFETY: this is the last four bytes of the live coherent mapping.
    unsafe { p.cast::<[u8; 4]>().write_unaligned(*b"line") };
    let b = group.switch();
    b.bind_buffer(ARRAY, name);
    assert_eq!(b.buffer_pointer(ARRAY, 0x88bd), Some(p));
    b.get_buffer_sub_data(ARRAY, 61, 4, |b| assert_eq!(b, b"line"));
    b.buffer_sub_data(Named(name), 61, 4, |_| panic!("dynamic writes disabled"));
    assert_eq!(b.take_error(), INVALID_OPERATION);
    let a = group.switch();
    assert_eq!(a.query(0x8894).unwrap().0[0], 0);
    let mut b = group.retire();
    assert_eq!(b.buffer_pointer(ARRAY, 0x88bd), Some(p));
    assert_eq!(b.buffer_parameter(Named(name), 0x8220), Some(0xc3));
    // SAFETY: the same shared object and mapping are still live.
    unsafe { p.add(2).write(b'v') };
    b.get_buffer_sub_data(ARRAY, 61, 4, |b| assert_eq!(b, b"live"));
    assert!(b.unmap_buffer(Named(name)));
    b.delete_buffer(name);
    assert_eq!(b.take_error(), 0);
    assert!(b.can_join_group());
}

#[test]
fn named_updates_resolve_live_textures_while_a_retired_generation_is_bound() {
    use crate::Texture::Named;
    let mut group = Pair::new();
    let a = &mut group.active;
    a.bind_texture(0xde1, 1);
    a.texture_storage(0xde1, 1, 0x8058, [4, 2]);
    a.sub_image(Named(1), 0, [0; 2], [4, 2], |_, _| [91; 4]);
    let b = group.switch();
    b.delete_texture(1);
    b.create_textures(0xde1, 2, |i, name| assert_eq!(name, i as u32 + 1));
    b.texture_storage(Named(1), 1, 0x8058, [1, 1]);
    let a = group.switch();
    a.sub_image(Named(1), 0, [0; 2], [1, 1], |_, _| [17; 4]);
    assert_eq!(a.texture_read(0xde1, 0).unwrap().color(0), [91; 4]);
    assert_eq!(a.texture_read(Named(1), 0).unwrap().color(0), [17; 4]);
    a.bind_textures(0, 2, |i| i as u32 + 1);
    assert_eq!(a.texture_read(0xde1, 0).unwrap().color(0), [17; 4]);
    a.active_texture(0x84c1);
    assert_eq!(a.textures.binding(), 2);
    assert_eq!(a.take_error(), 0);
    let mut b = group.retire();
    b.delete_texture(1);
    b.delete_texture(2);
    assert!(b.can_join_group());
}

#[test]
fn shared_list_offsets_use_the_calling_context_base() {
    use crate::{Command::*, Surface};
    let mut pair = Pair::new();
    let mut s = Surface::default();
    let c = &mut pair.active;
    c.submit(&mut s, ListBase(10));
    for (id, v) in [(11, 1), (21, 2)] {
        c.new_list(id, 0x1300);
        c.submit(&mut s, ListBase(v));
        c.end_list();
    }
    c.new_list(3, 0x1300);
    // SAFETY: one unsigned byte offset is copied during compilation.
    unsafe { c.call_lists(&mut s, 1, 0x1401, [1u8].as_ptr()) };
    c.end_list();
    let other = pair.switch();
    assert_eq!(other.list_base, 0);
    other.submit(&mut s, ListBase(20));
    other.submit(&mut s, Call(3));
    assert_eq!(other.list_base, 2);
    let mut survivor = pair.retire();
    assert_eq!(survivor.list_base, 10);
    survivor.submit(&mut s, Call(3));
    assert_eq!(survivor.list_base, 1);
}

#[test]
fn parked_storage_and_counter_ranges_keep_their_own_generation() {
    let mut pair = Pair::new();
    let a = &mut pair.active;
    a.bind_buffer(0x90d2, 5);
    a.buffer_data(0x90d2, 32, 0x88e8, |b| b.fill(7));
    a.bind_indexed_buffers(0x90d2, 0, 3, |_| (5, Some((8, 24))));
    a.bind_indexed_buffer(0x92c0, 0, 5, None);
    let b = pair.switch();
    assert_eq!(b.indexed_query(0x90d3, 0).unwrap().0[0], 0);
    b.delete_buffer(5);
    b.bind_buffer(0x90d2, 5);
    b.buffer_data(0x90d2, 4, 0x88e8, |b| b.fill(9));
    let a = pair.switch();
    a.buffer_sub_data(0x92c0, 0, 32, |b| assert_eq!(b, &[7; 32]));
    a.bind_buffer(0x90d2, 5);
    a.buffer_sub_data(0x90d2, 0, 4, |b| assert_eq!(b, &[9; 4]));
    a.bind_indexed_buffer(0x92c0, 0, 0, None);
    a.delete_buffer(5);
    assert_eq!(a.take_error(), 0);
    for i in 0..3 {
        assert_eq!(a.indexed_query(0x90d3, i).unwrap().0[0], 5);
        assert_eq!(a.indexed_query(0x90d4, i).unwrap().0[0], 8);
    }
    a.bind_indexed_buffers(0x90d2, 0, 2, |_| (0, None));
    let mut b = pair.retire();
    b.bind_buffer(0x90d2, 0);
    assert!(b.can_join_group());
}

#[test]
fn parked_dispatch_uses_the_original_arguments_and_program() {
    use crate::{ComputeGrid::Indirect, CoverageSource};
    const ARGS: u32 = 0x90ee;
    const STORAGE: u32 = 0x90d2;
    let mut pair = Pair::new();
    let a = &mut pair.active;
    let (s, p) = super::compute::program(
        a,
        r"#version 430
layout(local_size_x=1) in;
layout(std430,binding=0) writeonly buffer Data { uint result[]; };
void main(){ result[gl_GlobalInvocationID.x]=gl_NumWorkGroups.x; }",
    );
    a.bind_buffer(ARGS, 7);
    a.buffer_data(ARGS, 12, 0x88e8, |b| {
        for (w, n) in b.chunks_exact_mut(4).zip([2u32, 1, 1]) {
            w.copy_from_slice(&n.to_le_bytes());
        }
    });
    a.bind_buffer(STORAGE, 9);
    a.bind_indexed_buffer(STORAGE, 0, 9, None);
    a.buffer_data(STORAGE, 8, 0x88e8, |b| b.fill(0));
    assert_eq!(a.take_error(), 0);
    let b = pair.switch();
    assert_eq!(b.query(0x90ef).unwrap().0[0], 0);
    assert_eq!(b.programs.current_id(), 0);
    b.programs.delete(s, true).unwrap();
    b.programs.delete(p, false).unwrap();
    b.delete_buffer(7);
    b.bind_buffer(ARGS, 7);
    b.buffer_data(ARGS, 12, 0x88e8, |b| b.fill(0));
    let a = pair.switch();
    assert_eq!(a.query(0x90ef).unwrap().0[0], 7);
    assert_eq!(a.programs.current_id(), p);
    a.dispatch_compute(Indirect(0), &mut CoverageSource::default());
    a.get_buffer_sub_data(STORAGE, 0, 8, |b| assert_eq!(b, &[2, 0, 0, 0, 2, 0, 0, 0]));
    assert_eq!(a.take_error(), 0);
    a.delete_buffer(9);
    let mut b = pair.retire();
    assert!(!b.programs.exists(p, false));
    assert!(!b.programs.exists(s, true));
    b.get_buffer_sub_data(ARGS, 0, 12, |args| assert_eq!(args, &[0; 12]));
    b.delete_buffer(7);
    assert!(b.can_join_group());
}
