# Windows-driven development with deadctl

Edit and commit in the Windows checkout. DeadOS runs the compiler and
diagnostic programs. A deployment copies selected working files, including
uncommitted changes. A session never stages, commits or pushes Git changes.

## Prepare a laptop

Use a trusted private wired network and a dedicated, writable, empty FAT32
work volume. The lab targets a single user who trusts the Windows
host, the guest and the selected project. Use a separate USB work drive
or a dedicated whole-device FAT32 SATA volume with 512-byte sectors and
clusters no larger than 32 KiB. Partitioned SATA volumes are read-only. The drive can mount at D: through K: in DeadOS. Leave at least
128 MiB free and give the guest at least 2 GiB of RAM.

On Windows, run from the repository root with Git, Python 3.13 or newer
with OpenSSL 3 PSK support and the normal build tools. To build your own
image choose a new output name. Skip this step if you have the DevLink ISO.

~~~powershell
python -B scripts/build.py
python -B scripts/rust_dev_image.py target/DevLink.iso
~~~

Copy the chosen DevLink ISO to your boot media. The ISO itself is unpaired. For the
following example replace 192.168.1.10 with the Windows private IPv4 address
and E:\ with the Windows drive letter of the **guest work volume**.
Run the first command once. It refuses to overwrite an existing pairing.

~~~powershell
.\deadctl.cmd pair --bind 192.168.1.10 --media E:\
.\deadctl.cmd serve
~~~

The host keeps target/deadctl.bin. The guest volume receives LAB.PSK
and LAB.SEED. Eject that volume safely and connect it before booting
the laptop. Keep the Windows terminal open. Allow inbound TCP 19471
only from the DeadOS laptop on the private network. The optional
--port argument to pair selects a different port. The separate Windows
command port 19472 is loopback-only.

For repeated boots, use `.\deadctl.cmd serve --keep-listening` instead of
`serve`. A dropped guest connection ends that session and the host waits
for a fresh one. Start the guest agent once per boot. Jobs are never
replayed. An explicit `.\deadctl.cmd stop` ends the listener too.

For a USB work drive, **press W in the private image's boot menu**.
This enables experimental FAT32 writes on all eligible EHCI and xHCI
disks in that session. Disconnect other writable USB disks first.
Only use disposable work media. See the [USB filesystem and partition
requirements](HARDWARE.md#experimental-usb-fat32-writes). A default
boot keeps USB storage read-only. An exFAT Ventoy volume cannot serve
as the writable work drive.

In a DeadOS command prompt, confirm Ethernet has a DHCP lease and
locate the volume containing LAB.PSK and LAB.SEED. The commands below
assume D:. For E: run C:\dc.exe serve e or C:\dc.exe serve-screen e.
Leave the foreground agent running.

~~~bat
netdiag
dir D:\
C:\dc.exe serve
~~~

To allow desktop snapshots start C:\dc.exe serve-screen instead.
An agent session grants the paired host access to lab files, kernel
diagnostics and trusted code builds and tests. The guest opens the
connection. There is no guest listener, background installation, SSH
daemon or arbitrary command interpreter. Codex and Git stay on Windows.

## Work from Windows

In a second Windows terminal, at the checkout root, try the following.

~~~powershell
.\deadctl.cmd status
.\deadctl.cmd diag net
.\deadctl.cmd diag wlan
.\deadctl.cmd deploy iwl6300
.\deadctl.cmd pull out/driver.dll target/receiver.dll
.\deadctl.cmd screenshot
~~~

The one-step deployment synchronizes the Intel 6300 beacon decoder,
EAPOL framing, discovery policy, ABI records and development wrapper.
It compiles and links a DLL on the guest. The receiver checks synthetic
beacon timing and EAPOL headers at startup. A separate process tests a valid MPDU and a
truncated packet, then unloads the DLL. Hardware ownership stays with
the kernel. This
does not update live firmware, DMA, interrupts or the kernel itself.
The ordinary DevLink ISO has no WLAN test firmware module.

### Intel desktop copy comparison

Use an [Intel blitter development image](HARDWARE.md#experimental-gen6-desktop-copies)
with the matching agent and Windows listener. Start `dc.exe serve-screen`
and select an unscaled resolution. Wait for the desktop to settle and
leave it still during the comparison. Run the following on Windows.

~~~powershell
.\deadctl.cmd diag gpu
~~~

For the whole desktop and a centered 640 by 400 rectangle, the driver
copies the current pixels twice per request, once with the CPU and once
with the accelerated presenter. The order alternates. The first pair
in each order warms up the paths. The report gives medians of the next
eight pairs per size and saves the measured tick counts, clock frequency,
copy order, coverage and submission counts in the session directory.
Each pair pauses desktop updates. Cancellation takes effect between pairs.

The accelerated time includes staging, mapping checks, GPU waits and any
CPU remainder. A mixed result lists how many rows the GPU copied.
The measurements exclude the network, nine sampled readbacks per path,
compositing, application rendering and panel refresh. These are copy
times, not frame rates. A mode or coverage change invalidates the run.
If the command fails, check the kernel log for `Gen6 BLT` messages.
Use repeated runs on the same display and power settings before
drawing conclusions.

### Intel offscreen rendering

Before testing a new kernel on the default DevLink entry, run
`.\deadctl.cmd check-boot` from Windows. This compares the kernel ID
in the active session log with the first 16 hex digits of SHA-256 for
`target/x86_64-unknown-none/release/deados-kernel`. To compare with
an earlier build, pass the ID printed by that build as the argument.
The check returns a nonzero exit code for an absent or different ID
and for a recorded Gen6 retirement. Older images and incomplete boot
logs can lack the ID. This identifies the staged kernel only. It
doesn't verify the rest of the ISO or prove the GPU is available.
The workspace snapshot in `status` describes synchronized source files.

Boot a [Gen6 3D development image](HARDWARE.md#gen6-3d-boot-diagnostic)
with the runtime test enabled and start `dc.exe serve-screen`. Use the
matching listener. After the boot log confirms three verified scenes,
run the following on Windows.

~~~powershell
.\deadctl.cmd diag gpu3d
~~~

Each of twelve requests draws one 32 by 32 scene between desktop updates.
The host verifies the RGB pixels, draw sequence and clock, then saves
three native-size PNGs and a JSON timing report in the session directory.
The images show near-first and far-first with depth testing, then
near-first without depth testing. The first cycle warms up the driver.
The median of the next nine calls includes wake, command preparation,
execution, shutdown, verification and RGB conversion. It excludes
network and PNG processing. It measures the whole diagnostic operation.
Cancellation takes effect between requests. A driver failure in these
fixed scenes retires both accelerated paths for that boot.

To test a batch from Windows, use the updated listener and foreground
`serve-screen` agent. Each command requests one offscreen draw. The
default file contains all 20 faces from the EliteBook pose 2 failure.
Edit a separate copy to vary the geometry between calls.

~~~powershell
.\deadctl.cmd check-boot
.\deadctl.cmd diag gpu-tile
Copy-Item scripts/fixtures/lab/overlap.json target/tile.json
.\deadctl.cmd diag gpu-tile target/tile.json
~~~

The JSON input is limited to 4,096 bytes. Set `tile` to 0 through 3
and `faces` to 1 through 20 arrays of eight unsigned words in the
[operation 4 batch format](../user/CONTRACTS.md). Only the tile index
and packed face records travel to the agent. The kernel constructs
all device commands. Windows independently checks all 1,024 RGB values
and saves the verified PNG and JSON receipt in the session directory.

A rejected tile returns a failure. Look for `both engines retained`
in the log before testing another variation. This message is limited
to [verified completion with a lost overlap](HARDWARE.md#gen6-3d-boot-diagnostic).
The command skips submission after a logged Gen6 retirement. Neither
the agent nor the host can restore a retired engine.

On the same development image, run `C:\triangle.exe` locally to rotate
the near triangle over the fixed green triangle. The window enlarges
the GPU's 32 by 32 RGB readback to 352 by 352. Space pauses or resumes.
Left and Right pause and step one position. R pauses at the starting
position and Esc closes the window. Search the logs for
`triangle GPU` and `unique=128` to confirm all positions completed.
Local draws share the sequence counter, so the diagnostic accepts
gaps but rejects repeated or decreasing values. The moving single
triangle remains local to the window.

On standard VGA, use `C:\triangle.exe /reference` for the CPU window
test. The default command reports a failed GPU request and exits if
the driver is unavailable.

The newer `triangle.exe /mesh` uses the same kernel to rotate an
icosahedron. On an existing TriangleWindow boot, build the executable
on Windows and transfer it without replacing the boot image.

~~~powershell
.\deadctl.cmd put target/user-build/x86_64-pc-windows-msvc/release/triangle.exe ico20.exe
~~~

Leave the agent running. Use Win+R on the laptop to launch
`D:\DLAB\exchange\ico20.exe /mesh` on a D: lab volume. The controls
are the same as for the single triangle. Each frame requires 20 GPU
coverage masks. Check for `mesh GPU` and `unique=128` in the logs.
Use `/mesh-reference` for the CPU path. The original executable on
the TriangleWindow ISO only supports the single triangle.

On the MeshBatch development image, run `C:\triangle.exe /batch`.
Leave it rotating through the first 128 positions. The program compares
the 20 separate coverage requests with four tiled batches at each
position, alternates their order and checks every output pixel. It
then uses just the four batches per frame. Search the kernel log for
`batch matched=128` and `batch GPU`. The two medians in microseconds
exclude the first eight pairs, comparison, enlargement and presentation.
They include application geometry, submission, verification, readback
and assembly of the image. A failed request or pixel difference stops
the test. The previous kernel cannot accept batch requests.

On the Visible development image, start `C:\dc.exe serve-screen` over
Ethernet and leave it open. Check the boot ID and driver status from
Windows before submitting work. Run `deploy gen6` followed by
`diag gpu-turn` for the offscreen check described below. Keep the
window closed until the hardware test finishes.

Use Win+R to start `C:\triangle.exe /visible` on a healthy batch-capable
boot. It submits four tiles per frame. Each tile contains only faces
winning at least one sample. During the first rotation the window
compares each new pose against a separate SoftGL render. It stops on
an error. The log reports `visible matched=128` and median microseconds
for SoftGL and the complete tiled path, including face selection.
Updated executables also report `driver`. Each sample sums the four
driver intervals returned for that pose, including staging, GPU work,
shutdown, verification and readback. The log shows the median of those
sums over the same 120 poses as `batch`. It excludes the window's face
selection and assembly. Both measurements exclude painting and timer
waits. The driver time is already part of the tiled path.
Subsequent rotations use just the tiled path. Space pauses or resumes,
the arrow keys step, R resets the pose and Esc closes the window.

On the Canvas diagnostic image, check the boot log for
`64x64 and 32x32 targets, 16 pages` and the three successful boot scenes.
Run `C:\triangle.exe /canvas` to submit the union of the four visibility
masks in a single draw request per pose. The window compares 128 poses
with SoftGL and logs `canvas matched=128`. Here `driver` measures one
submission per pose. Use `/visible` on the same boot for the four-tile
comparison. If the driver reports `no guarded 64x64 space, 32x32 only`,
use `/visible` directly. The window stops if the selected mode fails.
It never switches modes during measurement. Both modes use the same
keyboard controls.

For a headless comparison on the Canvas kernel, use the updated
`serve-screen` agent and listener. Close any other triangle windows.
Run `.\deadctl.cmd diag gpu-compare` from Windows. This builds the
benchmark, transfers it to the reserved `exchange/gen6/bench.exe`
path when its hash changes, checks readback and runs `/compare`
without a window. No guest build or prior `deploy gen6` is needed.
Both modes must match SoftGL for 128 poses each, with 640 consecutive
GPU submissions. The report in the session directory includes the
executable hash and median times for the last 120 poses. Other GPU
draws can interrupt the sequence. A failed comparison is not retried.

For the [two-sampler shader comparison](audits/d3d11.md#elitebook-two-sampler-shader-readback),
use a kernel with the paired binary32 and RGBA texture commands.
Leave other GPU tests idle. An experimental GPU command can hang the
device or retire acceleration for the boot. Run from the paired host

~~~powershell
.\deadctl.cmd check-boot
.\deadctl.cmd diag gpu-compare shaders
~~~

This builds the fixed comparison executable with the shader test
enabled and uses the same agent job. The 640 mesh submissions must
pass first. The benchmark then checks two texture readbacks and
64 arithmetic requests against an independent formula. The JSON
receipt covers the executable hash and mesh timings. The host reads
the new session log entries for hardware markers and the final shader
sequence. A failed request ends the comparison. The normal
`gpu-compare` command rebuilds the mesh-only variant.

To exercise the installed graphics runtime with DxDiag's scene, use

~~~powershell
python -B scripts/verify_gpu_suite.py --apis
.\deadctl.cmd check-boot
.\deadctl.cmd diag gpu-compare apis
~~~

The first command boots a temporary QEMU image with CPU reference
tiles. The last uses the existing paired connection and hardware
runtime. Each profile gets a fresh hidden 128 by 128 window. The
test checks the front and back of the chevron and presents each
frame. The GL instancing case checks both instances. The physical
test requires 44 raster readbacks per view or 88 for two instances,
zero rejected requests and Gen6 markers for D3D9, D3D10/11 and OpenGL. It stops
at the first failure. Window visibility and panel output need separate
checks. The command needs the diagnostic runtime counters.

#### Standard runtime comparison

To test the [standard x64 providers](HARDWARE.md#experimental-gen6-application-rendering)
over the same connection, build a private image from Windows with
`python -B scripts/verify_gpu_suite.py --paired`. It uses the standard
runtime and enables DevLink on the first entry. It contains no pairing
file. Use the paired development volume and start `C:\dc.exe serve-screen`.
Both Start entries attempt acceleration. The second skips development
services. A GPU hang may require a power cycle. **Basic display** skips
the Intel driver. The ordinary ISO uses the same graphics code without
DevLink.

Run `.\deadctl.cmd diag gpu-compare standard` on the host. This command
first checks the boot ID against the local release kernel. After the
mesh comparison it checks D3D9, indexed D3D9, D3D10, D3D10.1, D3D11
and four OpenGL profiles in hidden windows. It requires 880 readbacks
across both views, no rejections and no diagnostic runtime markers.
On QEMU VGA the image builder checks software fallback and access to
the lab dimensions instead.

#### Texture filters and shader compilers

To compare OpenGL texture filters and the current shader compilers,
use an x64 Windows host with the SDK shader compiler installed.

~~~powershell
python -B scripts/verify_gpu_suite.py --textures
.\deadctl.cmd check-boot
.\deadctl.cmd diag gpu-compare textures
~~~

The QEMU run checks the installed OpenGL path against exact values
for a repeating 4 by 4 texture. The live comparison requires hardware
readbacks for the same nearest and bilinear draws, then runs the
checkout's D3D9, DXBC and GLSL shader code linked into the benchmark.
Seven SDK shaders and two GLSL programs check channel permutations,
masked writes and independent weights on a pair of textures.
Three further GLSL programs check [depth reads and shadows](audits/ioquake3.md#gen6-depth-texture-reads).
The first also checks every fragment depth written from sampled data.
A fourth depth program checks [discard and stencil](audits/ioquake3.md#depth-and-stencil-renderbuffers)
on a floating-point depth-stencil target. The linked tests require
406 consecutive readbacks and distinct depth and shadow markers. They exercise compiler changes without
replacing the installed runtime. The [texture audit](audits/d3d11.md#elitebook-texture-filters-and-channel-selection)
details which parts execute on the device.

For DirectCompute the Windows host needs the x64 SDK shader compiler,
Rust and WARP. Use the diagnostic runtime with `DeadosGraphicsCounter`
and a kernel with scalar, paired, raw and binary32 requests.

~~~powershell
python -B scripts/verify_gpu_suite.py --compute
.\deadctl.cmd check-boot
.\deadctl.cmd diag gpu-compare compute
~~~

Both commands that build the benchmark check 27 SDK shaders against
Windows. QEMU runs all 27 through the rebuilt D3D11 runtime using
reference tiles. On hardware the benchmark compares the mesh, runs
eight dispatches through the installed D3D11 runtime (38 GPU requests)
and runs 19 with the compiler linked into the benchmark (142 requests).
The latter cover source modifiers, independent inputs, two-dimensional
dispatches, thread groups and shared memory. This lets the installed
runtime stay loaded. The session log must contain the ordered results,
hardware markers and exact readback counts for one process. The JSON
receipt covers the mesh and executable hash. See the
[physical results](audits/d3d11.md#thread-groups-and-shared-memory).

The window and the lab DLL compile the same
`user/triangle/src/visibility.rs` source. The window links it statically.
Changing the DLL affects the offscreen tests. To test changed code in
the window, rebuild the executable and send it with `deadctl put`.

The earlier `triangle.exe /culled` mode works on a healthy batch-capable boot.
It omits back faces from the four tile requests for this closed convex
solid. The comparison path still draws all 20 faces. Look for
`culled matched=128`. This isolates the visible geometry from the
two-layer overlap test in `/batch`. Like the earlier mesh executable,
an updated executable can run from the work drive after a `deadctl put`.
Once the driver has retired, changing the executable cannot reactivate it.

### Reloadable Gen6 visibility pass

The development DLL chooses which triangles to keep for each
32 by 32 tile. This part runs in user mode and works on standard VGA
or after the GPU has retired. The kernel still owns submission,
shaders, mappings and device state. Changing those requires a new
kernel. The desktop and OpenGL provider do not load this DLL.

Build the agent and the host reference together from the checkout.
Repeat this step when changing the mesh or SoftGL.

~~~powershell
python -B -c "import sys; sys.path.insert(0, 'scripts'); import verify_devlink; verify_devlink.build()"
~~~

Use the current Windows listener and guest agent. With an older DevLink
image, the existing listener can send a new agent to the work drive.
For example, transfer the built `target/devlink/dc.exe` with
`.\deadctl.cmd put target/devlink/dc.exe dcgen6.exe`. Then close
the old session, start the updated listener and run
`D:\DLAB\exchange\dcgen6.exe serve-screen` on a D: work volume.
The CPU checks also work with ordinary `serve`.

~~~powershell
.\deadctl.cmd deploy gen6
.\deadctl.cmd test gen6
.\deadctl.cmd test gen6 scripts/fixtures/lab/overlap.json
~~~

Edit `user/triangle/src/visibility.rs` or the DLL entry point in
`scripts/fixtures/gen6_driver.rs` on Windows and repeat
`deploy gen6`. It adds both files to the current mirror, compiles and
links `out/gen6.dll` with the guest tools and tests the captured tile.
Each test replaces the reserved `exchange/gen6/tile.bin` input and
starts a new worker. The worker loads the DLL, calls `Gen6VisibleV1`
and unloads it before reporting a face mask. Bit zero denotes the first
face. The host checks that every winning face is present, including
the first winner at equal depth. The test receipt records the input,
mask, source snapshot and DLL hash. Rebuild after a new session or
changed deployment. Only use trusted development sources.

On an active Gen6 boot with `serve-screen`, run
`.\deadctl.cmd diag gpu-compact` with the same optional JSON path.
This tests the DLL again and submits just the selected faces through
the existing tile interface. Empty selections skip submission.
Use `diag gpu-tile` for the unfiltered comparison. A successful CPU
test alone makes no claim about hardware rendering.

#### Full rotation

After `deploy gen6`, run `.\deadctl.cmd test gen6-turn` to test all
128 poses of the triangle demo's icosahedron in one worker process.
The host sends the geometry once. The worker loads the DLL once, calls
it for each of four tiles per pose and unloads it before returning the
512 masks. The host checks winning face identity and compares the
reference pixels against the SoftGL images in `target/devlink/turn.bin`.
The receipt includes every mask and the geometry and RGB hashes.
This command requires neither screen access nor an active GPU.

On a development boot with a working Gen6 renderer and `serve-screen`,
`.\deadctl.cmd diag gpu-turn` runs the same checks before sending any
draw. It submits one compacted tile at a time and checks each readback,
clock and sequence. A successful run saves a PNG of all poses and a JSON
timing report. Driver time includes staging and readback and excludes
the network round trip. A rejected or mismatched draw stops the run.
The host saves a `.failed.json` report and the compacted `.tile.json`
input. Use `diag gpu-tile` with that input for an isolated test on a
healthy renderer. No draw is retried automatically.

To check the workflow on a disposable QEMU volume with the latest
agent on the work drive, run
`python -B scripts/verify_deadctl.py --iso target/DevLink.iso --gen6`
with an existing development ISO containing the Rust toolchain.

### Offline WPA2 client check

Use `dc.exe wlan-handshake` locally or `.\deadctl.cmd diag wlan-handshake`
with an updated listener and agent. Both use a fixed synthetic exchange.
They take no additional arguments and require no Wi-Fi hardware or pairing
with an access point. The local form works without a development session.

This check runs the authentication and association codecs, verifies the
selected RSN element against the client profile and checks the four-way
exchange against expected values. It feeds synthetic Intel RX and TX
notifications through the client, including a failed fourth-message
transmission and retry, and checks encrypted ARP frames and replay
handling. Exit zero means the synthetic checks
passed. It makes no claim about radio reception or Internet access.
The agent contains these checks so updating the DLL alone cannot change
them. The reloadable DLL checks beacon timing, EAPOL framing and discovery.

### Physical Intel 6300 diagnostics

To reserve the hardware lab, build the kernel and providers first and
supply the supported Intel firmware file when making the private ISO.

~~~powershell
python -B scripts/build.py
python -B scripts/rust_dev_image.py target/DevLink-WLAN.iso --iwl6300-lab target/wifi6300/iwlwifi-6000-4.ucode
~~~

With a paired SATA work disk select the default first boot entry. Other
entries, including W, omit the Intel lab flag. Keep Ethernet connected.
Start the listener and guest agent as above. The following actions run
one receive-only experiment and collect the resulting inventory.

~~~powershell
.\deadctl.cmd diag wlan
.\deadctl.cmd diag wlan-listen-2g
.\deadctl.cmd diag wlan-report
.\deadctl.cmd diag wlan
~~~

Use `.\deadctl.cmd diag wlan-scan` to run 5 GHz and then 2.4 GHz,
saving each inventory in the session directory. This Windows command
stops on the first failure. Use `wlan-listen-5g` for 5 GHz alone or
`wlan-setup` for receiver setup alone. Each run replaces the current
inventory results. The agent executes fixed NETDIAG commands and the
driver retains its
[radio and shutdown checks](HARDWARE.md#intel-6300-local-tests).
A successful dwell can observe zero networks. These jobs cannot join
a network. The paired connection can read network names via inventory.

Use `.\deadctl.cmd find iwl6300 "Example SSID"` for a single visible network.
Supply the name only, never a password. The host encodes 1 to 32 UTF-8 bytes
as hex for a fixed NETDIAG job. On matching builds the kernel checks every
validated beacon before the name limit. The command reports the first
matching band, channel and advertised security. It tries 2.4 GHz first and
tries 5 GHz only if the first survey completed without a valid match.
Exit 0 means observed, 2 means inconclusive and 3 means not observed.
A radio or transport error stops the request.

Use `.\deadctl.cmd station iwl6300 "Example SSID"` to test the Intel
firmware station table after an exact match. This requires an updated
listener, guest agent, CMD, NTDLL and lab kernel. No password is accepted.
Exit 0 requires acknowledgments for both entries and a clean radio stop.
Exit 2 also covers an ambiguous or unsupported profile. Use `diag wlan-report`
to review the last operation. The station command has no fallback to a
names-only scan.

Use `.\deadctl.cmd link iwl6300 "Example SSID"` for a station test
followed by firmware rate setup and a check of the empty management
queue. This command requires the updated Intel lab stack. Exit 0 means
both retry tables were acknowledged and the queue started and stopped.
No frame is sent and no connection remains open. Missing or unsupported
basic rates give exit 2. A firmware or shutdown failure stops the test.

Use `.\deadctl.cmd auth iwl6300 "Example SSID"` only for your own
2.4 GHz network. This command requests one over-the-air Open System
authentication transaction. It requires the updated lab kernel, agent
and listener. The only argument after the driver name is the SSID.
Do not pass a password. Exit 0 requires a matching firmware completion,
an accepting AP response and a clean radio stop. The test stops before
association or WPA key exchange. See the [channel and power restrictions](HARDWARE.md#intel-6300-local-tests).

Use `.\deadctl.cmd assoc iwl6300 "Example SSID"` for your own eligible
2.4 GHz WPA2-Personal network. This repeats authentication and sends one
association request only after the AP accepts. Exit 0 requires a matching
second transmit completion, an accepted response with a valid association
ID and successful shutdown. It leaves Wi-Fi offline. No password is used.
The AP may retain temporary client state. This requires an updated
listener, agent and lab kernel. Older builds cannot run this test.

Use `.\deadctl.cmd eapol iwl6300 "Example SSID"` for the same eligible
network to also wait for WPA2 message one. This requires the updated
lab kernel, listener and agent. It sends the same two management
requests as `assoc` and no EAPOL replies. It needs a fresh beacon
with usable timing. Exit 0 requires firmware confirmation of timing,
associated RXON and the power limit, a matching first message and
clean radio shutdown. Exit 2 can indicate a timeout
after association or a restricted test. Read the output to distinguish
these cases. There is no password argument or connection.

A Windows listener predating the find command can still run the tested discovery
DLL. In that case the client compares the escaped inventory byte for byte,
including case and spaces. It reports the band only. The normal scan receipt
and private log of nearby names are still written. A truncated inventory
without the requested name is inconclusive.

### One WPA2 exchange

With the updated Windows listener, `dc.exe`, NTDLL and Intel lab kernel
use this only for your own eligible 2.4 GHz WPA2-Personal network.

~~~powershell
.\deadctl.cmd wpa2 iwl6300 "Example SSID"
~~~

Enter the passphrase at the hidden Windows terminal prompt. The command
accepts 8 through 63 printable ASCII characters and a 1 to 32 byte UTF-8
network name. It refuses redirected input. The first client profile
requires exactly one PSK AKM and CCMP-128 for both ciphers, a 22-byte
RSN element with capabilities, optional or absent PMF and a unique
matching AP on an allowed channel. Mixed WPA2/WPA3 is unsupported.

Windows derives the 32-byte pairwise master key locally. Treat it as
sensitive as the passphrase. The key travels over both authenticated
TLS connections in a dedicated request. It is never a child command,
job receipt or workspace file. The guest supplies a fresh random nonce.
Use only trusted development machines. Python and TLS buffers can
retain temporary copies. This lab has no per-user isolation.

Exit 0 means the client verified message three, firmware confirmed
transmission of message four and the radio shut down cleanly. Exit 2
reports a restricted profile, a refusal, missing message or TX failure.
A missing verified third message alone cannot identify the cause.
A system or transport error gives exit 1. This synchronous operation
does not support job cancellation. Ethernet stays active. The test
discards the keys without creating a persistent connection or using DHCP.

### Keep the wireless receiver active

Use the updated Windows listener, guest agent and Intel lab kernel together.
With the same restrictions and hidden prompt as the one-shot test, run

~~~powershell
.\deadctl.cmd connect iwl6300 "Example SSID"
.\deadctl.cmd wifi-status iwl6300
.\deadctl.cmd disconnect iwl6300
~~~

A successful connect keeps the receiver running under the guest agent
until disconnect, agent exit or link failure. Use wifi-status repeatedly
to check the channel, association ID, beacon count and counts of accepted
and rejected encrypted frames. Exit 2 reports a lost link, radio block
or device failure. Other radio tests return busy while associated.

Connect alone leaves data transmission disabled. A successful exchange
does not prove the access point accepted the last message. Keep Ethernet
connected for all host commands. Automatic reconnection and key renewal
are unsupported.

### Test wireless DHCP

After connect, start the isolated IPv4 client with

~~~powershell
.\deadctl.cmd wifi-dhcp iwl6300
~~~

Repeat the same command to read progress without restarting discovery.
Exit 2 means the client is still discovering, requesting, checking for
an address conflict or waiting after a conflict. Exit 0 means the client
has bound a lease. Exit 1 indicates an unavailable link or command error.

The report separates firmware data acknowledgements from DHCP offers
and ACKs. Once bound, it shows the address, mask, gateway, DNS and lease
duration. Gateway status tracks a separate ARP and ICMP check. A timeout
can occur even with a valid lease. The wireless client is private to this
test. Applications and deadctl continue using Ethernet. Disconnect or
close the agent to stop the client and discard the lease.

### Reload the discovery policy on the same boot

With a current agent on an Intel lab boot use the following commands
from the Windows checkout. Rerun both after changing the driver.

~~~powershell
.\deadctl.cmd deploy iwl6300
.\deadctl.cmd scan iwl6300
~~~

The second command checks the guest source hashes and the tested DLL
against this host session. It runs a separate worker process on DeadOS.
The DLL chooses the band order, merges identical SSID bytes across
bands and sorts the results by raw name. Multiple access points can
share one name. The worker passes only 2.4 or 5 GHz requests to the existing lab
and validates the report and inventory after each operation. A failed
pass discards the combined list. Names appear in the private job log.
The desktop inventory still shows only the most recent band. There is
no association, transmission or kernel hot replacement through the DLL.

On an older DevLink-WLAN boot, update the agent once using the live
session. Choose an unused destination name if dcw.exe already exists.

~~~powershell
python -B -c "import sys; sys.path.insert(0, 'scripts'); import verify_devlink; verify_devlink.build()"
.\deadctl.cmd put target/devlink/dc.exe dcw.exe
.\deadctl.cmd stop
.\deadctl.cmd serve
~~~

Start `D:\DLAB\exchange\dcw.exe serve-screen` on DeadOS. Leave it
running while using a second Windows terminal for deploy and scan.
Use `serve` to omit screen access. The original C: agent remains available.

### Other builds and command reference

To build other freestanding source, select the paths explicitly.

~~~powershell
.\deadctl.cmd sync scripts/fixtures/rust_hello.rs
.\deadctl.cmd build scripts/fixtures/rust_hello.rs
.\deadctl.cmd pull out/work.obj
.\deadctl.cmd push kernel/src/drivers/wlan
.\deadctl.cmd build iwl6300
.\deadctl.cmd test iwl6300
~~~

The generic build produces an AMD64 COFF object with the staged Rust
core libraries. It supports no_std crate roots and their synced modules.
The original [offline Cargo and reload tests](RUST-LAB.md) remain available
locally. Full kernel builds, arbitrary Cargo projects and hot replacement
of the hardware driver are outside the current job set.

| Command | Behavior |
| --- | --- |
| status | Check the active guest and show the last deployment identity. |
| push paths... | Add or update selected repository paths. Keep the rest of the managed set. |
| sync paths... | Mirror the selection. Remove previously managed, now absent files only when their digests still match. |
| put file [name] | Send a single binary or text file into D:\DLAB\exchange. Reusing the name replaces its contents. |
| pull exchange/name [destination] | Save a verified file under target/. Also accepts src/ and out/. Existing destinations are refused. |
| diag rustc, diag net, diag wlan, diag wlan-report | Run the compiler version check or a read-only NETDIAG report. |
| diag wlan-handshake | Run the offline WPA2 client check without accessing the radio. |
| diag wlan-setup, diag wlan-listen-2g, diag wlan-listen-5g | Run receiver setup or direct tuning on an Intel 6300 lab boot. |
| find iwl6300 "Example SSID" | Check one exact network name without connecting. |
| scan iwl6300 | Run the tested discovery DLL once and save the combined result and source receipt. |
| station iwl6300 "Example SSID" | Test broadcast and AP station entries without associating. |
| link iwl6300 "Example SSID" | Verify rate selection, firmware retry tables and an empty management queue. |
| auth iwl6300 "Example SSID" | Request one Open System exchange on an eligible 2.4 GHz network. |
| assoc iwl6300 "Example SSID" | Test authentication and association, then stop before WPA key exchange. |
| eapol iwl6300 "Example SSID" | Also listen for the first WPA2 message and stop without replying. |
| wpa2 iwl6300 "Example SSID" | Prompt locally for one bounded WPA2 exchange, then stop the radio. |
| connect iwl6300 "Example SSID" | Keep the receiver active after a successful WPA2 exchange. |
| wifi-status iwl6300 | Read the link state and receive counters. |
| wifi-dhcp iwl6300 | Start or inspect the isolated wireless DHCP client. |
| disconnect iwl6300 | Stop the agent's wireless receiver and release its keys. |
| logs | Print the collected session log. |
| logs --follow | Follow kernel output from a separate terminal, including during builds. Start the viewer before a long job. Ctrl+C ends the local viewer. |
| screenshot | Save a PNG of the current logical desktop if locally enabled. |
| stop | End the agent and host session. Restart serve on both machines to reconnect. |

Press Ctrl+C in the **job terminal** to request cancellation. Only one
job runs at a time. The guest checks at output and heartbeat boundaries
and stops the child on cancellation, timeout or communication failure.
Cancellation reports 1223. The five-minute child deadline reports 1460.
The transport also has socket timeouts. Closing the terminal during a
file transfer can leave a completed transfer without a local confirmation.
Check status and repeat the sync after any interruption.

## Reproduce a result

Each session creates target/lab/<timestamp>-<id>/ with a kernel.log,
numbered JSON receipts, merged stdout and stderr logs and requested PNGs.
Review the recorded Git revision and SHA-256 manifest against your working
tree before committing. The snapshot ID hashes the sorted file digest map.
The revision alone cannot identify uncommitted changes. To compare the
current checkout with a successful build or test, run the following
offline with the actual receipt path printed by deadctl.

~~~powershell
.\deadctl.cmd verify target\lab\<session>\0011.json
~~~

This checks the raw bytes of each recorded source file in the working
tree. It does not check the Git index, unrelated files or new dependencies.
Review git diff and git status before committing. A new push or sync can invalidate the built
receiver. The controller checks the source hashes again before a build or
test and checks the DLL against the last successful build of this session.

Use a dedicated D:\DLAB directory. No other process should edit it.
Sync includes tracked and non-ignored untracked files selected by Git.
Review the selection for sensitive files before transferring it. Only
simple ASCII path components up to 100 characters and relative wire
paths up to 200 characters are accepted. Each file is bounded to 32 MiB,
the manifest to 1 MiB and the filesystem to its available space and
directory records. Source transfers verify SHA-256 before publishing a
staged replacement. The manifest marks a deployment pending until all
updates have succeeded. A sync is not an atomic directory transaction.
Repeat the same sync to recover. Empty directories are not synchronized.

## Trust and hardware limits

The host and guest use experimental TLS 1.3 external PSK with AES-128-GCM.
There is no forward secrecy or general certificate infrastructure. A
different random key protects the local command connection. Keep media,
pairing files, logs and images private. Do not copy the host key to the
guest. To rotate the pairing, stop both endpoints, use fresh work media
and a new host configuration with --config target/new-lab.bin before each
command. The Win32 fallback RNG uses an independent host-provisioned seed
only on private lab boots without RDRAND. Never clone or roll back a used
seed or a guest snapshot. The integrity check detects corruption and offers
no protection against someone who can replace the seed on disk.

The guest needs a working first Ethernet adapter with DHCP. The network
stack supports one external TCP stream. Stop the agent before using the
separate Codex bridge. A disconnected agent must be started again locally.
The kernel retains the latest 64 KiB of serial messages. Fast producers,
interrupts and lengthy transfers can lose output. The collector reports
cursor gaps. Desktop capture requires a retained display plane.

See [verification evidence](audits/deadctl.md).
