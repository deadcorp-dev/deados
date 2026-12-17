//! Host-side checks of the same freestanding policy compiled on the laptop.
#[path = "fixtures/rust_discovery.rs"]
mod discovery;
#[path = "fixtures/wlan_abi.rs"]
mod wlan_abi;
use discovery::DriverDiscover;
use wlan_abi::*;

fn fresh() -> Survey {
    Survey {
        size: size_of::<Survey>() as u32,
        version: VERSION,
        ..Default::default()
    }
}

unsafe extern "system" fn sample(band: u8, batch: *mut Batch) -> u32 {
    let b = unsafe { &mut *batch };
    b.band = band;
    b.channels = 3;
    b.pairs = 12;
    b.count = 12;
    b.truncated = u8::from(band == GHZ2);
    for (i, entry) in b.names.iter_mut().enumerate() {
        entry.len = 3;
        entry.bytes[..3].copy_from_slice(&[0xff, i as u8, if i == 0 { 0 } else { band }]);
        entry.bytes[3] = band; // bytes beyond the length do not identify a name
        entry.bands = band;
    }
    0
}

#[test]
fn merges_raw_names_across_bands_without_carrying_prior_results() {
    let mut survey = fresh();
    for _ in 0..2 {
        assert_eq!(unsafe { DriverDiscover(&mut survey, sample) }, 0);
        assert_eq!(survey.completed, GHZ2 | GHZ5);
        assert_eq!(survey.truncated, GHZ2);
        assert_eq!(survey.count, 23);
        assert_eq!(survey.names[0].bands, GHZ2 | GHZ5);
        assert_eq!(survey.names[1].bands, GHZ2);
        assert_eq!(survey.names[2].bands, GHZ5);
        for pair in survey.names[..survey.count as usize].windows(2) {
            assert!(pair[0].bytes[..3] < pair[1].bytes[..3]);
        }
    }
}

#[test]
fn second_band_failure_discards_the_first_result() {
    unsafe extern "system" fn interrupted(band: u8, b: *mut Batch) -> u32 {
        if band == GHZ2 {
            return 31;
        }
        unsafe { sample(band, b) }
    }
    let mut survey = fresh();
    assert_eq!(unsafe { DriverDiscover(&mut survey, interrupted) }, 31);
    assert_eq!(
        (survey.count, survey.completed, survey.truncated),
        (0, 0, 0)
    );
}

#[test]
fn rejects_stale_metadata_and_bad_names_before_publication() {
    unsafe extern "system" fn corrupt(band: u8, b: *mut Batch) -> u32 {
        if band != GHZ5 {
            return 31;
        }
        unsafe {
            sample(band, b);
            (*b).names[5].len = 33;
        }
        0
    }
    unsafe extern "system" fn stale(_: u8, _: *mut Batch) -> u32 {
        0
    }
    let mut survey = fresh();
    assert_eq!(unsafe { DriverDiscover(&mut survey, corrupt) }, 13);
    assert_eq!(survey.count, 0);
    assert_eq!(unsafe { DriverDiscover(&mut survey, stale) }, 13);
    survey.version += 1;
    assert_eq!(unsafe { DriverDiscover(&mut survey, sample) }, 1306);
    survey.size -= 1;
    assert_eq!(unsafe { DriverDiscover(&mut survey, sample) }, 87);
    assert_eq!(unsafe { DriverDiscover(core::ptr::null_mut(), sample) }, 87);
}
