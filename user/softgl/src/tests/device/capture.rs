use super::*;

const TEX: u32 = 0xde1;
const COPY: crate::Command = CopyTexImage(TEX, 0, 0x8058, [2, 3, 6, 4], 0);
static CAPTURE: FrameApi = FrameApi {
    snapshot: |s, rect| {
        log(Call::Snapshot(s, rect));
        Ok(next())
    },
    ..API
};

#[test]
fn live_capture_samples_the_subrect_and_orders_patch_and_delete() {
    static LIVE: FrameApi = FrameApi {
        surface_sampling: || true,
        ..CAPTURE
    };
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&LIVE);
    c.bind_texture(TEX, 7);
    c.parameter(TEX, 0x2801, 0x2601);
    c.submit(&mut s, Clear(0x4100));
    c.submit(&mut s, COPY);
    let calls = take();
    let [
        Call::CreateSurface(16, 16),
        Call::CreateSurface(6, 4),
        Call::Submit(window, _),
    ] = calls[..]
    else {
        panic!("{calls:?}");
    };
    c.submit(&mut s, Enable(TEX, true));
    triangle(&mut c, &mut s, 0., [1.; 3]);
    let calls = take();
    let [Call::Submit(surface, ref flip)] = calls[..] else {
        panic!("{calls:?}")
    };
    assert_ne!(window, surface);
    let draws = commands(flip);
    assert_eq!(draws[0].1[7], f::SURFACE_VIEW | window);
    let uv: Vec<_> = draws[1]
        .1
        .chunks_exact(f::VERTEX_WORDS)
        .map(|v| [v[5], v[6]].map(f32::from_bits))
        .collect();
    assert_eq!(uv, [[0.125, 0.8125], [0.875, 0.8125], [0.125, 0.3125]]);
    c.submit(&mut s, CopyTexSubImage(TEX, 0, [1, 2], [4, 6, 3, 2]));
    triangle(&mut c, &mut s, 0., [1.; 3]);
    c.delete_texture(7);
    let calls = take();
    let [
        Call::Submit(a, ref old),
        Call::Submit(b, ref patch),
        Call::Submit(d, ref new),
        Call::ReleaseSurface(released),
    ] = calls[..]
    else {
        panic!("{calls:?}");
    };
    assert_eq!((a, b, d, released), (window, surface, window, surface));
    for draw in [old, new] {
        assert_eq!(commands(draw)[0].1[7], f::SURFACE_VIEW | surface);
    }
    let state = commands(patch)[0].1;
    assert_eq!(state[7], f::SURFACE_VIEW | window);
    assert_eq!(state[3..5], [1 | 2 << 16, 4 | 4 << 16]);
    assert!(frame::flush_device());
    assert!(take().is_empty());
    assert_eq!(c.take_error(), 0);
    let stats = frame::frame_stats();
    assert_eq!((stats.snapshots, stats.reads, stats.textures), (0, 0, 0));
}

fn setup() -> (crate::Context, crate::Surface, u32) {
    let (mut c, mut s) = target();
    s.enable_device(&CAPTURE);
    c.bind_texture(TEX, 7);
    c.parameter(TEX, 0x2801, 0x2601);
    c.submit(&mut s, Clear(0x4100));
    c.submit(&mut s, COPY);
    assert_eq!(c.take_error(), 0);
    let calls = take();
    let [
        Call::CreateSurface(16, 16),
        Call::Submit(window, _),
        Call::Snapshot(source, [2, 9, 6, 4]),
        Call::CreateSurface(6, 4),
    ] = calls[..]
    else {
        panic!("{calls:?}");
    };
    assert_eq!(source, window);
    (c, s, window)
}

#[test]
fn sampling_keeps_the_view_alive_through_delete_and_submit() {
    let _serial = begin();
    let (mut c, mut s, window) = setup();
    c.submit(&mut s, Enable(TEX, true));
    triangle(&mut c, &mut s, 0., [1.; 3]);
    triangle(&mut c, &mut s, 0., [1.; 3]);
    let calls = take();
    let [
        Call::Submit(surface, ref words),
        Call::ReleaseTexture(source),
        Call::Snapshot(view, [0, 0, 6, 4]),
    ] = calls[..]
    else {
        panic!("{calls:?}");
    };
    assert_ne!(window, surface);
    assert_eq!(surface, view);
    let flip = commands(words);
    assert_eq!(flip[0].1[7], source);
    assert_eq!(flip[1].1.len(), frame::TRIANGLE);
    c.delete_texture(7);
    assert_eq!(take(), [Call::ReleaseSurface(surface)]);
    assert!(frame::flush_device());
    let calls = take();
    let [Call::Submit(out, ref words), Call::ReleaseTexture(sampled)] = calls[..] else {
        panic!("{calls:?}");
    };
    assert_eq!(out, window);
    assert_eq!(commands(words)[0].1[7], sampled);
    let stats = frame::frame_stats();
    assert_eq!((stats.snapshots, stats.reads, stats.textures), (2, 0, 0));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn patch_submits_the_old_view_then_samples_the_new_one_without_readback() {
    let _serial = begin();
    let (mut c, mut s, window) = setup();
    c.submit(&mut s, Enable(TEX, true));
    triangle(&mut c, &mut s, 0., [1.; 3]);
    let calls = take();
    let [
        Call::Submit(surface, _),
        Call::ReleaseTexture(_),
        Call::Snapshot(_, _),
    ] = calls[..]
    else {
        panic!("{calls:?}");
    };
    c.submit(&mut s, CopyTexSubImage(TEX, 0, [1, 2], [4, 6, 3, 2]));
    let calls = take();
    let [
        Call::Submit(out, ref words),
        Call::Snapshot(src, [4, 8, 3, 2]),
    ] = calls[..]
    else {
        panic!("{calls:?}");
    };
    assert_eq!((out, src), (window, window));
    let old = commands(words)[0].1[7];
    triangle(&mut c, &mut s, 0., [1.; 3]);
    let calls = take();
    let [
        Call::Submit(dest, ref patch),
        Call::ReleaseTexture(source),
        Call::ReleaseTexture(view),
        Call::Snapshot(new, [0, 0, 6, 4]),
    ] = calls[..]
    else {
        panic!("{calls:?}");
    };
    assert_eq!((dest, new), (surface, surface));
    assert_eq!(view, old);
    let state = commands(patch)[0].1;
    assert_ne!(state[0] & f::SCISSOR, 0);
    assert_eq!(state[3..5], [1 | 2 << 16, 4 | 4 << 16]);
    assert_eq!(state[7], source);
    assert!(frame::flush_device());
    let calls = take();
    let [Call::Submit(out, ref words)] = calls[..] else {
        panic!("{calls:?}");
    };
    assert_eq!(out, window);
    assert_ne!(commands(words)[0].1[7], old);
    let stats = frame::frame_stats();
    assert_eq!((stats.snapshots, stats.reads, stats.textures), (4, 0, 0));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn replacing_an_unused_copy_discards_the_pending_flip() {
    let _serial = begin();
    let (mut c, _s, _) = setup();
    c.image(TEX, 0, 0x8058, [2, 2], 0, |_, _| [66; 4]);
    assert!(frame::flush_device());
    let calls = take();
    assert!(
        matches!(
            calls[..],
            [Call::ReleaseTexture(_), Call::ReleaseSurface(_)]
        ),
        "{calls:?}"
    );
    assert_eq!(c.texture_read(TEX, 0).unwrap().color(1), [66; 4]);
}

#[test]
fn attachment_reads_resolve_exactly_once_and_return_storage_for_edits() {
    let _serial = begin();
    let (mut c, mut s, _) = setup();
    let mut fbo = 0;
    c.gen_framebuffers(1, |_, name| fbo = name);
    c.bind_framebuffer(0x8d40, fbo);
    c.framebuffer_texture_2d(0x8d40, 0x8ce0, TEX, 7, 0);
    assert_eq!(c.framebuffer_status(0x8d40), 0x8cd5);
    assert!(take().is_empty());
    let texel = [0x30, 0x20, 0x10, 0xff];
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(1, 0), texel));
    c.sub_image(TEX, 0, [0, 0], [1, 1], |_, _| [7; 4]);
    let pixels = c.texture_read(TEX, 0).unwrap();
    assert_eq!(pixels.color(0), [7; 4]);
    assert_eq!(pixels.color(23), texel);
    assert_eq!(c.take_error(), 0);
    let calls = take();
    assert!(
        matches!(calls[..], [Call::Submit(h, _), Call::ReleaseTexture(_),
        Call::Read(r, f::COLOR), Call::ReleaseSurface(t)] if h == r && r == t),
        "{calls:?}"
    );
}

#[test]
fn failed_read_never_exposes_unwritten_bytes_or_applies_an_edit() {
    let _serial = begin();
    let (mut c, _s, _) = setup();
    FAIL_OFFSCREEN.store(4, Relaxed);
    assert!(c.texture_read(TEX, 0).is_none());
    assert_eq!(c.take_error(), crate::INVALID_OPERATION);
    c.sub_image(TEX, 0, [0, 0], [1, 1], |_, _| panic!("must not edit"));
    assert_eq!(c.take_error(), crate::INVALID_OPERATION);
    c.delete_texture(7);
    let calls = take();
    assert!(
        matches!(calls[..], [Call::Submit(h, _), Call::ReleaseTexture(_),
        Call::Read(r, f::COLOR), Call::ReleaseSurface(t)] if h == r && r == t),
        "{calls:?}"
    );
    assert!(frame::frame_stats().failed);
}

#[test]
fn failed_source_copy_preserves_the_previous_level() {
    static BROKEN: FrameApi = FrameApi {
        snapshot: |_, _| Err(()),
        ..API
    };
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&BROKEN);
    c.bind_texture(TEX, 7);
    c.image(TEX, 0, 0x8058, [2, 2], 0, |_, _| [81; 4]);
    c.submit(&mut s, Clear(0x4100));
    c.submit(&mut s, COPY);
    assert_eq!(c.take_error(), crate::INVALID_OPERATION);
    assert!(!s.device_active());
    assert_eq!(c.texture_read(TEX, 0).unwrap().color(3), [81; 4]);
    assert_eq!(c.texture_read_size(TEX, 0, 0x1908), Some([2, 2]));
    assert_eq!(frame::frame_stats().reads, 0);
}

#[test]
fn no_private_surface_releases_the_snapshot_and_reads_the_window_once() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&CAPTURE);
    c.submit(&mut s, Clear(0x4100));
    FAIL_OFFSCREEN.store(1, Relaxed);
    c.submit(&mut s, COPY);
    assert_eq!(c.take_error(), 0);
    assert_eq!(
        c.texture_read(TEX, 0).unwrap().color(23),
        [0x30, 0x20, 0x10, 255]
    );
    let calls = take();
    assert!(
        matches!(calls[..], [Call::CreateSurface(16, 16), Call::Submit(w, _),
        Call::Snapshot(s, _), Call::CreateSurface(6, 4), Call::ReleaseTexture(_),
        Call::Read(r, f::COLOR)] if w == s && s == r),
        "{calls:?}"
    );
}
