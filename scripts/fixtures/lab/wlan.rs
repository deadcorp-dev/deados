//! Discovery worker and paired wireless operations.
//! Hardware, reset and DMA ownership stay in the kernel.
use super::*;
use crate::wlan_abi::*;
use deados_abi as abi;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetModuleHandleA(name: *const u8) -> H;
    fn GetProcAddress(module: H, name: *const u8) -> usize;
    fn LoadLibraryExW(name: *const u16, file: H, flags: u32) -> H;
    fn FreeLibrary(module: H) -> i32;
    fn GetCurrentDirectoryW(capacity: u32, buffer: *mut u16) -> u32;
}

type Lab = unsafe extern "system" fn(u32, *mut abi::WlanLabReport, u32) -> u32;
type Inventory = unsafe extern "system" fn(*mut abi::WlanInventory, u32) -> u32;

fn export(module: H, name: &core::ffi::CStr) -> Result<usize> {
    if module == 0 {
        return Err(126);
    }
    let address = unsafe { GetProcAddress(module, name.as_ptr().cast()) };
    if address == 0 { Err(127) } else { Ok(address) }
}

// Dedicated binary operation on the paired link. Never construct a job
// string, launch a process or put client material in an output record.
pub(super) fn handshake(arg: &[u8], retain: bool) -> Result<u32> {
    let (pmk, ssid) = arg.split_first_chunk::<32>().ok_or(INVALID)?;
    if !(1..=32).contains(&ssid.len()) || ssid.iter().all(|&b| b == 0) || *pmk == [0; 32] {
        return Err(INVALID);
    }
    let module = unsafe { GetModuleHandleA(c"ntdll.dll".as_ptr().cast()) };
    let lab = unsafe { core::mem::transmute::<usize, Lab>(export(module, c"DeadosWlanLab")?) };
    let mut input = abi::WlanHandshake::default();
    input.lookup.len = ssid.len() as u32;
    input.lookup.name[..ssid.len()].copy_from_slice(ssid);
    if unsafe { ProcessPrng(input.nonce.as_mut_ptr(), 32) } == 0 || input.nonce == [0; 32] {
        deados_protection::clear(&mut input.nonce);
        return Err(31);
    }
    input.pmk.copy_from_slice(pmk);
    let code = unsafe {
        lab(
            if retain {
                abi::WLAN_LAB_CONNECT_2G
            } else {
                abi::WLAN_LAB_WPA2_2G
            },
            (&raw mut input).cast(),
            size_of::<abi::WlanHandshake>() as u32,
        )
    };
    let cleared = input.pmk == [0; 32] && input.nonce == [0; 32];
    deados_protection::clear(&mut input.pmk);
    deados_protection::clear(&mut input.nonce);
    if code != 0 {
        return Err(code);
    }
    if !cleared
        || input.lookup.len as usize != ssid.len()
        || &input.lookup.name[..ssid.len()] != ssid
    {
        return Err(13);
    }
    Ok(input.lookup.flags)
}

pub(super) fn dhcp() -> Result<[u8; 44]> {
    let module = unsafe { GetModuleHandleA(c"ntdll.dll".as_ptr().cast()) };
    let lab = unsafe { core::mem::transmute::<usize, Lab>(export(module, c"DeadosWlanLab")?) };
    let mut status = abi::WlanDhcp::default();
    let code = unsafe {
        lab(
            abi::WLAN_LAB_DHCP,
            (&raw mut status).cast(),
            size_of::<abi::WlanDhcp>() as u32,
        )
    };
    if code != 0 {
        return Err(code);
    }
    // SAFETY: the x64 ABI checks the size and offsets of the padding-free
    // integer record. IPv4 addresses are already in network byte order.
    Ok(unsafe { core::mem::transmute::<abi::WlanDhcp, [u8; 44]>(status) })
}

pub(super) fn link_state(disconnect: bool) -> Result<[u8; 20]> {
    let module = unsafe { GetModuleHandleA(c"ntdll.dll".as_ptr().cast()) };
    let lab = unsafe { core::mem::transmute::<usize, Lab>(export(module, c"DeadosWlanLab")?) };
    if disconnect {
        let code = unsafe { lab(abi::WLAN_LAB_DISCONNECT, ptr::null_mut(), 0) };
        if code != 0 {
            return Err(code);
        }
    }
    let mut status = abi::WlanLink::default();
    let code = unsafe {
        lab(
            abi::WLAN_LAB_LINK_STATUS,
            (&raw mut status).cast(),
            size_of::<abi::WlanLink>() as u32,
        )
    };
    if code != 0 {
        return Err(code);
    }
    let mut reply = [0; 20];
    reply[..4].copy_from_slice(&status.state.to_le_bytes());
    reply[4..6].copy_from_slice(&status.aid.to_le_bytes());
    reply[6] = status.channel;
    reply[8..12].copy_from_slice(&status.beacons.to_le_bytes());
    reply[12..16].copy_from_slice(&status.accepted.to_le_bytes());
    reply[16..].copy_from_slice(&status.dropped.to_le_bytes());
    Ok(reply)
}

fn listen(band: u8, batch: &mut Batch) -> Result<()> {
    let (action, ghz) = match band {
        GHZ2 => (abi::WLAN_LAB_LISTEN_2G, 2),
        GHZ5 => (abi::WLAN_LAB_LISTEN_5G, 5),
        _ => return Err(INVALID),
    };
    let module = unsafe { GetModuleHandleA(c"ntdll.dll".as_ptr().cast()) };
    // These private NTDLL exports are absent on Windows. Resolve both
    // before requesting a run and use their exact versioned record sizes.
    let lab = unsafe { core::mem::transmute::<usize, Lab>(export(module, c"DeadosWlanLab")?) };
    let inventory = unsafe {
        core::mem::transmute::<usize, Inventory>(export(module, c"DeadosQueryWlanInventory")?)
    };
    let mut report = abi::WlanLabReport::default();
    let code = unsafe { lab(action, ptr::null_mut(), 0) };
    if code != 0 {
        return Err(code);
    }
    let code = unsafe {
        lab(
            abi::WLAN_LAB_REPORT,
            &mut report,
            size_of::<abi::WlanLabReport>() as u32,
        )
    };
    if code != 0 {
        return Err(code);
    }
    let row = &report.rows[5];
    let p = &row.progress;
    if report.stopped != 0
        || p.stop != 0
        || p.cause != 0
        || row.firmware != abi::WLAN_FW_SCAN_COMPLETE
        || p.flags != abi::WLAN_SCAN_LISTEN | abi::WLAN_SCAN_DONE
        || p.band != ghz
        || p.results == 0
        || p.results != p.expected
    {
        return Err(31);
    }
    let mut data = abi::WlanInventoryV5::default();
    let code = unsafe {
        inventory(
            (&raw mut data).cast(),
            size_of::<abi::WlanInventoryV5>() as u32,
        )
    };
    if code != 0 {
        return Err(code);
    }
    let scan = &data.v4.v3.scan;
    let slot = scan.slot.checked_sub(1).ok_or(13u32)? as usize;
    let current = data.progress.get(slot).ok_or(13u32)?;
    if report.slot != u32::from(scan.slot)
        || current.band != p.band
        || current.flags != p.flags
        || current.stop != 0
        || current.status != p.status
        || current.results != p.results
        || scan.channels != p.results
        || scan.count != row.names
        || data.v4.v3.v2.radios[slot].firmware != abi::WLAN_FW_SCAN_COMPLETE
    {
        return Err(13);
    }
    batch.band = band;
    batch.pairs = p.status;
    batch.channels = scan.channels;
    batch.truncated = scan.truncated;
    batch.count = scan.count;
    for (dst, src) in batch.names.iter_mut().zip(&scan.entries) {
        *dst = Name {
            bytes: src.ssid,
            len: src.len,
            bands: src.bands,
        };
    }
    Ok(())
}

unsafe extern "system" fn tune(band: u8, batch: *mut Batch) -> u32 {
    if batch.is_null() || !batch.is_aligned() {
        return INVALID;
    }
    // The synchronous DLL callback lends the worker a single writable record.
    let batch = unsafe { &mut *batch };
    if let Err(code) = listen(band, batch) {
        return code;
    }
    use core::fmt::Write;
    let mut line = Line {
        bytes: [0; 96],
        used: 0,
    };
    if write!(
        line,
        "{} GHz: {} channels, {} pairs, {} names",
        if band == GHZ5 { "5" } else { "2.4" },
        batch.channels,
        batch.pairs,
        batch.count
    )
    .is_err()
    {
        return 122;
    }
    show(&line.bytes[..line.used]);
    0
}

struct Line {
    bytes: [u8; 96],
    used: usize,
}

impl core::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.used.checked_add(s.len()).ok_or(core::fmt::Error)?;
        self.bytes
            .get_mut(self.used..end)
            .ok_or(core::fmt::Error)?
            .copy_from_slice(s.as_bytes());
        self.used = end;
        Ok(())
    }
}

fn publish(survey: &Survey) -> Result<()> {
    if survey.completed != GHZ2 | GHZ5 || survey.count as usize > survey.names.len() {
        return Err(13);
    }
    // Never put SSIDs in the kernel log. Escape opaque bytes, including
    // control characters and the escape marker, on the inherited pipe.
    for name in survey.names.iter().take(survey.count as usize) {
        let mut line = [0; 144];
        let prefix: &[u8] = match name.bands {
            GHZ2 => b"2.4 GHz  ",
            GHZ5 => b"5 GHz    ",
            3 => b"Dual     ",
            _ => return Err(13),
        };
        let bytes = name.bytes.get(..name.len as usize).ok_or(13u32)?;
        line[..prefix.len()].copy_from_slice(prefix);
        let mut n = prefix.len();
        const HEX: &[u8] = b"0123456789ABCDEF";
        for &c in bytes {
            if (32..127).contains(&c) && c != b'\\' {
                line[n] = c;
                n += 1;
            } else {
                line[n..n + 4].copy_from_slice(&[
                    92,
                    b'x',
                    HEX[(c >> 4) as usize],
                    HEX[(c & 15) as usize],
                ]);
                n += 4;
            }
        }
        show(&line[..n]);
    }
    if survey.truncated != 0 {
        show(b"Additional names omitted by the radio inventory.");
    }
    Ok(())
}

pub(crate) fn worker() -> Result<()> {
    let mut dir = [0; 512];
    let n = unsafe { GetCurrentDirectoryW(512, dir.as_mut_ptr()) } as usize;
    let mut path = [0; 64];
    for (c, &b) in path.iter_mut().zip(br"D:\DLAB\out\driver.dll") {
        *c = b as u16;
    }
    if n != 7 || !(68..=75).contains(&dir[0]) || dir[1..7] != path[1..7] {
        return Err(3);
    }
    path[0] = dir[0];
    let module = unsafe { LoadLibraryExW(path.as_ptr(), 0, 0x800) };
    if module == 0 {
        return Err(unsafe { GetLastError() });
    }
    let mut survey = Survey {
        size: size_of::<Survey>() as u32,
        version: VERSION,
        ..Default::default()
    };
    let result = export(module, c"DriverDiscover").and_then(|address| {
        // The build exports the typed, synchronous driver entry. It has
        // returned and relinquished its callback before FreeLibrary.
        let discover = unsafe { core::mem::transmute::<usize, Discover>(address) };
        let code = unsafe { discover(&mut survey, tune) };
        if code == 0 { Ok(()) } else { Err(code) }
    });
    if unsafe { FreeLibrary(module) } == 0 {
        return Err(unsafe { GetLastError() });
    }
    result?;
    publish(&survey)?;
    show(b"Discovery complete. Driver unloaded.");
    Ok(())
}
