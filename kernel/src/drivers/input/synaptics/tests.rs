use super::pointer;
use crate::drivers::input::{Decoder, Event, PointerEvent, ps2::MouseFormat};

fn pad() -> Decoder {
    Decoder::new(MouseFormat::Synaptics { stick: true })
}

fn sample(
    d: &mut Decoder,
    ms: u64,
    x: u16,
    y: u16,
    w: u8,
    z: u8,
    buttons: u8,
) -> Option<PointerEvent> {
    let packet = [
        0x80 | (w & 12) << 2 | (w & 2) << 1 | buttons,
        ((y >> 4) as u8 & 0xf0) | ((x >> 8) as u8 & 15),
        z,
        0xc0 | (y >> 7) as u8 & 32 | (x >> 8) as u8 & 16 | (w & 1) << 2 | buttons,
        x as u8,
        y as u8,
    ];
    for &b in &packet[..5] {
        assert_eq!(d.feed_at(0xe1, b, ms), None);
    }
    d.feed_at(0xe1, packet[5], ms).map(|event| {
        let Event::Pointer(p) = event else { panic!() };
        p
    })
}

fn lift(d: &mut Decoder, ms: u64) -> Option<PointerEvent> {
    sample(d, ms, 0, 0, 0, 0, 0)
}

#[test]
fn two_finger_motion_scrolls_in_both_directions_without_pointer_jumps_or_taps() {
    let mut d = pad();
    assert_eq!(sample(&mut d, 0, 3500, 3100, 5, 45, 0), None);
    assert_eq!(sample(&mut d, 20, 4400, 4150, 0, 60, 0), None);
    for (ms, y) in [(30, 4120), (40, 4050), (50, 3991)] {
        assert_eq!(sample(&mut d, ms, 4410, y, 0, 60, 0), None);
    }
    assert_eq!(
        sample(&mut d, 60, 4410, 3990, 0, 60, 0),
        Some(pointer(0, 0, -1, 0))
    );
    assert_eq!(
        sample(&mut d, 80, 4400, 4310, 0, 60, 0),
        Some(pointer(0, 0, 2, 0))
    );
    assert_eq!(sample(&mut d, 100, 3100, 3200, 5, 35, 0), None);
    assert_eq!(sample(&mut d, 110, 2850, 3100, 5, 35, 0), None);
    assert_eq!(lift(&mut d, 120), None);
    assert_eq!(d.pending(), None);
}

#[test]
fn taps_are_paired_even_when_reporting_stops_after_lift() {
    let mut d = pad();
    for (width, button) in [(5, 1), (0, 2), (1, 4)] {
        assert_eq!(sample(&mut d, 0, 3500, 3100, 5, 45, 0), None);
        assert_eq!(sample(&mut d, 20, 3500, 3100, width, 45, 0), None);
        assert_eq!(sample(&mut d, 40, 3510, 3110, 5, 23, 0), None);
        assert_eq!(lift(&mut d, 70), Some(pointer(0, 0, 0, button)));
        assert_eq!(d.pending(), Some(Event::Pointer(pointer(0, 0, 0, 0))));
        assert_eq!(d.pending(), None);
    }
}

#[test]
fn tap_drag_presses_before_moving_and_releases_on_error() {
    let mut d = pad();
    sample(&mut d, 10, 4080, 4050, 5, 50, 0);
    lift(&mut d, 80).unwrap();
    d.pending().unwrap();
    sample(&mut d, 190, 4080, 4050, 5, 50, 0);
    assert_eq!(
        sample(&mut d, 220, 4160, 4170, 5, 50, 0),
        Some(pointer(0, 0, 0, 1))
    );
    assert_eq!(d.pending(), Some(Event::Pointer(pointer(20, 30, 0, 1))));
    assert_eq!(
        sample(&mut d, 260, 4120, 4170, 5, 50, 0),
        Some(pointer(-10, 0, 0, 1))
    );
    assert_eq!(
        d.feed_at(0xe5, 0xff, 270),
        Some(Event::Pointer(pointer(0, 0, 0, 0)))
    );
    sample(&mut d, 300, 4120, 4170, 5, 50, 0);
    assert_eq!(lift(&mut d, 330), None);
}

#[test]
fn malformed_partial_packets_palms_and_long_holds_do_not_click() {
    let mut d = pad();
    for (i, b) in [0x80, 0x88, 40, 0x00, 0x80, 0x22].into_iter().enumerate() {
        assert_eq!(d.feed_at(0xe1, b, i as u64), None);
    }
    assert_eq!(lift(&mut d, 100), None);
    sample(&mut d, 150, 3100, 2300, 13, 70, 0);
    assert_eq!(sample(&mut d, 165, 3500, 2600, 5, 45, 0), None);
    assert_eq!(lift(&mut d, 200), None);
    sample(&mut d, 230, 3100, 2300, 5, 55, 0);
    assert_eq!(lift(&mut d, 800), None);
    assert_eq!(d.pending(), None);
}

#[test]
fn rejected_jump_cannot_reappear_on_the_next_small_motion() {
    let mut d = pad();
    sample(&mut d, 0, 3200, 3100, 5, 45, 0);
    assert_eq!(sample(&mut d, 10, 4900, 3100, 5, 45, 0), None);
    assert_eq!(sample(&mut d, 20, 4904, 3100, 5, 45, 0), None);
    assert_eq!(
        sample(&mut d, 30, 4980, 3100, 5, 45, 0),
        Some(pointer(20, 0, 0, 0))
    );
    assert_eq!(lift(&mut d, 40), None);
}

#[test]
fn stick_buttons_survive_interleaved_pad_and_keyboard_packets() {
    let mut d = pad();
    assert_eq!(d.feed(0x21, 9), None);
    assert_eq!(
        sample(&mut d, 10, 3400, 2100, 4, 50, 2),
        Some(pointer(0, 0, 0, 2))
    );
    assert!(matches!(d.feed(1, 0x1e), Some(Event::Key(_))));
    assert_eq!(d.feed(0x21, 10), None);
    assert_eq!(d.feed(0x21, 0), Some(Event::Pointer(pointer(10, 0, 0, 3))));
    assert_eq!(lift(&mut d, 80), Some(pointer(0, 0, 0, 1)));
    assert_eq!(
        d.feed(0x25, 0xfe),
        Some(Event::Pointer(pointer(0, 0, 0, 0)))
    );
    assert_eq!(d.pending(), None);
}
