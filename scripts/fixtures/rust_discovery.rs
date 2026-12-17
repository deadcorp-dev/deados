//! Reloadable Intel 6300 discovery policy. Keep opaque SSID bytes, merge
//! identical names across bands and never publish an interrupted pass.
use super::wlan_abi::*;

fn merge(out: &mut Survey, band: u8) -> Result<(), u32> {
    let b = &out.current;
    if b.band != band
        || b.truncated > 1
        || b.channels == 0
        || b.channels > if band == GHZ5 { 9 } else { 13 }
        || b.count as usize > b.names.len()
        || u32::from(b.count) > b.pairs
    {
        return Err(13);
    }
    'names: for name in b.names.iter().take(b.count as usize) {
        let len = name.len as usize;
        if !(1..=32).contains(&len)
            || name.bands != band
            || name.bytes.iter().take(len).all(|c| *c == 0)
        {
            return Err(13);
        }
        let used = out.count as usize;
        // A maximum of 24 entries. Keep the list in raw byte order so
        // repeated scans are comparable even when beacon order changes.
        let mut pending = *name;
        for entry in out.names.iter_mut().take(used) {
            let order = entry
                .bytes
                .iter()
                .take(entry.len as usize)
                .cmp(pending.bytes.iter().take(pending.len as usize));
            match order {
                core::cmp::Ordering::Equal => {
                    entry.bands |= pending.bands;
                    continue 'names;
                }
                core::cmp::Ordering::Greater => core::mem::swap(entry, &mut pending),
                core::cmp::Ordering::Less => {}
            }
        }
        *out.names.get_mut(used).ok_or(122u32)? = pending;
        out.count += 1;
    }
    if b.truncated != 0 {
        out.truncated |= band;
    }
    out.completed |= band;
    Ok(())
}

/// # Safety
/// The caller supplies one exclusive initialized Survey and a synchronous
/// worker callback which writes only the selected Batch.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DriverDiscover(out: *mut Survey, listen: Listen) -> u32 {
    if out.is_null() || !out.is_aligned() || unsafe { (*out).size } != size_of::<Survey>() as u32 {
        return 87;
    }
    let out = unsafe { &mut *out };
    if out.version != VERSION {
        return 1306;
    }
    out.count = 0;
    out.completed = 0;
    out.truncated = 0;
    for band in [GHZ5, GHZ2] {
        out.current.band = 0;
        let status = unsafe { listen(band, &mut out.current) };
        let result = if status == 0 {
            merge(out, band)
        } else {
            Err(status)
        };
        if let Err(code) = result {
            out.count = 0;
            out.completed = 0;
            out.truncated = 0;
            return code;
        }
    }
    0
}
const _: Discover = DriverDiscover;
