# Windows to DeadOS development checks

[Operator guide](../DEADCTL.md) · [Rust toolchain checks](rust-host.md)

## Repeatable checks

From the checkout on the Windows build host, use a fresh ISO name.
Run the verification commands sequentially because they share the
compiler staging trees and retained serial output directories.

~~~powershell
cargo test --workspace --lib --locked --offline --target x86_64-pc-windows-msvc
python -B scripts/build.py
python -B scripts/verify_deadctl_host.py
python -B scripts/verify_devlink.py --legacy --dns
python -B scripts/rust_dev_image.py target/DeadOS-0.1.471-DevLink-USB.iso
python -B scripts/verify_deadctl.py --usb --read-only
python -B scripts/verify_deadctl.py --usb --second --abort --no-screen
python -B scripts/verify_deadctl.py --usb --full --iso target/DeadOS-0.1.471-DevLink-USB.iso
~~~

The Windows verifier launches the WSL Debian guest harness. For an
already prepared tree the guest-only commands use python3 -Bu in WSL.
QEMU TCG, BIOS, standard VGA, two CPUs, RTL8139 with user networking
and a SandyBridge CPU model with AES and RDRAND explicitly disabled
exercise the fallback paths. QEMU warns that TCG lacks TSC deadline.
The USB checks attach an emulated high-speed EHCI disk with a disposable
128 MiB FAT32 partition. They omit the writable DOSFS system disk.
No host physical disk, laptop session or real firmware is used.

## Observations

The Windows x64 workspace library run reported 600 passed and 15 ignored.
The portable AES-128 implementation passed the FIPS 197 example and
AES-GCM zero vector, including a failed authentication check. Two
sequential HMAC_DRBG outputs matched an independent Python calculation.
The Windows check exercised disposable media provisioning, overwrite
denial, wrong and correct local command keys, worktree change detection,
streamed output and exit propagation. The Windows control test uses a
local fixture. Actual guest commands use the same Python controller in WSL.

A separate legacy CPU guest completed the external PSK handshake with
the app-server bridge and resolved example.com. The recorded seed
changed after the guest shut down and its check value matched.
The default USB boot mounted the partition read-only, declined to seed
the generator and preserved the entire disk byte for byte. With W selected,
the EHCI mode sense and cache sync probe passed before the writable mount.
The second-volume case assigned D: to VirtIO and E: to USB. The verifier
requested E: explicitly, tested denied screen access, interrupted a transfer
and checked that the process exited with 20121 and its mappings retired.
The old 65,539-byte file survived on disk. Outside-partition guards matched.

The private DevLink-USB ISO is 496,558,080 bytes. SHA-256 is
ca28bef38ed18f92bc82f6231da218710a7ae333ebc8d92fd773f1f898e612c8.
The boot package contained 24 lab files. The agent and receiver harness
matched their build outputs. No pairing files or entropy seed were present.
The verifier pressed W in the boot menu and ran dc serve-screen from Run.
The 1280 by 800 PNG agreed with over 99.99 percent of the RGB components
in the separately sampled QEMU display. Kernel log reads returned distinct
positions before and after the network job. The captured report included
a DHCP lease and a reachable gateway.

Transfers exercised lengths 0, 4093, 4094 and 65539, malformed paths,
an excessive length, a forbidden output path, a damaged digest and
a stale deletion request. A disposable working copy exercised nested
paths, an unchanged three-file sync, one modified source, a removed
managed file and preservation of an unrelated file. Cancellation returned
1223, a deliberate Rust compile error returned 1 and a subsequent build
produced a retrievable AMD64 COFF object.

The final USB run built and linked the three-file Intel 6300 development
receiver, exercised its positive and negative beacon checks and unloaded
the DLL. The controller repeated the deployment using the local PSK
command transport and captured output and exit status. It also round-tripped
262,155 bytes, refused an existing Windows destination and refused to
test a stale build. The last build took 54.337 seconds and the test took
0.320 seconds under TCG. These timings do not estimate laptop performance.
The worktree verification command matched all three sources on Windows at
revision ab0f40a037b01e3686b39a392dd5a08636312aa1 with snapshot
c41bfd8fdd079654e366e16e88c2bc671b9eb07165124eeaf82456e1ac5c6c06.

The controller started after earlier raw protocol checks had already
filled the serial ring. Its log reported the initial 92,630-byte gap,
then recorded the build, link and receiver process exits. All test
children and the agent retired their mappings. A separate Windows viewer
check observed previous and new log output while another command ran.
The normal guest exit left USB partition guard bytes intact and stored
a new valid seed. No physical EliteBook boot or live NIC replacement
was performed.

## Headless Gen6 comparison

The host checks exercised the listener over loopback with two sessions,
an interrupted connection and a clean stop. They also rejected malformed,
truncated and inconsistent timing reports. The triangle replay exercised
both draw modes at 128 poses, validated the 640-submission report and
stopped at the first deliberately corrupted pixel.

The `--gen6` QEMU run used a disposable volume and standard VGA. The
agent launched the transferred benchmark, returned the expected failure
when no renderer was available, remained responsive and ran the Gen6
build, reload and rotation checks. The session ended with process cleanup
and seed rotation. A complete successful comparison on physical hardware
remains unverified.

## References

The design uses [USB Bulk-Only Transport](https://www.usb.org/sites/default/files/usbmassbulk_10.pdf),
the shared SCSI wrappers and partition extent checks. The crypto checks
use [FIPS 197](https://csrc.nist.gov/pubs/fips/197/final),
[SP 800-90A Rev. 1 section 10.1.2](https://nvlpubs.nist.gov/nistpubs/SpecialPublications/NIST.SP.800-90Ar1.pdf)
and [TLS 1.3](https://www.rfc-editor.org/rfc/rfc8446.html).
These checks provide no certification of the lab protocol or the entropy source.
