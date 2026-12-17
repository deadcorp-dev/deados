//! Linux-only lab check for the 8460p. See docs/audits/wlan.md.
//! Build with rustc --edition 2024 -O scripts/verify_iwl6300.rs.
//! For a read-only check with iwlwifi still bound, pass the debugfs nvm
//! path followed by --channels. The firmware test requires an already
//! detached, powered PCI function, a saved Linux debugfs NVM dump and
//! the original Intel firmware file.
extern crate self as deados_protection;
#[allow(unused_attributes, dead_code)]
#[path = "../crates/protection/src/lib.rs"]
mod protection;
pub use protection::*;
// This lab deliberately exercises only the non-DMA entry point.
#[allow(dead_code)]
#[path = "../kernel/src/drivers/wlan/iwl6300.rs"]
mod iwl;

use iwl::{Registers, WORDS};
use std::{
    fs,
    os::fd::AsRawFd,
    path::Path,
    time::{Duration, Instant},
};

unsafe extern "C" {
    fn mmap(addr: usize, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut u8;
    fn munmap(addr: *mut u8, len: usize) -> i32;
}

struct Bar(*mut u8);
impl Drop for Bar {
    fn drop(&mut self) {
        unsafe {
            munmap(self.0, 8192);
        }
    }
}

impl Registers for Bar {
    fn read(&mut self, offset: u32) -> u32 {
        assert!((offset <= 0x450 || offset == 0x1de0) && offset % 4 == 0);
        // SAFETY: the exclusively held mapping spans 8192 bytes and the
        // device protocol uses aligned, little-endian 32-bit MMIO.
        unsafe { self.0.add(offset as usize).cast::<u32>().read_volatile() }
    }
    fn write(&mut self, offset: u32, value: u32) {
        assert!(matches!(
            offset,
            0 | 0x08 | 0x20 | 0x24 | 0x2c | 0x34 | 0x40c | 0x410 | 0x418 | 0x444 | 0x448 | 0x44c
        ));
        unsafe {
            self.0
                .add(offset as usize)
                .cast::<u32>()
                .write_volatile(value)
        }
    }
    fn delay_us(&self, n: u32) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_micros(n as u64) {
            std::hint::spin_loop();
        }
    }
}

fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    assert_eq!(
        args.len(),
        3,
        "expected Linux NVM dump and firmware or --channels"
    );
    let data = fs::read_to_string(&args[1]).unwrap();
    let bytes: Vec<u8> = data
        .lines()
        .skip(1)
        .flat_map(|l| {
            l.split_whitespace()
                .skip(1)
                .map(|w| u8::from_str_radix(w, 16).unwrap())
        })
        .collect();
    assert_eq!(bytes.len(), 2 * WORDS);
    let reference: [u16; WORDS] =
        std::array::from_fn(|i| u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]));
    let expected = iwl::decode(&reference).unwrap();
    let (channels_2g, channels_5g) = expected.channels.counts();
    if args[2] == "--channels" {
        for c in expected.channels.iter() {
            println!(
                "{} {} {} {}",
                if c.band_5g { 5 } else { 2 },
                c.number,
                u8::from(c.passive_only),
                u8::from(c.radar)
            );
        }
        return;
    }
    let mut bytes = fs::read(&args[2]).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    assert!(iwl::Image::parse(&bytes).is_none());
    bytes[last] ^= 1;
    let fw = iwl::Image::parse(&bytes).expect("Intel 6000 API 4 firmware");

    let pci = Path::new("/sys/bus/pci/devices/0000:24:00.0");
    for (name, value) in [
        ("vendor", "0x8086"),
        ("device", "0x4238"),
        ("subsystem_vendor", "0x8086"),
        ("subsystem_device", "0x1111"),
        ("revision", "0x3e"),
        ("class", "0x028000"),
        ("power_state", "D0"),
    ] {
        assert_eq!(fs::read_to_string(pci.join(name)).unwrap().trim(), value);
    }
    assert!(!pci.join("driver").try_exists().unwrap());
    let config = fs::read(pci.join("config")).unwrap();
    assert_eq!(config[4] & 6, 2, "memory decode on, bus mastering off");
    let f = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(pci.join("resource0"))
        .unwrap();
    assert_eq!(f.metadata().unwrap().len(), 8192);
    // SAFETY: interactive lab test under exclusive ownership of the exact
    // unbound device above. MAP_SHARED and PROT_READ | PROT_WRITE on x86-64.
    let ptr = unsafe { mmap(0, 8192, 3, 1, f.as_raw_fd(), 0) };
    assert_ne!(ptr as isize, -1);
    let mut mm = Bar(ptr);
    let mut words = [0; WORDS];
    let start = Instant::now();
    iwl::read_shadow(&mut mm, &mut words).unwrap();
    assert!(words == reference);
    assert_eq!(iwl::decode(&words).unwrap(), expected);
    println!(
        "NVM matched in {:?}, channels {}/{}",
        start.elapsed(),
        channels_2g,
        channels_5g
    );
    assert!(iwl::radio_allowed(&mut mm).unwrap(), "RF blocked");
    for stage in [iwl::Stage::Init, iwl::Stage::Runtime] {
        assert_eq!(fs::read(pci.join("config")).unwrap()[4] & 6, 2);
        let start = Instant::now();
        let result = iwl::check_scheduler(&mut mm, &fw, stage);
        println!(
            "{stage:?} {result:?}, reset {:x}, int {:x}, gp {:x}",
            mm.read(0x20),
            mm.read(8),
            mm.read(0x24)
        );
        let base = result.unwrap();
        assert_eq!(mm.read(8) & 1, 0);
        assert_eq!(mm.read(0x24) & 12, 0);
        assert_eq!(fs::read(pci.join("config")).unwrap()[4] & 6, 2);
        assert_eq!(mm.read(0x20) & 1, 1);
        println!(
            "{stage:?} ALIVE and empty scheduler {base:#x} verified in {:?}",
            start.elapsed()
        );
    }
}
