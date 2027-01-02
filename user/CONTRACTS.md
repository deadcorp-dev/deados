# NT/Win32 application contracts

Current supported application contracts and implementation limits. This is
not a complete Windows API implementation. See [user-mode overview](README.md)
and [hardware and storage](../docs/HARDWARE.md).

Applications are ordinary PE executables importing NT/Win32 DLLs. A program
owns its content, resources, commands and application state. Shared providers
own controls, input, dialog lifetime and Shell services. Extend a provider when
an API is missing; do not make every application implement a substitute.

## Provider coverage and limits

The [import audit](../docs/audits/chrome-providers.md) describes the scope
and validation of the shared providers. The A wrappers use the installed
ANSI code page. VirtualAllocEx and VirtualFreeEx inherit the native memory
service's process restrictions. VERSION queries read the PE version resource
and support fixed, translation and string values without running image code.

The [PhotoCraft audit](../docs/audits/photocraft.md) distinguishes import
resolution from application startup. The following limits apply to these
shared desktop interfaces.

- SHCreateMemStream copies the initial buffer. IStream clones share storage
  and have independent seek positions. Direct reads, writes, seeks, resize,
  copy and statistics use a 32-bit size limit. Transactions and region
  locks are unsupported.
- Common control subclass helpers support up to 16 callbacks per local
  window on the owner thread. The desktop tracks one hidden, non-bitmap
  caret per GUI thread. It has no blinking caret, touch input, synthesized
  SendInput events or IME context service. Physical and logical coordinates
  coincide on the single display.
- GDI draws filled and outlined ellipses with the current brush, pen and
  clip. SetBitmapBits copies complete WORD-aligned rows. Font enumeration
  covers the session's Latin catalog. GetFontData reads selected outline
  files and individual sfnt tables. Only unmanaged color mode is available.
- The process and module queries in PSAPI share KERNEL32's existing limits.
  The system reports one NUMA node. Extended allocation calls accept
  ordinary allocations without extended parameters. Firmware DIMM sizes
  and per-process I/O counters are unavailable. Native device control
  supports synchronous requests handled by the existing I/O provider.
  Registry key summaries enumerate names and value sizes without class,
  security or timestamp metadata.
- Local printer discovery returns an empty set. Print jobs and tickets,
  trust verification and catalog services, anonymous impersonation,
  Direct2D factory creation, WinRT agile references and file streams, UI
  Automation providers, visual styles and the color chooser report failure
  or return no object. A successful DLL load conveys no trust decision.
There is no satellite resource merge.

The rights of a process handle alone decide which process a memory call
may change, whether or not the target has started to run.
NtWriteVirtualMemory needs PROCESS_VM_WRITE and obeys the target's page
permissions. WriteProcessMemory also needs PROCESS_VM_OPERATION and
writes to executable pages that are not writable by changing their
protection for the duration of the copy. A copy that meets an
inaccessible page reports the bytes before it. VirtualAllocEx,
VirtualFreeEx and VirtualProtectEx need PROCESS_VM_OPERATION and apply
the limits of the local calls to the target, including for executable
pages. A kernel address fails with error 998, where Windows reports 87.

CreateRemoteThread and CreateRemoteThreadEx accept only the calling process.
The latter supports an empty list or a single GROUP_AFFINITY attribute.
The kernel checks the nonzero group-zero mask against the process mask
before publishing the thread. Other thread attributes are unsupported.
FlushInstructionCache accepts the current
process pseudo-handle and serializes the whole instruction stream on the
single active processor. Runtime exception module registration stores
up to 16 path and context pairs per process. The local unhandled exception
reporter can identify registered modules. There is no out-of-process WER
service, callback dispatch, crash upload or debugger launch.
Application restart settings store a command line and flags in the process.
Queries accept the current-process pseudo-handle. Registration does not
schedule a relaunch on crash, hang, patch or reboot.

DirectWrite exposes IDWriteFactory through IDWriteFactory3 with a common
IUnknown identity, shared and isolated instances, typed rendering parameters,
typography features and text formats. CreateNumberSubstitution supports
DWRITE_NUMBER_SUBSTITUTION_METHOD_NONE. GetSystemFontFallback maps the
first contiguous UTF-16 span returned by the text source. It tries the
requested family in a provider collection, then installed families in
catalog order. Selection uses glyph coverage and nearest weight with
unit scale. An uncovered scalar returns no font. Locale-specific ranking,
fallback builders and color glyph runs are unavailable. IDWriteFontCollection1
and IDWriteFontFamily1 expose the local catalog and font locality. Font sets,
downloads and IDWriteFont3 are unavailable.
The system collection exposes the session's TrueType outlines with English
names. Its generic Sans family shares Selawik's regular and bold files.
Family lookup, selection by nearest available weight, face metrics,
Unicode coverage, glyph indices, horizontal design metrics and OpenType
table access use the installed faces. GetFiles exposes each outline via a
session loader and an immutable file stream. The reference key belongs
to the file and fragments borrow stream storage. The system loader also
supports IDWriteLocalFontFileLoader for those keys. It returns paths in
the Windows Fonts directory and the boot volume's zero last-write time.
The stream reports E_NOTIMPL for GetLastWriteTime.
Each factory tracks custom file and collection loaders separately. File
references copy their nonempty key and retain the loader. Enumeration
reads at most seven single-face TrueType files, each up to 16 MiB, with
family names up to 32 UTF-16 units. The collection retains the files and
their validated outline data. GetFiles on a custom face returns the
original file. IDWriteFactory::CreateFontFace accepts one TrueType
file, index zero and no simulations. A file-created face retains the file
and validated outline independently of the caller. It has no originating
family for collection lookup. Path-based references are unavailable.
There is no custom collection cache or support for TTC,
CFF or variable font axes.

IDWriteFactory3::CreateFontFaceReference accepts a font file object. The
reference reports the file's size and time through its loader and compares
equal when loader, key, index and simulations match. A reference can name a
simulated face or a later index, but only index zero without simulations
opens. Each call opens a new face, while Windows returns a cached one.
Faces expose IDWriteFontFace1 through IDWriteFontFace3. Coverage ranges,
names, style, kerning pairs, caret slope and monospacing come from the font's
cmap, name, OS/2, kern, hhea and post tables. Metrics use the typographic
height when the font sets USE_TYPO_METRICS. Color palettes, glyph variants of
fonts with a `vert` feature and sideways advances of fonts with a vmtx table
return E_NOTIMPL. The recommended rendering mode follows the gasp table. It
never directs large text to outlines, because geometry sinks are unavailable.

Horizontal GDI-compatible metrics round to the device pixel grid without
TrueType hinting. Glyph run analysis supports uniform positive scaling,
horizontal shear up to one unit per unit of height, optional advances
and offsets, bi-level, grayscale and RGB coverage, and clipped texture copies.
IDWriteFactory2 and IDWriteFactory3 select grayscale coverage with
DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE. Their grid fit modes are validated and
have no effect on unhinted outlines. Each run supports up to 65,536
glyphs and a 16 MiB mask. Pixel sizes are rounded to 1 through 1,024.
The session reports standard grayscale font smoothing. Automatic style
synthesis, shaping, text layouts and geometry sinks are unavailable. The factory returns E_NOINTERFACE for unknown interfaces
and unsupported creation methods return E_NOTIMPL.

Number and currency formatting support the en-US and invariant profiles
and explicit Unicode format records. Geographic data covers the US home
location and world region. FoldStringW uses the installed composition
table, common BMP digits, compatibility forms and Latin ligatures. It has
no full Unicode normalization database.

Toolhelp retains process, thread and module snapshots with separate cursors.
The ANSI `Module32First` and `Module32Next` share the module cursor with
their wide counterparts. They convert names through the Windows-1252 ACP.
On the Windows 26100 AMD64 reference, an undersized ANSI record fails
with error 87 for First and 13 for Next without advancing the cursor.
Larger ANSI records retain the caller's size. Wide records require an
exact size and report error 24 on a mismatch.
Thread records capture thread ID, owning process ID and scheduler priority.
The shell registers its desktop window separately from the taskbar. USER32
returns that handle until the desktop or shell host is destroyed, subject
to the calling job's window restrictions.
The snapshot path pool holds 2048 UTF-16 units. Live PSAPI module queries
use the process loader catalogue, including EnumProcessModules and
GetModuleBaseNameA/W. The K32 aliases of GetModuleBaseNameA/W and
GetModuleFileNameExA/W use the same catalogue. K32GetMappedFileNameW covers loaded PE
images only. Foreign module enumeration requires process query and read
access. A 32-bit caller cannot enumerate a native 64-bit target.

IP Helper `GetAdaptersInfo` returns the started IPv4 adapters as a linked
list in the caller's buffer. It reports the required byte count on overflow
and returns `ERROR_NO_DATA` when no adapter has started. Each interface has
a boot-local index independent of its link and lease. The private DeadOS
network diagnostics and [WLAN inventory](../docs/HARDWARE.md#wireless-discovery-and-intel-6300-diagnostics)
do not expose a Windows WLAN provider. `DeadosQueryWlanInventory` accepts
an aligned buffer of exactly 136 bytes (PCI inventory), 264 bytes
(inventory and per-device diagnostics), 676 bytes (also the startup
scan), 932 bytes (also startup messages), 1092 bytes (also per-slot
scan progress and teardown) or 1220 bytes (also firmware errors).
The shorter layouts remain unchanged. The progress stop mask identifies
unconfirmed checks, and its cause byte describes a preceding error when
available. A firmware fault record with valid set to one supplies an
error ID, firmware line and last command header. Other fault records
are zero. Faults exclude device addresses and frame contents.
When the progress cause is `WLAN_FW_RECEIVER_PENDING`, `last` holds the
queued message ID that blocked receiver setup or direct tuning.
Scan completion for a single band does not establish a usable list.
Only the completed inventory scan carries names.
A zero NVM version means no board data was obtained.
The firmware status byte can still carry a `WLAN_PROBE_*` failure in
that case. Validated board data and startup messages survive a later
failure. Only a live controller supplies switch state on request.
The firmware status byte describes the boot test or latest lab action. It distinguishes a
processor ALIVE interrupt from an INIT ALIVE message received by DMA.
The final byte of each 16-byte radio record reports the number of
accepted records after INIT calibration completes, even if runtime
replay then fails. It remains zero if INIT calibration did not complete.
Runtime acknowledgement means every replay command received a matching
reply. No test outcome indicates link state. Explorer uses this inventory
for the wireless portion of the taskbar network panel and `GetAdaptersInfo`
for assigned IPv4 addresses. Only the desktop Wi-Fi profile also queries
the current link state. Explorer makes no Internet reachability claim.

The private `DeadosResumeWlan` takes a one-based inventory slot. Only
the boot-selected diagnostic for a deferred controller is eligible.
Inventory calls remain read-only. The synchronous result is 0 for a
completed diagnostic, 87 for an invalid slot, 1168 for no pending
startup, 21 for an RF block or 31 for test failure. Query the inventory
again for the specific status. A retry that starts and then loses RF
reports `WLAN_FW_RF_INTERRUPTED` and cannot be restarted again.

The private NTDLL export DeadosLabRead(op, cursor, buffer, bytes)
returns a 64-bit result or UINT64_MAX on failure. Only dev-lab boots
enable these operations. Operation 1 reads up to 4,088 bytes of serial
history with an eight-byte little-endian first byte position. Operation
2 with a null buffer and zero bytes returns width and height in the low
and high halves. An exact-sized destination receives a snapshot of the
retained logical BGRX desktop. The session stops users during capture.
Operation 3 runs one paired display copy on an idle, unscaled Intel
blitter development desktop. Cursor bit 0 requests GPU first and bit 1
selects a centered 640 by 400 area. Other bits must be zero. The exact
48-byte result contains three 64-bit counts (TSC frequency in Hz, CPU
ticks, accelerated ticks) and six 32-bit values (desktop width and height,
copy width and height, GPU rows, submissions). Success returns 48.
Operation 4 requests one offscreen draw after the Gen6 boot test.
Cursor 0 draws near first, 1 draws far first and 2 draws near first
without depth testing. A local caller can set bits 63 through 48 to
the value 1 and supply six bytes in the low 48 bits, least significant
first (x0, y0, x1, y1, x2, y2). This selects scene 3 and moves the near
triangle in the first scene. Each coordinate is 1 through 255 in eighths
of a pixel. The signed area must be positive in top-down coordinates.
For each directed edge AB, the cross product of B minus A and (4,4)
minus A must be nonzero modulo eight to exclude sample-center ties.
For a batch set bits 63 through 48 to 2, bits 9 through 8 to the
tile index (top left, top right, bottom left, bottom right), and bits
7 through 0 to a face count from 1 through 20. All other bits must
be zero. The kernel snapshots 320 input bytes starting at byte 24
of the same record. Each 16-byte face has six little-endian 16-bit
coordinates in eighths of a pixel (1 through 511), then four bytes
for green, red, blue and layer. The same signed area and sample-center
rules apply. Layer 0 uses depth 0.25 and layer 1 uses 0.75. Strict
LESS keeps the first face at equal depth. Only the counted faces
are used. Success returns scene 4 and replaces the input with one
32 by 32 tile of the 64 by 64 canvas. A rejected tile returns
UINT64_MAX without publishing a frame. A completed draw can consume
a sequence number even if its pixels fail verification.

For scenes 0 through 4 the exact 3,096-byte result
contains the 64-bit TSC frequency and elapsed ticks, a 32-bit sequence
and scene index, then 32 rows of 32 RGB triples in top-down order.
Success returns 3,096.

For a complete 64 by 64 frame, set bits 63 through 48 to 3, bits
7 through 0 to the face count and all other bits to zero. This uses
the same 320-byte input at byte 24, ordering and validation rules.
The exact 12,312-byte record has the same header and 64 top-down
rows of 64 RGB triples. Success returns 12,312 and scene 5. A
tile-only boot rejects this request before submitting or advancing
the render sequence.

Six additional local operation 4 requests require that same full
canvas reservation. Only the high 16 cursor bits may be nonzero.
Tag 4 reads six signed 24.8 coordinates at byte 24, each within
4096 pixels of zero, with positive signed area. It returns scene 6
in a 12,312-byte record. Tag 5 uses the same positions and adds
three triples of signed Q16 coefficients at byte 48. Each triple
gives the X slope, Y slope and value at the first pixel center.
Absolute slopes are at most one and absolute intercepts at most 64.
Tag 6 uses two such planes for U and V in texel units, requires a
zero third plane and adds 256 opaque BGRA8 texels at byte 84, in
16 rows of 16. The device clamps coordinates to this private image.
Tag 7 takes the same snapshot with bilinear filtering. Each Q16
coefficient must be a multiple of 256 for exact 1/256-texel units.
Tags 5 through 7 return scenes 7 through 9 respectively in a
16,408-byte record with the same header. Each top-down BGRA pixel has a zero
fourth byte for coverage or the clear value 0xff112233.

Tags 8 and 9 accept the tag 6 and 7 inputs respectively with arbitrary
alpha in every texel. They return scenes 10 and 11 in a 16,920-byte
record. The 24-byte header precedes 4096 BGRA8 samples and 64
little-endian 64-bit coverage rows. Bit x of row y indicates that
sample (x,y) is covered, independently of its color and opacity.
Uncovered pixels retain 0xff112233. Tag 10 uses the same RGBA record
and returns scene 12. Its three planes are U/W, V/W and 1/W in Q16.
The last plane must remain in [1/256, 64] over the full tile. Nearest
sampling divides the first two planes by the third before clamping
each coordinate to the source window.

Tag 11 uses a 16,408-byte record for independent word
transforms. At byte 24 the input contains a 32-bit dispatch base
aligned to 256 and below 2^20, eight pairs of 32-bit operation and
operand fields, then 256 input words. At least one operation is
required. Unused trailing pairs must be zero. Codes 1, 30, 41, 60,
82, 85 and 87 select AND, addition, left shift, OR, multiplication,
logical right shift and XOR. Shifts accept 0 through 31. For AND,
addition, OR and XOR, bit 8 selects the global X index and requires
a zero operand field. Scene 13 returns the result in the upper-left
16 by 16 words with a row pitch of 64 words after the header.
Tag 12 appends 256 more input words at byte 1116 of the same
record. At least one operation must use bit 9 to select the second
column with a zero operand field. This is valid for AND, addition,
OR, multiplication and XOR. The two selector bits are mutually
exclusive. Scene 14 uses the same result layout as scene 13.

For binary32 arithmetic each active operation sets bit 7. Codes
128 and 184 add and multiply by the immediate operand interpreted
as binary32. Tag 12 also permits 640 and 696 to add and multiply by
the second column with a zero operand field. Float chains exclude
bit 8 and integer operations. Inputs and each separately rounded
result must be normal or signed zero. The kernel rejects the full
request before submission if any lane fails validation.

Tags 13 and 14 use the tag 10 inputs and RGBA record with bilinear
filtering. Tag 13 rounds the projected texel coordinates to the
nearest 1/256 and returns scene 15. Tag 14 rounds them down to a
multiple of 1/256 and returns scene 16. The half-texel offset and
four clamped taps apply independently to each axis and channel.
Other tags or record sizes fail.

No addresses, GPU command streams or executable shader code
are accepted. The agent requires local screen opt-in for operations
2 through 4. The display copy comparison returns no pixels.
The operating system offers no per-user isolation for these development
diagnostics. See [deadctl](../docs/DEADCTL.md).

The private NTDLL export `DeadosWlanLab(action, report, bytes)` addresses
the first controller prepared by the [Intel 6300 lab boot](../docs/HARDWARE.md#intel-6300-local-tests).
Action 0 accepts four-byte aligned reports of 440, 480, 512 or 544 bytes. The
one-based slot and stopped flag are 32-bit words followed by six 72-byte
rows. A zero firmware byte marks an unused row. The 480-byte form appends
ten 32-bit words for test 6. These hold the initial and final queue read
pointers, initial and final RX closed indices, GP, GP1, TX error, TX
status and the queue and scheduler shutdown readbacks. Interpret the
extension only when row 6 has `WLAN_SCAN_POSTED`. The 512-byte form adds
eight 32-bit words for the last request. They give the sample count, time
and Q4 pointer of the last good sample before a fault, first failure
time, GP and interrupt values at failure, fault source and recovery.
Times are microseconds since posting. The driver now samples Q4 after
completion or the reply deadline. An earlier interrupt can leave the
sample count at zero. Zero for the last good time can also mean only
the pre-scan pointer was available. Fault codes 1 to 4
mean TX status, Q4, clock and TX error respectively. Zero means no
sampled fault. Recovery 1 means a retry succeeded before processor hold,
2 means access was confirmed only after processor hold. Zero gives no
recovery confirmation. None of these fields confirms a scan reply.
The 544-byte form adds eight 32-bit words. The first two give the
posted command size including the four-byte header and the number of
channels completed in earlier requests. When interrupt bit 29 is set
on that request, the remaining words give the elapsed microseconds at
fault handling, FH interrupt status, TX error, TX status, channel 7
credit and buffer status. Unavailable register values are all ones.
All versions retain results across a radio reset. The report carries no frame data,
device addresses or network names. Actions 1 through 6 run one fixed
test, 7 checks and resets the stopped processor and 8 clears the rows.
Actions 9 and 10 request direct listening on 2.4 and 5 GHz respectively.
They replace row 6 and set `WLAN_SCAN_LISTEN` in the progress flags.
For this mode, `channel` is the current or last channel, `results` and
`expected` count completed and planned intervals, and `status` counts
matched PHY/MPDU pairs. `WLAN_SCAN_DONE` means all intervals elapsed.
Only a successful inventory result after shutdown contains network names.
These actions take a null pointer and zero bytes. CMD coordinates the
batch through separate synchronous calls. Status 0 means the request
completed. Check each row for firmware success. Other results include 87
for invalid arguments, 13 for a failed report copy, 50 for an unavailable
lab, 21 for an RF block and 31 for a halted lab. A halted lab allows
only report reads. Results are shared across processes until reboot.

Actions 11 and 12 use direct listening on 2.4 and 5 GHz respectively.
They require a four-byte aligned 52-byte WlanLookup. The first 32 bytes
hold the name followed by its 32-bit length (1 to 32, at least one nonzero
octet). Only the declared name is input. On a completed survey the first
validated match supplies BSSID, channel, beacon interval in TU, capability
and flags for the advertised RSN suites and management frame protection.
A zero channel means no usable match. Flags also indicate multiple profiles
or rejected matching frames. The lookup is local to this call. Row 6 and
the normal inventory are replaced as for direct listening. An incomplete
firmware survey returns 1117 unless a more specific lab error applies.

Actions 13 and 14 extend the same per-band lookup with an opt-in
[station table test](../docs/HARDWARE.md#intel-6300-local-tests).
The record layout is unchanged. The WLAN_MATCH_STATION_ACK bit (512)
requires both firmware acknowledgments and successful teardown. A
completed survey can return status 0 with this bit clear if there was
no eligible match. The caller must test the bit before reporting a pass.
No station survives shutdown and the flag does not indicate association.

Actions 15 and 16 use the same WlanLookup for the 2.4 and 5 GHz link
test respectively. Bits 16 through 23 of flags contain the selected
legacy basic rate in 500 kb/s units or zero for no compatible rate.
WLAN_MATCH_LINK_READY (1024) requires acknowledged firmware retry tables
and a verified empty management queue followed by clean shutdown. The
rate alone never implies a successful test. No packet data or DMA address
is accepted or returned.

Action 17 reuses WlanLookup for the opt-in 2.4 GHz Open System client
test. Bits 11 through 15 of flags indicate restricted (1), fresh beacon
missing (2), missing TX completion (3), firmware TX failure (4), no AP
reply (5), or AP response (6). For 4 and 6, bits 16 through 31 carry
the firmware or IEEE status respectively. No rate occupies these bits
for action 17. First check call success, a nonzero channel and the
station and queue flags. Only state 6 with status zero after verified
shutdown indicates acceptance. It conveys no WPA or connectivity state.

Action 18 uses the same 52-byte lookup for the 2.4 GHz association
diagnostic. States 1 through 6 describe the authentication step. State
7 means no association TX completion, 8 TX failure, 9 no valid reply,
10 refusal and 11 acceptance. The upper 16 bits hold firmware status
for 8, AP status for 10 and the validated association ID for 11. Only
state 11 after successful teardown indicates an accepted association
response. There is no persistent link or WPA key exchange.

Action 19 accepts the same 52-byte lookup and 2.4 GHz restrictions.
It preserves the earlier failure states. After AP acceptance it returns
state 12 for a matching first EAPOL-Key message or state 13 for a completed
wait without one. Both retain the AID in bits 16 through 31. These states
require the association TX completion, firmware acknowledgement of
timing, associated RXON and the power limit, and clean radio shutdown.
The fresh beacon must supply usable timing before the driver transmits.
No key data or packet contents cross action 19.

Action 20 adds a development-only WPA2 test. The four-byte aligned
116-byte WlanHandshake contains a WlanLookup at offset 0, a 32-byte
pairwise master key at offset 52 and a fresh 32-byte station nonce at
offset 84. Each call consumes one pair of nonzero inputs. The caller
must clear both fields on every return. After capturing a writable
request, the service clears them before radio I/O. Only lookup results
are published. This action accepts no arbitrary frame data.

The result uses the same five-bit state at bit 11 and 16-bit value at
bit 16. Authentication and association failures keep their earlier
states. State 13 means no first message, 14 means message two was
acknowledged without a verified message three, 15 reports a missing TX
completion and 16 a failed transmission. States 13 and 14 retain the
AID. State 15 carries the Q0 slot and 16 the firmware status. State 17
requires a verified third message, a successful matching fourth-message
completion and clean teardown. It returns the AID and releases the radio.

Action 21 uses the same WlanHandshake input and failure reports as
action 20. State 18 returns the AID after the fourth transmission
completes and retains the receiver under the caller's process ID.
Another radio operation returns 170 while the link is active. Failed
result delivery, owner exit and link failure release the receiver.

Action 22 reads a four-byte aligned 20-byte WlanLink snapshot. State
at offset 0 is a u32 with values 0 idle, 1 associated, 2 lost, 3 RF
blocked, 4 device fault and 5 shutdown failure. AID is a u16 at 4,
channel a byte at 6 and byte 7 reserved zero. Saturating u32 counters
at 8, 12 and 16 count beacons, accepted data and rejected data.
Only state 1 indicates an active link. Action 23 takes a null pointer
and zero length. Only the owner may disconnect an active link. Other
callers receive 5. Neither action exports keys or packet contents.

Action 24 starts the retained link's private IPv4 client on first use
and returns a snapshot on every call. Without a lab it returns 50,
without a link 1167 and for a different owner 5. A failed initial
copy-out cancels the start. The four-byte aligned 44-byte WlanDhcp
result contains six u32 fields at offsets 0 through 20 for DHCP phase,
gateway state, offers, DHCP ACKs, acknowledged data frames and failed
data frames. Phases 1 through 5 mean discover, request, address probe,
bound and conflict hold. Gateway values 0 through 4 mean none, ARP,
waiting for a reply, reachable and timeout. IPv4 address, mask, router
and DNS occupy offsets 24, 28, 32 and 36 in network byte order. Lease
duration in seconds is a u32 at 40. Only the bound phase publishes
configuration. This action never installs an application route.

On the [desktop Wi-Fi profile](../docs/HARDWARE.md#desktop-wi-fi-on-the-intel-6300)
the private service accepts action 25 for a WlanLink snapshot, 26 for a
2.4 GHz scan, 27 for a WPA2-Personal join and 28 for owner disconnect.
Scan and disconnect take null and zero length. Join takes a four-byte
aligned 104-byte input record with SSID and password arrays at offsets
0 and 36 and u32 lengths at 32 and 100. SSIDs occupy 1 to 32 bytes and
passwords 8 to 63 printable ASCII bytes. The kernel clears its password
buffer on return. A successful join publishes an adapter and starts DHCP.
The profile keeps diagnostic actions 1 through 24 disabled.

Only the registered shell may use actions 29 through 35. Action 29
returns a 140-byte WifiList containing count, automatic attempt due,
profile drive letter (zero for session only), automatic attempt scheduled
and four 34-byte WlanName records. The scheduled flag at byte 3 includes
waiting for a retry deadline or the physical switch. The due flag at
byte 1 is set only when the deadline has passed and the radio allows use.
Actions 30 and 31 import and export an opaque 296-byte authenticated
file. Action 32 takes the same input as 27 and
remembers a credential only after successful association. Actions 33
and 34 select an existing profile by exact SSID in a WlanName for
reconnection and removal. Action 35 takes null and zero length and
consumes one due automatic pass. The kernel schedules another pass
after a lost saved link, an interrupted switch or an absent network.
Action 28 from the shell also cancels a pending retry while disconnected.
The shell handles disk errors separately from association. The kernel
never returns a password or plaintext wireless key to these callers.

In the 676-byte and 932-byte forms, the scan starts at byte 264. A one-based inventory
slot identifies the first radio with a completed passive scan. Zero
means no completed scan, distinct from a nonzero slot with zero names.
The next three bytes give the name count (0 to 12), truncation flag and
number of channels scanned. Each 34-byte entry contains up to 32 raw
SSID octets followed by length and band mask (1 for 2.4 GHz, 2 for 5 GHz).
The startup list remains fixed outside interactive scan profiles.
Hidden names are omitted and
identical byte strings are merged across bands. Explorer and NETDIAG
escape backslashes and render nonprintable or non-ASCII bytes as
`\xHH`. Names are never used as commands or written to the boot log.

The 932-byte form appends eight 32-byte startup records at offset 676.
Each describes the latest attempted DMA firmware stage for the same
inventory slot. Stage zero has no trace, 1 means INIT and 2 means runtime.
Up to 16 message IDs precede the received count and stage. Command ID
and queue index refer to the last prepared startup command. A zero reply
ID indicates no matching response. Flags and length are from the
response header, with length including the four-byte command header.
Only an eight-byte reply supplies a raw response word. Its interpretation
is command-specific. The last dword records observed result operation
bits, including observations preceding a timeout. No scan frames or DMA
addresses are exposed through this trace.

WS2_32 and WSOCK32 expose getprotobyname and getprotobynumber at
ordinals 53 and 54. Protocol lookup returns a thread-owned PROTOENT
with a null-terminated alias list. Names are case insensitive. Unknown
names and numbers return WSANO_DATA. A protocol name can be known
even when sockets for that protocol are unavailable.

Winsock event selection tracks read, write, accept, connect and close on
the in-process IPv4 sockets. Adapter-backed TCP clients can also select
read, write, connect and close. A per-process worker checks adapter
readiness and pending overlapped I/O while external streams need service.
WSAAsyncSelect uses the same readiness and rearm state, delivering one
message per enabled event to a window in the calling process. Accept
inherits the notification target with the accepted socket's identity.
The catalogue exposes TCP and UDP.
A duplication ticket is valid once, in the same process, while the
endpoint is open. The local namespace holds up to 64 service registrations
with a single IPv4 address pair each and 32 snapshot lookups.
TCP accepts a zero SO_SNDBUF. Sends then submit directly up to the
transport's limit. The setting does not remove the kernel's 64 KiB send
buffer or the peer's receive queue. Accepted streams inherit the listener's
send buffer size.
On an adapter stream, a short segment waits while earlier data is
unacknowledged. TCP_NODELAY turns this off. Loopback never waits.
Synchronous SIO_KEEPALIVE_VALS sets TCP idle and retry times in
milliseconds. TCP_KEEPIDLE and TCP_KEEPINTVL report whole seconds.
Accepted sockets inherit the configuration. Disabling keep-alive
retains the times for a later SO_KEEPALIVE enable. Adapter streams
send probes while idle. Local peers signal closure directly.
GetExtendedTcpTable supports the three IPv4 TCP_TABLE_OWNER_PID
classes. It combines the session's loopback and adapter endpoints
in one snapshot, with optional address and port ordering. Bound
sockets that have neither listened nor connected are omitted.
Other table classes and IPv6 remain unsupported.
Vector operations support synchronous and overlapped I/O. An overlapped
TCP send remains pending across short writes until the entire vector is
accepted or an error occurs. Later sends on the same stream, including
through socket aliases, wait behind it. Closing the last socket during
a partially accepted send reports ERROR_CONNECTION_ABORTED and the
accepted byte count on the completion port.
A socket associated with a completion port accepts an OVERLAPPED without an event.
A supplied event is also signaled. Its low bit suppresses port delivery.
The socket's aliases share the association and completion key until the
last close. An attempt to bind the endpoint again fails. The supported
AcceptEx, ConnectEx and DisconnectEx paths use the same completion
mechanism. Closing a socket cancels its pending transfers. Port-bound
operations reserve a packet before transfer and share the kernel's pending
request and queue limits. SetFileCompletionNotificationModes accumulates
flags on the endpoint, including before association. Skipping synchronous
success suppresses only the inline completion packet. Skipping the file
object event preserves explicit OVERLAPPED events. Socket handles have
no separately waitable file event. Per-request CancelIoEx on sockets is
unsupported.
WSASendMsg shares WSASendTo for messages without ancillary data. The
local stack has no installable provider catalog for WSCGetProviderInfo.
Up to 64 pending transfers of at most 16 MiB each and 32 asynchronous
address lookups are supported. Completion callbacks are unsupported.
Address results must be released with the matching provider. IPv6
address formatting does not add IPv6 transport. See Windows Sockets for
the separate per-adapter IPv4 and DNS limits.

WinMM exposes the existing HDA renderer as one output device when present.
There is no capture endpoint. Waveform output accepts 16-bit stereo PCM
at 48 or 44.1 kHz, with the shared rate converter for the latter. It shares
exclusive access to the underlying driver with WASAPI. Header loops and
thread callbacks are unsupported. Each stream has 64 header slots. WinMM
also provides one virtual process-local MIDI loopback cable. Short messages
and system-exclusive data go to the opened input port. There is no physical
MIDI transport or synthesizer. Timer period requests are process-local and
the kernel already counts wait deadlines in milliseconds. There are no
auxiliary devices, mixer lines, MCI drivers or multimedia timer callbacks.

The ETW provider registry retains up to 64 per-process registrations,
with up to 16 event GUIDs per classic provider. There is no session
controller, enable callback delivery or event recording. EventWrite and
EventWriteTransfer check the registration and follow the disabled path.
EventSetInformation accepts provider traits up to 512 bytes and the
descriptor-type flag.

OpenThread checks access for retained thread objects. GetExitCodeThread
accepts THREAD_QUERY_INFORMATION or THREAD_QUERY_LIMITED_INFORMATION.
It returns STILL_ACTIVE until exit and the retained exit code afterward.
Thread times and cycle queries use the kernel's timestamp-counter
accounting. The native
NtQueryInformationThread provider implements ThreadTimes only. Context queries
support saved control, integer, segment and floating-point state in the
target's execution mode. Debug registers and extended processor state are
unsupported. Priority boost disablement is a per-thread policy flag. The
scheduler currently has no dynamic boosts. Processor relationships use the
single group of admitted xAPIC CPUs and a homogeneous CPUID profile.
SetThreadDescription stores up to 511 UTF-16 code units on the retained
thread. GetThreadDescription returns a separate LocalFree allocation.
Setting requires thread set or set-limited information access, and reading
requires query or query-limited information access.

Working set queries report residency, protection, sharing and lock bits.
Lock, unlock and prefetch cover committed private ranges in one allocation.
The lock budget is 256 pages per process. Discard accepts unlocked, aligned
read-write private pages and clears their contents while retaining commitment.
Memory priority hints on new private commitments use a reduced second chance
for priorities 1 through 3. The lower of process and thread priority applies.
Dynamic code prohibition is one way. It rejects executable allocations and
protection changes that the restricted process makes, in any process. An
unrestricted process can still make them in a restricted one. Shutdown
levels order process retirement. There is no retry dialog. DeadOS reports
an unknown Windows edition and unknown battery and AC telemetry.
`GetFirmwareType` reports the active BIOS or UEFI boot path.
Firmware reads expose captured ACPI FACP, APIC, HPET and MCFG tables
up to 4096 bytes each. Simple power requests retain at most 127 UTF-16 units.
System and execution requests inhibit system idle, display requests inhibit
display idle. Away mode and localized resource reasons are unsupported.

Jobs support one membership per process. Children inherit membership.
IsProcessInJob queries a live process against a specific job or any job.
The session supports up to 32 jobs with 24 processes each. Basic
accounting, process IDs, active process limits and termination on last
handle close are implemented.
Lowering an active process limit to zero leaves current members running
and blocks further admissions. A job can report to one completion port.
It posts new processes, normal and abnormal exits, the last exit and a
refused process, and drops messages that a full port cannot hold. Exits
caused by TerminateJobObject are not posted. Processes that are already
members are announced on association. Closing the last handle to the job
ends the association. Windows posts more messages than DeadOS when it
refuses a new child over the limit. Limit violation messages and the
notification limits remain unsupported. A named job gets the same default
DACL as a [named mapping](#shared-sections-and-mapped-views).
CreateJobObject refuses a security descriptor.
The extended limits support suppression of the unhandled fault dialog
and process memory limits at least as large as the address-space mapping
ceiling. Tighter limits, job-wide memory limits, nested jobs, breakaway
and extended I/O counters remain unsupported. Peak counters sample
private commitments on assignment and after address-space edits.

Before assignment a job may restrict the use of other jobs' USER handles,
clipboard reads and writes, display changes, global atoms, desktop creation
and shutdown. System parameter setters are unsupported throughout the
session. Private global atom namespaces share the session's storage limit.
Changing UI restrictions with active members is unsupported.

GetProcessMitigationPolicy accepts an eight- or sixteen-byte creation
options mask. The creation attribute supports DEP, which is enforced
on both native and compatibility address spaces. Neither address space
uses user shadow stacks. A 16-byte creation policy may explicitly request
CET_USER_SHADOW_STACKS_ALWAYS_OFF in its second word. The four-byte
ProcessUserShadowStackPolicy query reports zero flags. Enabling shadow
stacks or strict mode is unsupported. Other creation mitigations are
neither reported as available nor accepted.

SetProcessMitigationPolicy supports the dynamic code, strict handle check
and signature policies on a running process. None can be turned off again.
The signature policy maps executable images only from the boot volume's
System32 and SysWOW64, whose files are read-only, and refuses others with
error 577. DeadOS does not evaluate Authenticode signatures, so neither
Microsoft nor Store signatures are told apart. Strict handle checks accept
both flags together. A call that names a handle which is not open then
raises STATUS_INVALID_HANDLE at its return address. CloseHandle and the
source of a duplicate only fail, as on Windows. The check covers file,
memory, section, token, synchronization, wait, process, thread, job and
completion port services. GUI, registry, socket and device services only
fail the call.

PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY supports zero and
PROCESS_CREATION_CHILD_PROCESS_RESTRICTED. The kernel applies the
restriction to the new process's token before its first thread runs.
It persists through token duplication and filtering. A restricted
creator cannot launch another process, including with an explicit token.
GetProcessMitigationPolicy reports the restriction through
ProcessChildProcessPolicy. Overrides and secure-process exceptions
remain unsupported.

A registered wait whose callback runs in the wait thread shares that
thread with up to 62 other such waits. Other registered waits use a
dedicated pool worker. Each retains a duplicate of the target handle until
its thread leaves the last kernel wait on it. Process creation accepts the
current parent as a startup attribute. Other parent selection fails. A restricted DLL search can include the application folder,
the configured DLL directory and the system folder.

RegQueryMultipleValuesW can take one value in a single registry service
call. Larger requests fail with ERROR_NOT_SUPPORTED because independent
queries cannot supply a consistent snapshot.

Native key mutation targets the same volatile profile as HKCU, under the
current desktop token's SID. Machine hives stay read-only. Counted strings
use the process heap for owned buffers. NT error translation covers the
provider status set and records the last translation on the thread object.
Object queries supply basic grants and counts, types, file names and
available synchronization names. Volume names identify the current mount
profile. Volume path resolution is limited to drive mounts. Size and free
space queries are supported only on the boot filesystem. The desktop has
one console session and an empty MSIX package catalogue.

### Local diagnostics, drawing and property storage

DbgHelp supports eight independent symbol sessions. The default search
path is the current directory. With module enumeration enabled, lookups
cover named PE exports in loaded local images. StackWalk64 follows flat
i386 frame-pointer chains. FPO recovery, PDB and source lines, remote
symbols, symbol servers and minidump generation are unavailable.

Each DC can record up to 4096 path points for line, polygon, rectangle
and flattened cubic segments. Painting or selecting the completed path
consumes it. Path widening and saving an active path are unsupported.
GdiAlphaBlend and AlphaBlend handle memory surfaces with constant or
premultiplied alpha. TransparentBlt supports RGB color keys on memory DCs
with positive dimensions and nonoverlapping source and destination.
Logical fonts with nonzero lfUnderline use the selected face's underline
position and thickness on window and memory DCs. GetObject preserves
the requested byte and GetTextMetrics reports a set underline flag.
Enhanced metafiles retain a validated in-memory copy up to 16 MiB.
Unscaled playback covers pixels, moves, lines, ellipses and rectangles.
There is no recording or printer DC. Selected TrueType faces provide
glyph indices, ranges, advance and bearing queries, and glyph metrics.
Uniscribe supports a single printable ASCII run with a per-font cache.
Bitmap fonts use character codes. Complex scripts and bidi are unsupported.

PROPSYS memory stores retain their own values through final release.
Property name resolution covers a fixed set of canonical keys. Numeric
and string comparisons do not provide general variant coercion.

## Rust support is optional

- `deados-bindings` contains ABI types and raw DLL imports. It is `no_std` and
  supplies no allocator, panic handler, runtime initialization or entry point.
- `deados-helpers` adds optional Rust conveniences such as strings and command
  parsing. It does not choose the application's allocator or startup policy.
- `deados-startup` is an explicit choice for the current freestanding Rust
  programs: process-heap allocation, stack probing and abort-on-panic behavior.
- `deados-runtime` implements the exported services. Conventional DLL providers
  expose their own PE export tables and forward implemented names to it. The
  remaining static test clients share implementation through `deados-win32`.

An application built in another language needs the public DLL ABI, not these
Rust crates. Rust applications using another runtime may use the bindings
without linking DeadOS's allocator and panic handler.

## Registry, verification contexts and token membership

ADVAPI32 reads the mounted machine SOFTWARE and SYSTEM hives. The class
root resolves through the machine Software\Classes branch. The current
user has a session-wide volatile profile, initially containing Software.
New keys require REG_OPTION_VOLATILE. Persistent creation and writes to
machine hives return errors. There is one shared view for both machines.
The profile holds 64 keys and 96 values with up to 2 KiB per value.
Case-insensitive lookup folds ASCII letters and compares uncased Latin-1
symbols such as ® literally. It rejects non-ASCII letters with case.
Profile components and value names are limited to 255 UTF-16 code units.
Key handles use process access grants. Deleting a
leaf invalidates its identity even when another handle survives deletion.
The native query path remains limited to mounted machine hives.
RegSetKeyValueW creates a missing relative key. RegDeleteKeyValueW only
opens an existing one. Both close temporary handles. Atomic key rename,
transaction creation and transacted registry writes are unsupported.
A failed transaction never falls back to a normal registry operation.

CryptAcquireContextA/W support verification-only PROV_RSA_FULL and
PROV_RSA_AES contexts with the default provider or its enumerated name.
BCryptGenRandom accepts the system-preferred flag with a null handle or
the RNG pseudo-handle without that flag. The
legacy input-entropy flag is ignored. For nonempty requests, both
CryptGenRandom and BCryptGenRandom use RDRAND and report failure on
exhausted retries. Without RDRAND the kernel can supply HMAC_DRBG output
from a successfully rotated private dev-lab seed or the desktop Wi-Fi
profile's boot-time TPM seed. The latter enables only the random operation
of the private development service. This limited
implementation does not reproduce the Windows default provider.
SystemFunction036 (RtlGenRandom) draws from the same source. The CNG
provider supports streaming SHA-1 and SHA-256 with private hash state.
Open hashes survive closing the algorithm handle. HMAC, reusable hashes,
public-key algorithms and persisted key containers remain unavailable.
ProcessPrng uses the same source with a pointer-sized byte count. It
reports failure if no random source is available. Windows
documents an unconditional success return.

ADVAPI32 builds ACL headers, absolute descriptors and trustee records
in caller storage. ConvertStringSecurityDescriptorToSecurityDescriptorW
supports a subset of revision 1 SDDL with numeric and selected well-known
SIDs, ordinary allow, deny, audit and mandatory label entries. It accepts
up to 4095 ASCII characters and returns a self-relative descriptor of
up to 4096 bytes owned by LocalFree. Conversion alone does not grant
object access or imply support for all policies at object creation.
LookupAccountNameW resolves selected English well-known principals on
the local system, including SYSTEM, Everyone, built-in aliases and the
application package group. For known primary token SIDs, GetUserNameA/W
return the account name and count the terminator. With a short buffer the
ANSI call reports twice that count for the supported ASCII names, as
observed on Windows build 26100 with code page 1252. GetUserNameExW
supports the SAM-compatible name format. The desktop is a standalone
workstation with no domain, workgroup or cloud join. NETAPI32 returns
local join status and basic machine role. Remote queries, SAM account
records and domain lookup are unsupported.

BuildSecurityDescriptorW accepts a single access entry on a new or empty
DACL. It retains existing SACL bytes, resolves SID trustees and selected
well-known names, and reads CURRENT_USER from the live process token.
One ordinary grant can extend an existing canonical DACL containing
unflagged allow and deny entries. Adding audit entries or replacing
permissions in a populated DACL remains unsupported.
SetEntriesInAclW accepts up to 32 ordinary grants and revocations
without inheritance flags in a 4,096-byte ACL. It also accepts a single
set or deny on an empty ACL. AddMandatoryAce appends an integrity label
to caller storage if the ACL has room. Descriptor readers support
absolute and self-relative records
with ordinary ACEs, mandatory labels and SIDs of up to 15 subauthorities.
Component, ACE and subauthority pointers borrow the source record. String
SID conversions use LocalFree storage and support decimal subauthorities,
hexadecimal authorities and the SDDL provider's known aliases.

GetExplicitEntriesFromAclW copies ordinary access grants and denials
and their SIDs into one LocalFree allocation. Object and audit entries are
unsupported. The desktop has no service control manager, alternate logon
session launcher or lookup-only job open.

ADVAPI32 exposes provider names and types, incremental SHA-1 and
PROV_RSA_AES SHA-256 hashes, hash value injection and retrieval, and
legacy RC4 session key generation, key length and algorithm queries,
plaintext key blob import, export and decryption. RC4 is
for legacy interoperation only. Verification contexts return NTE_NO_KEY
for user keys and NTE_BAD_KEYSET for signing. Local Unicode event sources
send type, category, event ID and insertion strings to the serial diagnostic
sink within 512 UTF-16 units. Remote logging, SID and binary attachments
and persistent event logs are unsupported.

CRYPT32 memory stores support adding encoded certificates, enumeration,
find-any and SHA-1/SHA-256 thumbprint searches, context reference counting
and hash properties. Deletion consumes the supplied reference and removes
the certificate from enumeration. Other references remain valid. The local
OID table supports lookup and release of explicitly installed functions
with a null module. Registry loading, signed CTLs, persisted NCrypt keys,
certificate-management UI and credential prompts are unavailable.
Local collection stores retain ordered siblings.
Logical system stores are process-local, initially empty and volatile.
The DER subset supports RSA and EC public keys, v3 extensions, common
name and alternative name queries, and key and enhanced key usage.
Binary queries parse X.509 and CMS SignedData. File queries also extract
the first revision 2 PKCS #7 signature from a PE certificate table up to
16 MiB. CryptMsgGetParam returns version 1 issuer-and-serial signer records
in caller storage. CERT_FIND_SUBJECT_CERT searches for that identity.
These operations only inspect metadata. Native signer authentication,
revocation checking and system trust anchors are unavailable. Issuer
search follows at most 16 local elements. Every chain reports a partial
chain or an untrusted root. Explicit signature checks support RSA PKCS#1
v1.5 with SHA-256. Private key acquisition can return an explicitly
cached, caller-owned provider handle. It cannot load private keys.
Closing a store ordinarily leaves outstanding contexts usable until
their last reference is freed.

WinVerifyTrust defaults to TRUST_E_PROVIDER_UNKNOWN. For isolated tests,
run `python scripts/cache_authenticode.py OUTPUT FILE [FILE ...]` on a
trusted 64-bit Windows host. Set `DEADOS_WVT_CACHE` to the absolute output
path and pass `features=["authenticode-lab"]` to `runtime.compile_runtime`
for a private test build. The host checks each file with the generic
noninteractive verification action. The embedded cache accepts only
stateless file requests with matching policy, extension, size and full-file
SHA-256, within one hour of the check according to the guest clock.
This assumes trusted build inputs and time. No guest chain evaluation or
revocation refresh occurs. Do not distribute test runtimes.

Data protection uses a private authenticated record format with optional
entropy and an encrypted description. The secret lasts only for the
current desktop boot. After restart, previously protected data cannot
be recovered. There is no Windows DPAPI blob interchange or prompt UI.
Memory protection uses deterministic XTS-AES on whole 16-byte blocks.
It supports process, machine and logon scope. Memory blocks do not carry
authentication tags. Both APIs require AES-NI and RDRAND and accept up to
16 MiB per request.

SHELL32 IsUserAnAdmin (also ordinal 680) tests enabled Administrators
membership on the effective token.

IP Helper exposes IPv4 adapter and loopback rows through GetIfTable2
and GetIfEntry2. A nonzero interface LUID takes precedence over an index.
Free the returned allocation with FreeMibTable. Interface indices, LUIDs,
names and GUIDs identify the current adapter slots. GUIDs also incorporate
the MAC address. A retained desktop Wi-Fi connection uses
[interface type 71](https://learn.microsoft.com/windows/win32/api/iptypes/ns-iptypes-ip_adapter_info)
and [native 802.11 media](https://learn.microsoft.com/en-us/windows-hardware/drivers/netcx/writing-a-wificx-client-driver).
Rate and traffic data are unavailable and read as zero.
No DHCP parameter requests or lease management are available.
DnsQuery_W accepts standard synchronous A queries, returns one address
with zero TTL and uses DnsFree with DnsFreeRecordList for cleanup.

## Windows Sockets

WS2_32 supports IPv4 TCP loopback across processes without an adapter.
The kernel owns a session-wide table of 256 bound endpoints, including
listeners and both sides of each connection. A queued connection belongs
to the listener until accept. Closing the listener resets queued connections
and leaves accepted streams intact. Bind accepts 127/8 or the wildcard
address and assigns ephemeral ports in 49152?65535. Wildcard binds
overlap every local address on that port. Concurrent overlapping TCP binds
are rejected even with SO_REUSEADDR.

Each direction has a 16 KiB receive queue. Calls may transfer fewer bytes
than requested. Send shutdown allows queued data to drain before EOF
and leaves the reverse direction available.

A blocking call sleeps in the kernel until one of its own streams is ready,
another thread of the process changes a socket, or its timeout ends. A call
that waits for more than 64 different streams samples them every 10 ms. One
thread per process delivers WSAEventSelect and WSAAsyncSelect notifications
and overlapped results when the kernel reports a change. Ending a thread that
sleeps in a call is safe. Ending or suspending one while it runs inside WS2_32
can leave the provider's lock held, and then other Winsock calls of the
process wait.

The process owns up to 256 socket handles before aliases. Its final
WSACleanup closes its endpoints. Process exit also releases kernel state.
UDP delivery remains process-local. Readiness sets hold up to 64 sockets.
Legacy name queries cover the local host, numeric IPv4 addresses and a
small service table.

An unbound IPv4 stream or one bound to INADDR_ANY can connect through the first
Ethernet adapter with a DHCP lease, falling back to a leased desktop
Wi-Fi adapter. An explicit wildcard binding retains its assigned port
through the adapter connection. A failed connect restores the binding.
Automatic port allocation skips wildcard reservations and live or closing
adapter connections. Up to eight external connections
and one DNS lookup can run at a time per adapter. Existing operations
stay on their original interface. Nonblocking connect reports WSAEWOULDBLOCK while
the handshake is in progress. WSAEnumNetworkEvents reports the outcome
in FD_CONNECT. SO_ERROR consumes the saved asynchronous socket error.
The adapter requires a DHCP lease and the client needs the shared random
source described above. The stream supports send, receive, peek, timeouts,
select, WSAPoll and shutdown. It buffers 64 KiB in each direction and
reports that it is writable when 2 KiB are free. SO_SNDBUF and SO_RCVBUF do
not change these sizes. External listening, external connections bound to a
specific local address, generic UDP, IPv6 and cross-process socket handle
transfer are unsupported. See docs/HARDWARE.md for transport limits.

GetAddrInfoW and FreeAddrInfoW share the IPv4 resolver with getaddrinfo.
The resolver can send an ASCII A question to the DHCP DNS
server. Numeric-only queries and reserved invalid names stay local.
The resolver consumes one address. It has no search suffix, cache,
DNSSEC, TCP fallback or reverse network lookup. No public Schannel or
general HTTPS implementation is implied by the private TLS client.
WSAPoll checks local read and write readiness, pending accepts, EOF and
invalid descriptors. Notification masks accept FD_OOB, but there is no
out-of-band source. The if_nametoindex
lookup is limited to the identifiers returned by GetAdaptersInfo.

InternetGetConnectedState and InternetGetConnectedStateExW report a LAN
connection for an active adapter with link, IPv4 address and router.
This local status does not establish reachability of any particular host.
InternetQueryOptionW supports connected state and direct proxy settings
for a null handle.

WinINet supports direct synchronous ANSI HTTP GET over IPv4. Responses
must use Content-Length or close the connection and fit in 4 MiB including
headers. Handles inherit timeouts, context and status callbacks. Closing
a session invalidates its connections and requests. InternetCrackUrlA
splits HTTP, HTTPS and FTP URLs without decoding. InternetCanonicalizeUrlA
handles HTTP and HTTPS with ASCII authorities without user information,
default port removal, path dot segments and selected escaping options.
It preserves the query and fragment without decoding. InternetSetCookieW
accepts simple ASCII host-only session cookies for HTTP in this process.
TLS, proxies, redirects, asynchronous I/O, uploads, chunked responses,
persistent cookies and wide session creation are unavailable.

The limited WLDAP32 exports use the WinLDAP and WinBER C calling convention.
There is no LDAP session, transport or message allocator. Initialization
returns null and directory operations report errors.

The offline WinHTTP profile cannot create a session. Option, callback,
authentication and upload calls reject unsupported operations or invalid
handles. SSPI exposes a version 1 ANSI table with no packages.
The asynchronous WinHTTP proxy resolver is unavailable. CryptHashCertificate2
supports SHA-1 and SHA-256 with default flags. Generic certificate encoding,
self-signed certificate creation and image certificate editing are unsupported.
No credential vault, password-protected key import or
CNG cipher and key agreement provider is available. The default certificate
chain query supports the basic parameter block, current time and local
issuer search without usage constraints. Every root remains untrusted.
A chain result alone does not establish TLS authentication.

## COM and Automation

OLE32 supports per-thread initialization counts, STA/MTA exclusion,
task memory, GUIDs and same-thread in-process multiple-use factories.
CoGetMalloc shares the shell task allocator. External locks retain local
COM objects until unlock or thread apartment teardown. Remote object
disconnection and OLE clipboard rendering are unavailable.
CoGetApartmentType distinguishes the first STA, secondary STAs and
explicit or implicit MTA membership. CoIncrementMTAUsage supports up to
64 outstanding process-wide cookies. CoDecrementMTAUsage releases a cookie
on any thread. Neutral and application STAs are
unsupported. CoRegisterMessageFilter retains one filter per STA, transfers
the old reference on request and releases the filter on teardown.
There is no cross-apartment call dispatcher to invoke the filter.
CoGetObjectContext exposes IUnknown and IContextCallback for explicitly
initialized threads. Callback dispatch requires the original thread and
the same live context. There is no marshaling to another apartment.
Class monikers accept the clsid:GUID: syntax without bind options.
Each apartment has 16 registrations and 32 local drop-target slots.
Registration retains the interface until revocation or cleanup.
Cross-thread marshaling, external servers and OLE drag transport are
outside this profile.

OLEAUT32 supplies length-prefixed UTF-16 strings, variant initialization
and cleanup, and owned one-dimensional arrays of scalars, BSTRs and
variants. Array access tracks locks. Deep copies retain interface
values inside variants. Interface arrays, foreign descriptors and
multidimensional arrays are unsupported. DispGetParam handles reversed
positional and named arguments, exact copies and selected integral
conversions including conversion to double. Vector queries and element
access validate owned descriptors and use the declared lower bound.
VariantCopy and array BSTR copies preserve odd byte lengths. VarBstrCmp
uses the shared UTF-16 collation rules. LoadRegTypeLib looks up the
class hive, where this installation has no registered type libraries.
Parsing a registered type library is unsupported.

WinRT initialization shares the COM apartment and balancing rules.
The string contract supports copied HSTRINGs and caller-owned references
through deletion. The reference buffer and header must remain live.
No activatable WinRT classes are installed.

The desktop delivers legacy keyboard and mouse messages and keyboard
WM_INPUT packets. A process registers the keyboard with
RegisterRawInputDevices, either for its focus window or for a target
window. A target window with RIDEV_INPUTSINK also receives keys while
another process has focus, with RIM_INPUTSINK. RIDEV_EXINPUTSINK does the
same only while the focus process registers no keyboard.
RIDEV_NOLEGACY withholds legacy key messages from the focus process, and
RIDEV_NOHOTKEYS withholds its RegisterHotKey chords.
GetRawInputData returns RAWINPUTHEADER and RAWKEYBOARD with a null
hDevice, as for injected input, because no device is enumerable.
Registration for the mouse fails with ERROR_NOT_SUPPORTED, as does
page-only registration for generic desktop controls. Registrations for
other HID collections succeed but deliver nothing, because no HID input
device is enumerable. Destroying a target window removes its
registrations. The desktop publishes no digitizers or WM_TOUCH handles.
Pointer and raw input enumeration return empty lists. Touch injection
is unavailable. On AMD64, GetRawInputBuffer consumes keyboard packets
from the calling thread only. The WOW64 buffered layout is unsupported.
Registration for pointer device changes is unsupported.
The desktop also lacks device broadcast and power setting subscriptions.
Registration for either fails with ERROR_NOT_SUPPORTED for valid requests.

WTSAPI32 reports the console session ID, active state and local
protocol on the current server. WTSFreeMemory releases query buffers.
There is no remote desktop service binding for session notifications.

TPM Base Services exposes no TPM device and issues no TBS contexts.
Device queries report TBS_E_TPM_NOT_FOUND. Command submission rejects
invalid contexts without accessing input or result buffers.

WinHttpGetIEProxyConfigForCurrentUser reports ERROR_FILE_NOT_FOUND.
The local profile has no IE connection settings store. HTTP transport
and proxy discovery are unsupported.

IP Helper exposes no pending address-change subscription. NotifyAddrChange
returns ERROR_NOT_SUPPORTED for paired arguments. CancelIPChangeNotify
reports no matching request. NotifyIpInterfaceChange rejects subscriptions
and CancelMibChangeNotify2 has no live registration to cancel.
GetAdaptersAddresses and GetInterfaceInfo report ERROR_NO_DATA without
a native adapter. GetInterfaceInfo does not marshal a running adapter.
GetAdaptersInfo retains the legacy IPv4 snapshot.

GetAdaptersAddresses returns IPv4 records for AF_UNSPEC and AF_INET.
With a native adapter present, it includes the local IPv4 loopback path
and uses the interface indices and LUIDs from GetIfEntry2. Records,
strings and socket addresses live in the caller's buffer. A sizing call
or a short buffer reports ERROR_BUFFER_OVERFLOW and the required size.
The provider supports skipping unicast addresses, DNS servers and
friendly names and requesting IPv4 prefixes and gateways. It has no
IPv6 data, WINS servers, anycast addresses or multicast membership
list. Compartment selection, tunnel order and flags outside 0x1ff
are unsupported. The connected subnet and additional prefix entries
describe address ranges, independent of multicast membership.

The desktop supports the canonical DPI contexts on a single virtual
96-DPI panel. Awareness is selected once per process. GetSystemMetricsForDpi
scales the classic caption, menu, button, icon, scrolling and minimum
size metrics. The screen and fixed frame strokes retain their dimensions.
AdjustWindowRectExForDpi uses those caption and menu metrics. SHCORE
exposes the same monitor and awareness calls as the scaling API set.
EnableNonClientDpiScaling accepts per-monitor-aware top-level windows
during WM_NCCREATE on the GUI thread. The display stays at 96 DPI.
Thread overrides,
manifest DPI selection, different per-monitor scale factors and physical
density measurements are unsupported. The BIOS power profile cannot
subscribe to suspend or resume notifications.

## WASAPI rendering

CoCreateInstance supports the in-process MMDeviceEnumerator after COM
initialization. GetDefaultAudioEndpoint exposes active HD Audio render
and capture endpoints for all three roles. An unavailable direction
returns E_NOTFOUND. EnumAudioEndpoints returns a snapshot of matching
devices, including an empty capture collection on output-only hardware.
GetId returns a caller-owned opaque string. GetDevice reopens the endpoint
by that ID. Free returned ID strings with CoTaskMemFree.
OpenPropertyStore supports read-only access to the friendly name, device
description, interface name, form factor and native format. Strings and
format blobs are caller-owned and released with PropVariantClear.
Activate supports IAudioClient. GetMixFormat
returns caller-owned WAVEFORMATEXTENSIBLE PCM allocated with CoTaskMemAlloc.

The shared-mode render profile accepts one client system-wide, zero
periodicity and a null session identifier. The native format is signed
16-bit stereo PCM at 48 kHz, either WAVE_FORMAT_PCM or matching extensible
PCM. Initialize also accepts 44.1 kHz stereo S16 with
[AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM](https://learn.microsoft.com/en-us/windows/win32/coreaudio/audclnt-streamflags-xxx-constants).
The converter uses linear interpolation and preserves phase between packets.
AUDCLNT_STREAMFLAGS_EVENTCALLBACK enables event-driven rendering. Register
an event with SetEventHandle before Start. While running, the device signals
it at most once per 10 ms when at least 480 device frames are free. The
kernel retains a reference until replacement, stream close or process exit.
Other stream flags and sample formats are unsupported.
IAudioStreamVolume supplies two independent linear gains from zero to one.
Click the taskbar speaker for a vertical volume slider and Mute checkbox.
The arrow keys adjust the level and Space toggles mute. Right-clicking the
speaker offers preset levels and a [stereo sound test](../docs/HARDWARE.md#intel-hd-audio-playback).
The test uses the active analog output and cannot interrupt a PCM client.
Changes apply to new packets, leaving samples
already queued for DMA unchanged. The master setting belongs to the
controller and resets at boot.
Initialize provides 100 to 1000 ms of capacity. GetBufferSize and
GetCurrentPadding report frames at the client rate. IAudioRenderClient
permits one outstanding packet. ReleaseBuffer accepts the full reservation,
cancellation with zero frames, or AUDCLNT_BUFFERFLAGS_SILENT. Stop preserves
pending samples, Reset discards stopped data, and Start resumes playback.
The device is released on process exit or when all client and service
references are gone. Polling and packet submission serialize on the
client. A contending thread parks on the client's busy byte so the owner
can run and release it even when the polling thread has higher priority.

[IAudioClock](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclock-getposition)
reports consumed device frames at 48,000 units per second, including for
converted streams. GetPosition can also return the performance counter in
100 ns units. The position freezes on Stop and returns to zero on Reset.
When the queue drains, DMA stops and the clock holds its last position until
more samples play. It does not extrapolate through underruns.

Exclusive mode, mixing, writable property stores,
notifications and latency queries are unsupported. The device period is a
nominal 10 ms interval. See [IAudioClient](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nn-audioclient-iaudioclient)
and [render packets](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nn-audioclient-iaudiorenderclient).

## WASAPI capture

Select the default eCapture device, activate IAudioClient and use
shared mode with the native 48 kHz stereo S16 PCM mix format. The
[internal microphone](../docs/HARDWARE.md#built-in-microphone) has one
system-wide capture client independent of rendering. Initialize reserves
the input without starting DMA. Capacity is 100 to 1000 ms, rounded up
to a complete 10 ms period. Polling and event-driven capture are available.
Register a separate event before Start when using EVENTCALLBACK.

GetCurrentPadding and GetNextPacketSize report the next packet length
(480 frames, or zero when empty). [IAudioCaptureClient::GetBuffer](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudiocaptureclient-getbuffer)
returns one packet with optional frame position and an estimated timestamp
in 100 ns units based on the millisecond device poll. A queue overrun drops
the oldest packets and flags a discontinuity on the next delivered packet.
An empty read reports AUDCLNT_S_BUFFER_EMPTY. Pair a successful read on
the same thread with [ReleaseBuffer](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudiocaptureclient-releasebuffer).
Release the whole packet to consume it or zero frames to read it again.

Stop preserves queued complete packets. Reset on a stopped client clears
the queue and resets the 48 kHz [audio clock](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclock-getposition).
Releasing the final client or service reference or exiting the owner
process releases capture. Capture format conversion, loopback recording,
input gain controls, exclusive mode and legacy waveIn recording are unavailable.

## Shell path utilities and RPC UUIDs

The local profile maps CSIDL_COMMON_APPDATA and FOLDERID_ProgramData
to ProgramData at the system drive root. Folder creation and existence
checks follow the same flags as the other physical folder lookups.

SHLWAPI IsOS reports the local NT workstation profile. QISearch uses
the first table entry for IUnknown and retains successful results.
SHLWAPI supplies the selected legacy `MAX_PATH` path operations, string
comparison and integer conversion, URL classification and extraction, and
ANSI file-URL conversion. File and directory tests query the shared file
provider with caller-width NT attributes. The string comparison profile
covers simple English and Latin ordering. Locale-specific collation, DBCS
paths and general URL canonicalization remain outside this profile.
StrCmpLogicalW compares ASCII digit runs by value, then by leading
zero count. SHCreateMemStream and IsCharSpaceW are also exported at
ordinals 12 and 29. SHAutoComplete has no completion source. SHDeleteKeyW
shares the registry provider's recursive deletion limit.
PathMatchSpecW compares the full supplied name against semicolon-separated
patterns within the legacy path bound. It skips leading spaces in each
pattern and supports DOS star, question mark and extension matching.

RPCRT4 supplies `UuidCreate`, `UuidFromStringW`, `UuidToStringW` and
`RpcStringFreeW`. It parses canonical UUID text, returns lowercase text in
process-heap allocations, and clears the string pointer on release. Generation
uses the CPU's advertised RDRAND and produces version-4 UUIDs. An unavailable
random source returns `RPC_S_CANNOT_SUPPORT` and leaves the UUID unchanged.
RPC bindings and transport remain outside this profile.

## DOS path names

`GetShortPathNameA/W` and `GetLongPathNameA/W` validate local paths through
the shared file provider. They use stored alternate names exposed by
FAT32 and read-only NTFS directories. Components without an alternate
spelling retain the caller's spelling. Relative paths, current-drive rooted
paths and local drive paths preserve the caller's separators and dot
components in the result.
Size queries include the terminator. Successful writes report the name length
and support in-place conversion. A separate undersized wide buffer can receive
complete components before the size is returned.

Each directory search or exact component lookup accepts up to 255 UTF-16
units. The native path must still fit in 512 UTF-16 units including the
mount prefix. The ANSI entry points use Windows-1252 and substitute `?`
for unrepresentable characters. Use the wide APIs for lossless Unicode
conversion. UNC paths, per-drive working-directory history and aliases
beyond those exposed by the filesystem provider remain outside this profile.

`GetFullPathNameW` expands local DOS paths, conventional UNC paths, and
device spellings lexically. It preserves the trailing directory separator
when applicable and returns the final component pointer inside the caller's
buffer. Qualification and size queries do not open the path or its volume.
The qualified spelling is bounded to 512 UTF-16 units. Per-drive working
directory history and UNC file access are outside this profile.

File operations resolve bare and relative drive names on the current
drive against the process working directory. CreateFile accepts default
security attributes and propagates the inheritance flag to the new
handle. Explicit security descriptors remain unsupported.

The desktop environment publishes USERPROFILE, APPDATA and LOCALAPPDATA
for the Default profile. The corresponding Shell paths can be used for
writes when a writable system data volume supplies those directories.
ExpandEnvironmentStringsA/W preserve unknown variables. The ANSI call
uses Windows-1252. As observed on build 26100, its size query and short
buffer result include one extra byte beyond the terminated text. Success
returns the actual byte count including the terminator.

## Temporary files and legacy file seek

`GetTempPathW` selects `TMP`, `TEMP`, `USERPROFILE`, then the Windows directory.
It expands relative local DOS paths against the current directory and appends
a trailing backslash without querying the filesystem. GetTempPath2W uses
the same search order for the current non-SYSTEM desktop identity.
UNC paths and per-drive
directory history are outside this profile.

`GetTempFileNameW` validates the supplied directory, uses up to three prefix
units and formats the low 16 bits of the supplied value. A nonzero value
formats the name alone. An automatic value reserves an empty file with
exclusive creation, retries name collisions and closes the file before
returning. Creation follows the mounted volume's filename and attribute limits.

`SetFilePointer` joins the optional high word with the low word and checks the
result before updating the shared file offset. A successful low-word result
of `0xffffffff` clears last error. Negative seeks report
`ERROR_NEGATIVE_SEEK` for both seek APIs.

`MulDiv` uses a wide intermediate, rounds halfway results away from zero,
and preserves last error. The x86 and AMD64 entries follow their respective
NT 10 behavior at the signed 32-bit extrema.

## ANSI file names, file size and directories

`CreateFileA`, `GetFileAttributesA` and `SetCurrentDirectoryA` decode the name
through Windows-1252 and call the Unicode entry point; a NULL name stays NULL.
Names of 32,767 bytes or more fail with `ERROR_INVALID_PARAMETER`, and names of
65,535 bytes or more with `ERROR_FILENAME_EXCED_RANGE`, before the Unicode
entry point runs. The Unicode path functions report a NULL or empty name as
`ERROR_PATH_NOT_FOUND`, except that `ReplaceFileW` rejects NULL names with
`ERROR_INVALID_PARAMETER`. `SetCurrentDirectoryW` reports NULL as
`ERROR_INVALID_PARAMETER`, an empty name as `ERROR_INVALID_NAME`, and a name of
`MAX_PATH` or more units as `ERROR_FILENAME_EXCED_RANGE`. A successful
`CreateFileA/W` sets the last error to `ERROR_ALREADY_EXISTS` when
`CREATE_ALWAYS` or `OPEN_ALWAYS` found the file, and to zero otherwise. Every
handle it opens also holds `SYNCHRONIZE` and `FILE_READ_ATTRIBUTES`, so access
0 still opens a handle that can query the file. The file functions remove all
trailing dots and spaces from the final name component, and one trailing dot
from an earlier component unless another dot precedes it, as Windows full-path
resolution does. Windows passes `\\?\` names through literally; DeadOS still
resolves their dot components and trailing characters.

`GetFileSize` returns the low word of the size and stores the high word when
asked; a low word of `0xffffffff` sets the last error to zero. Other successes
leave it unchanged. `GetSystemDirectoryA/W` return `system32` under the Windows
directory published in the shared data page, for 32-bit processes as well. A
short buffer is left untouched, and the size returned includes the
terminator.

`RemoveDirectoryW` deletes an empty directory. Another handle that reads or
traverses the directory without sharing delete access makes the call fail
with `ERROR_SHARING_VIOLATION`, as does the calling process's current
directory under any spelling. As in Windows, share checks ignore handles
without read, write or delete access, such as one that only reads
attributes. The volume root fails with
`ERROR_ACCESS_DENIED`. Windows also refuses other processes' current
directories, because every process holds its current directory open; DeadOS
holds no such handle. When other handles share delete access, Windows
removes the name at once; DeadOS keeps it pending until the last handle
closes, as `DeleteFileW` does.

CreateFileW accepts [FILE_FLAG_OPEN_REPARSE_POINT](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew)
on ordinary files. The supported volumes expose no reparse points, so the
same lookup and sharing checks apply. The combination with CREATE_ALWAYS
remains unsupported.

CreateFileW supports FILE_FLAG_DELETE_ON_CLOSE on writable regular files.
The requesting open includes DELETE access. Compatible readers can still
open with FILE_SHARE_DELETE until the final copy of the requesting handle
closes. New opens then fail with access denied. Final release removes the
file. This profile excludes concurrent image and data-section leases on
files marked for cleanup. Drive-relative file names on other drives start
at the drive root. Per-drive working directories are unsupported.

### File metadata, copying and renaming

`GetFileTime` reads the three optional timestamps from one native basic
information query. Query failure leaves the outputs untouched.
`CompareFileTime` compares the high and low DWORDs as unsigned values.

On the writable DOSFS boot volume, `SetFileAttributesW` changes a file or
directory without rewriting its data. Zero resets a regular file to
`FILE_ATTRIBUTE_NORMAL`. The directory bit follows the object type. Setting
the temporary attribute on a directory fails. Read-only files refuse new
data writes and appends, but an existing writer keeps its access, including
the handle that created a read-only file. Read-only files and directories
can be renamed. Deletion fails with `STATUS_CANNOT_DELETE`
(`ERROR_ACCESS_DENIED`). `TRUNCATE_EXISTING` requires `GENERIC_WRITE` and
preserves hidden and system attributes.

`NtSetInformationFile` accepts the 40-byte `FileBasicInformation` record
with `FILE_WRITE_ATTRIBUTES`. Zero fields retain their previous values.
For ordinary writes and EOF changes, -1 suppresses automatic last-write or
change time updates on that open description and -2 restores them. DeadOS
does not maintain automatic last-access updates.

`CopyFileW` copies the default data stream in bounded chunks. It preserves
the source last-write time and selected attributes, adds archive and omits
offline and not-content-indexed. An existing destination retains its creation
time. The provider checks file identity before truncation and refuses a
read-only destination or loss of hidden or system attributes. If writing
fails, it requests deletion of a newly created destination. Overwrites are
not transactional. ACLs, encryption and alternate data streams are outside
this profile.

`CopyFileExW` supports flags zero and `COPY_FILE_FAIL_IF_EXISTS`. It
reports a stream switch followed by each completed chunk for stream 1.
Continue keeps callbacks active. Quiet suppresses further callbacks while
the cancellation flag remains effective. Cancel requests deletion through
the destination handle. Stop retains the partial destination. Both abort
with `ERROR_REQUEST_ABORTED` when cleanup succeeds. Restartable copies
and `CopyFile2` progress callbacks remain unsupported.

`MoveFileTransactedW` and `DeleteFileTransactedW` fail without changing
files. Null and INVALID_HANDLE_VALUE transactions give ERROR_INVALID_TRANSACTION.
Other handles give ERROR_NOT_SUPPORTED.

`MoveFileW` and `MoveFileExW` support same-volume renames. MoveFileExA
and FileRenameInfo share this path. The handle form requires a null root
and a terminated path inside the supplied record. A destination
collision without replacement gives `ERROR_ALREADY_EXISTS`. DOSFS renames
a directory and its descendants in one root update. An open descendant
blocks the move. File replacement requires a closed, writable target.
Cross-volume moves fail even with `MOVEFILE_COPY_ALLOWED`. External
filesystems retain their own storage restrictions on renaming, replacement
and metadata updates.

## Operating system version

`GetVersionExA/W`, `GetVersion` and `VerifyVersionInfoA/W` apply the main
executable's embedded process manifest (RT_MANIFEST 1). Without a Windows 8.1
or Windows 10 `supportedOS` entry, a newer system reports 6.2.9200. A Windows
8.1 entry reports 6.3.9600. A Windows 10 entry reports the real version.
Platform, service pack, suite mask and product type stay real.
`RtlGetVersion` and `RtlVerifyVersionInfo` always use the real version
recorded in the PEB.

`GetVersionExA/W` accept only their base and extended record sizes. Other
sizes fail with `ERROR_INSUFFICIENT_BUFFER`. Success leaves last error
unchanged and writes only the first service-pack character. `RtlGetVersion`
fills the base record for any size. It writes the extended fields only for
`RTL_OSVERSIONINFOEXW` and leaves that record's reserved byte unchanged. A null
record faults.

`VerSetConditionMask` sets bit 63 in every nonzero result. The highest
requested type bit selects the condition slot. The x86 and AMD64 entries
differ beyond bit 63, as on NT 10. `VerifyVersionInfoA/W` report
`ERROR_OLD_WIN_VERSION` for an unmet request and `ERROR_BAD_ARGUMENTS` for an
invalid one. They check the suite with AND or OR, then product type, platform,
and build. Major, minor and service-pack numbers compare as one ordered
version. A zero condition mask compares every field with condition zero.

External manifest files, activation contexts and application compatibility
modes are not read. A nonzero condition mask without bit 63 is rejected as
invalid; Windows reads it in a layout this profile does not reproduce.
Undocumented results for other record sizes are not reproduced. These include
`GetVersionExW` with 300 bytes and `RtlGetVersion` with 292 or 300 bytes. Below
the Windows 10 manifest level, Windows inverts some minor-version comparisons
in `VerifyVersionInfoW`. DeadOS does not reproduce this. The suite mask comes
from shared OS data, which DeadOS leaves at zero; how Windows masks the
terminal-server suite bit there is unresolved.

## Private profiles

KERNELBASE forwards a subset of the process, thread, last-error and
module functions to the same runtime as KERNEL32. Both base DLLs
publish RT_VERSION resources generated from the NT compatibility
version in the boot registry. This version is distinct from the DeadOS
release number.

KERNEL32 provides the A and W private-profile string, integer and structure
APIs and whole-section writes for standalone INI files. Reads use the first
matching section and key, return double-NUL enumerations, and verify binary
structure checksums. Writes serialize across the session and publish through
the shared file replacement path. They preserve the file's CP1252 or
BOM-marked UTF-16LE encoding and unrelated lines. New files use CP1252.
Bare filenames resolve in the Windows directory. Files are bounded to 1 MiB.
Registry IniFileMapping, profile caching and ANSI best-fit conversion remain
outside this profile.

## Resources and service ownership

Author dialogs, strings and menus in `.rc` files. The build compiles them to COFF
resource objects with GNU windres and links each object into its owning PE.
Load resources from that module. Keep resource identifiers local to the module;
do not give the kernel a list of application names or special layouts.

USER32 owns resource and indirect dialogs, Button, Static, Edit, ComboBox and
ListBox behavior. COMDLG32 owns the file picker. SHELL32 owns About and Run,
including their dialog resources and localizable strings. About's project
branding is shared provider artwork. The project Winver only calls ShellAboutW.

The conventional Shell32 RunFileDlg entry is exported at ordinal 61. It uses
the caller's owner, directory, title, description and flags. It does not read
the calling executable's command line to invent an initial command. The thin
Run executable parses its own argument tail and supplies it explicitly through
DeadOS's `SHRunDialogW` options extension. That extension returns 1 for launch,
0 for cancellation, and -1 for failure with GetLastError. Owner validation,
history, environment expansion, quoting, launch errors and Browse remain in
the shared service.

USER32 loads standard MENU and MENUEX resources into owned menu objects.
Explorer loads its own Start menu and calls TrackPopupMenu, then handles the
returned command. Shared menu code owns rendering, keyboard/mouse handling,
submenus, selection notifications, focus and lifetime. Hover selects a new
row and opens its submenu immediately. Motion aimed into an open submenu
can defer a switch for up to 120 ms. Further movement along that path
updates the target without restarting the timer. Keep app-specific
actions out of that implementation.

## DLL initialization belongs to the loader

RtlGetUnloadEventTraceEx returns addresses of process-local trace variables.
The loader records the last 64 removals observed during module list refresh.
Entries expose the documented name and image fields. On AMD64 the stride
follows build 26100. No cross-process address equivalence is guaranteed.

The kernel captures and maps the complete image graph, with up to 96
images per process including the executable. Selected API set names
resolve to the corresponding shared host for imports and unqualified
loads. Selected core contracts use KERNEL32 or installed forwarder DLLs.
The supported version contracts use VERSION. The registry and security
base contracts use ADVAPI32. CRT contracts, including the multibyte
contract, require an available ucrtbase.dll, which the OS does not ship.
Missing hosts and absent exports fail resolution. Forwarder DLLs for API
set contracts in the system directory load even when the caller's token
cannot open system files, because Windows resolves these names without
opening a file. Other DLLs need file access. An unqualified name then
fails with ERROR_ACCESS_DENIED, where Windows reports
ERROR_MOD_NOT_FOUND. The first user-mode
entry is the owned NTDLL `DeadosProcessStart` bootstrap, which initializes DLLs
in dependency order before calling the executable's actual PE entry. This is
an internal DeadOS loader contract, not an implementation of a differently
shaped Windows entry-point signature. It applies to every admitted NT/Win32
process, independently of its executable name.

AMD64 NTDLL exposes public functions at executable RVAs in its own PE
image. Services declared with `ntdll::native!` are 16-byte system call
stubs there: mov r10, rcx; mov eax, number; syscall; ret. They use the
service numbers of Windows 11 24H2. Programs may read, copy or replace
these instructions, and the shared providers call the same exports. Each
argument has the documented type and the kernel ignores the unused half
of a 32-bit argument. Linker-generated thunks import the other functions
from deados_runtime.dll. Private DeadOS entry points and the I386 NTDLL
continue to use PE forwarders. Windows stubs also test a shared flag and
offer INT 2Eh, which these stubs omit.

The runtime publishes process-local PEB loader lists for the executable
and DLLs. The load and memory lists follow catalogue order. The initialization
list follows dependency order and excludes the executable. Only the prefixes
through BaseDllName are available. The kernel retains its own authoritative
module records. DLL and thread notifications run under a critical section
published in the PEB. The initial executable TLS callback runs outside
that section. FlsGetValue2 preserves last error on both valid and invalid
indices. Private assembly probing supports bounded UTF-8 asm.v1
manifests, language-neutral dependencies and loose manifest files beside
the executable or in an assembly subdirectory. System-only loads bypass
private assemblies. Shared assembly stores, policies and redirects are unsupported.

An absolute LoadLibraryExW request with LOAD_WITH_ALTERED_SEARCH_PATH
uses the top DLL's directory in place of the executable directory when
searching for dependencies. The substitution ends before initialization.
LOAD_LIBRARY_SEARCH_DEFAULT_DIRS alone searches the application directory,
configured user DLL directory and system directory for the requested
basename and its dependencies after private assembly resolution. It does
not add the current directory or PATH or change the process search policy.
LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR combined with LOAD_LIBRARY_SEARCH_DEFAULT_DIRS
requires an absolute name. After private assembly resolution the dependency
search uses the DLL directory first, then the application directory, the
configured user DLL directory and the system directory. It excludes the
current directory and PATH and leaves the process search policy unchanged.
LoadLibraryExW runs actual DLL entry callbacks before returning a new handle.
Repeated retained loads do not repeat initialization. Final FreeLibrary calls
detach in reverse initialization order before unmapping. Failed dynamic
initialization returns error 1114 and rolls back the new graph while retaining
existing references and state. A failed static process attach exits with
status C0000142 without entering the application or running a detach pass.
ExitProcess notifies DLLs before handle and mapping cleanup; NtTerminateProcess
ends the process directly. 

GetModuleHandleExW looks up the current image, a module name or an
address in the mapped catalogue. A retained reference and optional pin
are applied during lookup. A pin keeps the image and its dependencies
reachable for the rest of the process. FreeLibraryAndExitThread performs
release and thread exit from the resident runtime.

The private module transport and statically linked verification clients move
together; applications should use the stable DLL contracts. The thread that
loads, frees, resolves an export or runs a thread notification owns the process
loader until it finishes; another thread entering the loader waits for it,
like the NT loader lock, so concurrent LoadLibrary calls for one DLL both
succeed after a single attach. During static and dynamic process attach the owner can
acquire a reference to an already mapped dependency without reentering
initialization. That owner can also load a new graph when every new DLL
has neither an entry point nor a TLS directory. Other recursive mapping
and unloading requests still report error 50. A thread terminated during its own load
or unload leaves the loader owned, as TerminateThread on Windows does not
release a critical section the thread owns.

The loader does not process the delay-import directory. As on Windows, the
image's linked helper resolves a delay-loaded import on its first call through
LoadLibraryExW and GetProcAddress, including the helper's missing-module path.

The loader supports 96 images per process and 4,096 imports per image.
Executables and DLLs can carry a PE static TLS directory. Each thread has
a 96-slot vector at TEB.ThreadLocalStoragePointer (0x58 on AMD64 and 0x2c
on I386). Each block starts with the relocated template and ends in zero
fill. Startup assigns slots in image load order, starting with the
executable when it has a TLS template. The dependency order still
governs initialization callbacks. LoadLibrary assigns
stable slots to new modules and initializes every live thread before the
first process-attach callback. Existing threads receive no retroactive
thread-attach notification. TLS callbacks precede DllMain. Detach and
failed-attach rollback retain the blocks until the DLL is unmapped.

A process without startup TLS uses one 4 KiB page per thread including the
vector. Startup templates increase this area in page increments. Each thread
also reserves address space for later modules, 1 MiB in 64-bit processes and
64 KiB in 32-bit processes. Later loads use aligned free space without
relocating live blocks, and commit more of the reservation in every live
thread when they need it. Windows has no such limit. A valid block that cannot
fit fails with ERROR_NOT_ENOUGH_MEMORY. A malformed TLS directory fails with
ERROR_BAD_EXE_FORMAT.

Each thread after the first notifies initialized DLLs before its start routine:
TLS callbacks and then DllMain with DLL_THREAD_ATTACH, in load order, followed
by the executable's TLS callbacks. ExitThread notifies DLL_THREAD_DETACH in
reverse initialization order, again followed by the executable's TLS
callbacks; TerminateThread sends no notification. lpReserved is NULL and the
DllMain result is ignored. A thread created during process initialization or
another loader operation waits until it completes. DisableThreadLibraryCalls
returns TRUE without changing the last error; it has no effect on a DLL with
static TLS, and an unknown handle fails with ERROR_MOD_NOT_FOUND. Windows
10.0.26100 x64 walks a load-order list that its parallel loader may permute
(observed in 1 of 10 runs); DeadOS load order is deterministic. When the last
thread leaves through ExitThread, DLLs receive DLL_THREAD_DETACH and the
process ends without a DLL_PROCESS_DETACH pass.

## Legacy desktop services

Timer queues support the default queue, 32 explicit queues and 64 timers per
process. Callbacks for one timer run serially. Individual timer deletion can
signal a completion event. Queue deletion supports a null handle or a blocking
wait. Directory change notifications use up to 32 waitable events per process.
Each owns a directory handle and an overlapped read. FindNextChangeNotification
rearms after completion and FindCloseChangeNotification cancels a pending read
before releasing its storage. TerminateThread supports same-process threads.

PropertySheetW hosts up to seven pages in a modal tabbed dialog. Wizard and
modeless sheets are unsupported. SetMapMode supports MM_TEXT. AddFontResourceExW
uses immutable TrueType files with private and non-enumerable flags. The
automation numeric parser uses English decimal conventions and rounds ties
to even. AcceptEx and GetAcceptExSockaddrs use the provider's local IPv4 TCP
transport and event-based overlapped I/O. WSASocketA shares the IPv4
catalogue with WSASocketW. SIO_GET_EXTENSION_FUNCTION_POINTER returns
these two accept helpers, ConnectEx and DisconnectEx. ConnectEx requires
a bound loopback TCP socket, an event and no initial payload. Use
SO_UPDATE_CONNECT_CONTEXT before querying the endpoints. DisconnectEx
supports loopback TCP synchronously or with an event, without socket reuse.

DirectSoundCreate and DirectSoundCreate8 expose a software playback ring for
16-bit stereo PCM on the HDA output. A DirectSoundCreate device exposes
IDirectSound only and also accepts the DirectX 6 DSBUFFERDESC1.
DirectSoundEnumerateA and DirectSoundEnumerateW report the HDA output as the
primary sound driver (NULL GUID), the only device. Lock and Unlock support
wrapping writes. Buffers support volume and pan control. Frequency conversion
uses nearest samples. Simultaneous mixing, playing the primary buffer, 3D
audio, effects and position notifications are unsupported. SoftGL shares one color plane across supported
read buffers. glGetFloatv includes fixed-function matrices and current state.

## Stack growth and selected C runtime contracts

For I386 images the primary thread reserves at least 256 KiB. Worker creation
uses the original PE sizes. When a commit request reaches the image reserve,
the worker reserve rounds up in MiB units. This also applies when the request
defaults to a PE commit equal to the reserve. These small-stack rules reflect
[Windows build 26100 WOW64 observations](../docs/audits/project64.md).

Each thread retains its PE reservation and initial commitment separately. A
user-mode nonpresent read/write of the next adjacent stack page can commit one
zeroed RW/NX page and update TEB.StackLimit before retrying the instruction.
Recovery saves every general register, FPU/SIMD state and interrupted flags.
Growth retains an inaccessible bottom page. Skipped-page, protection, execute,
foreign-stack and exhausted-reservation faults do not enter this recovery path.
User-created PAGE_GUARD mappings remain unsupported. Syscall buffers must be logically committed;
demand-zero destinations are materialized by the stopped kernel owner.

The owned msvcrt DLL exposes actual writable `_commode`, `_fmode` and
`_wcmdln` data in its own mapped image. It has a genuine DLL
entry that initializes `_wcmdln` from this process's command line before client
entry and clears it during detach. The raw zero defaults for the two mode
globals match the selected native legacy msvcrt contract, tested with a fresh
authored PE. The narrow command line and initial environment are available
through `_acmdln` and `__initenv` from process attach until detach.

`_initterm` invokes non-null constructors in the caller's half-open table.
`_initterm_e` also stops and returns the first nonzero initializer result.
The provider shares the existing real `memset`. `__wgetmainargs` builds actual
wide argument arrays, with legacy MSVCRT program-name and doubled-quote rules.
It expands real wildcard matches, including quoted patterns and directories,
keeps unmatched patterns, and preserves each path prefix. Sorting follows the
file provider's selected ASCII case-insensitive namespace. Repeated calls
replace argv and retain the owned first-call environment snapshot. Returned
arrays are NUL-terminated pointer tables; allocation failures report errno.
The startup descriptor sets the queryable new-handler mode. `__getmainargs`
uses the same parser with ANSI conversion and returns the initial environment.
`_putenv` updates the process environment and replaces the snapshot used by
`getenv`. The process heap backs malloc, calloc, realloc and free. C++ new
and allocation failure callbacks remain unsupported.

The AMD64 CRT has 64 stream slots including three borrowed standard handles.
CRT-opened files own their handles until close or detach. Disk streams
allocate an 8 KiB buffer on their first read or write unless setvbuf
supplies a different size, a caller buffer or unbuffered mode. Large binary
reads can bypass the buffer, and a write into an empty buffer passes whole
multiples of the buffer size straight to the file. Pending output is written
by fflush, seeks, position queries, reads, close and detach at process exit.
Raw bytes are buffered before CRLF and Ctrl-Z processing on text streams.
Position queries and relative seeks account for unread bytes, text lookahead
and one byte of pushback. Only files opened for reading that have the
read-only attribute or lie on a volume reporting FILE_READ_ONLY_VOLUME reuse
a buffer across seeks. Borrowed standard handles and descriptor reads do not
initiate read-ahead. Stream close releases CRT allocations and leaves caller
buffers alone. `_fdopen` accepts existing CRT slots only. File searches and
metadata use the Win32 namespace.

Formatting and scanning cover selected integer, floating, string and character
conversions with AMD64 variadic arguments. Output is staged in memory. The
printf family excludes `%n` and limits floating precision to 1024 digits.
Character classification uses the single-byte C locale. Calendar conversion
uses the guest's UTC clock. CRT error, locale and signal state is process-wide.

`atexit` and `_onexit` own a fallible, heap-backed callback queue. Full cleanup
runs it in reverse registration order and accepts registrations during a
callback. `_cexit` returns; `exit` then invokes ordinary process exit. Quick
cleanup suppresses callbacks during later DLL detach while retaining them for
a later explicit full cleanup. `_c_exit` returns; `_exit` terminates. Direct
Win32 ExitProcess can run pending CRT callbacks during CRT DLL detach,
after other DLLs have received detach notifications. 

CRT objects and code live in their own DLL. It imports ordinary Kernel32 heap,
file and environment APIs; it shares the process heap with its clients. Final
FreeLibrary runs pending callbacks before unmapping; a subsequent load starts
with fresh mode/error data and initialized command-line state. Its arguments,
environment snapshot and callback queue are released by CRT detach. USER/Shell
and core loader state remain with their providers. 

Environment names can begin with an equals sign, as in the CRT drive
directory entry `=C:=C:\Apps`. Later equals signs belong to the separator
or value.
GetEnvironmentStringsW returns an independently allocated snapshot which remains
valid across environment changes, and FreeEnvironmentStringsW releases it. CRT
startup uses those ABI calls rather than private process-parameter access.
See [the CRT provider](msvcrt/README.md) for its build and ownership boundary.
General C/C++ exception support remains incomplete.
These conventional DLL contracts are independent of opt-in Rust startup helpers.

## Current compatibility profile

ANSI Toolhelp process enumeration and PSAPI EnumProcesses use the existing
process snapshot provider. EnumProcesses reports bytes copied and closes
its private snapshot. The ANSI console title, input and rectangular output
adapters use OEM 437. FlushConsoleInputBuffer clears pending input on the
owned console. IsDBCSLeadByteEx uses the admitted code page's lead-byte ranges.
The multimedia timer reports periods from 1 to 1,000,000 ms. ExtractIconExA/W
count PE icon groups and extract small icons within the existing 16 by 16
DIB profile. For a missing file, a count query returns zero and an extraction
returns UINT_MAX. Both set ERROR_FILE_NOT_FOUND. Large icon output and
standalone ICO files remain unsupported.

GetModuleFileNameW and GetModuleFileNameA return the retained module path,
including the main executable; the A form converts it through the ANSI code
page and counts bytes. The namespace reports canonical DOS paths for C: and
admitted mounted drives. A buffer that cannot hold the path and its NUL
receives a NUL-terminated prefix, and the call returns the buffer size with
ERROR_INSUFFICIENT_BUFFER. A size of zero fails with that error without
writing. Success sets the last error to zero, as Windows 11 24H2 does in both
forms. An unwritable buffer raises an access violation, and a value that is
not a module base fails with ERROR_MOD_NOT_FOUND.

LoadLibraryA and LoadLibraryExA convert the name through the ANSI code page
and continue as LoadLibraryExW. A NULL or empty name, or a file handle, fails
with ERROR_INVALID_PARAMETER. An ANSI name of 32767 bytes or more fails with
ERROR_INVALID_PARAMETER, and one of 65535 or more with
ERROR_FILENAME_EXCED_RANGE, as the ANSI_STRING conversion does on Windows.
A name longer than 512 units fails with ERROR_FILENAME_EXCED_RANGE; Windows
searches longer names and reports ERROR_MOD_NOT_FOUND up to about 32,600
units. A load reports success without changing the last error.

A bare name that matches a loaded module's base name, in any case and with or
without ".dll", returns that module. Otherwise the search order is the
executable's directory; the SetDllDirectoryA/W directory, if any; the system
directory; \Windows\System; \Windows; the current directory, unless
SetDllDirectoryA/W set a directory or an empty string; then each PATH entry.
LOAD_LIBRARY_SEARCH_SYSTEM32 searches only the system directory. Dependencies
of a loaded DLL and exports forwarded to an unloaded DLL use the same order;
a process's startup imports search only the executable's directory and the
system directory. The search passes over a DLL built for another machine, as
Windows does. If no candidate for the process machine remains, the load fails
with ERROR_BAD_EXE_FORMAT; with no candidate at all, ERROR_MOD_NOT_FOUND.
A raw-data or image-resource view takes the first file found, whatever its
machine. KnownDLLs are not modeled: a copy of a system DLL in the
executable's directory is loaded before the system one.

SetDllDirectoryA/W keep the path as given, so a relative directory resolves
against the current directory at each load. A ';' or a path of 32767 units or
more fails with ERROR_INVALID_PARAMETER and leaves the previous setting. NULL
restores the default order. Success leaves the last error unchanged. Child
processes start with the default order; Windows inheritance was not checked.
FreeResource returns FALSE and leaves the last error unchanged, as on Windows:
resource data lasts as long as its module.

LoadLibraryExW supports exclusive raw-data (0x40) and image-resource (0x60) views
in a distinct kernel catalogue. ResourceFile accepts x86 PE32 and AMD64/ARM64
PE32+ data layouts; executable SEC_IMAGE admission remains AMD64-only, and
I386 execution is limited to the 32-bit process profile below. Views have real read-only NX
pages, retained file identity, independent handles and explicit unload/exit
cleanup. They neither resolve imports nor invoke DLL entry. They are excluded
from GetModuleHandle/GetProcAddress and return error 126 for module-file-name
queries. Nonexclusive resource flags remain unsupported rather than inheriting
different sharing behavior silently. A view is bounded to 1 MiB and each
process can hold 16 views.

The shared resource loader supports RC Config v1 association and en-US MUI
satellites beside their language-neutral module. It checks the main association
checksum and language, follows declared localized resource types, retains
satellites until actual owner unload and clears stale/negative cache state.
LoadResource/SizeofResource accept the original language-neutral handle for a
redirected resource. Native/guest tests cover returned pointers, independent
data views, final release/reload, missing files, bad association and native
service-checksum acceptance. Other UI languages and the complete Windows MUI
preference/install policy remain outside the selected profile.

An empty PE relocation directory permits movement when no fixups are declared.
IMAGE_FILE_RELOCS_STRIPPED instead requires the preferred address; a dynamic
DLL collision reports error 487. Authored native tests reserve the preferred
address to distinguish these cases. No caller filename selects loader behavior.

VirtualAlloc/VirtualFree call the same genuine NT reservation/commit/decommit/
release services used by the process heap. Their supported flags/protections
follow that service's documented profile; errors retain native status mappings.
The native allocation, protection and free calls read and update their
base-address and region-size fields in the caller's pointer width.

MEM_RESET alone accepts whole pages within one private reservation of
the current process. The range rounds inward as observed on AMD64 Windows
build 26100. DeadOS discards eligible contents immediately and preserves
commitment, protection and reserved holes. A later fault initializes the
page from zeros. Applications cannot rely on zero filling on Windows.
Locked pages, mapped views, overlapping native output fields within the
reset range, MEM_RESET_UNDO and resets in another process are unsupported.

ReadProcessMemory accepts the current process or a process handle with
PROCESS_VM_READ. It checks the source range before copying and uses the
normal demand-zero, image, paging and section read paths. A failed transfer
reports the number of bytes copied in the caller's pointer width. Copies
stop at the first inaccessible destination page. Short, faulting writes
can differ from Windows at instruction boundaries.

VirtualProtect/VirtualProtectEx and NtProtectVirtualMemory change the
permissions of fully committed ranges inside one private reservation. They
preserve the backing frames, return the first page's previous protection,
round to page boundaries and fail without modification if any page is
uncommitted. Recommit applies the requested protection without clearing
existing pages. Supported base protections are NOACCESS, READONLY,
READWRITE, EXECUTE, EXECUTE_READ and EXECUTE_READWRITE. AMD64 execute-only
pages remain hardware-readable; the requested protection is retained for
queries. NOACCESS stays committed but has a nonpresent owned hardware leaf.
The same stopped-root retirement used for unmapping prevents stale AP
translations after a protection change.

They also change committed pages of a loaded image, including code. Each
affected page first gets its own frame, so other processes keep the
original contents. A later change can restore execution. Image pages
accept PAGE_WRITECOPY and PAGE_EXECUTE_WRITECOPY, but a query reports
PAGE_READWRITE or PAGE_EXECUTE_READWRITE at once. Windows does so only
after the first write.

VirtualQuery/VirtualQueryEx and NtQueryVirtualMemory (MemoryBasicInformation)
return the real free/reserved/committed runs, initial reservation protection,
current page protection, and mapping type. Cross-process protection changes
require PROCESS_VM_OPERATION. Queries require PROCESS_QUERY_INFORMATION as
specified by the public VirtualQueryEx contract; query-limited-only handles
are not admitted by this initial profile. The caller receives a 28-byte
I386 or 48-byte AMD64 basic information record and a native-width length.
The current process can switch committed non-executable PE data between
read-only and read-write access. Clean aliases become private before the
change. DeadOS currently reports PAGE_READWRITE immediately for detached
data, even before the first write. The original shared frames, executable
pages, managed stacks, resource views and system data keep their existing
permissions. Loader-owned image allocation protection reports DeadOS's
loader policy; native SEC_IMAGE views report PAGE_EXECUTE_WRITECOPY. Guard, private-memory
PAGE_WRITECOPY protection and cache modifiers remain unsupported; data-section
copy-on-write views and optional private paging are described below.
The lower virtual address range is not available to the private allocator.

Private VirtualAlloc commitments reserve a mapping slot, page-table path
and one admitted RAM or disk charge for each committed page, without
immediately assigning a physical frame. A permitted first
CPL3 access materializes a zeroed page; a denied access is still a fault.
Recommit and protection changes operate on both lazy and resident metadata;
decommit/release and process teardown return either type of ownership.
Kernel output buffers materialize on copy, while immutable reads of untouched
zero-filled sources capture zeros without assigning a frame. Joining all
AP contexts before a mapping edit allows concurrent first accesses to the
same page without duplicate frames. The process working set now counts
resident frames, and private commitment includes demand-zero charges. System
commit total and peak include reserved charges, independently of physical
availability. With the optional paging device described below, materialized
private VirtualAlloc pages and first-touched writable BSS image pages can
also be evicted. Existing per-process mapping and table limits still apply.
`user/tests/demand_paging_services.rs` verifies first-access zeros, protection,
working-set/commit accounting, kernel-buffer copies and multi-CPU access.

### Shared sections and mapped views

CreateFileMappingW/OpenFileMappingW, MapViewOfFile/MapViewOfFileEx,
UnmapViewOfFile and FlushViewOfFile use the shared section owner behind
NtCreateSection/NtOpenSection/NtMapViewOfSection/NtUnmapViewOfSection.
The section service captures names, absolute descriptors, handles, base
addresses and sizes using the calling process's pointer width. The file
offset and the maximum section size remain 64-bit on both architectures.
CreateFileMappingW accepts noninheritable security attributes with the
default owner and group. Absolute descriptors support no SACL and an
optional DACL. Self-relative descriptors require an explicit non-null
DACL and use 32-bit byte offsets on both architectures. They may include
one 28-byte SACL containing a non-inheriting no-write-up label at
untrusted, low, medium, high or system integrity, at most the caller's
integrity. Without a label the threshold is the creator's integrity, at
most medium. A caller below low integrity cannot add a name to the object
namespace.
The kernel captures and validates up to 512 bytes of ordinary allow and
deny entries. The initial handle gets its creation grant. Later opens,
including another create of the same name, check the stored integrity
threshold and DACL. A present empty ACL denies later mapping access. A
null DACL admits everyone. Without a DACL, a named mapping grants full
access to SYSTEM, the creator's user and the logon session. An unnamed one
keeps no list, and its handles carry the access. Other SACL policies
remain unsupported.

A named section uses the single desktop session's Local namespace
(unprefixed names are aliases) or the Global namespace; incompatible named
dispatcher objects cannot coexist under the same name. Native named opens
accept the profile's canonical absolute session/global names with no root
handle and case-sensitive object attributes. The last handle's
close removes the object's name while retained views keep backing alive.
Multiple views and processes map the same counted physical frames with
independent read-only/read-write page permissions. Native map/unmap checks
PROCESS_VM_OPERATION and section access, 64 KiB offset/base alignment,
view bounds, map conflicts, and output pointers. VirtualQuery reports data
views as MEM_MAPPED and native image views as MEM_IMAGE. View teardown and process exit retire every frame
reference before releasing the section and any file identity lease.

This bounded profile supports SEC_COMMIT pagefile-backed and local data-file
sections with PAGE_READONLY/PAGE_READWRITE/PAGE_WRITECOPY. A separately counted
backing object owns the physical pages for each file; independently opened sections
retain it, with their own fixed maximum sizes and view protections. A writable
section requires read and write data rights. File identity leases outlive file
and mapping handles while any view survives. Read-only and write-copy sections
may coexist with executable image leases; shared-writable sections exclude images.

### Native SEC_IMAGE views

NtCreateSection and CreateFileMappingW support ordinary file-backed x64
SEC_IMAGE sections. Each section object retains a counted reference to the
same validated image backing used by executable and DLL loader modules,
rather than a shared data-file backing. The backing owns the file identity
and one image-file lease. Independent named/unnamed handles and views
retain the section object; closing the original file and section handles
does not retire mapped image pages. The final module or section reference
releases the backing, allowing file mutation and snapshot retirement.
Creation validates file rights for the requested section protection.
Native mapping validates section rights for the requested view protection
and the target process's VM operation right; actual leaf protections follow
PE section flags, not the request. Win32 named opens translate
FILE_MAP_EXECUTE to the native section access bit; an existing named
section cannot be opened with zero desired access. See the public
[ZwCreateSection](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nf-wdm-zwcreatesection),
[ZwMapViewOfSection](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nf-wdm-zwmapviewofsection)
and [CreateFileMappingW](https://learn.microsoft.com/en-us/windows/win32/api/memoryapi/nf-memoryapi-createfilemappingw)
contracts.

Full and partial views map PE virtual RVAs (not raw file offsets), with
64 KiB base/offset alignment and page-rounded size. MaximumSize bounds
the section; zero uses the complete SizeOfImage. Explicit address
conflicts refuse mapping, while unspecified bases prefer ImageBase plus
the view offset and choose an available alternative if necessary. A
displaced view returns the successful informational status
STATUS_IMAGE_NOT_AT_BASE. The native image view does not bind imports,
register a DLL, execute initializers or apply loader relocations; the
preferred base is the canonical source base in this non-ASLR profile.
A normal LoadLibrary remains an independent binding operation over the
same immutable source. Only byte-identical immutable physical pages are
shared with raw views.

The same demand-paged image owner handles reads, initialized COW pages
and clean refault. Reserved gaps remain MEM_RESERVE within MEM_IMAGE;
readable headers and code report their PE protections. AllocationProtect
is PAGE_EXECUTE_WRITECOPY; initialized writable pages report PAGE_WRITECOPY
until a private write. Completely zero-filled writable image pages
initially report PAGE_WRITECOPY but become private PAGE_READWRITE on first
read or write, as observed in Windows 11 Pro build 26100 x64. RAM and disk
commitments are reserved before publication. Kernel output privatizes
the destination before copying. Modified pages use private paging;
FlushViewOfFile succeeds without writing private image bytes to the file.
Unmap accepts an interior address, even a reserved hole, retires the full
view and returns its charges, backing loans and metadata; the same
lifetime applies to remotely mapped views and process exit.

This is a limited image-section profile: normal x64 PE layout supported
by the loader's validated source parser, boot files and persistent C:
sources. ASLR, SEC_IMAGE_NO_EXECUTE, inherited views, execute-only and
writable-executable sections, shared-writable PE sections, and image
VirtualProtect are not implemented.
The inactive Windows image-cache distinction in extension-error statuses
is not retained after the last DeadOS image lease; an active source
rejects an oversized maximum with STATUS_SECTION_TOO_BIG, and a first
extension failure reports STATUS_SECTION_NOT_EXTENDED.

### Section information queries

NtQuerySection is exported through the shared NTDLL provider. It requires
SECTION_QUERY (1) on a real section handle, not a mapping address or
file handle. The i386 provider currently supports SectionBasicInformation
only, using a 16-byte record and a four-byte return length. The supported
x86_64 classes are:

| Class | Record size | Returned fields |
| --- | ---: | --- |
| SectionBasicInformation (0) | 24 | Base address (zero for the supported non-based sections), allocation attributes, maximum size |
| SectionImageInformation (1) | 64 | Canonical transfer address, stack reserve/commit, subsystem and OS versions, characteristics, machine, code and image flags, loader flags, raw file length and checksum |
| SectionRelocationInformation (2) | 8 | Canonical section relocation delta |
| SectionOriginalBaseInformation (3) | 8 | Original PE ImageBase |

The layouts follow Microsoft's
[NtQuerySection documentation](https://learn.microsoft.com/en-us/windows/win32/devnotes/ntquerysection)
and the
[Windows 11 24H2 x64 symbol layout](https://www.vergiliusproject.com/kernels/x64/windows-11/24h2/_SECTION_IMAGE_INFORMATION).
The ABI declarations have explicit size, alignment and offset checks.
Basic information reports SEC_COMMIT for anonymous sections, SEC_FILE
for data files, and SEC_IMAGE | SEC_FILE for images. Anonymous maxima
are page rounded; data and image section maxima retain their original
byte sizes independently of backing growth and page-rounded views.
No image payload must become resident to query metadata: the validated
complete or compact source already retains the necessary PE headers.
Image code presence follows SizeOfCode or an executable section, as
observed on build 26100; ordinary native images return the true raw
file size and optional-header values, including unrounded stack sizes.
In this non-ASLR profile the canonical section relocation delta is zero
even when a view maps elsewhere; the transfer address uses the canonical
preferred base and entry RVA. Managed CLR image-information flags are
not supported; those class-1 queries fail rather than return made-up flags.

Like the Windows 11 reference, the query checks the entire declared
writable output span, four-byte record alignment and optional result
length pointer before class, required length and handle validation.
The return-length pointer itself may be unaligned; it is stored last,
including if it overlaps the record. Short valid buffers and failed
queries do not publish record bytes or a success length. Oversized
buffers leave their extra bytes untouched. The four ABI padding bytes
in the basic record are not written; the image record has initialized
padding. Image-only queries on data or anonymous sections return
STATUS_SECTION_NOT_IMAGE; unsupported information classes report
STATUS_INVALID_INFO_CLASS (including class 4 on the native reference).

### Mapped-file coherence

The stopped-root dispatcher uses the same backing for ordinary `ReadFile` and
`WriteFile` (including native File services) while a section exists. Reads
capture current mapped bytes without first flushing. Ordinary writes
capture only the caller's input, reserve new shared pages when necessary,
and stream the coherent replacement page by page. Dirty resident aliases
supply the old logical bytes; the captured patch takes precedence. The
filesystem publishes the replacement once.
Existing physical aliases are updated only after successful publication,
including read-only views. Growth through WriteFile or a larger writable
mapping extends the backing without expanding old sections' maximum sizes;
newly added holes are zero-filled. Failed admission/allocation or disk I/O
does not discard existing dirty pages. This is a synchronous local-file
profile, not NT's general Cache Manager or a guarantee about remote Windows
file/mapping I/O coherence.

FlushViewOfFile compares stopped shared pages with the last published file
bytes and writes back the requested page-rounded range. The final partial
page is clipped at EOF. FlushFileBuffers also writes back dirty cached pages
before flushing the device. Unmapping and process exit write back remaining
dirty view pages. Failed explicit writeback leaves the view mapped; forced
exit retains a deferred backing reference, and shutdown retries pending data
before committing to power-off. It tries every file. If a write fails,
NtShutdownSystem returns that error and the system keeps running. Explorer and
Task Manager then offer to continue without the changes that could not be
saved. A volume that fails after this point does not stop the power-off. A
successful complete-cache write or flush retires those deferred references.
Truncation (SetEndOfFile and overwrite), rename and deletion are still rejected
while a data-section lease exists.

FILE_MAP_COPY (or native PAGE_WRITECOPY view protection) creates independently
charged aliases of the same original backing. At map time every page reserves
a private commitment; the resident leaf is initially hardware read-only.
A permitted user write fault or a kernel copy to that destination consumes
the reserved commitment, duplicates the original page into a new frame and
replaces the stopped leaf. A concurrent fault on the same view reuses the
already private page. VirtualQuery reports PAGE_WRITECOPY before the copy and
PAGE_READWRITE after it, while AllocationProtect remains PAGE_WRITECOPY and
the mapping type remains MEM_MAPPED. Other views and file I/O see only the
original backing. Private copies are never written back to disk; unmap and
process exit release both copied pages and unused private commitments.
PAGE_WRITECOPY on private VirtualAlloc and changes to mapped protections via
VirtualProtect are not supported by this profile.

Shared data sections now reserve backing rather than assigning every frame.
Anonymous SEC_COMMIT and file-backed sections reserve one shared-record
slot and RAM commitment for each logical backing page; each mapped view
retains committed but nonpresent leaves. A first user access resolves the
backing page and attaches the requesting view, including across processes.
The first write of a nonresident COW view also consumes its independent
private charge. Unaccessed views do not inflate the resident working set,
and simultaneous faults reuse the same materialized backing. Kernel input
capture can read pending pages directly from the authoritative backing
without making the user's leaf resident; output preparation resolves
pending leaves first. Logical alias checks include pending views, so
distinct virtual addresses do not bypass overlapping-output admission.

Sequential faults on anonymous shared sections can materialize up to
64 pages per fault in either direction within the existing commitment.
Prediction stops at the view boundary, a change in protection or an
already populated page. It skips speculative work under memory
pressure and leaves private copies to actual write faults.

Nonresident persistent file-backed pages now read their actual byte ranges
from the storage device. The boot data store resolves the current published
bank; FAT resolves its validated cluster chain, exFAT its admitted
contiguous extent or read-only FAT-linked stream, and NTFS its current
resident or nonresident data attribute. The range reader clips at EOF.
Read-only exFAT and NTFS return zeros beyond initialized stream data.
With an exact resident
published baseline it reads only intersecting sectors (plus metadata);
without one it validates the complete logical page against its published
CRC32 before returning the requested bytes. Short, inconsistent or
failed disk reads cannot fall back to the cache or publish a frame. The final
partial page is zero-filled past EOF. Immutable boot module mappings
remain memory-backed and anonymous sections remain demand-zero.
Kernel capture from a pending file view likewise reads its requested
nonresident range from disk, unless a resident shared backing already
contains the authoritative bytes, including unflushed changes.

Buffered updates to pending pages are published to the volume cache without allocating mapping frames;
flushes inspect only resident backing pages. Section/file growth reserves
additional capabilities transactionally, and teardown releases both unused
charges and residents. File-backed sections and views can span up to
32 MiB on FAT32 and 8 MiB on FAT12/16, exFAT and NTFS. On DOSFS they can
span up to the volume's file size limit, 1 or 8 MiB. Read-only mappings
of immutable boot files can span up to 96 MiB. Section backing metadata
uses one supervisor frame per 128 pages, allocated on growth and returned
on rollback or final release. Anonymous sections support up to 96 MiB
within the shared commitment budget.
There are up to 512 live section objects, 512 backing objects, 384
views per process, and 131072 global shared-record slots including system
data. Reservations consume a shared-record slot and RAM commitment but
not a resident PFN; an admitted full view still needs available page-table
space, and COW views need their own private commitments.

### Address-space metadata

Desktop address spaces no longer reserve a 4096-entry mapping array.
A sorted directory identifies sparse 256 KiB virtual groups; each group
gets one ordinary physical metadata page for up to 64 logical leaves.
Lookup selects the group by virtual address. Reserve-only regions do
not allocate groups, failed admission returns empty newly allocated
metadata pages, and decommit/release/exit retire empty groups and all
their capabilities. The desktop no longer retains a per-process contiguous
64-page hardware table pool. CR3 and initial PDPT are ordinary owned
physical frames; additional PDPT/PD/PT frames are donated on demand at
range preflight, before publishing any new PTE or commitment. Failure
returns unused table frames; decommit and unmap disconnect empty
user branches bottom-up and retire their frames after the stopped-root
edit. Nonpresent demand, paged-out, section and no-access leaves are
still owned mappings, not empty slots. The lower supervisor and shared
OS-data mappings remain intact until root retirement. CPU translation
retirement is unchanged (AP join, non-PCID roots); hardware Accessed and
Dirty bits do not have long-lived mutable Rust aliases.

Each process can track 2,048 virtual address regions, shared among images,
stacks, process data, mapped views and private reservations.
The current owner-directory ceilings are 1024 hardware table descriptors
and 6144 logical metadata groups (at most 393216 leaves, or 1536 MiB,
including process startup/image mappings). They are descriptor limits,
not preallocated physical tables. Sparse layout, available ordinary RAM,
commitment and region capacity can reduce admission earlier. Both
hardware table and metadata PFNs are charged against ordinary RAM.
Each group caches its resident and private counts until its records are
mutably accessed. The process refreshes its totals after each edit.
The bootstrap verification path retains its fixed test-table profile.
The table encoding and retirement rules follow the published AMD64
Architecture Programmer's Manual, Volume 2, and Intel SDM Volume 3A
paging-structure invalidation contract.

### Working-set trimming

File-backed cache eviction now reclaims clean resident backing pages when
the final shared user alias is retired, including unmap, process exit and
complete cache flush. The shared PFN is returned to the physical allocator
while its reserved commitment and logical section identity survive. Ordinary
file bytes are the authority on refault; a failed writeback preserves the
dirty backing. Writeback stops at EOF; clean eviction also requires the
unused tail of a partial page to match the refault's zero-fill.

K32EmptyWorkingSet and SetProcessWorkingSetSize with both size arguments
equal to SIZE_T(-1) perform a synchronous file-view and clean-image
working-set trim and, when an admitted paging disk is present, page out
eligible private memory.
The latter requires PROCESS_SET_QUOTA; K32EmptyWorkingSet additionally
requires either query right. The dispatcher writes dirty target view
ranges before detaching shared leaves, including untouched COW aliases.
Other processes' resident aliases keep their shared PFN, and copied
private pages and anonymous shared data remain resident in this profile.
VirtualQuery still reports committed mappings; refault
attaches or reconstructs their backing.

The stopped BSP dispatcher also runs automatic clean-file-page maintenance.
When the unique resident file-page cache exceeds 512 pages (2 MiB), it
aims for 384 pages (1.5 MiB); when physical free RAM drops below 256 pages
(1 MiB), it aims for 512 free pages. Separate hysteresis and a 128-PFN
budget per 500 ms pass bound the work. A clock-style second chance samples
and clears the AMD64 Accessed bit on stopped shared leaves, aggregating
activity across all aliases and processes. Recently accessed pages, dirty
pages (including kernel-written bytes), private COW copies and anonymous
backings are not discard candidates. A selected clean page is detached
from all shared views before returning its PFN; failed ownership checks
cannot free a referenced frame. Rotating the starting file spreads the
budget across backings. This internal policy is not an NT quota contract.
It performs no disk I/O and may leave the target unmet if pages remain
active or dirty. Reclamation preserves RAM-backed section commitments.

### Private paging

The optional dedicated private paging device is a raw 512-byte-sector
block image, not a mounted user volume or NT pagefile.sys. Create a
new image with `python scripts/paging_image.py target/paging.raw` and attach
it as the fifth block device, after the four data-volume slots (VirtIO
or admitted AHCI).
The default 256 MiB image has a reserved header page and 65,535 paging slots.
Existing 4 MiB images remain supported; use `--slots 1023` to create one.
The slot count may be between 1 and 65,535, without changing the v1 format.
The allocator uses a word-level bitmap hint and an eight-byte owned slot
capability; slot indices above 1023 are not truncated.
Mounting requires the explicit DOSPAGE1 version-1 header, exact geometry
and a writable flush-capable transport; unknown disks are never formatted
or used for paging. The disk is not exposed with a drive letter.

Private VirtualAlloc commitments first reserve ordinary RAM capacity, then
exclusive disk slots when ordinary capacity is exhausted. An untouched
disk commitment still reads as zero, never as stale slot bytes. On an
explicit trim or automatic pressure sweep, resident RAM-backed private
pages can also be converted to disk commitments. A page read or write
uses one 4 KiB VirtIO request (eight 512-byte sectors); the generic block
contract also supports single-sector fallback. The driver admits the
complete range before submitting it. The transitional split-ring
transport admits up to 16 outstanding requests per disk, bounded by the
reported queue size (three descriptors per chain). Each has its own
pinned header, data and status record. Batches advance the available
index once and send one queue notification; completions are identified
by descriptor head, not assumed to be in submission order. The driver
validates wrapping indices, returned heads and status, ignores used lengths
on the legacy block interface, drains
every chain on normal I/O errors, and resets/disables bus mastering on
malformed completion or timeout. Small queues fall back to a smaller
batch, including one request. This path is synchronously drained by its
owner; asynchronous application I/O and interrupt-driven submission are
not implied. Each started disk obtains an 80 KiB contiguous, page-aligned
DMA arena from the common boot DMA pool; unused devices no longer reserve
driver-specific static arenas. Small reported queues use fewer records
without changing this allocation. Published DMA allocations stay pinned
until firmware handoff, including after a failed reset. Queue and ordering rules follow
[VirtIO 1.2](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html)
sections 2.7 and 5.2.
An explicit trim or pressure sweep stages up to 16 page writes per
flush, copying the inputs into transport-owned buffers. The flush is
sent only after every submitted write succeeds. The retired-root editor
keeps every staged resident PFN and mapping authoritative until the
flush succeeds. A failed write or flush leaves the unflushed batch
resident, discards unsubmitted writes before releasing newly reserved
slots, and preserves previously flushed batches.
On a permitted fault a new frame is populated from the complete slot
before publishing the leaf. The slot survives a failed read. After two
adjacent stored-page demands in the same private reservation, the
predictor recognizes forward or backward traversal. It may preload up
to seven additional pages, following the endpoint of the previous
successful run. Selection stops at a reservation boundary, protection
change, resident/untouched page or hole, or a nonconsecutive disk slot.
The demanded page is resolved independently, then speculative neighbors
are read as a contiguous group into bounded scratch and published only
after all candidate bytes are initialized. Failed read-ahead discards
the unexposed frames without failing an otherwise valid demand; a later
demand retries the retained slot and reports an in-page error if the
read still fails. Speculation leaves 512 ordinary pages available and
never forces replacement. It does not read unused demand-zero slots.
A disk commitment retains its slot even while resident, so a replacement
writes into its own slot and requires no additional slot. Fault-time
replacement of one page still requires a flush before publishing it.
Kernel input capture reads nonresident bytes directly from the slot;
output preparation admits up to eight contiguous stored pages per
required group, without extending beyond the validated destination.
A group failure cannot publish partially read pages or change the
destination bytes before complete admission. Protection changes, decommit, release and process exit preserve or
retire the exact slot capability, and shutdown verifies all slots returned.
An unresolved permitted user paging fault reports STATUS_IN_PAGE_ERROR through
the exception path.

Slot identities are volatile, reset on every boot, and full pages are
overwritten before reuse. The dedicated device contains unencrypted
transient process data and is not intended for persistent user files.
The memory owner reserves a resident pool of at most 256 RAM pages,
bounded also by the device size and a quarter of initial ordinary RAM
capacity. Ordinary allocations cannot consume unused pool capacity.
Disk-committed residents draw from the guaranteed pool first; beyond
that floor they may borrow uncommitted ordinary RAM without consuming a
second commit charge. Loans never consume pending ordinary commitments.
When neither the pool nor surplus RAM can admit another resident,
fault-time replacement rotates processes and mapping indices, preferring
cold leaves before a forced victim. This allows progress even when every
disk slot is charged. Kernel output preparation excludes the complete
target range from replacement and may borrow enough frames to admit a
multi-megabyte destination. If the complete output cannot be resident,
the operation fails before changing its destination bytes.

System commit limit is managed RAM pages minus the reserved pool plus
admitted disk slots. Commit charge counts each disk commitment once,
whether resident or not; ordinary RAM charges remain guaranteed. For
the default 65,535-slot device and 256-page pool, this adds 65,279 pages
(261,116 KiB) of private commitment. The legacy 1023-slot device adds
767 pages with that same pool. Shared/COW backing and pinned kernel
allocations still require ordinary RAM capacity. A full disk forbids
new disk commitments, but already committed pages can still be replaced.
If no paging device or sufficient resident pool is admitted, the previous
RAM-only commitment and file-view trim remain available. Private commit
admission still requires ordinary RAM for pinned mapping metadata and
hardware tables. On allocation exhaustion it may reclaim up to 32
resident private pages (borrowed disk frames first, then RAM-backed
pages) and retry once. It still reports failure if metadata or commitment
capacity cannot be admitted.

After the clean-file and clean-image sweeps, low physical or ordinary commit availability
below 256 pages starts private pressure maintenance toward 512 pages.
Borrowed disk residents can be reclaimed to return ordinary RAM even
when no new paging slots are available.
It samples private Accessed bits and pages out up to 32 cold PFNs per
500 ms pass; the synchronous transfer budget and second chance bound
the housekeeping. Disk-pool replacement is independent of that cadence.
Eager non-reconstructible image patches, stacks, TEBs, private
COW pages and anonymous shared
backing remain pinned in this profile.

### Volume cache

The mounted-volume cache now retains independent 4 KiB physical pages,
not contiguous full-file buffers. Mount admission validates existing files
and records metadata and per-page CRC32 stamps without retaining contents.
Opening a file does not read its contents. Ordinary reads fetch bounded
runs of up to eight missing logical pages, stopping at a resident page
or the requested range. A complete group is read and every page CRC,
including the logical EOF tail, validated before any candidate is
installed. Contiguous aligned sectors use the multi-request transport;
FAT chains coalesce only genuinely adjacent clusters. Unaligned edges
and fragmented runs retain exact sector fallback. Mount stamping and
read-only copy paths also use bounded windows. Exact resident bytes
take precedence on hits; clean pages can age out
while a description or section remains open. The stopped BSP frees idle
files immediately and runs a bounded second-chance pass on open files
every 500 ms, or under low physical/ordinary commit availability.
Required memory admission also has a synchronous, allocation-free
cache-reclamation path. It computes the larger of the ordinary PFN
deficit and, for a mandatory pin, the cache-slot deficit; each
discarded frame satisfies one of each. Retire stale/idle records first,
then untouched open pages, then bypass the second chance only if the
remaining request still needs hot clean frames. Stop at the requested
capacity or when no eligible frames remain. Unlinked data, the identity
being pinned, and exact published baselines of resident shared backing
are excluded. Dirty shared frames themselves are never candidates:
dematerializing a shared page would not release its retained ordinary
commit charge. No disk I/O, dirty writeback or user PTE edits occur in
this reclaim pass; actual allocation and validation still determine
whether the operation can succeed.

Large read/write snapshots, new and extended section backings, orphan
pins/growth, and failed mapped/private commitment admissions can request
that capacity without waiting for the timer. Disk-resident output and
required private page-in may also release clean cache frames before
falling back to private paging replacement. Speculative read-ahead does
not request capacity. Bounds for shared records, mapping metadata,
commitment and cache slots remain independently enforced.

### PE image residency

The PE loader bounds its frame demand using the populated image
segments, initial stack commitment and startup pages. Unmapped
image holes do not count. Initialized writable pages and process
startup frames require ordinary RAM; eligible complete writable
zero-tail pages require private commitment, not data frames. The
ordinary lower bound includes zero-tail commitments that cannot fit
free paging slots. Immutable/patch pages and possible eager zero-tail
patch targets are accounted conservatively by the actual mapper. Its conservative
metadata bound adds 256 KiB mapping groups and the relevant hardware
table spans, including a new process root and shared system-data
mapping; overlapping metadata ranges may be counted more than once.
If the data lower bound cannot fit, reclaim toward the metadata bound
before constructing the mappings. Otherwise construct normally. A
genuine physical-exhaustion failure rolls back the detached builder
or all newly mapped DLL/resource ranges before one reclamation/retry.
Malformed images and other errors are not retried. The process,
module catalogue, image leases and resource handles publish only after
mapping succeeds; DLL initializer failure keeps the existing
user-mode loader transaction rollback.

Bound executable and DLL read-only/RX pages may share a counted image
frame under the exclusive stopped loader lane. The 1,024-entry index
keys candidates by file identity, RVA and immutable protection, and
compares all 4 KiB of initialized bytes, including relocation/import
results and padding, before taking a new mapping loan. Different bound
bytes always require distinct frames; writable sections (including BSS),
stacks, startup data and resource-only views remain independently owned.
Immutable image mappings are not ordinary section views or private
pagefile victims. Loader regions retain their own protection/lifetime
policy rather than generic private VirtualProtect/VirtualFree.
If the bounded index/shared-record capacity is unavailable, the loader
uses the existing private immutable mapping path. The mapping loan is
released on mapping failure, and idle index owners are retired on
rollback, DLL unload and process exit; shutdown asserts the image
index is empty. Process working sets still include mapped image pages,
while their private commitment excludes the shared image frames.

The executable/DLL loader now admits reconstructible immutable pages as
logically committed, nonresident image leaves. After PE validation,
relocation and import binding, a page is eligible only if its entire
initialized contents match the original file prefix and zero padding.
Changed fixup/import pages and writable pages with raw initializers
remain eager. Full writable zero-tail pages without any patch targets
are admitted as ordinary private demand-zero or disk-demand leaves.
On a permitted read or instruction-fetch fault, the stopped loader
resolves the checked raw file range for that module/RVA, initializes or
reuses an exact pooled frame, and publishes the original protection.
Retained bytes are read directly; discarded raw pages are read from
persistent storage. A kernel capture of an untouched image buffer uses
the same backing without attaching a user mapping. Unload/rollback
clears pending leaves as well as resident loans; no private paging slot
or duplicate full-file copy is needed for a refault.
Executable image source backing is no longer a permanently reserved
2 MiB buffer per process. Immutable boot files are borrowed directly
from their retained boot modules; mutable memory-backed sources retain
an immutable copy. Linked persistent images instead discover only the
checked header, import, export and relocation raw pages in the existing
bounded I/O staging area. The parser requests absent in-bounds ranges;
only successfully read pages are marked, so old scratch contents cannot
supply a header or lookup entry. Header geometry is validated against
the actual file length, not the selection's length. The selected pages
are packed into an ordinary-RAM aperture allocation; no complete raw
file is read or separately allocated for initial image admission. The
existing 1 MiB I/O staging limit and C: persistent-store file limit
still apply. A file whose metadata genuinely occupies many pages must
still retain those pages.

One reference-counted image backing is keyed by the checked volume file
identity. Its file lease excludes data mutation and deletion. Additional
loads and native image sections retain the same parsed source without
recapturing the complete file or opening another backing lease.
The stopped loader stages counted references before preparing mappings
and transfers them to module records only after successful publication.
Failed graph admission or mapping drops the staged references; a failed
DLL attach retires the newly published modules via ordinary unload.
The backing table has room for the current per-process module limits,
one complete staged graph and the native section-object limit (120
distinct sources); resource-only mappings retain their separate file leases.
The PE decoder retains the checked import/ordinal/name/forwarder and
relocation tables, including malformed unused export lookup ranges so
later lookup errors are unchanged. Staged/rollback catalogues share the
same immutable backing. Exit and unload drop the catalogue and file
lease before returning the final source. A later replaced file is
admitted from current bytes, not a retired source.

Missing prefixes use the checked file identity and length, and live
faults additionally require the published image lease. Raw reads split
at storage-page boundaries even when PE FileAlignment
is smaller than 4 KiB. Direct reads verify published data against the
volume cache baseline or page checksum, and errors never substitute
stale cached data or attach an incomplete image leaf. Virtual zero-fill
needs no disk read. A failed permitted fault reports STATUS_IN_PAGE_ERROR.
A dynamically populated supervisor-only aperture in the boot page-table
root gives the stopped BSP a contiguous virtual byte view for the PE
parser. Each snapshot owns its data pages, lower-level tables and sparse
frame-list bookkeeping; admission includes all metadata. The aperture
shares a PDPT that exists only while a source is live. The aperture is
absent from user page-table roots and is never used for AP mailbox work
or DMA. Capture is writable/NX until fully initialized, then read-only/NX.
Retirement disconnects the branch and reloads the boot root before
returning any data, table or bookkeeping frame. A partial unpublished
allocation or failed file capture returns all its pages.

The executable/DLL mapping path no longer allocates a full-image
contiguous scratch run. A validated layout and fully resolved bounded
import list precede publication. The mapper fetches raw data only for
writable or relocation/IAT-targeted pages; unpatched immutable leaves
need no payload read before publication. Only relocation/IAT target pages need
temporary independently owned PFNs, indexed by sparse 128-page groups
whose metadata also owns one frame each. Base relocations read the
current bytes in file order, including overlapping/duplicate and
cross-page words, then import binding overwrites its targets. This
preserves the full-buffer mapper's initialized byte result.
Unpatched immutable pages become pending mappings directly from raw
PE page metadata; unpatched writable pages retain a private commitment
without reading the initializer. Pages with raw data retain a distinct
source-pending state from complete demand-zero pages. Patched pages are
compared against the
reconstructible bytes after all patches. One 4 KiB local copy preserves
a staged patch while its temporary frame is released before resident
mapping/sharing. Unused patch frames and metadata retire on every
success/failure, and the existing builder/editor rolls back leaves.
The process object retains only a validated base/entry identity.

Executable mapping capacity is
independent of a contiguous full-image allocation; file parser, module,
mapping, ordinary RAM and filesystem limits still apply. Persistent
source snapshots also no longer require adjacent physical pages. The
source aperture has a 1 GiB virtual slot per snapshot; the authored
C: persistent store limits each file to 1 or 8 MiB, and
non-executable resource views retain their separate staging path.
Writable image sections follow the PE initialization and zero-fill rules:
[IMAGE_SECTION_HEADER documentation](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-image_section_header).
Every unpatched writable page reserves an ordinary or disk commitment
before publication, without allocating a resident frame. Complete raw-zero
pages use private demand-zero; a patch in the otherwise zero tail stays
eager. Initialized pages use PAGE_WRITECOPY until the process obtains
a writable private page. A first read can attach an immutable shared
initializer matched by file identity, RVA, protection and all 4096 bytes,
including zero padding. The process keeps its independent private write
charge while holding the shared loan. A first write on a pending page
initializes its private frame directly; a write to a shared alias copies
the full page into the existing charge before retiring the read-only
leaf. A bounded sharing index or insufficient spare ordinary RAM falls
back to an exclusive clean frame, still write-copy protected; its first
write changes permissions without another copy.
If the conservative all-RAM bound does not fit and paging slots are
available, these commitments prefer slots to leave ordinary RAM for
table, image and startup frames. With no disk, commitments must fit
ordinary RAM. Disk-charged clean aliases can share ordinary image-pool
frames; a write obtains the already committed disk-backed frame. Clean
exclusive disk frames can be returned to their original pending state
by pool replacement without writing a slot. Untouched slots are never
read. Private modified contents use ordinary private pageout/refault,
not executable writeback. With no paging disk they remain resident.
Kernel input capture can synthesize untouched zeros or capture the
original validated bytes without a resident frame. Kernel output
materializes or privatizes the complete checked destination, preserving
bytes outside the written range and protecting the output run from
disk-frame replacement. Failed reads, initializer or copy failures
leave the previous pending kind/charge or read-only alias authoritative.
The stopped-root editor retires all CPU translations during the
transition. A deferred AP fault rechecks the current image backing.
VirtualQuery reports MEM_IMAGE/MEM_COMMIT throughout, PAGE_WRITECOPY
for a clean raw initializer and PAGE_READWRITE after its private write,
as observed on Windows 11 Pro build 26100 x64. The documented mapping
and reporting contracts are described in
[Memory Protection Constants](https://learn.microsoft.com/en-us/windows/win32/memory/memory-protection-constants)
and [VirtualQuery](https://learn.microsoft.com/en-us/windows/win32/api/memoryapi/nf-memoryapi-virtualquery).
Loader rollback, unload and exit return untouched charges, frame loans,
private PFNs and used slots. Predictive read-ahead is still limited
to ordinary private VM reservations. Relocation/IAT target pages
remain eager in loader-bound images and BSS pages remain private on first
touch. Raw SEC_IMAGE views use the original source layout without applying
loader patches. They do not support VirtualProtect.
The native bootstrap verification path retains its eager mapper.

A clean materialized image leaf retains its original source provenance.
Reconstructible immutable leaves return to `ImagePending`; clean writable
initializers return to their separately charged raw-data pending state.
A modified relocation or import page, even with read-only protection,
stays resident; modified writable pages use private paging instead. Explicit working-set
trim clears all eligible target leaves, with or without a paging device.
Each alias holds its own counted physical loan; the pool returns a PFN
only after the last mapping releases it. A bounded second-chance sweep
also starts below 256 physical or ordinary free pages, aims for 512,
and detaches at most 64 eligible leaves per 500 ms pass. Cold aliases
can be removed while a hot alias retains the shared PFN; a hot leaf
has its accessed bit cleared with all user translations stopped and
receives another chance. The sweep rotates between address spaces,
counts actual free frames separately from detached aliases, and does
not write image bytes to disk. Failed private commitment and loader
admission can request one bounded cold-image sweep after clean-file
cache demand reclamation, before private pageout/retry. Logical image
commitment and permissions remain unchanged throughout trim/refault.

### File I/O and transfer limits

Large ordinary reads still capture a complete independent transfer
snapshot before publishing output (including when the destination
aliases a section). If ordinary commitment cannot accommodate both
that snapshot and an equally large cache fill plus 256 pages of
headroom, the cold-data reader validates the same groups without
allocating extra cache PFNs. Resident published bytes and dirty shared
aliases retain precedence. The snapshot itself remains mandatory;
this does not imply that every transfer fits an arbitrarily small RAM
budget.

The exclusive FAT volume owner retains one fully validated logical
chain in its donated storage (at most 256 KiB per volume slot). A hit
for the same file identity, first cluster and length reuses only the
allocation geometry; it still reads and checks actual file data.
On a miss, the full chain, mirrored FAT entries, expected length and
admitted occupancy are checked before publishing the cache key. Every
mutation attempt that can change allocation, raw-device borrow, failed
reader callback or remount invalidates the geometry. Destructive
allocation admission checks the actual FAT even on a previous hit.
The cache assumes exclusive device ownership and does not support
external edits to a live mounted image. A separate writable allocation
bitmap scales with the actual cluster count. Larger volumes retain a
physical memory loan until their last filesystem reference is retired.

Writes and EOF changes compose candidate data in 4 KiB pages.
USB storage and VirtIO block group up to eight pages into a 32 KiB
window. A window of unchanged, nonresident full pages can use a
single checked read when no mapped view supplies newer data. Patches,
partial pages and resident baselines use per-page composition. Other
transports keep a single-page window. A source failure discards any
incomplete window. Unchanged data comes from the old resident cache or the
admitted old disk extent, with cold pages checked against published CRCs.
Fully overwritten pages and new zero-filled gaps require no old reads.
Within each output window, consecutive physical sectors are staged as
one run. A fragmented FAT chain splits at the actual discontinuity.
VirtIO copies these runs into its bounded request queue and retires them
in batches. An old-data read first completes staged candidate writes,
so a failed completion is a device mutation failure rather than a
recoverable source refusal. NTFS aligned metadata writes and exFAT
cluster writes also use the contiguous transfer contract. FAT16/32
allocation and release edit consecutive logical-chain entries sharing
a FAT sector together, check all mirrors and preserve unrelated entries
and FAT32 reserved bits. FAT12 keeps its packed-entry path. The ATA
fallback completes each sector synchronously.
DOSFS retains the alternate-bank root protocol, in which one flush
covers the data and the root; FAT, exFAT and NTFS retain their
allocate/flush/publish/retire order and dirty-volume policy.
A source refusal before allocation metadata publication retires the
candidate writes and leaves the previous file usable. A failed device
write/flush or uncertain metadata publication still poisons the mount.
This is transaction-local write staging, not a lazy dirty-file cache:
on FAT, exFAT and NTFS all data must complete and flush before publishing
new allocation metadata, and on every volume successful ordinary writes
remain durable.
New checksums and changed cache pages publish only after durable success;
unmodified cold pages and unused zero-extension pages are not populated
merely to perform a write.
When an identity is replaced with live descriptions, all old pages must
be retained before unlinking, and unlinked growth reserves its pages
before publication. The unlinked data cannot be evicted until retirement.

Mapped resident frames have independent ownership and can hold unflushed
changes. Sequential file-view read faults recognize adjacent forward or
backward demands within the same view and protection. The demanded page
resolves independently, then up to seven cold neighboring pages are
read directly into scratch, checked against all published stamps and
any exact resident baselines, and attached using the retained section
charges. Existing shared resident/dirty backing, COW-private pages,
view boundaries, and memory pressure terminate speculation. A failed
speculative I/O group changes no backing or user PTE; later demand
retries actual storage. If an attachment cannot be made after a fully
validated read, the section retains its valid backing and releases the
temporary attachment reference. Shared resident frames always take precedence instead
of issuing a replacement read. Their exact published baselines are retained when available;
ordinary reads and writes overlay the shared resident bytes. Automatic
shared-page reclamation compares exact bytes without disk I/O. Explicit
writeback/trim may read a missing baseline from storage for an exact
comparison; a checksum alone never proves a mapped page is clean.
Pending mapping faults always read the current disk range and compare a
resident baseline or, if absent, validate the full logical page's CRC32.
The checksum is an accidental-corruption guard, not authentication.
Image loading copies uncached bytes into the loader arena. Resource mapping
reuses bounded file staging and its independent image staging, without
pinning ordinary cache pages. The namespace/size limits and filesystem
metadata remain bounded.

Numeric working-set limits, a general NT pagefile.sys implementation,
asynchronous file page-ins/lazy writing and a general NT cache manager
are not implemented. Published baseline pages for resident shared PFNs
and unlinked data remain pinned. The complete replacement allocation is
still written to disk for copy-on-write durability; only the caller's
patch and bounded page windows are staged in RAM. DOSFS skips pages that
its replacement extent already holds. FAT32 regular files can
grow to 32 MiB. FAT12/16, exFAT and NTFS retain an 8 MiB limit. DOSFS
v1 has fixed banks of 8 MiB in the 640-record layout and 1 MiB in the
others. The resident volume cache has a global
4096-page (16 MiB) slot budget. Files above 1 MiB use an additional
56 KiB contiguous index while cached. Shrinking back to 1 MiB or less
releases this index. Linked files can read cold pages directly. Unlinking
a file that must remain accessible requires enough cache slots to pin all
its pages, so such an unlink can fail even with free space on the volume.
Mount/import and cold reads resolve the
file allocation once per reader scope; imported data is checked page by
page without warming the cache. Synchronous transfers above 1 MiB use
temporary, independently owned physical-frame snapshots, released on
success or failure. Source capture completes before publication; reads
stage every byte and admit the destination before copying. These are
bounded by available physical memory and process address space. A
single write can be at most 32 MiB. A larger read moves in successive
snapshots of at most 32 MiB, each captured before its part of the
destination is written. Large ordinary transfers also
work against live mapped files: resident shared data takes precedence over
published bytes, cold runs use scoped readers, and post-commit alias refresh
uses the retained patch snapshot rather than allocating new shared PFNs.
Loader and resource staging limits are unchanged.
SEC_IMAGE_NO_EXECUTE, inherited views and custom security descriptors
are also unsupported. No third-party
dependency is used.

NTDLL heap allocation, reallocation and release share the Win32 heap
owner. RtlInitAnsiString borrows its buffer. RtlAnsiStringToUnicodeString
uses Windows-1252 and either a caller buffer or a process heap allocation.
RtlDuplicateUnicodeString supports flags 0, 1 and 3. RtlFreeUnicodeString
releases allocated strings. Comparisons use counted UTF-16 units with
optional single-unit uppercasing. NtDuplicateObject uses the same handle
transfer as DuplicateHandle with OBJ_INHERIT as the supported explicit
attribute. NtReadVirtualMemory returns the process memory service status.
NtOpenProcess and NtOpenThread open by CLIENT_ID. NtSetInformationThread
supports only the impersonation token. NtQueryInformationProcess returns
the handle values of a process (class 58) for handles with query and
duplicate rights.
RtlDosPathNameToNtPathName_U_WithStatus returns a heap-owned name and an
optional pointer into that name. Relative directory references and NT
object directory enumeration are unsupported. PathCchCanonicalize uses
the bounded MAX_PATH canonicalizer. PropVariantToString supports wide
strings, empty values and selected integers. WICConvertBitmapSource
retains a source with the requested pixel format. Pixel conversion is
unsupported.

GetProcessHeaps enumerates the default heap and up to 32 live private heaps.
HeapCreate uses independent, page-backed segment lists. A nonzero maximum
commits the full rounded size at creation. Growable heaps add segments.
HeapCreate, HeapAlloc and HeapReAlloc support HEAP_GENERATE_EXCEPTIONS.
On allocation failure the provider releases its heap guard before raising
STATUS_NO_MEMORY. Executable heaps remain unsupported. The provider
retains internal serialization even when a caller supplies HEAP_NO_SERIALIZE.
RtlCreateHeap and RtlDestroyHeap use the same heaps. Caller-supplied
storage, locks and tuning parameters are unsupported.
HeapLock is recursive per thread and per heap. A contended heap lock spins
briefly, then waits until its owner releases it. HeapDestroy rejects the
default heap and releases all segments of a private heap.

HeapSetInformation supports irreversible HeapEnableTerminationOnCorruption for
the process heap, including the null-heap process policy form. Detected invalid
heap metadata or an exact double free terminates with STATUS_HEAP_CORRUPTION
after enabling it. Ordinary allocation exhaustion still returns failure. This
profile starts with the policy disabled; it does not claim every Windows heap
implementation's defaults, LFH, heap optimization or WER integration.

HeapQueryInformation reports the standard heap compatibility mode.
HeapWalk enumerates committed regions and busy and free blocks. Each call
holds the allocator lock. Callers need a stable heap across calls for a
consistent walk. HeapValidate checks a busy allocation or the segment and
block chain. HeapCompact reports the largest available payload after the
allocator's ordinary coalescing on release and shrink.

The Global and Local memory APIs use the shared process heap. Fixed
allocations return directly usable pointers. Movable allocations have
process-owned handles and lock counts. Resizing preserves data and keeps
the movable handle stable. A zero-byte movable allocation starts discarded.
Explicit discard releases the backing allocation and retains the handle.
GlobalReAlloc can convert a fixed allocation into a movable object with
GMEM_MODIFY and GMEM_MOVEABLE. Obsolete sharing flags leave allocations
process-local.

GetStdHandle and SetStdHandle read and update the real process parameters.
Replacing a value neither duplicates nor closes a handle. File APIs still
validate the selected handle; custom child handle inheritance is not implied.

FindFirstFileExW supports standard and basic name searches. Basic searches
suppress alternate names. A process holds up to 16 open searches; any of
its threads may continue or close one. The handle metadata service reads
basic, standard and file ID information and sets basic, disposition and
end-of-file data.
Boot drive space queries count 512-byte allocation units and available
DOSFS slots. On mounted FAT, exFAT and NTFS volumes, GetDiskFreeSpaceW
reports data clusters and sectors per cluster. GetDiskFreeSpaceExW
returns the corresponding bytes for ordinary and extended drive-qualified
directory paths such as `\\?\D:\Apps`. NtQueryVolumeInformationFile uses the
same geometry for FileFsSizeInformation and FileFsFullSizeInformation.
The current profile has no per-user quota. Free clusters describe the
filesystem even on read-only media. Catalog limits and replacement
space requirements can still prevent writes.
Writable volumes cannot create hard links or reparse points. The desktop
token lacks the symbolic link creation privilege.

Anonymous pipes use up to 16 independent 4 KiB byte queues, with separate
read and write handles. Synchronous ReadFile and WriteFile retry empty and
full queues at millisecond intervals. NtReadFile and NtWriteFile share
these queues for synchronous transfers without an event, APC, offset or key. PeekNamedPipe copies without consuming.
Duplicate handles keep their endpoint alive. These anonymous endpoints do
not support overlapped transfers or custom security descriptors.

NUL is a character endpoint. Reads return zero bytes and writes discard
the supplied bytes. Handles support inheritance and duplication. ReadFile
and WriteFile can complete immediately with an OVERLAPPED and signal its
event. There is no completion port association for this device.

The native pipe directory supports handle-relative, unnamed byte streams.
NtCreateNamedPipeFile accepts one asynchronous server instance with
a relative timeout. NtOpenFile connects a synchronous client through the
server handle. ReadFileEx and WriteFileEx on overlapped pipes ignore
hEvent and reserve a callback slot on the submitting thread. Immediate
errors suppress the callback. Completion and cancellation use the same
alertable waits as user APCs. Completion-port bindings are excluded.

CreateNamedPipeA and ReplaceFileA convert paths through Windows-1252.
GetOverlappedResultEx supports zero, finite and infinite waits on the
existing file and pipe completions. A zero timeout reports incomplete
I/O immediately. An expired finite wait reports WAIT_TIMEOUT.

Local named pipes support up to 96 instances per desktop session with
same-user access, byte or message mode, synchronous or overlapped I/O,
transaction replies and handle-specific read modes. The namespace folds
ASCII case. NtQueryObject reports File and counts handles to each pipe
endpoint separately across processes. Named instances retain their server
spelling under \Device\NamedPipe\. Unnamed and detached endpoints have no
reported name. Windows pointer-count bias and disconnected name errors
are outside this subset. Each direction holds up to 64 KiB and 64 message
boundaries. A byte-mode write larger than the free space completes after
the reader makes room, and writes from one end leave in order. In nonwait
mode such a write stores what fits. Messages larger than 64 KiB fail.
A server may supply a self-relative security
descriptor with default ownership and an ordinary DACL up to 512 bytes.
The kernel captures this policy for client and additional instance opens.
Without a descriptor, SYSTEM, Administrators and the creator's user get
full access and Everyone and Anonymous Logon can read. A descriptor
without a DACL omits the last two, and a null DACL admits everyone.
Without a label, writing needs the creator's integrity, at most medium.
A caller below low integrity cannot add a pipe name. Only an absent SACL
or a single untrusted label with no policy bits is supported. Other
mandatory policies, remote paths, impersonation and remote collection
limits are unavailable.

There are 128 completion ports with 128 packets apiece and 256 outstanding
requests per session. A duplicated file end shares its association, key
and notification flags. A request retains its event until completion or
cancellation. Bit zero of the event handle suppresses port delivery.
Disk transfers at explicit offsets finish inline. A synchronous disk handle
also accepts an OVERLAPPED byte offset and publishes the event, byte count
and status without acquiring a port association. GetQueuedCompletionStatusEx
waits for the first packet and drains available packets up to capacity.
GetQueuedCompletionStatus and non-alertable GetQueuedCompletionStatusEx
block on the port and recheck the port handle at least every half second.
Alertable GetQueuedCompletionStatusEx polls at millisecond intervals to
deliver APCs. Port waits do not implement worker concurrency throttling or
file-handle signaling. An event can be supplied for an explicit wait.

ReadDirectoryChangesW supports synchronous and event or completion-port
delivery for local directory handles. Up to 16 watches retain their initial
filters and buffers of up to 64 KiB, with one active request each. Namespace,
attribute, timestamp and regular write changes are captured on the file
service path. Overflow signals a rescan with a zero byte count. Mapped
writes, security changes and completion routines are outside this profile.

COM10 and COM11 form a local, exclusive virtual null-modem pair. They
support bounded byte transfers, interval and total timeouts, DTR and RTS
signals, output holds, break and error reporting, and purge or cancellation.
They do not access the diagnostic serial port. Line settings control data
width and mismatched framing, without physical baud-rate pacing. DeviceIoControl
supports serial baud and timeout queries and updates, modem status, and
FSCTL_GET_COMPRESSION on uncompressed files. Unsupported control codes fail.

LockFile and UnlockFile support synchronous disk handles. LockFileEx
and UnlockFileEx accept an offset in OVERLAPPED and a null event.
Nonempty unsigned byte ranges can extend through the last 64-bit offset. Up to 128 byte ranges share the session.
Locks belong to an open description and disappear on its final close.
Read and write requests check overlapping ranges before transfer. A mapped
view does not take this path. Blocking lock acquisition retries on contention
without an ordering guarantee.

The session has one visible interactive window station, WinSta0.
GetUserObjectInformationW provides its name, type and flags.
The session also supports creating noninteractive stations and desktop
objects within them. Up to 16 live objects and 64 process-owned handles
share the namespace. Names use up to 127 ASCII characters. A desktop
retains its parent. The selected station cannot be closed. Station
selection changes the desktop creation namespace. The calling thread
stays on its original desktop and retains global atom lookup. Clipboard
access is unavailable while a noninteractive station is selected.
For named files and directories, GetNamedSecurityInfoW and GetSecurityInfo
report the file object's SYSTEM owner and fixed DACL after a READ_CONTROL
check. The single-account guest uses one FILE_ALL_ACCESS allow ACE for
LocalSystem. The kernel applies it on file opens and handle access checks.
Restricted tokens must pass the restricting SID check too. Media, attribute
and integrity restrictions still limit the grant. Caller-owned LocalFree
storage holds the self-relative descriptor. There is no per-file ACL storage
or inheritance. Group and SACL requests are unsupported.

GetSecurityInfo returns the owner, group and DACL for a readable station
or desktop in a self-relative LocalFree allocation. Component pointers
borrow this allocation. Ordinary DACLs up to 512 bytes are checked on
reopen. SetSecurityInfo accepts DACL replacement on private window stations
and desktops with WRITE_DAC. With WRITE_OWNER, these objects can also
receive a single mandatory label at or below the caller's integrity level,
with no inheritance and either zero policy or no-write-up. READ_CONTROL
allows reading the stored label. Existing grants survive changes. File
ACLs, interactive object changes, propagation and protection flags are
unsupported. Other SACL policies, inheritable handles, binding threads or processes
to a private desktop and displaying windows there are unsupported.

OpenFileMappingA, GetFullPathNameA, RegOpenKeyExA, RegQueryValueExA and
RegEnumKeyExA use Windows-1252 and share the wide providers. Registry
queries convert stored string data including embedded NULs within the
2,048-byte storage limit. Enumeration returns names only, without class
or last-write information.

ReadConsoleA converts up to 512 cooked characters per call to OEM 437.
The process-local console reports OEM 437 through `GetConsoleOutputCP`.
`WriteConsoleA` decodes this single-byte page and shares processed output
with `WriteConsoleW`. Both calls accept an optional count pointer and leave
it untouched on failure. Line feed starts the next row at column zero.
The bell occupies no cell and produces no sound. `ReadConsoleOutputCharacterW`
reads across rows without moving the cursor, clips at the buffer end and
zero-fills the unused part of the request. These calls support up to 65,536
input or output units per request. AttachConsole can join a live console of
the same user by PID or parent. Attached writers share a 4096-unit output
queue serviced by the window owner, and writes can be short. Closing the
host detaches its clients. The display is windowed. The host retains the
screen buffer and command history. Changing the code page is unsupported.
A console-subsystem child on the interactive desktop joins the parent's
console unless detached or given explicit standard handles. While the
owner pumps keyboard messages outside its own line editor, one attached
reader can receive characters through ReadConsoleA/W or synchronous
ReadFile. Client input modes are local to the attached process. Line
mode supports Backspace, up to 512 characters, CRLF and optional echo.
Hidden input bypasses the owner's keyboard records and command history.
There is no shared input record queue or simultaneous client editing.
GetConsoleProcessList reports membership. CMD waits for attached commands,
services the window and collects the exit status. START runs independently.

The console's keyboard queue supports event counts, OEM peeks, UTF-16
reads and record injection on its GUI thread. Up to 16 control handlers
run in reverse order for processed Ctrl+C input on that thread. The existing
line editor handles an unclaimed interrupt. Console control threads,
cross-process control signals and the complete mouse and focus event stream
are outside this profile. Beep waits for the requested duration. The
kernel uses a started [HD Audio endpoint](../docs/HARDWARE.md#intel-hd-audio-playback)
below 24 kHz when no PCM client owns it. Higher frequencies, an occupied
endpoint and systems without a supported endpoint use PC speaker channel 2.
Audible output depends on device and VM settings.

DuplicateHandle creates an independently owned handle to the same object,
including across live process tables with PROCESS_DUP_HANDLE access. Real
handles can retain or reduce their access grant. Requested rights that the
object's type does not define are left out, and reserved bits are refused.
Windows can also widen the access of a duplicate after checking the
object's DACL, which is unsupported. File duplicates share the open
description and cursor. Current-process and current-thread pseudo handles
can become real handles with any valid access. Close-source requests close
eligible source handles even when the destination is invalid.
GetHandleInformation and SetHandleInformation expose the inherit and
protect-from-close flags.
The file service captures OBJECT_ATTRIBUTES and UNICODE_STRING and returns
file handles and IO_STATUS_BLOCK in the caller's pointer width.

The CRT owns app/error policy and callback state in its own DLL. The legacy
default diagnostic sink follows the executable's PE subsystem, independently
of the retained __set_app_type startup value. _set_error_mode can select real
stderr writes or the shared User32 MessageBox through ordinary DLL imports.
_amsg_exit emits an authored numeric diagnostic and exits with status 255;
abort emits its diagnostic and exits with status 3. Both skip atexit callbacks
and perform ordinary DLL detach. The decorated terminate/set_terminate exports
retain and invoke the actual callback, falling back to abort when it returns.
Native and guest traces check callback order, exit status, stderr bytes and
DLL lifetime. The diagnostic wording is authored DeadOS content.

sqrt computes real results, including signed zero and nonfinite values. For a
negative argument, __setusermatherr's callback receives an actual _exception
record and can replace its result. A zero callback return sets domain errno;
a nonzero return retains the callback's errno. This is selected math support,
not a full math library.

The legacy signal/_XcptFilter contracts retain real per-exception callback
actions. Default and unmapped cases continue the search; ignore and handled
cases can continue execution. Callback resets, floating subcodes, nested public
exception-pointer state and final DLL unload/reload are tested against native
Windows. abort invokes a registered SIGABRT callback before its fallback error
path. `raise` dispatches supported signals synchronously. Asynchronous console
events and per-thread CRT initialization remain unsupported.

__C_specific_handler uses the public C scope-table format for filters and
finally callbacks. A positive filter result performs an actual targeted unwind
and resumes the catch block with the native sign-extended exception code.
The CRT calls public NT RtlUnwindEx; the NT provider owns stack walking and
context restoration. The selected RtlRestoreContext contract restores full
AMD64 integer/control and x87/SIMD state in the current code/stack selectors.
On AMD64 the restore path handles STATUS_LONGJUMP from a jump buffer and
STATUS_UNWIND_CONSOLIDATE through the callback supplied by the language
handler. Partial, debug and extended contexts remain unsupported. RtlUnwindEx supports a non-null target frame; exit,
collided and nested unwind dispatch are not claimed. Malformed metadata and
unsupported dispositions terminate explicitly. Direct C-scope calls and actual
catch/finally transfers use the targeted-unwind profile described above.

RtlCaptureContext captures the caller's x64 integer/control and floating-point
state, including all XMM registers. RtlLookupFunctionEntry searches the actual
mapped image's PE exception directory by binary search. It validates the
matching entry independently of unrelated ranges. An unloaded DLL no
longer supplies an entry. For AMD64 code outside the image catalogue,
RtlAddFunctionTable and RtlAddGrowableFunctionTable share 128 registrations.
Each table holds sorted, nonoverlapping entries. Growable tables may start
empty. RtlGrowFunctionTable publishes an increased prefix within the declared
capacity. The registered half-open address range limits lookup. An entry
can extend past that range, as observed on Windows build 26100.
Callers retain the storage and keep published
entries stable until RtlDeleteFunctionTable or RtlDeleteGrowableFunctionTable
respectively. Unwind history caching and callback tables remain unsupported.

RtlVirtualUnwind interprets validated version-1 x64 metadata: partial prologues,
small/large allocations, frame registers, integer/XMM saves, machine frames and
chained unwind data. It recognizes epilogue suffixes and supported tail jumps,
restores actual caller registers/stack state, publishes the corresponding save
locations and returns handler/data addresses for the requested handler kind.
Authored native/guest probes also check the native FAR integer-pointer and RET
immediate behaviors. Malformed or unsupported metadata terminates this profile
with STATUS_BAD_FUNCTION_TABLE; it does not report a successful unwind.
Unwind v2/v3 remain unsupported.

The AMD64 kernel delivers selected synchronous CPU faults and software raises
to the current thread's NTDLL dispatcher. It saves the machine's CONTEXT and
EXCEPTION_RECORD on the user's stack. The AMD64 dispatcher searches PE unwind
metadata, and the I386 dispatcher searches the stack registration chain at
FS:[0]. Both can resume a modified context through NtContinue. RaiseException
copies the exception arguments into the record and uses NtRaiseException to
enter first-chance dispatch. An unhandled exception takes the last-chance path
and ends the process with the exception status. An image without a dispatcher,
or a fault whose dispatcher frame cannot be written, keeps the terminal fault
path. I386 RtlCaptureContext captures integer, control, segment and legacy and
extended floating-point state. I386 RtlRestoreContext uses the context service.
RtlUnwind uses the AMD64 targeted unwind provider. On I386 it removes
intervening stack registrations while invoking their unwind handlers, then
resumes the caller with the return value in EAX. RtlCaptureStackBackTrace
walks AMD64 unwind metadata or the I386 caller and available frame pointers.
Optimized I386 frames may be absent. Up to 64 process-local vectored
handlers run before frame search. They can unregister during dispatch.
Debugger notification,
nested and collided dispatch and extended processor state remain unsupported.

The KERNEL32 lstrlen, lstrcpy, lstrcpyn and lstrcat families operate on bytes
for A calls and UTF-16 code units for W calls. lstrcpyn counts the terminator
against the supplied capacity. Their memory accesses run under the thread's
exception dispatcher. A failing access returns zero length or a null pointer,
preserves last error, and leaves any already copied units in the destination.
Copy and append require a destination that can hold the requested result.

OutputDebugStringA and OutputDebugStringW send application diagnostics to the
system serial debug sink. Each record carries the process ID and up to 512
bytes or UTF-16 code units. Control characters are escaped and Unicode text is
emitted as UTF-8. Calls preserve last error. IsDebuggerPresent reads the
process's user-debugger flag. User-mode debugger attachment and event delivery
remain outside this profile.

SetUnhandledExceptionFilter retains and returns the actual per-process callback.
UnhandledExceptionFilter invokes it with the caller's supplied exception/context,
honors its continuation/handler result, and uses the shared error dialog for
default handling unless the process mode suppresses it. Kernel-owned error modes
are inherited by child processes; callback addresses are not inherited. The x64
profile ignores the architecture-dependent alignment-fixup mode. The exception
dispatcher consults the top-level filter when frame search declines the record.

Core process contracts expose the actual process/thread IDs, current-process
pseudo handle and retained startup metadata. Sleep yields or waits through the
scheduler, including an infinite wait. TerminateProcess checks an owned process
handle and its termination right, retires the target and signals its waiters;
it skips DLL detach notifications. Authored native/guest probes check self and
external termination, actual exit codes, waiting and invalid handles.
CreateProcessA converts application, command line, current directory and
ANSI environment strings through Windows-1252. CREATE_UNICODE_ENVIRONMENT
passes a UTF-16 block through unchanged. Both A and W use the common
4096-unit environment limit. STARTF_FORCEOFFFEEDBACK keeps the ordinary
cursor. STARTF_USESHOWWINDOW admits SW_HIDE and SW_SHOWNORMAL, supplied on
the first ShowWindow call and on SW_SHOWDEFAULT. STARTF_USESTDHANDLES supports
null handles, INVALID_HANDLE_VALUE and inheritable handles selected for
the child. The invalid sentinel is copied at the child's pointer width
without transferring an object. Output and error may refer to a single
listed handle. CREATE_SUSPENDED holds the initial thread
until resume. DETACHED_PROCESS and CREATE_NO_WINDOW suppress attachment
to the parent's console. A GUI image never inherits that console.
Explicit standard handles still use the normal inheritance checks.
DeadOS does not allocate a separate hidden console for the child.
The W path accepts a named noninteractive station and desktop of up to
255 UTF-16 units. The first connection resolves the pair and checks both
grants. A pending or private desktop cannot display session windows or
access the session clipboard. Other non-default startup fields are unsupported.

With EXTENDED_STARTUPINFO_PRESENT and bInheritHandles set, an explicit
PROC_THREAD_ATTRIBUTE_HANDLE_LIST selects up to 32 distinct inheritable
handles. The child retains the same numeric slots, granted access and
flags for objects supported by DuplicateHandle. A failed transfer unwinds
earlier copies before cancelling the unpublished process. A mixed list
of real handles and null entries preserves the supplied standard handle
numbers but transfers no objects. An all-null list fails with
ERROR_INVALID_PARAMETER. These null-entry cases are observations on
Windows build 26100 AMD64. Without a handle list, bInheritHandles
selects all inheritable handles within the same limit. Unredirected console children can share the parent console.
PROC_THREAD_ATTRIBUTE_JOB_LIST accepts one job for a parent outside a
job. Membership is installed before initial dispatch.

PDH supports 16 local queries and 64 counters for available bytes,
available MiB and system uptime. Remote machines and log sources are
unsupported. SetupAPI exposes up to 16 local read-only device sets based
on the CFGMGR32 device nodes. CM_Get_Child and CM_Get_Sibling enumerate
present children of the same parent in discovery order. CM_Get_Parent
returns the direct [PCI bridge](../docs/HARDWARE.md#hardware-abstraction-and-device-inventory)
when identified or the local root for other devices. The root has no
parent or sibling. CM_Get_Device_IDW returns the instance name.
No interface paths or device registry keys
are published. CM_Open_DevNode_Key reports missing keys for existing-only
opens and cannot create them. RegEnumValueW enumerates readable machine
and volatile user values with separate name and data capacities.

PowerDeterminePlatformRoleEx reads the captured FADT profile, falling
back to Desktop without a usable profile. GetSystemPowerStatus reports
AC, charge flags and percentage from the
[EliteBook power monitor](../docs/HARDWARE.md#elitebook-battery-and-ac-power).
It distinguishes confirmed empty slots from unknown battery status.
Unsupported systems report unknown AC and battery fields. Both lifetime
estimates remain unknown and battery saver is off.
CallNtPowerInformation supports SystemExecutionState and reports the
aggregate system and display holds. Its battery and processor information
levels are unsupported.

SetThreadExecutionState tracks continuous system and display requests per
thread. One-shot requests reset idle timers. Exit releases outstanding
requests, and explicit shutdown remains independent. Display holds
prevent idle blanking on the [supported Intel panel](../docs/HARDWARE.md#lid-screen-blanking-and-power-button).
Closing the lid still blanks the panel. Automatic suspend and away
mode are unsupported.
InitializeSListHead initializes aligned 8-byte I386 and 16-byte AMD64
headers. Push, pop and flush operate on the full header. Pop and flush
serialize removals within a process to protect the next pointer during
ownership transfer. Lists shared between processes are unsupported.
Drive-qualified executable and module names now use the same file namespace
and mount admission as ordinary file opens. A mounted D: through K: volume can
supply an AMD64 process image, its current directory, startup dependencies
and later executable or data-file DLL loads. The loader reports the actual
drive-qualified image/module path instead of exposing the internal mount
point as a C: path. On-demand read-only filesystem nodes receive their
ordinary cache admission and image lease before bytes are captured. The
existing ASCII module-name, path length and module count limits still apply.
Disk PE discovery supports up to 64 MiB of admitted foreign-file bytes.
Files exceeding the normal 1 MiB I/O scratch use a temporary contiguous
physical run, returned on success or failure; only selected raw metadata pages
remain retained. The C: DOSFS file-length bound still applies. Fragmented or
insufficient physical RAM can still refuse the temporary loan.

The common PE decoder recognizes I386 (PE32), AMD64 (PE32+) and ARM64
(PE32+), enforces the matching optional header, uses 4- or 8-byte import
thunks and IAT writes, and validates HIGHLOW x86 or DIR64 AMD64/ARM64 base
fixups. Complete buffers and compact streamed sources share the same
checked geometry and relocation policy. Other machine IDs and unsupported
relocation forms are rejected; ARM64EC/ARM64X and ARM64 unwind handling are
not implemented. Module catalogues forbid mixing machine types. The AMD64
executive rejects ARM64 executables, and I386 executables when no 32-bit
ntdll.dll is installed, before publishing processes or callable modules
(Win32 error 193). The decoder's ability to construct their image bytes does
not imply WoW64 or ARM64 user-mode execution. The AMD64 kernel's opt-in compat32 boot verifier now executes a
freestanding I386 PE at CPL3 in IA-32e compatibility mode, including a
relocated image. Explicit layout selection admits I386 image construction
through the common eager/streamed loader policy and retains its machine
identity. The shared address-space and reservation owners support
0x10000 through 0x7ffeffff for I386. The system-data page at 0x7ffe0000
is read-only and its entire 64 KiB allocation unit is unavailable for
application mappings. Ordinary 32-bit processes use the
same layout (see below). A shared pointer-width-aware parameter serializer and selected x86
PEB/TEB fields are available: four-byte normalized string
and environment pointers, initial stack and client IDs, version facts,
FS-relative self/PEB and LastError. The x86 parameter header is the pinned
Wine RTL_USER_PROCESS_PARAMETERS32 declaration, not a claim of full
NT 10.0.26100 private-layout parity. Distinct TEBs can share one PEB with
separate stack bounds and LastError; the diagnostic explicitly transitions
between them, not through a production scheduler.

### 32-bit processes

CreateProcessW admits an I386 executable as a 32-bit process in the low
aperture. I386 callers inherit the current directory and environment through
their 32-bit process parameters and receive 32-bit PROCESS_INFORMATION.
The executable keeps a usable preferred base, including
0x00400000 for fixed images. A relocatable executable whose preferred
range is unavailable falls back to 0x10000 if the image fits. An image with
IMAGE_FILE_RELOCS_STRIPPED requires its preferred base (error 487 on a
base conflict). The current I386 layout also applies to large-address-aware
images. DLLs keep a free preferred base
inside the aperture or are relocated upward from 0x50000000. Dependencies
follow the module search order above with \Windows\SysWOW64 as the system
directory; ntdll.dll and kernel32.dll are always loaded. The production image
installs the I386 build of the shared providers in SysWOW64. LoadLibrary and
SetDllDirectoryW work as for native processes; the search reads the current
directory and PATH from the process's own PEB32 parameters.

Module loading applies WoW64 file-system redirection. A 32-bit process's path
in \Windows\System32 names the file in \Windows\SysWOW64, and its SysWOW64
modules are reported under System32, as GetModuleFileName shows them in a
Windows 11 24H2 WoW64 process. A 32-bit executable stored in System32 therefore
binds the SysWOW64 providers. Only module loads, module-name queries and
GetModuleHandle path matching are redirected: file APIs, the System32
subdirectories that Windows exempts and Sysnative are not. A DLL loaded
through an explicit SysWOW64 path is also reported under System32, where
Windows keeps the path it loaded.

The initial thread starts at the 32-bit ntdll!DeadosProcessStart in
compatibility mode with ESP at the stack top minus 4. The PEB32, TEB32 and
four-byte parameters come from the shared serializer; TEB32 ClientId holds
the real process and thread IDs, and stack growth updates the TEB32
StackLimit. Selectors match the NT KGDT64 values in the SDK's ksamd64.inc:
CS 0x23, DS/ES/SS 0x2b and FS 0x53 (native CS 0x33). FS selects a per-CPU
descriptor whose base is rewritten to the running thread's TEB32 on each
return to 32-bit code, so threads sharing a processor each see their own
FS:[0x18].

System services enter through INT 0x2E (a DPL3 gate; the legacy PIC moved to
vectors 0x30..0x3f). EAX holds the native service number. The caller stores
the four register arguments as 64-bit values at [ESP+8..ESP+40) and later
arguments at [ESP+40+8n], exactly as an x64 caller's home and stack slots,
and passes native x64 structure layouts. Handles and NTSTATUS arguments are
sign-extended. This conversion belongs to the 32-bit ntdll, as wow64.dll's
does on Windows; the kernel performs none. EDX:EAX carries 64-bit results.
SYSCALL from 32-bit code reports STATUS_ILLEGAL_INSTRUCTION on Intel
(#UD) and AMD (CSTAR) processors. Unhandled processor faults end the process
with the same NT status as a native process.

Delay imports are resolved by the image, as for native processes. For static
TLS the kernel reserves each thread's blocks and points TEB32
ThreadLocalStoragePointer (0x2c) at the vector. The shared loader copies
templates at startup and thread creation and runs the callbacks. The kernel
installs late arrivals across live threads under the loader transaction.
The minimal test providers omit these services.

The I386 build exposes a subset of the native provider surface. The owned
MSVCRT, UCRT, and Visual C++ runtimes are unavailable for I386. WoW64
process-information translation remains outside this profile.
user/tests/modules/compat32_ntdll.rs and compat32_kernel32.rs are minimal
test-only providers for user/tests/compat32_process_services.rs.



KERNEL32 CreateThread, ExitThread, GetExitCodeThread and GetCurrentThread
provide initial local worker-thread support. Threads share their process image,
heap, handle table and PEB but have separately committed stacks, TEBs, IDs,
LastError, general-register and FPU/SIMD state. Returning from a worker routine
ends only that thread; a retained thread handle signals at exit. Closing it
while running does not terminate the thread. Exiting the last thread retires
the process. ExitProcess and TerminateProcess retire all its threads.
One GUI queue owns desktop input per process. The first thread to
create a window, retrieve or post messages binds that queue. Other threads
can own message-only roots and hidden, unowned top-level windows with
separate posted-message queues. Workers can acquire and release DCs
for their own hidden windows. Each
thread retires its own windows on normal exit. Concurrent visible window
trees, custom thread security attributes and fully synchronized CRT
state remain unsupported.
DllMain thread notifications and loader serialization follow the module
loading contract. Initial stack commitments or reservation sizes are supported
within the bounded stack and mapping capacities (24 live processes, 512
total live threads, including one process and thread for the compositor).
Worker code should use the implemented native/Win32
memory, file and process/thread contracts; this is not a general thread-safe
Win32 provider profile.

## Thread synchronization

The calling processor performs most waits and signals itself while it holds
the shared kernel state; see [initial multi-processor
support](#initial-multi-processor-support). User slices on other processors
continue. Slices using an address space are parked before its mappings
change. Events (manual and auto reset), recursive
owner-tracked mutexes and counting semaphores have real
signal/acquisition state. Create/Open named objects use the case-sensitive
desktop namespace (Local and unprefixed aliases, separate Global names).
Name collisions between object kinds report ERROR_INVALID_HANDLE. Handles
and pending waits independently retain objects. Closing the last reference
removes the object and its name. Mutex owner death sets abandoned state and
the next acquirer receives WAIT_ABANDONED.

WaitForSingleObject, WaitForMultipleObjects and their Ex variants support
process/thread objects and the implemented dispatcher types. Wait-any selects
the lowest ready index, wait-all first checks every distinct object then commits acquisition
atomically, and zero/finite/infinite waits use the scheduler. A wait owns
counted references until completion, timeout or thread retirement. The
process handle table admits 5,120 handles and the session dispatcher store
admits 6,144 objects. The session can retain 256 open file descriptions.
The desktop session supports 512 live threads and 640 thread objects,
including objects retained by handles after thread exit. Each job still admits
at most eight members, matching the capacity of its process ID snapshot.
Same-process QueueUserAPC checks the thread handle's THREAD_SET_CONTEXT access
and queues up to 16 callbacks per thread. An alertable Ex wait delivers queued
callbacks FIFO in the target thread and returns WAIT_IO_COMPLETION before
consuming a signaled object. New workers deliver pre-start callbacks after
loader initialization. Exiting threads discard their queue. Cross-process
APCs and absolute NT wait times remain outside this profile.
Synchronization objects accept non-inheritable attributes with no descriptor
or the same absolute and self-relative policies as shared sections.
Explicit ordinary DACLs up to 512 bytes are captured at creation. Objects
without one get the same default DACL and label as shared sections. Later
opens and creates by name check the retained integrity threshold and ACL.
An empty ACL grants no event modification or wait access. Handle inheritance
and owner overrides remain unsupported.

Waitable timers share the dispatcher store and named-object namespace. They
support manual and synchronization reset, relative or absolute UTC due times,
periodic signaling, cancellation, and SYNCHRONIZE handles opened by name.
Cancellation preserves an already signaled timer. An absolute due time is
converted to the scheduler clock when armed. CreateWaitableTimerExA uses
the ASCII object name path. SetWaitableTimerEx schedules the requested
due time without coalescing. High-resolution requests, timer callbacks
and wake contexts remain unsupported.

GlobalAddAtomW, GlobalFindAtomW and GlobalDeleteAtom share a desktop-session
table across processes. Integer atoms consume no slots. String atoms retain
references beyond process exit until explicit deletion and compare with
single-code-unit case folding. The session admits 256 live string atoms of
up to 255 UTF-16 code units each.

WaitOnAddress and WakeByAddressSingle/All expose process-scoped address
waits through the synchronization API-set. Comparison and registration
happen under the stopped user-root boundary, so a racing wake cannot be
lost between them. Critical sections and SRW locks use their real public
x64 layouts, atomic user-mode fast paths and these scheduler waits under
contention. SRW release wakes contenders when the lock becomes available.
Uncontended SRW release needs no scheduler call. These locks require
valid lifetimes and do not implement Windows
private lock encodings, debug allocation or performance spin-count hints.

Condition variables use address waits with a generation counter and
reacquire the caller's SRW lock or critical section after a wake or timeout. InitOnce supports
synchronous callbacks. Native SRW, condition variable and run-once entry
points share this state. RtlSleepConditionVariableSRW converts finite NT
intervals to milliseconds rounded up. Intervals that cannot be represented
below INFINITE are unsupported. Interlocked lists support push and flush. Thread pool
work, waits and timers accept the default callback environment. Each object
uses one worker, with a second worker for work submissions when capacity
permits. Workers hold references through callback return, including deferred
DLL release. Closing a public handle does not wait for executing callbacks.
TrySubmitThreadpoolCallback and QueueUserWorkItem schedule one invocation
per worker. QueueUserWorkItem accepts default and long-running work.
GetSystemCpuSetInformation describes the single homogeneous group using
boot-stable IDs. Ideal-processor hints and full working set enumeration
are unsupported.
CallbackMayRunLong reports whether another worker on that object is
available. Custom pools and memory pressure notifications are unsupported.

FLS provides 127 indexes. A process can hold FLS data for up to 1024
threads and suspended fibers at once. Thread conversion preserves FLS
values. Cooperative switches save the nonvolatile registers,
floating-point state, exception chain and TIB stack bounds. FlsFree, fiber
deletion and normal thread exit call cleanup callbacks outside the table
lock. CreateFiber and ConvertThreadToFiber use the zero-flag Ex paths.
Created fibers use fully committed stacks with a default 1 MiB
reservation and no guard growth. Deleting a suspended fiber releases its
stack. A stack still active at thread exit remains mapped until process
exit.
EncodePointer and DecodePointer share a process-local key.
Without hardware random support the fallback only provides obfuscation.

I386 workers enter with a caller-width stack frame and independent TEB32,
and share the process PEB32. Dynamic TLS allocates up to 1088 process indexes
with independent per-thread values, clearing live slots on free and on
new-thread creation. The first 64 values use the TEB's TlsSlots array at
0x1480 on AMD64 and 0xe10 on i386. The two-page AMD64 TEB is separate from
process parameters and static TLS. The remaining 1024 values have private
per-thread storage without a user-visible expansion array. TlsGetValue
sets last error to zero on success. PE static TLS follows the module loading
contract above. GetThreadErrorMode and SetThreadErrorMode own
independent per-thread state (initial zero, valid mask 0x8003), while the
process error mode remains a separate contract. CreateThread supports
CREATE_SUSPENDED; SuspendThread/ResumeThread manipulate counted suspension
without discarding a pending wait. Single-group processor affinity is
enforced by the scheduler.

GetPriorityClass and SetPriorityClass support idle, below normal, normal,
above normal and high. CreateProcessW accepts class flags and otherwise
inherits idle or below normal, defaulting to normal for other parents.
Toolhelp process snapshots report the process base. GetThreadPriority and
SetThreadPriority use relative levels. Changing the class recalculates
each live thread's scheduling level, including suspended and waiting
threads, without changing its relative priority. At dispatch, priority
takes precedence over placement preferences. A thread below priority 16
that remains ready for more than four times the current ready-thread count
in queue insertions gets one dispatch at rank 15, oldest first. Blocked,
suspended and unused slots do not increase that count. This DeadOS fairness
policy leaves reported priorities unchanged. The current token profile lacks
SeIncreaseBasePriorityPrivilege, so real-time requests resolve to high as
observed on Windows build 26100. Privileged real-time scheduling, dynamic
boosts and background mode remain unsupported.

The selected PC profile interprets CMOS as UTC and has a UTC local time zone,
without daylight-saving transitions. `GetTimeZoneInformation` and
`GetDynamicTimeZoneInformation` return `TIME_ZONE_ID_UNKNOWN`, zero biases
and transition dates, and “Coordinated Universal Time” for both display
names. The dynamic record reports the key `UTC` and a clear
`DynamicDaylightTimeDisabled` flag. A calibrated TSC advances wall time after
the boot sample and supplies the performance counter/frequency and uptime.
GetSystemTimePreciseAsFileTime reads the same counter-based UTC clock.
Absolute accuracy is limited by the boot sample and counter calibration.
Gregorian conversions validate dates, apply century leap rules and compute
weekdays; FILETIME fractions are truncated to SYSTEMTIME milliseconds. Time-zone
configuration is fixed. Explicit zone conversions accept fixed offsets
and absolute or recurring transition rules. SetLocalTime rejects invalid
dates and the desktop token lacks the privilege to change the clock. Selected API-set DLL
names forward to these real implementations; this is not a general API-set
schema implementation.

GetCommandLineA caches an ANSI conversion for the process lifetime.
FormatMessageA/W accept a bounded English system message catalogue or a
direct string, string inserts, escapes and local allocation. Module message
tables, numeric formats and arbitrary wrapping widths remain unsupported.
Named comparison, locale information and casing accept English, invariant
and default locale names. Casing handles one UTF-16 code unit at a time.

GetDateFormatW/GetTimeFormatW implement English Gregorian picture tokens,
quoting, date names, 12/24-hour clocks, required-length queries and bounded
output. The installed formatting locales are en-US, the current user/system
defaults (en-US), and invariant. Other locales, alternate calendars, layout
marks, pre-1601 dates and time-field suppression options report unsupported
operation. Invalid parameters, flags and short output buffers report their
corresponding errors. Locale data and preferences are versioned OS policy;
this profile does not install every Windows locale or user override.

`CompareStringA/W` and `lstrcmpA/W` and `lstrcmpiA/W` use the installed en-US
and invariant collation profile. ANSI input uses Windows-1252, the code page
reported by `GetACP`. The comparison supports ASCII, selected Latin letters
and symbols, single supported combining accents after a base letter, and
fullwidth ASCII letters and digits. It implements word and string sorting with the
supported case, accent, symbol and width options. Unsupported text or numeric
sorting through `CompareStringW` reports `ERROR_NOT_SUPPORTED`. The positive
counts in `CompareString` include any embedded NULs in the input range.
`GetLocaleInfoA/W` expose selected identity, code page, number, currency,
Gregorian date and time fields, including size queries and numeric output
for supported fields. User and system defaults resolve to en-US.

`MultiByteToWideChar` and `WideCharToMultiByte` convert Windows-1252
(`CP_ACP`, `CP_THREAD_ACP`), OEM 437 (`CP_OEMCP`) and UTF-8. Other code pages,
including `CP_MACCP`, `CP_SYMBOL` and UTF-7, fail with
`ERROR_INVALID_PARAMETER`, as a code page that is not installed does on
Windows. Byte, best-fit and `MB_USEGLYPHCHARS` mappings, `MB_COMPOSITE`
decompositions and the `WC_COMPOSITECHECK` compositions follow Windows 11
24H2 for these pages. Composite checking treats units that have
`C3_NONSPACING` without `C3_ALPHA` as marks. Only the first mark after a base
can compose, and a composed result does not compose again; `WC_DISCARDNS`,
`WC_DEFAULTCHAR` or separate conversion handles the rest of the cluster.
UTF-8 decoding replaces ill-formed input with U+FFFD using the Windows
grouping, and lone surrogates encode as U+FFFD. The `*_ERR_INVALID_CHARS`
flags finish the conversion and then fail with
`ERROR_NO_UNICODE_TRANSLATION`. Each page accepts its Windows flag set;
other flags fail with `ERROR_INVALID_FLAGS` after the parameter checks. A
negative source length includes the terminating NUL. A short buffer receives
the units that fit, whole sequences for UTF-8 output, and the call fails with
`ERROR_INSUFFICIENT_BUFFER`. Overlapping buffers convert as a forward stream;
identical source and destination pointers fail with
`ERROR_INVALID_PARAMETER`. Single-byte pages use the first byte of
`lpDefaultChar`, or `?`, and store `*lpUsedDefaultChar` even when the buffer
is short; a best-fit mapping does not count as a default. UTF-8 ignores
`lpDefaultChar` and stores the flag only when the conversion finishes. A
successful call leaves the last error unchanged, including a `WC_DISCARDNS`
result of zero. The provider's other ANSI entry points still convert through
code page 1252 without best-fit mapping.

`GetStringTypeW`, `GetStringTypeExW`, `GetStringTypeA` and
`GetStringTypeExA` return the Windows 11 24H2 `CT_CTYPE1`, `CT_CTYPE2` and
`CT_CTYPE3` classes of each UTF-16 code unit. A surrogate pair receives the
classes of its two units; supplementary characters have no classes of their
own. A zero count, a null pointer or identical source and output pointers fail
with `ERROR_INVALID_PARAMETER`, as does a locale that `GetLocaleInfoA/W` do not
resolve; other information types then fail with `ERROR_INVALID_FLAGS`. Windows
accepts its other installed locales too. A negative count includes the
terminating NUL, and a positive count includes embedded NULs. The ANSI forms
decode each byte through code page 1252, the ANSI code page of every supported
locale, and return one value per byte. Overlapping buffers classify as a
forward stream in the Unicode forms; the ANSI forms classify a copy of the
input. A successful call leaves the last error unchanged.

The mounted system namespace has a shared 8192-node budget. Writable data buffers,
handles, loaded-image tables and individual object pools retain separate bounds.
The writable [DOSFS data volume](../boot/storage.md) has 16 records by
default. For a new image, `scripts/storage_image.py` also accepts
`--files 30`, `--files 320` or `--files 640`. The desktop installer uses
the largest of these three that fits the disk. Each file or directory
consumes one record. The file size limit is 8 MiB with 640 records and
1 MiB in the other layouts.

## Shared OS data

Every process has the same OS-owned page at the public AMD64 shared-data address
`0x7ffe0000`. Its user mapping is read-only and nonexecutable. The physical
memory owner counts each process view separately; retiring one address space
cannot free the backing used by another. Ordinary VM release cannot remove it.
Only this page is made user-accessible in its supervisor identity-map region.
Native kernel work uses the permanent kernel page tables for physical writes.

The selected WDK layout exposes the actual boot version, system root, machine
profile, QPC frequency, system/interrupt time and tick values. The expiration
date is zero because DeadOS has no evaluation timeout. Clock fields update on
kernel and scheduler activity including the BSP's user-mode timer interrupt,
so a busy user loop no longer prevents time advancement.
Unimplemented extended shared-data facilities remain outside this profile.

ShellExecuteW uses the same process launch and association support as
ShellExecuteExW. SHCreateAssociationRegistration supplies a read-only
IApplicationAssociationRegistration. QueryCurrentDefault reads machine
and effective extension ProgIDs or legacy protocol command templates
from the machine classes, up to 2047 UTF-16 units. There are no per-user
overrides. Missing associations return HRESULT_FROM_WIN32(ERROR_NO_ASSOCIATION).
MIME, Start menu and default-changing methods are unsupported.
DragQueryPoint, DragQueryFileW and DragFinish read and
release an existing HDROP with UTF-16 or Windows-1252 paths. Producing
drag gestures is outside this profile. SHGetFolderPathA/W and
SHGetSpecialFolderPathW support Windows, System, local and roaming
AppData, profile, Desktop directory and Documents on the single local
profile. SHGetKnownFolderPath covers the same physical folders plus
Downloads and ProgramData. It accepts the create, default-path and
skip-verification flags. KF_FLAG_NO_ALIAS and KF_FLAG_SIMPLE_IDLIST
are accepted for these filesystem paths.
Each returned path belongs to the caller and requires CoTaskMemFree.
Folder creation covers the last path component. Alternate tokens and
redirected profile folders are unsupported.

USERENV reports a local profile with GetProfileType. No Group Policy
service runs on this installation. Registration with a non-null event and
entry into a policy section fail with ERROR_SERVICE_DOES_NOT_EXIST.
Unregistering or leaving an unknown policy section fails with
ERROR_INVALID_HANDLE. The caller retains ownership of its event.

The Shell desktop folder exposes IUnknown and the IShellFolder methods
for parsing, comparing and querying local filesystem items. Other
interface methods return E_NOTIMPL. PIDLs use private, self-contained
SHITEMID data for absolute drive paths shorter than MAX_PATH.
SHGetPathFromIDListA/W recover the local path. Lists returned by this
provider can be freed with ILFree or the IMalloc interface returned by
SHGetMalloc. Shell and COM task allocations share the process heap.
The virtual namespace and shell extensions are absent.
The classic folder picker supports local directories, root restriction,
an address field, list navigation and Unicode selection messages.
SHOpenFolderAndSelectItems queues one absolute item (zero child count)
for selection in the shell browser. SHChangeNotify coalesces filesystem
refreshes for that browser. There is no general subscription service.

SHFileOperationW supports one fully qualified source and a single
destination for silent, unconfirmed file copy, move or rename. Deletion
supports a file or empty directory. Wildcards, recursive copies, undo,
replacement and confirmation UI are unsupported. SHAppBarMessage reads
the current bottom taskbar's position and state. Shell_NotifyIconW
supports up to eight window-and-ID entries with 16-pixel icons, legacy
mouse callbacks, modification and removal. GUIDs, tooltips, balloons
and newer notification versions are unsupported. The private
SHDesktopService interface connects the registered taskbar to copied
icon data, click delivery and folder selection requests. Its HOST_SHUTDOWN
operation powers off or restarts for any caller that holds
SeShutdownPrivilege. If changes to mapped files cannot be saved, it asks
before losing them, with Cancel as the default. NtShutdownSystem has no
private action value for this.

DeadOS Shell32 owns the displayed OS version, branding and shared dialog
presentation.

This foundation does not implement every Windows API. Unsupported imports fail
resolution; unsupported admitted options must report failure rather than fake
success. Expand the DLL implementation behind the existing ABI as support grows.

USER monitor selection covers the single primary DISPLAY1 framebuffer and
its work area above the selected taskbar. GetMonitorInfoA/W accepts the
40-byte base record or the corresponding 72/104-byte extended record.
Mapping uses screen-space client origins and left-to-right coordinates.
ChildWindowFromPointEx tests immediate children in stacking order, with
optional hidden, disabled and transparent exclusions. WindowFromPoint
descends into visible enabled children. Application-defined hit-test
overrides, static-text pass-through and a separate desktop HWND are outside
this profile. GA_PARENT on a top-level window returns NULL. EnumChildWindows
captures a subtree before callbacks and skips handles destroyed before use.

An HWND_MESSAGE parent creates a message-only window. Its descendants
remain hidden and out of EnumWindows. They can receive direct and queued
messages on their owning thread. Borderless popups may have empty
geometry without allocating pixels. Searching the message-only tree by
class or title and a separate message-only parent HWND are unsupported.

RegisterClassW shares Unicode registration with RegisterClassExW.
RegisterClassA and RegisterClassExA retain the ANSI class identity for
local IsWindowUnicode queries and WM_SETTEXT and WM_GETTEXT callbacks.
The window text store remains UTF-16.
UnregisterClassW/A rejects removal while a class owns live windows.
Class procedure and module queries through GetClassLongPtrW preserve
the full pointer width. Class
names, window extra bytes and dialog-item messages are local to the GUI
process. GetWindowLongW and SetWindowLongA/W use four-byte extra slots on
both architectures. Style changes and ANSI subclassing remain unsupported.
ANSI text uses Windows-1252. Character navigation skips supported nonspacing
marks in UTF-16. Case mapping is limited to one unit per input unit.
SendMessageA translates WM_SETTEXT, WM_GETTEXT, character input and common
control string inputs. ANSI creation structures and list/combo text output
are unsupported. CheckDlgButton supports unchecked and checked states.
CheckRadioButton uses the inclusive child ID range. Auto radio buttons
use WS_GROUP boundaries. New child windows start below existing siblings.
Dialog templates may name a locally registered class with DLGWINDOWEXTRA
storage that delegates dialog processing to DefDlgProcA.
GetDlgItemInt uses a 512-unit buffer. On the observed Windows 26100 profile,
a numeric prefix followed by other text returns the prefix with the
translation flag clear.

RegisterWindowMessageA/W and RegisterClipboardFormatW share up to 256
session name registrations, separate from the reference-counted global
atom table. The GUI thread can open the shared clipboard for CF_UNICODETEXT
and Windows-1252 CF_TEXT. The session captures up to 32767 UTF-16 units.
The caller relinquishes the movable memory handle on successful publication.
GetClipboardSequenceNumber tracks clearing and replacing session text.
IsClipboardFormatAvailable reports both text formats for published text.
Replacement, emptying and close release local clipboard handles. Custom
formats, delayed rendering and owner notifications remain unsupported.

GetMessagePos and GetMessageTime report the packed position and timestamp
of the last retrieved message on the process GUI queue. The keyboard and
mouse drivers supply no extra message data. GetCaretBlinkTime and
GetDoubleClickTime expose the 500 ms intervals used by EDIT and the
session input dispatcher.

GetClassInfoW and GetClassInfoExW query the process class table by atom
or name. Class extra storage remains unsupported. GetClassLongW exposes
class metadata and GetClassWord returns GCW_ATOM. SetClassLongW can
toggle CS_DBLCLKS for current and future windows. SetClassLongPtrA/W
share pointer-sized cursor, brush and icon replacement. InSendMessage
and InSendMessageEx report no blocked sender for same-queue dispatch.
IsGUIThread identifies the existing GUI thread. Conversion to another
GUI thread is unavailable. GetGUIThreadInfo reports the calling GUI
thread's active, focus, capture and caret windows and the caret's
client rectangle. A zero thread ID requires the caller to own the
foreground window. Cross-thread queries and menu and move/size loop
state are unsupported.

Overlapped windows acquire WS_CAPTION even with a zero initial style.
A borderless child can start at zero size and acquire pixels on resize.
Captioned overlapped windows receive WM_GETMINMAXINFO before WM_NCCREATE.
The classic desktop uses a default minimum tracking size of 120 by 80.
Applications may change the tracking limits within the supported surface
dimensions. The same default limits apply during nonclient resizing.

GetWindowPlacement reads the normal bounds, including the saved restore
rectangle for a maximized window. The desktop has a fixed work-area
origin and no custom minimized or maximized point overrides. A desktop
parent supplied to CreateWindowExW on a top-level window is preserved
in CREATESTRUCT and creates no owner link. GA_PARENT returns the desktop
for ordinary top-level windows. There is no public message-only root HWND.

SetWindowPos accepts HWND_TOP to raise a child. With SWP_NOZORDER,
child layout can send WM_CHILDACTIVATE. An enabled hidden top-level
window can be positioned on a queue with no other active window.
Activation and focus before showing it are local to the creating queue
and do not transfer the desktop foreground. Deferred top-level moves
still require SWP_NOACTIVATE.

With size and position preserved, a single request can activate an
ordinary visible top-level window at HWND_TOP, show a top-level window
at HWND_TOP without activation, or hide a window without activation or
Z-order changes. Repeating the same show at the top of its Z-order band
does not send another WM_WINDOWPOSCHANGED. Other moves require
SWP_NOACTIVATE and either SWP_NOZORDER or HWND_NOTOPMOST for an ordinary
non-topmost window. SWP_NOMOVE, SWP_NOSIZE,
SWP_NOREDRAW, SWP_NOSENDCHANGING, SWP_NOOWNERZORDER, SWP_NOCOPYBITS and
SWP_FRAMECHANGED are supported. A top-level window without a menu or
client edge can remove its caption through GWL_STYLE and a frame refresh,
or request the whole window as its client in WM_NCCALCSIZE. General style
changes, arbitrary insets and WVR_VALIDRECTS are unsupported.

ToUnicodeEx translates stateless US keyboard input. Stateful Alt+numpad,
VK_PACKET and other layouts remain unsupported. SetKeyboardState updates
the down and toggle bits of the primary GUI queue without changing
physical asynchronous key state.

The GUI process can hold 16 deferred
batches, each with up to 64 distinct sibling windows. EndDeferWindowPos
detaches the batch before notifying applications. USER validates every
placement and checks available surface space before publishing the group.
A repeated geometry-only request with no effective change does not issue
WM_WINDOWPOSCHANGED, WM_MOVE or WM_SIZE.
A failed DeferWindowPos discards its batch. Callback side effects are
outside the placement transaction.

For ordinary top-level windows owned by the caller's GUI thread, ShowWindow
sends WM_WINDOWPOSCHANGED synchronously after a visibility transition
with SW_HIDE, SW_SHOWNORMAL, SW_SHOWNOACTIVATE, SW_SHOW or SW_SHOWNA.
The callback receives the current bounds and the show or hide flag.
SW_SHOWNOACTIVATE restores a minimized or maximized window. SW_SHOWNA keeps
that state. Neither changes the foreground window.
Maximizing and restoring a local captioned top-level window also sends
WM_WINDOWPOSCHANGED with its new bounds. DefWindowProc generates
WM_SIZE with the current size state and WM_MOVE synchronously.
Top-level popups receive initial WM_SIZE and WM_MOVE after WM_CREATE.
Ordinary overlapped windows defer the pair until first shown unless
a size change has already supplied the dimensions. Hiding and showing
the same window does not repeat the initial pair.
The full Windows notification sequence and Z-order hints remain incomplete.

LISTBOX accepts LBS_NODATA with LBS_OWNERDRAWFIXED and without LBS_SORT
or LBS_HASSTRINGS. LB_SETCOUNT changes the virtual row count.
The parent measures and draws rows. WM_SETREDRAW controls redraw.
Individual virtual item insertion, deletion and storage are unsupported.

Window properties use a session pool of 256 associations for process-owned
windows. Each named association retains its global atom. Removal and
window teardown release the name and leave the data handle to the caller.
SendNotifyMessageW, SendMessageCallbackW and SendMessageTimeoutW dispatch
directly on the calling GUI thread. Cross-thread sends and broadcasts
are unsupported. The timeout does not interrupt a same-thread procedure.

GetPixel and SetPixel cover the current window DC bounds. GetNearestColor
accepts RGB triples on the true-color target. DrawIconEx supports normal
drawing of provider-owned 16-by-16 icons with no animation or background
brush. DrawFocusRect uses the same XOR border as the controls. DrawTextA
and GetTextExtentPoint32A convert up to 512 Windows-1252 bytes and use
the same layout and font measurements as the Unicode paths. DrawText
supports single-line labels, explicit line breaks and basic word wrapping
at spaces. Static text controls with SS_LEFT, SS_CENTER or SS_RIGHT
wrap ordinary text within their client bounds. SS_LEFTNOWORDWRAP
honors explicit line breaks without word wrapping. Expanding embedded
tabs remains unsupported.

GDI regions support signed 27-bit rectangle coordinates, offsets, the
five CombineRgn modes and solid brush fills. SetRectRgn replaces the
previous geometry. EqualRgn compares normalized bands, GetRgnBox reports
their bounding rectangle and GetRegionData writes a 32-byte header and
the ordered rectangles. DeleteObject retires handles immediately.
CreatePolyPolygonRgn uses
alternate or winding fill with up to 128 polygons, 1024 vertices and
8192 scan lines. The process GUI queue holds up to 128 regions with
a 1024-rectangle working limit per region. SetWindowRgn accepts empty
or rectangular regions, consumes the caller's region on success and clips
both the window and its descendants during composition and hit testing.
GetWindowRgn writes an independent copy. NULL clears the window region.
CreateBrushIndirect and GetObjectW cover solid LOGBRUSH records only.

Resource dialogs share an eight-entry table for modal and modeless
windows. DestroyWindow releases a modeless slot and its font. Tab traversal
uses direct controls. MapDialogRect uses the dialog's retained base units.
DWLP_DLGPROC is at offset 4 on I386 and 8 on AMD64. FindWindowExW follows
sibling order. Class matching is process-local and foreign title matching
is limited to stored captions. CallWindowProcA converts supported messages
for registered Unicode procedures. Standalone ANSI callbacks receive the
original arguments. SystemParametersInfoW supports SPI_GETWORKAREA.
MessageBoxA/W supports MB_TOPMOST via the dialog's WS_EX_TOPMOST style.
MessageBoxIndirectW accepts strings and resource IDs within MessageBoxW's
profile. Custom icons, callbacks and language selection remain limited.

LoadAcceleratorsA/W retains up to 32 distinct PE tables of up to 64 KiB
each for the process lifetime. CreateAcceleratorTableA owns a separate
copy in one of 32 dynamic slots. CopyAcceleratorTableA accepts both kinds
of tables. DestroyAcceleratorTable releases dynamic tables only.
TranslateAcceleratorA/W sends WM_COMMAND for matching keys.
System menu accelerators are outside this profile.
wsprintfA/W use the C variadic convention and Windows-1252 for narrow
text. The formatter caps output at 1024 units plus the terminator. Callers
must supply enough space. Overlong cross-encoding fields can differ from
Windows. Floating point formatting is unsupported.

The current menus support text, separators, checks, disabled/default items and
popup tracking and single-row captioned window menu bars (SetMenu/GetMenu,
DrawMenuBar and dialog MENU resources), with mouse and keyboard navigation.
InsertMenuA/W and ModifyMenuW share item storage with AppendMenuW.
InsertMenuItemW, SetMenuItemInfoW and GetMenuItemInfoW accept the current
and pre-bitmap MENUITEMINFOW layouts. Supported fields include IDs, text,
separator and popup owner-draw types, checked/disabled/default states,
submenus and pointer-sized application data. GetMenuStringW supports
length queries and bounded copies. Replacing a submenu destroys the
previous tree. RemoveMenu detaches it. A ModifyMenuW label change without
MF_POPUP keeps the existing submenu, as observed on Windows 26100.
GetMenuItemRect uses screen coordinates for a single-row bar or a visible
tracked popup row. LoadMenuA accepts numeric and Windows-1252 resource names.

Class menu resources, bitmap items, owner-drawn menu bars, wrapping menu bars
and right-to-left layout remain unsupported. Popup owner-drawn items use
MEASUREITEMSTRUCT/DRAWITEMSTRUCT callbacks and WM_MENUCHAR, with bounds and
opaque application item data retained by the menu owner. RegisterClassExW with a class menu
fails with error 50. Menu
objects are bounded to 64 per process; template parsing permits 256 items and
32 nested levels. The current classic theme follows ReactOS settings with DeadOS branding.
It is not a claim of pixel parity with every Windows theme.

USER32 exposes a single US keyboard layout (00000409) for the current
thread. MapVirtualKeyA/W and MapVirtualKeyExA/W cover set-1 scan codes,
extended keys and unshifted characters. VkKeyScanExA maps US characters to
virtual keys with Shift and Ctrl, excluding numeric keypad alternatives.
ImmGetIMEFileNameW returns
an empty name for this non-IME layout when given space for a terminator.
ImmGetDescriptionW returns zero without changing the output buffer.
No composition font or IME capability flags are available.
Layout selection, other layouts and input method editors are unsupported.

GetLastInputInfo returns the low 32 bits of the most recent session
input time. Desktop timer ticks do not refresh it. GetQueueStatus
tracks new and present category bits on the process GUI queue.
Only the requested bits become observed on a status query.

GetMessageW and PeekMessageW support window, thread-only and numeric
filters on the calling thread's queue. When keyboard input is first
in the matching queue, a matching posted message takes precedence.
This lets a translated character precede a pending key release.
Other input, paint and timer categories retain their existing ordering.
PeekMessageW can inspect a message without advancing delivered keyboard
state. PostThreadMessageW targets the calling thread.
MsgWaitForMultipleObjectsEx admits up to 63 dispatcher objects plus the queue and supports alertable and wait-all
modes. Queue masks cover posted messages, keyboard, mouse, paint, timers
and hotkeys. Worker queues support posted messages and timers. SetTimer
accepts a TIMERPROC; retrieval puts it in WM_TIMER's lParam and
DispatchMessageW calls it instead of the window procedure, but only when a
timer of the process registered that callback. A timer without a window
belongs to the calling thread's queue. A matching ID of that thread's
timers is replaced; otherwise the timer gets a new ID counting down from
0x7fff. Synchronous
foreign sends are unsupported. Hooks are limited to 32 GUI-thread WH_GETMESSAGE and
WH_MSGFILTER callbacks. ShowWindowAsync queues local show requests.
SetActiveWindow and BringWindowToTop use the foreground activation rules.
A new foreground owner queues WM_ACTIVATEAPP for both applications'
top-level windows on their primary queues. The other thread ID comes
from the window creator. Child and message-only windows are excluded.
GetWindowDC and GetDCEx support owned windows and the DCX_WINDOW and
DCX_CACHE flags. External clipping regions are unsupported.

GetMessageW converts the internal message to the caller's MSG layout
(28 bytes on I386, 48 on AMD64). TranslateMessage translates ordinary
and system key-down messages using the US layout and the current queue
keyboard state, including for a saved MSG. Key releases and keys without
a character return nonzero without posting a character. Independent
layouts, dead keys and Alt+numpad composition are unsupported.

GetKeyboardState returns the 256-byte snapshot associated with the last
retrieved input for the process GUI queue. GetKeyState uses the same
snapshot. GetAsyncKeyState reads the physical state and consumes the
session's recent-press bit for that key. The input profile tracks left
and right modifiers, three mouse buttons and the Caps Lock toggle.
Other lock toggles and independent keyboard input queues are unsupported.

Consecutive unread physical WM_MOUSEMOVE messages for the same target
and input state can collapse to the latest position. Peeked messages and
intervening input or posted messages end the sequence.

SystemParametersInfoA/W exposes fixed read-only mouse settings. SPI_GETMOUSE
returns thresholds 6 and 10 and acceleration level 1, SPI_GETMOUSESPEED
returns 10 and SPI_GETWHEELSCROLLLINES returns 3. See the
[USB input profile](../docs/HARDWARE.md) for the motion rules.
GetSystemMetrics and GetSystemMetricsForDpi report live mouse and vertical
wheel availability through SM_MOUSEPRESENT and SM_MOUSEWHEELPRESENT.
The virtual screen metrics describe the single display. It starts at the
origin, SM_CMONITORS returns 1 and SM_SAMEDISPLAYFORMAT is nonzero.

For a supported PS/2 or USB wheel, WM_MOUSEWHEEL goes to the focused window with
screen coordinates, button and modifier flags, and a signed delta of 120
per detent. DefWindowProc forwards unhandled wheel messages to a child
window's parent. Multiline edit, list box, list view and tree view controls
use three rows per full detent. Inactive-window scrolling, fractional
detents and configurable wheel settings are outside this profile.

Window timers work while hidden
or disabled, have independent IDs and reset when replaced; timer callbacks and
thread timers remain unsupported. PostMessageW currently supports the current
process's window/thread queue and a foreground-authorized pointer-free WM_CLOSE
request to a foreign top-level window. General cross-process routing and
broadcast remain unsupported. English is the current resource-language fallback.
About and Run still lack non-null caller HICON support.

LoadCursorW and LoadImageW support shared system arrow, cross, I-beam
and sizing cursors. CreateIconIndirect takes a 16x16 32-bit color bitmap
and a monochrome mask. Icons support opaque or transparent pixels and
private cursors support black, white and transparent pixels. LoadIconW
and LoadImageW share the small application icon and support 16x16
4-, 8- and 32-bit DIB entries in executable icon groups. GetIconInfo
returns separate caller-owned mask and color bitmaps for these icons.
Disk files, resizing and application cursor resources remain unsupported.
The GUI thread has a cursor visibility counter and a selected client
cursor. TrackMouseEvent
covers client hover and leave, query and cancellation. FlashWindowEx
supports caption flashing and stopping. Taskbar flashing is unsupported.

## Classic desktop and initial Task Manager profile

LoadImageW accepts original-size module bitmap resources with zero flags.
The decoder supports a 40-byte BITMAPINFOHEADER with 8-, 24- or 32-bit
BI_RGB or bottom-up BI_RLE8. It returns a caller-owned display bitmap.
File loading, scaling and LR_CREATEDIBSECTION for bitmaps are unsupported.

The runtime supports 64 memory DCs and 192 bitmap slots per process,
including each DC's initial monochrome bitmap. Contending threads retry
bitmap table access for up to one second. Reentry and sustained contention
return ERROR_BUSY. A bitmap can be selected
into one DC at a time. Deleting the DC releases its stock bitmap and
leaves caller-owned bitmaps intact. BI_RGB sections support
1, 8, 24 and 32 bits per pixel, either row orientation, a maximum side of
8192 and up to 16,777,216 pixels. GetDIBits and SetDIBits require matching
dimensions and depth. CreateDIBSection accepts anonymous pixel storage or
a writable shared mapping with a DWORD-aligned offset. It also accepts
32-bit BI_BITFIELDS with 40-, 108- or 124-byte headers and RGB masks
0x00ff0000, 0x0000ff00 and 0x000000ff. V4 and V5 accept alpha masks of
zero or 0xff000000. The high byte survives direct pixel access. The bitmap owns
a separate view through deletion. The caller retains its section handle
and must synchronize access to shared pixels. Copy-on-write DIBs are
unsupported. GetObjectW supports BITMAP and the BI_RGB DIBSECTION view
including the supplied handle and offset. SetGraphicsMode and
GetGraphicsMode track GM_COMPATIBLE and GM_ADVANCED per context.
GetWorldTransform reports identity. SetWorldTransform and
ModifyWorldTransform accept only identity operations in advanced mode.
Transformed drawing, rotations and scaling via XFORM remain unsupported.
SelectClipRgn copies the supplied region or clears the selection for a
null handle. GetClipRgn retrieves the application selection. GetClipBox
bounds the effective clip within the selected bitmap or window client
area. It does not account for occlusion by other windows.
BitBlt and StretchBlt support positive-size SRCCOPY with overlap, clipping at the
destination and stretch modes 1 through 3. Unscaled window DC sources
are captured in top-down bands of up to 4 MiB. A worker thread may
read a DC owned by its process. Source bounds must fit the DC.
StretchDIBits uses the same
path for complete 32-bit BI_RGB images with either row orientation.
It accepts a 40-byte header or a 44-byte BITMAPINFO size. Unscaled
window transfers up to 4 MiB without an application clip skip the
intermediate pixel buffer.
A completed DIB upload to a client DC requests presentation even when
the application keeps that DC open across frames. During a paint
transaction the compositor retains the previous image until EndPaint.
Memory DCs support pixel
operations and bitmap transfer. GetDeviceCaps covers display technology,
resolution, color depth, planes, color count and logical DPI.
CreateDCW and CreateICW support DISPLAY and the primary adapter at the
current mode. OUT_OUTLINE_PRECIS selects an outline family, falling back
to Selawik for missing families. CLEARTYPE_QUALITY uses the existing
rasterizer without subpixel rendering.
The resulting display DC supports capability queries, compatible bitmap
and memory DC creation, font selection, text measurement and explicit
DeleteDC. GetDC(NULL) uses a separate screen DC released via ReleaseDC.
Neither provides direct desktop raster access or an associated ICM profile.
A worker can acquire a client DC on another thread's window in the
same process, upload packed pixels and release that DC. The caller must
serialize access and release a common DC on the acquiring thread.
GetDC also serves windows of other processes on the caller's desktop,
including top-level and CS_OWNDC windows. As on Windows, the caller's
token and integrity do not matter. A job with JOB_OBJECT_UILIMIT_HANDLES
still refuses windows outside the job. The caller always receives a new
common DC. The DC and its selections belong to the caller. It retires
on release, caller exit or target window destruction. GetWindowDC and
DCX_CACHE fail for windows of other processes.
CS_OWNDC retains one private client DC across GetDC, ReleaseDC and
paint calls until the HWND is destroyed. Temporary update clips intersect
the application clip during painting. Releasing a borrowed private DC
leaves the active paint intact. One paint transaction at a time is
supported on a private DC. Window, menu and DCX_CACHE
contexts remain temporary. CS_PARENTDC and CS_CLASSDC are unsupported.
GetWindowRgnBox reports an assigned rectangular or empty region.
WindowFromDC returns the owner window for live window DCs, the desktop
for borrowed screen DCs and NULL for created display or memory DCs.
SystemParametersInfoW reports the classic icon title font and the selected
caption font and width in the 500 and 504 byte nonclient metrics layouts. GetGuiResources counts current
process windows, menus, icons, private cursors, DCs, non-stock bitmaps,
regions and drawing tools. Peak, global and other process counts are
unsupported.

USER has no snap operation. IsWindowArranged reports false, including for
maximized windows. Display affinity is WDA_NONE. Protected capture modes
are unsupported.

DWMAPI returns extended frame bounds in screen coordinates and reports
windows as uncloaked. USER handles nonclient input. The compositor has
no glass extension, so only zero margins are supported. Changing window
effects and querying hardware presentation timing return errors.

Window property stores support the local USER queue, up to 256 entries
per process and VT_EMPTY removal, VT_BOOL, VT_I4, VT_UI4 and VT_LPWSTR.
Reads return independent task-allocated strings. Enumeration reports
stored entries, which can differ from Windows window property stores.
No taskbar grouping or Jump List integration consumes these values.

SetWinEventHook supports out-of-context observers of one thread, one process
or the whole session. Any thread that retrieves messages can observe,
including one without windows. The window manager reports creation,
destruction, showing, hiding, enabled state, location, foreground, minimize
and move or size changes. NotifyWinEvent adds explicit notifications. The
source of an event is the thread owning the window, so the process, thread
and skip-own filters do not depend on the caller. Process and thread
filters never select the desktop window's events. Destroying a tree does
not report its child windows.
Message retrieval returns a matching posted message first, then runs all
pending callbacks before synthesizing paint and timer messages. Pending
callbacks have the QS_SENDMESSAGE status in queue queries and waits.
The session holds 128 registrations and 512 undelivered notifications, at
most 128 per thread. At either limit a new notification replaces its oldest
identical one and is otherwise lost. A process in a UI-restricted job or on
a private desktop can only observe itself.
In-context hooks fail with ERROR_NOT_SUPPORTED. Reorder, name, capture and
cloak events and an automatic accessibility tree are not provided.
AccessibleObjectFromWindow and LresultFromObject support synchronous
WM_GETOBJECT exchanges on the local GUI thread. Standard proxies,
child traversal, reverse HWND lookup and cross-process marshaling
are unavailable.

The desktop HWND covers the primary display for geometry and enumeration.
Reparenting supports existing child windows between local parents and
preserves parent-relative coordinates. The per-window system menu can
be edited and reset. EnableMenuItem on Close also updates the caption.
Input attachment supports disjoint pairs of primary queues with live
windows, sharing delivered key state and focus until detach or exit.
No synchronous cross-thread sender can currently wait for ReplyMessage.
MessageBeep requests a short asynchronous alert on the same output as Beep.

Client invalidation tracks region bands until validation or BeginPaint.
RedrawWindow supports local client updates, internal paint, erasure and
immediate dispatch. Nonclient flags, recursive child updates and global
redraw are unsupported. The paint DC uses the drawing provider's region
clip for supported operations. A procedure that ignores a dequeued
WM_PAINT does not receive automatic repeats until another invalidation.

The drawing provider keeps the pen, brush, logical palette, brush
origin, current point and clipping bands per DC. MM_TEXT translates
logical points by the viewport origin minus the window origin. SaveDC
and RestoreDC retain the drawing attributes and application clip on
memory and window DCs, up to 64 levels per DC. Active paths cannot be
saved. A paint update region lasts only for its own paint transaction.
LineTo and Rectangle use a solid cosmetic or null pen. FrameRect draws
a one-unit border
with the supplied brush and the current clip, preserving the selected
brush and the interior. Pattern brushes snapshot a color
bitmap. Region clips cover shapes, fills, SetPixel and SRCCOPY.
Palette indices resolve through the selected logical palette. The
true-color display has no physical palette. RealizePalette maps no
hardware entries and UpdateColors reports failure. Monochrome pattern
brushes and explicit or reserved palette entries are unsupported.

Font enumeration and text metrics use the installed outline faces and
the System bitmap font. CreateFontA decodes its face name as Windows-1252.
Fixed-pitch requests and common terminal face names can select the bundled
UniVGA outline. Height selects the size, with no independent width stretch.
The ANSI width calls convert Windows-1252 characters individually.
GetCharacterPlacementW and GetOutlineTextMetricsA report unsupported operations.
Window DC text supports horizontal and vertical alignment, updating
the current point, explicit character advances, opaque backgrounds and
rectangular clipping. Language flags cover simple glyph availability.
Memory DCs support clipped text on the selected bitmap. Complex shaping
and glyph-index output are unsupported.

The classic 96-DPI palette and metrics follow the pinned ReactOS sources listed
in `licenses/reactos/NOTICE.md`. Tahoma regular/bold are the unmodified files
from that ReactOS checkout, with their accompanying font license. System remains
a separate bitmap stock font; DEFAULT_GUI_FONT selects classic Tahoma. Exact
embedded one-bit strikes are used when present (regular 8-16 ppem, bold 9-13
ppem) with their actual glyph bearings/advances in the logical cell. Partial
strike coverage falls back to the original outlines, not a substituted bitmap.
Other outline sizes remain antialiased and unhinted.
The shared nonclient owner paints and hit-tests captions and system
buttons, including minimize/maximize/restore for windows requesting those styles.
Restored captioned WS_THICKFRAME windows support the four classic sizing
cursors, edge/corner tracking, application minimum/maximum limits and
WM_SIZE-driven live layout. Consecutive unread physical WM_NCMOUSEMOVE
messages for the same sizing edge and window can collapse to the most
recent screen position. A peek, application post or intervening input
edge prevents replacement. Button release applies its final coordinates.
Escape cancels the sizing gesture.
The desktop reserves 28 pixels for the Classic taskbar or 48 pixels for
Windows 11. The registered shell changes appearance through SHDesktopService.
USER checks space for the taskbar and maximized windows before resizing them
and checks queue space for repainting visible windows and child controls.
System brushes and GetSysColor follow the session palette, including for
previously registered classes. Windows 11 Light uses light gray panels,
a lighter toolbar and white content. Windows 11 Dark uses charcoal
panels, a slightly lighter toolbar and near-black content. Switching
between Light and Dark repaints windows without resizing them. Applications
retain their explicit drawing colors. All three styles share client insets,
menu bar height and resize borders.
Windows 11 uses 46-pixel caption buttons that narrow for small windows,
Selawik titles and rounded corners on restored top-level windows. USER
clips the corners for input and resolves the exposed pixels against the
underlying published layers before exporting opaque BGRX to DWM.
Explorer enumerates actual visible, titled, unowned top-level windows and
switches to/restores or minimizes the active one on a captured button click.
Its topmost non-activating taskbar, actual right-button input, context menus
and Show Desktop preserve the active application's focus. Classic places the
clock and Show Desktop icon in a shared frame. Start uses the DeadOS
chevron in all three styles. In either Windows 11 style, Taskbar alignment
moves Start, the pinned Explorer shortcut and running windows together.
Center is the default. Left makes the bottom-left corner part of Start.
The menu opens above Start in either position. The clock, tray and Show
Desktop stay at the right edge. Both Windows 11 taskbars sample the
wallpaper. All styles use the same Start menu, application controls and
dialogs. Start uses the shared menu tracker with an owner-drawn DeadOS
banner, icons and cascading submenus. The Run dialog uses the classic
227x95-DLU Shell layout.
The window-bound RegisterHotKey/UnregisterHotKey subset supports Ctrl+Esc,
Win+R, Win+D, Win+E and Win+B, with no-repeat and lifetime cleanup. The
Windows key alone, thread hotkeys and multiple registrations with the same
HWND/id are not yet implemented. Task buttons use a copy of the current
caption icon, with a generic window glyph for windows that supply no usable
icon. The registered shell reads pixels by window ID without borrowing a
process-local HICON.
Programs groups Calculator, Command Prompt and Notepad under Accessories,
and Gears and Minefield under Games. Both submenus use the same artwork as
the program windows. Shell namespace and logon management remain limited.
Explorer owns an opaque, nonactivating desktop surface below application
windows, with My Computer, My Documents, Network, Recycle Bin and Command
Prompt icons.
Single-click selection and double-click activation are retained. The desktop
context menu offers Refresh and Display Properties. Start > Settings opens
Control Panel or Display Properties. Unsupported shell actions are disabled.
My Computer browses local volumes. The Recycle Bin opens in the same
browser. Network browsing is not implemented yet.

Control Panel is an Explorer folder under My Computer in the Folders
tree. Open it from Start > Settings, Explorer's Go menu or address bar,
or run `control.exe` without arguments. Double-click Device Manager,
Display or System, or select an icon and press Enter. Details lists
names and descriptions. These items have no file operations. The
launcher does not load CPL files or accept applet names. See the
[Control Panel guest checks](../docs/audits/control-panel.md).

Display Properties uses the shared tab, list, combo and modal controls.
Its Background page previews original DeadOS wallpapers or uncompressed
24/32-bit Windows BMP files (up to 2.5 MiB, within available storage), five
placements and six desktop colors. Appearance previews Classic (the
default), Windows 11 Light and Windows 11 Dark. Apply or OK updates
the desktop and saves the settings to `display.dat` in the default user's
local data directory when a writable volume is available. Cancel discards
unapplied changes.
Byte 7 of DOD1 stores Classic (0), Light (1) or Dark (2) in bits 0 through 6.
Bit 7 selects left alignment for both Windows 11 styles. Classic always
uses the left edge and preserves the Windows 11 setting. Earlier files
keep their original appearance and alignment. Screen savers remain
unsupported.
See the [appearance checks](../docs/audits/control-panel.md#desktop-appearance).

On a [supported Intel panel](../docs/HARDWARE.md#desktop-display),
Settings also shows the current brightness. Dimmer, Brighter and the
brightness keys adjust the active backlight immediately, independently
of Apply and Cancel. The registered shell uses a private desktop service
to read and step the level. It hides the controls when no level is available.

Win+P and the Project button in Settings use the registered shell's private
desktop service to query, start or stop [EliteBook mirroring](../docs/HARDWARE.md#desktop-display).
The change takes effect immediately and ends on display blanking.
The shell reports the selected signal as DisplayPort, HDMI, DVI-compatible
video or VGA. It does not configure an audio endpoint.
The second output reads the same surface and adds no logical monitor.
A mode switch that needs a different physical stride fails while mirroring.

USER32 enumerates the single active adapter and monitor with
EnumDisplayDevicesW (flags zero). EnumDisplayMonitors supports a null
device context, optional clipping and early callback termination.
No display device interface paths or CCD path database are exposed.
GetDisplayConfigBufferSizes, QueryDisplayConfig and DisplayConfigGetDeviceInfo
report unsupported display configuration for valid requests.

USER32 exposes a 32-bpp subset of EnumDisplaySettingsW, EnumDisplaySettingsExW and
ChangeDisplaySettingsW for the [active display miniport](../docs/HARDWARE.md#desktop-display).
On a fixed firmware display these modes describe desktop source sizes.
The first entry is the physical size. Smaller sources and larger sources
up to 1366 by 768 scale with preserved aspect ratio. EnumDisplayDevicesW
describes the fixed target separately. The QEMU VirtIO-VGA miniport
uses the same fixed-size scaling and reports `VirtIO GPU (2D)` or
`VirtIO GPU (VirGL)` after the corresponding probe. The public adapter
remains display-only. BasicRender retains its separate handles and budget.
Standard VGA can also offer a
1366 by 768 desktop on an aligned physical output. On supported Sandy
Bridge LVDS hardware the Intel miniport exposes a native 1366 by 768
plane and uses the firmware plane for other sizes. EnumDisplayDevicesW
identifies the active Intel adapter only after a successful probe.
Explorer's Advanced button reads a private, size-checked 128-byte
`DeadosQueryDisplayDiagnostics` snapshot via NTDLL. It reports the boot
framebuffer, confirmed output, current desktop and viewport, the last
mode switch failure flag and any Intel startup observations. No device
addresses or register access are exposed. Opening the report leaves
pending dialog choices intact.
CDS_TEST checks the requested mode without changing scanout. Registry
reset/update, multiple monitors, rotation and other pixel formats are
unsupported. The chooser confirms live changes within fifteen seconds
or restores the previous mode. USER updates screen bounds, cursor,
reachable window geometry and WM_DISPLAYCHANGE notifications. The shell
resizes its desktop and taskbar. Maximize reflow is bounded by the
24 MiB retained surface arena.

Worker threads may read local time and request window enumeration
snapshots independently of the desktop input queue.
USER32 now exposes selected EnumWindows, GetWindowThreadProcessId, GetWindow
(GW_OWNER), GetForegroundWindow, SetForegroundWindow, IsIconic and foreign
caption text/visibility. GetWindowRect, GetClientRect and ClientToScreen
accept any window on the desktop. GetWindowLong and GetWindowLongPtr read
GWL_STYLE and GWL_EXSTYLE, and GetClassName reads names of up to 64 UTF-16
units, for windows of other threads and processes. Longer foreign names fail with
ERROR_NOT_SUPPORTED. Activation is limited to the foreground/last-input
owner in the current single session, plus a one-shot startup handoff from
an eligible launcher (revoked by subsequent hardware input). Interactive ShowWindow minimize, maximize
and restore use the same permission for foreign top-level windows. A minimized
window remains enumerable and
visible in the style sense, while its surface is omitted from composition.
COMCTL32 exports InitCommonControls at ordinal 17 for the classic class
groups. Subclass installation, query, removal and default dispatch have
ordinals 410 through 413. InitCommonControlsEx accepts ICC_STANDARD_CLASSES
for the built-in USER32 controls, including combined requests with
ICC_PROGRESS_CLASS. It supports single-row tabs, text-only
report list views, classic Unicode status bars and
single-selection tree views. The A and W messages for inserting, reading
and updating items share one UTF-16 store. Selection and expansion notices
follow the parent window's character encoding. Tree views retain hierarchical items,
expansion, keyboard/mouse selection, notification callbacks and vertical
scrolling. An owner can insert a node with TVIF_CHILDREN and cChildren set
to one, then populate it during TVN_ITEMEXPANDINGW or veto the request.
TVM_SETITEMW supports changing just this hint (zero or one). Successful
first expansion sends TVN_ITEMEXPANDEDW and sets TVIS_EXPANDEDONCE.
Later explicit TVM_EXPAND requests suppress these notifications. Mouse
and keyboard expansion still notify the owner. Callback child counts and
TVE_COLLAPSERESET are unsupported.
Image lists load 16x16 uncompressed bitmap resource strips.
ImageList_Create and ImageList_Add support up to 64 classic 16x16
images per list. The list owns a snapshot of the GDI strip and optional
monochrome mask. Rendering uses RGB and mask bits without alpha blending.
The ICC_WIN95_CLASSES groups also register progress, up-down, trackbar,
hotkey, header, toolbar, tooltip and animation classes. Progress supports
range, position and stepping. Trackbars and up-down controls support
basic range and position messages. Hotkeys store a key and modifiers.
Header and toolbar item collections remain empty. Tooltips support
delay state without tool registration. Animation playback, tree label
editing, drag-drop and owner-drawn status bar parts remain unsupported.

## Graphics kernel and GDI32 thunks

DeadOS separates adapter discovery, resource ownership, scheduling and
presentation in [kernel/src/graphics](../kernel/src/graphics). The design
uses the division of responsibilities in Microsoft's
[WDDM architecture](https://learn.microsoft.com/en-us/windows-hardware/drivers/display/windows-vista-and-later-display-driver-model-architecture).
The current implementation is a CPU engine with a small Windows ABI
subset. It cannot load Windows display drivers.

The experimental OpenGL provider exposes two double-buffered generic
RGB window formats. GDI32 owns pixel format selection and
`SwapBuffers`. A window keeps its format and buffers until destruction.
A context can move between windows with the same pixel format.
WGL binds one current context per thread. Failed switches unbind the
caller. A context cannot be bound or deleted by a competing thread.
The runtime releases bindings on normal thread exit and window destruction.

On x86 and x64, [WGL context creation](../docs/audits/ioquake3.md#context-creation-and-sharing)
supports the main layer through wglCreateContext and wglCreateLayerContext.
wglGetProcAddress exposes ARB and EXT WGL extension strings, the ARB
pixel format queries and chooser, and wglCreateContextAttribsARB.
wglChoosePixelFormatARB filters both formats by exact flags, enums
and minimum bit counts. A valid request with no match succeeds with a
count of zero. Both have 24 RGB bits, no alpha plane and a copy swap.
Format 1 has 32 depth bits. Format 2 has [24 depth bits and eight
stencil bits](../docs/audits/ioquake3.md#window-depth-and-stencil).
ChoosePixelFormat selects format 2 for a nonzero stencil request.
Both report WGL_NO_ACCELERATION_ARB because there is no Windows ICD
or MCD for the formats. Individual draws can use the device paths below.

Null or empty context attributes and defined
OpenGL 1.x and 2.x requests select the existing experimental 2.1 subset.
Requests above 2.1, nonzero layers and nonzero flags fail. No core,
debug or forward-compatible context is available. A failed creation
leaves the calling thread's current context intact.

The share argument or wglShareLists joins contexts into one group.
An independent destination of wglShareLists must own no shareable objects
and be outside primitive and display list recording. Groups cannot merge.
A call with the same valid handle twice succeeds. For distinct handles
an existing share group must still be empty for a repeated join to succeed.
Display lists, textures, samplers, buffers, renderbuffers, shaders,
programs and fences survive the creating context while another member
remains. Bindings, texture zero, vertex arrays, framebuffers, queries,
viewport and error state remain local. Deleting a name leaves other
contexts' references to that generation intact, including attachments
to an unbound framebuffer. The provider serializes GL calls across threads.

[Raster positions and bitmaps](../docs/audits/ioquake3.md#raster-positions-and-bitmaps)
use the current context's raster state. glRasterPos transforms and clips
a position, capturing lighting and texture coordinates. glWindowPos
sets window coordinates directly and applies the depth range. Its
OpenGL 1.4 and ARB spellings resolve through wglGetProcAddress.
glBitmap accepts client memory and unpack-buffer offsets, including
row alignment, row length, skipped rows and pixels, and either bit order.
A compiled bitmap owns its source bits. Replay uses the current raster
position, fragment state and draw framebuffer. An empty bitmap moves
a valid position. An invalid position suppresses drawing and movement.
Visible runs can use the retained device frame path.

[Pixel rectangles](../docs/audits/ioquake3.md#pixel-draws-zoom-and-framebuffer-copies)
support glDrawPixels, glCopyPixels and glPixelZoom. Draws unpack
color, depth, stencil or packed depth and stencil. Display lists own
the unpacked input. Copies snapshot the selected read buffer on each
execution, before resolving the draw attachment. Zoom is local to the
context, supports either sign and leaves the raster position unchanged.
Stencil transfers obey scissor and the front write mask. Combined
transfers also obey the depth write mask.

An eligible byte-color rectangle uses a nearest-filtered texture and
two device triangles. Replaying a compiled draw can reuse its texture.
A [VirGL color copy](../docs/audits/ioquake3.md#virgl-color-snapshots)
can sample an independent snapshot of the current window. This requires
a device-resident window, an in-bounds source, integer endpoints and
zoom, compatible fragment state and a BGRA sampler. Unsupported copies
and depth or stencil transfers still capture the source on the CPU.
Other draws can submit runs through the existing fragment path. Color-index
rendering, pixel transfer maps, nondefault transfer scales and biases,
and selection mode remain unsupported.

[Display lists](../docs/audits/ioquake3.md#display-list-offsets-and-replay)
support GL_COMPILE and GL_COMPILE_AND_EXECUTE for recordable commands,
with up to 64 nested calls. glCallLists accepts all ten offset types.
A recorded call copies the input offsets and resolves the list names
on replay. The list base is local to the context and sampled once per
call. Floating offsets truncate toward zero. The tested Intel Windows
driver rounds negative fractional offsets down. A direct glCallList
of zero gives GL_INVALID_VALUE. Unassigned names in a group are ignored.

On a verified [VirtIO-VGA GL device](../docs/HARDWARE.md#desktop-display),
the standard x86 and x64 WGL providers batch eligible opaque fixed-function
display lists on format 1 drawables up to 512 by 512. VirGL interpolates
colors and rasterizes filled triangles with LESS depth testing and depth
writes. Consecutive eligible lists can share one submission across matrix
pushes, pops, translations and rotations.

For up to eight compatible lists, VirGL transforms object positions and
normals, normalizes them, and clips and culls after lighting. The
vertex program accepts up to eight directional lights. Each light has
its own direction and diffuse product. The constant term includes
emission, scene ambient and all enabled light ambient products. The
shader discards negative normal-light dot products and clamps the
color only after adding all diffuse terms. Positional lights, spotlights,
active specular products and nonopaque diffuse materials use CPU
vertex lighting.

Each list has a separate draw range with its own matrices and
material. The object-space path requires GL_NORMALIZE,
CCW front faces, back-face culling, a full drawable viewport, default
depth range, unit vertex W and an identity texture matrix when textured.
The material must stay constant across primitives within each list.
Flat faces use the provoking vertex normal at every corner. Other
eligible batches use CPU transformation, lighting, clipping and culling.
The provider resolves pending vertices before unrelated GL
commands, reads, context changes, resize or teardown. `glGetError` can
read the accumulated error without resolving geometry. The buffered path merges
the nearest returned samples into the existing color and depth buffers.
Eligible textured display lists and immediate filled primitives use
one unit-zero 2D RGB or RGBA texture with MODULATE. Each dimension must
be in 1..=256. Minification and magnification independently select
nearest or linear filtering. Minification can also select the nearest
mip level or interpolate between levels. Mip filtering requires all
levels down to 1 by 1. Each axis can independently repeat or clamp to
edge. VirGL interpolates UVs with perspective correction. Projective
texture coordinates (Q other than one), compressed or sRGB data,
blending, partial RGB writes, scissor, programmable shaders, sample
queries and framebuffer objects use software. Rejected batches replay
on the CPU from saved projected vertices or from object vertices and
the matrices, material and light captured for each draw range.

Filled fixed-function triangles that no list batch takes, including
vertex arrays, use retained device frames on window drawables up to
2048 by 2048, in x64 and x86 processes. VirGL and, on the EliteBook, the
[Intel render engine](../docs/HARDWARE.md#gen6-retained-frames) serve
these frames. The device then keeps color and depth between swaps,
and its stream also takes later list draws and clears. SoftGL still
transforms, lights, fogs, clips and culls each vertex. The device
reproduces depth tests and writes, alpha tests, separate blend factors
and equations, blend color, RGB write masks, scissor and polygon
offset. It samples one unit-zero 2D texture up to 2048 by 2048 with
the CPU's environment and format rules. The retained sampler supports
repeat, mirrored repeat, [mirror clamp to edge](../docs/audits/d3d11.md#mirror-once-addressing),
edge clamp, [border colors](../docs/audits/d3d11.md#sampler-border-colors),
nearest, linear or mip filtering and a mip LOD bias in sixteenths.
Gen6 requires a transparent black border after format expansion.
The [LOD limits](../docs/audits/d3d11.md#sampler-lod-limits) can select
part of the mip chain. After bias and limits, positive LOD selects
minification. Zero and negative LOD select magnification. This
[filter choice](../docs/audits/d3d11.md#device-minification-and-magnification)
applies to both levels of a mip blend. Bias must be exact in signed
sixteenths from -8 to 7.9375. Limits inside the chain must be exact in
sixteenths.
[VirGL sRGB sampling](../docs/audits/d3d11.md#virgl-srgb-sampling)
uses the device's RGBA8 sRGB sampler format when advertised. The CPU
expands S3TC blocks before upload. RGB decoding precedes filtering and
alpha stays linear. [RGTC](../docs/audits/ioquake3.md#rgtc-textures)
uses R16G16_UNORM for unsigned data and R32G32_FLOAT for signed data
after CPU decoding. The Intel retained frame backend and devices without
the corresponding sampler format use software for these reads. Window
alpha stays one.
GLSL triangles use device frames when their fragment program reduces
to a fixed combine for that triangle. Uniforms, and varyings equal at
the three vertices, act as constants, so branches on them fold. The
program must not write depth or several outputs. The result must be
interpolated color, a [component-wise product](../docs/audits/d3d11.md#fragment-color-products)
of two interpolated colors, or one 1D or 2D read at interpolated coordinates
times interpolated color in every channel or only in alpha, or its RGB
with interpolated alpha. A [pair of reads](../docs/audits/d3d11.md#two-texture-draws)
can also feed a component-wise add or multiply. Both lookups use
unmodified RGBA and independent perspective UV coordinates.
The product can include an interpolated RGBA factor in [0, 1].
The factor can multiply either sample before the other sample enters
the product, or multiply the completed product. The device preserves
that [multiplication order](../docs/audits/d3d11.md#color-modulation-of-two-samples).
[Independent samplers](../docs/audits/d3d11.md#independent-samplers)
on VirGL can use separate wrapping, spatial filtering and bias.
The [two units](../docs/audits/ioquake3.md#nearest-mip-selection-on-two-units)
can independently use the base level, select the nearest mip or
[interpolate between mip levels](../docs/audits/d3d12.md#independent-mip-filtering-and-limits).
Each sampler can limit the LOD range in sixteenths of a level.
Both units can set [different borders and coordinate limits](../docs/audits/d3d11.md#independent-addressing-on-two-textures).
GL_MIRROR_CLAMP_TO_EDGE reflects once. For GL_CLAMP, two nearest
spatial filters use the edge and two linear filters include half
the border at the edge. Mixed GL_CLAMP filters still use software.
[Gen6](../docs/audits/d3d11.md#independent-samplers-on-gen6) accepts
separate filters, mip ranges and mirror-once axes with transparent
black borders. Linear GL_CLAMP uses software on Gen6.
Devices lacking independent sampler support require matching sampler
state for both units. For untextured products each
channel can use its own pair of factors. A lone value uses one as the other factor. Both
inputs must stay in [0, 1]. This works for windows and eligible
framebuffer attachments. Shader colors must stay in [0, 1]. The device
receives [floating-point vertex colors](../docs/audits/d3d11.md#floating-point-vertex-colors)
when any channel would lose precision in RGBA8. Interpolation and
modulation precede conversion to the target format. A discard that compares
the result alpha with a constant in [0, 1] becomes the alpha test unless
fixed alpha testing is also on. A triangle that discards on every path
draws nothing. Discard based on a product in alpha, flat shading,
gl_FragCoord, derivatives, other nonlinear functions of varying values
and other texture uses stay on the CPU.
Format 2 uses retained frames for eligible lists and ordinary draws
when the device supports D24S8. Otherwise window rendering uses the CPU.
The packed plane supports two-sided stencil with or without depth testing.
Full clears use device clears. Scissored or masked clears and upper-half
odd D24 codes below the maximum use a quad to preserve precision.
On the EliteBook, `SwapBuffers` has the render engine copy color into
the panel plane when the window is a top-level client of the drawable's
size with no paint in progress, nothing covers it, no cursor ink touches
it and the desktop has no pending composition.
[VirGL](../docs/audits/d3d11.md#retained-frame-presentation-on-virgl)
can present a visible, unobstructed client wholly on screen when its
size matches the retained drawable, up to 2,048 pixels per side. It
copies the published color to a separate device image and overlays
cursor ink on the scanout. Clients above 512 pixels on either axis
share a [larger snapshot](../docs/audits/d3d11.md#large-retained-windows)
allocated on first use. If the guest cannot reserve that storage or
the client is ineligible, the renderer reads color back for GDI.
The desktop restores the published pixels before composition, pixel
reads or coverage by another window.
Window reads, copies and blits first bring back the planes they use.
Lines, points, line or point polygon modes, other GLSL programs, sample
queries, depth textures, unsupported sRGB reads, `GL_BLEND` with alpha textures and
unknown enums return both planes to the CPU. The CPU then keeps the
drawable for 1, 2, 4 and up to 256 swaps after successive demotions.
A failed transfer disables the device path for that drawable. A failed
stream submission disables it across the process. Frames drawn since
the last readback can be lost. A window read or framebuffer blit that
cannot retrieve the requested planes reports INVALID_OPERATION and
leaves the destination untouched.
Retired texture copies are released after the last recorded stream
that can sample them. Every stream sets state before its first
triangles, and the kernel rejects a malformed stream as a whole.

WGL exposes [OpenGL fence sync objects](../docs/audits/ioquake3.md#fences-and-device-submission)
through wglGetProcAddress. glFlush, glFinish and glFenceSync resolve
pending display lists and submit any retained frame commands.
glFinish waits for completion without transferring color or depth.
A failed submission raises INVALID_OPERATION and fence creation
returns null. Fences belong to the creating context's share group.
VirGL fences can remain unsignaled until the recorded batch completes.
Client waits support zero-timeout polling and nanosecond deadlines
with scheduler wakeup granularity. A completed fence stays signaled.
Server waits require zero flags and TIMEOUT_IGNORED. The same ordered
queue executes the commands that follow. Gen6 waits for the current
ring sequence when creating a fence.
The maximum server wait is the largest signed 64-bit nanosecond value.
glGetInteger64v also widens the supported integer state queries.

Direct3D 1, 2, 3, 7 and 8 on x86 and Direct3D 9 and 9Ex on x86 and x64 record the
same frames for eligible color targets. This covers triangle lists, strips and fans with no
shaders and no stencil whose color and alpha stages select or modulate
diffuse and one stage-zero 2D texture. The texture's levels are copied
to the device on first use and again after any write to it. Wrap,
clamp, [mirror and border addressing](../docs/audits/d3d11.md#retained-texture-addressing),
point and linear filters, mip filtering and the mip LOD bias carry over.
Direct3D 8 and 9 support [mirror-once](../docs/audits/d3d11.md#mirror-once-addressing)
on either axis and report D3DPTADDRESSCAPS_MIRRORONCE.
VirGL accepts [custom border colors](../docs/audits/d3d11.md#sampler-border-colors)
in D3D8 and D3D9. D3DSAMP_SRGBTEXTURE decodes stored texels and
leaves the border in linear space.
In Direct3D 9 and 9Ex, changing D3DSAMP_SRGBTEXTURE replaces the
cached texture on its next device draw. VirGL requires the sRGB
sampler format for these reads. Direct3D 8 and 9 support
[MAXMIPLEVEL and managed SetLOD](../docs/audits/d3d11.md#sampler-lod-limits)
on the device with matching spatial filters. With mip filtering off,
only SetLOD restricts the level. With mip filtering on, bias must be
exact in signed sixteenths from -8 to 7.9375. Gen6 uses software for
nonzero border colors. Texture-coordinate transforms other than
D3DTTFF_COUNT2 stay on the CPU.

[Direct3D 3 and 7](../docs/audits/d3d11.md#direct3d-3-and-7-light-maps)
and [Direct3D 8, 9 and 9Ex](../docs/audits/d3d11.md#direct3d-8-and-9-light-maps)
can use both 2D bindings in one frame command. Stage zero can copy
the texel or modulate it by white. Stage one can add or multiply
CURRENT and TEXTURE in all channels. For multiplication, stage zero
can also modulate the texel by [diffuse color](../docs/audits/d3d11.md#color-modulation-of-two-samples)
in RGB, alpha or both. The frame carries floating-point colors
when the selected components cannot round-trip through bytes.
Stage one can also
[add RGB and multiply alpha](../docs/audits/d3d11.md#rgb-addition-with-multiplied-alpha)
with saturation before alpha testing and blending. The pair excludes
fog. VirGL supports independent spatial filters and
[distinct border colors](../docs/audits/d3d11.md#independent-addressing-on-two-textures)
on both stages. Direct3D 8 and 9 can also use mirror-once on
either axis of either stage. The
[Direct3D 9Ex comparison](../docs/audits/d3d11.md#direct3d-9ex-shared-mip-chain)
covers point mip selection, interpolation and level limits on
one or both stages. A shared texture supplies the longer mip chain.
[Gen6](../docs/audits/d3d11.md#independent-samplers-on-gen6) also
accepts independent filters, mirror-once axes and mip limits.
Both borders must be zero on Gen6.
An RGBA sum with blending or alpha testing, or two views of one
resource with different sRGB decoding, uses the CPU. Devices without
the pair capability keep the single-texture path and use software
for the cascade.

The ps_2_0 and ps_3_0 device paths accept a single direct sample
and a sum or product of two unmodified samples. Each read may use
a different sampler slot and coordinate register. A [color factor](../docs/audits/d3d11.md#direct3d-9-shader-modulation)
can multiply one sample, either sample before a product, or the
product itself. The sample operations use full-register MOV and
MUL without saturation. A factor can select diffuse components or
come from DEF and the current device constants. The CPU evaluates
full-register, unsaturated arithmetic on constants once per draw.
The [Shader Model 3 control flow](../docs/audits/d3d11.md#direct3d-9-shader-control-flow)
path can resolve conditions and iteration counts before a draw when
their operands are known. The selected tint can change while both
textures stay resident. Pixel-dependent branches use the interpreter. Constant channels must be zero or normal floats in
[0, 1]. A two-sample draw with this factor needs the additional
frame capability for color modulation. Other supported shader operations
use the CPU.

On VirGL, eligible fixed-function single-texture draws with base-level
linear filtering use [rounded interpolation](../docs/audits/d3d11.md#perspective-filtering)
in the fragment shader. This preserves the observed Windows byte
rounding on the perspective ramp. Paired, mipmapped, sRGB and fogged
draws retain their existing filters.

With linear vertex fog the CPU computes each vertex's factor. The device
blends RGB toward D3DRS_FOGCOLOR after the texture stages and keeps alpha. It interpolates
the factor with perspective correction, where the CPU interpolates it
linearly in screen space. A bound D16, D24S8 or D24X8 surface must
match the active color target for device rendering. [D16](../docs/audits/d3d11.md#virgl-depth-formats)
uses a device UNORM16 plane when supported and otherwise uses software.
[D24X8 and D24S8](../docs/audits/d3d11.md#packed-depth-and-stencil)
require a packed device plane with 24-bit UNORM depth. D24S8 supports
masked stencil comparisons and writes, including separate clockwise
and counterclockwise operations. The device reproduces culling,
flat shading, the depth test and write, alpha test, D3DBLEND factors
one through ten with all five blend operations, write masks, and
the viewport and scissor bounds. X8 alpha stays opaque. Full and
rectangular clears can select depth and stencil independently. Clears
requiring sRGB conversion use software.
`Present` copies color directly as `SwapBuffers` does when the
client has the back buffer's size.

[Direct3D 9 and 9Ex render targets](../docs/audits/d3d11.md#direct3d-9-render-target-copies)
can keep independent device color planes for the back buffer, standalone
targets and renderable texture levels. Switching either attachment
returns the shared depth plane to its CPU image. A whole or rectangular
`ColorFill` on an eligible default-pool target or offscreen plain
surface ignores the current viewport, scissor and draw state.
`StretchRect` accepts distinct default-pool A8R8G8B8 or X8R8G8B8
surfaces. A texture, render target or offscreen plain surface can feed a
render target. Two offscreen plain surfaces require equal rectangle
extents. Depth, multisampling and in-place copies are unsupported.

On VirGL, same-format copies between eligible images transfer the
rectangle directly. Scaling uses an independent snapshot of the
source rectangle, with edge clamping and point or bilinear filtering.
The same snapshot mechanism supplies a reusable base-level view of a
rendered texture for linear-color sampling. Writes invalidate that view.
The CPU handles format changes, unavailable device operations, and
preparing sRGB and mipmapped views of rendered textures. Locks,
`UpdateSurface`, `GetRenderTargetData` and GDI presentation read back
the planes they need. Repeated reads reuse current CPU copies. Other
draws and clears can return both planes and stay on the CPU with the
same backoff. Occlusion queries use the CPU. Reset replaces implicit
surfaces. Referenced targets can survive ResetEx.

On x86 and x64, the WGL list renderer and the Direct3D 10, 10.1 and 11
devices share the synchronous VirGL triangle transport.
They require the exact byte count and a complete depth plane with values
in [0, 1] before merging pixels. WGL uses retained geometry and texture
streams. Direct3D can retain color and depth across batches and present
eligible DXGI windows. The separate Gen6 tile path remains x64 only.

The private `TRIANGLE_LIMIT` query returns zero or a maximum of 3072
vertices. `DRAW_TRIANGLES` takes the input pointer in low and high words,
vertex count, output pointer in low and high words, exact output byte
count, drawable width and height. Both dimensions must be in 1..=512.
By default each captured vertex has four finite clip coordinates and
four normalized color components in binary32. The kernel constructs the commands and
shaders. No device addresses, resource handles or shader text cross this
interface. `DRAW_TRIANGLES` clears both offscreen targets and reads
back the drawable rectangle as two tightly packed planes, BGRA8 then
binary32 depth, totaling eight bytes per pixel. The kernel retains the
private context and 512 by 512 targets across calls until shutdown.

For plain clip-space triangles, `STAGE_TRIANGLES` takes the vertex
pointer pair, count, width, height and previous ticket. An optional
suffix supplies three normalized binary32 RGB components. Zero as
the previous ticket starts with a full color and depth clear. A
continuation requires the current ticket, the same process and the
same dimensions. Each successful draw fence publishes a fresh nonzero
ticket. The serial never wraps.
`READ_TRIANGLES` consumes the ticket and takes the destination pointer
pair, byte count and dimensions. `DISCARD_TRIANGLES` takes just the
ticket. Process exit retires the owner's ticket. An ordinary offscreen
draw, direct WGL presentation or composition of a staged paint invalidates
the previous contents before submission. A stale request cannot
read or discard a newer target.

`PRESENT_TARGET` takes the owner's window followed by the same staging
arguments including RGB. Zero vertices with a null pointer require a
live ticket, as when the application has already flushed all draws.
After checking client eligibility the kernel blits that target or
submits the final draw and blit together. The scanout flush must
complete before the kernel returns the ticket. The published color
remains available to restore the desktop even after the caller
discards its ticket.

`DRAW_TRIANGLES` and `PRESENT_TRIANGLES` can append three words after any texture arguments
to select object-space lighting. These give the low and high pointer words
and a count of 1..=8 records with an optional flag in bit 31.
Each record starts with an increasing, exclusive vertex end divisible
by three. The last end must equal the vertex count. Ten binary32
vectors of four components follow in row order. They hold four
model-view-projection rows, three padded inverse-transpose normal
rows, a light direction, the constant color and a diffuse product.
Constant alpha is one and diffuse alpha is zero.

With bit 31 clear, each record occupies 41 words. With
`TRIANGLE_MULTI_LIGHT` set, every record in the batch occupies 97
words. The additional seven pairs each hold a direction and diffuse
product, with both fourth components zero. WGL zeroes unused pairs.
The kernel checks the count and selected size before copying the
table and validates every record before submission. Each object
vertex contains XYZ, one, normal XYZ and zero. All vertex and
constant components must be finite with magnitude at most 65536.

The pointer forms of both requests capture complete expanded geometry.
The kernel compares each corner with the preceding triangle. Reuse
requires bitwise-equal position, color or normal, and any texture coordinates.
If packing the shared vertices and 16-bit indices reduces the payload,
VirGL draws in the original order using a private index buffer.
Otherwise the draw uses consecutive vertices.

The vertex buffer holds four ranges each for positions with color or
normal and for UVs. The index buffer has four independent ranges.
A range can supply an exact matching prefix, so changing a texture,
UVs or vertex colors can leave other streams resident. Each stream
replaces unpinned ranges in rotation. The kernel updates the CPU copies
only after the upload or draw fence retires. A failed submission
invalidates the ranges and handles. Only the kernel selects buffer
offsets and index values.

For lit lists the private `CREATE_GEOMETRY` request captures immutable
object vertices and optional UVs. It takes low and high vertex pointer
words, a vertex count and optionally two UV pointer words. The count
must be a positive multiple of three up to 3072. The returned nonzero
handle belongs to the calling process and pins the ranges it uses.
Matching ranges can have multiple pins. Up to two handles per process
and three per device leave at least one writable range for ordinary
draws. `RELEASE_GEOMETRY` takes one handle. Process exit releases any
remaining handles. A released handle cannot name a later registration.

`DRAW_GEOMETRY` and `PRESENT_GEOMETRY` replace the vertex pointer with
the handle and a zero word, retain the original count, omit the UV
pointer and require the lighting table. Ownership, count, texture
presence and group boundaries are checked on each submission. WGL
keeps one plain and one textured snapshot per drawable. When assembling
a batch it compares the full vertex and UV streams bit for bit before
reusing a handle. A change to either stream replaces that snapshot.
If registration fails, WGL can still submit the pointer form. Drawable
destruction releases both snapshots.

At `glEndList`, SoftGL records primitive counts, expanded vertex counts
and final state for eligible lit lists. A list can skip command replay
if it sets the shading mode and normal before the first vertex, sets
texture coordinates before that vertex when textured, and contains
only supported primitives, attributes and material changes. Color
commands use ordinary replay. Each reusable definition gets a unique
generation across redefinitions and contexts. A matching sequence
of generations reuses the drawable's registered draw ranges without
reassembling or comparing vertex arrays. Each call still updates current
attributes, material, shading mode and generated primitive queries.
The provider supplies fresh transforms and lighting and selects the
current texture. The kernel constructs the VirGL packet for each batch.

On a shorter or divergent sequence, SoftGL recovers the matching prefix
from the saved object vertices and UVs before completing the new batch.
The same copies support software replay if the renderer rejects the
draw. Deleting a list or reusing its name cannot change pending work.
The drawable counts geometry reuse separately from successful
resident readbacks, accepted direct swaps and software replays of
object-space groups.

For a whole, on-screen top-level client on an unscaled display,
`SwapBuffers` can use `PRESENT_TRIANGLES` during a single active paint.
The private request contains the vertex pointer in two words, vertex
count, client DC, width and height. The kernel checks ownership and
computes the destination from the window. It holds private input or
pinned geometry until the matching `EndPaint` or an earlier operation
that needs the pixels. For `PRESENT_GEOMETRY`, a successful direct
`EndPaint` accepts the frame for execution. Up to two draws using
registered geometry and either no texture or a registered image can
be in flight. The scheduler publishes them in submission order, even
if the later draw finishes first. A third draw waits for a free slot.
CPU access to the direct client drains both slots and restores the
last published color target. Registration, release, pointer uploads
and shutdown also wait for outstanding frames. Creating or releasing
a geometry or image handle can preserve the published color on the GPU.
A staged paint still resolves before a handle change because it can
share upload storage or reference the handle being released. A delayed
device error takes the driver offline and invalidates the desktop frame.
Direct draws with copied vertices still wait for the flush before returning.
Only one client can occupy this path. Its starting buffers must be black
with depth one. WGL keeps the batch for swap-copy semantics
until CPU access requires replay or a full color and depth clear replaces it.

A successful swap saves the sampled texture name, object generation,
filters and wrap modes, or records that texturing was disabled.
Subsequent 2D binds, filter and wrap changes, and texture enable changes
take effect immediately. They can leave the old batch pending, as can
name generation and image uploads to a different object. Defining or
editing the sampled image resolves the batch first. The same saved
sampler applies to hardware and software replay. A partial clear
preserves the unaffected plane. A full unmasked color and depth clear
can discard the batch without transferring either plane.

After a successful untextured swap of lit object groups, the drawable
owns the mesh, transforms and lighting needed to reproduce both planes.
Deleting lists or textures, unbinding the context and deleting it can
leave that swap pending. Binding another context resolves the old
frame first, with software replay if the GPU rejects the draw. Window
destruction can discard the saved swap after the destruction callbacks
return. Other batches, including textured swaps and unsubmitted work,
still resolve before object deletion or unbinding.

Both private triangle requests can append five words for texturing.
The first two pairs are low/high pointers to one binary32 UV pair per
vertex and tightly packed RGBA8 pixels. With mip filtering the second
pointer instead addresses an array of 64-bit pixel pointers, one per
level starting at zero. Each level halves both dimensions, rounding
down and clamping each to one. The final word has the following layout.

| Bits | Meaning |
| --- | --- |
| 0..7, 8..15 | Low bytes of width and height |
| 16 | Linear minification within a level |
| 17, 18 | Clamp S, T to edge |
| 19 | Magnification filter differs from minification within a level |
| 20..21 | Mip selection (0 disabled, 1 nearest, 2 linear) |
| 22, 23 | Width and height high bits for 256 |
| 24 | Use an immutable image handle in place of the pixel pointer pair |
| 25..31 | Reserved, must be zero |

The private `CREATE_IMAGE` request takes the pixel pointer pair and
descriptor with bit 24 clear. The kernel captures the level pointer
table when present and all sampled pixels. It returns a process-owned
handle after the view and all uploads have retired. On a draw with
bit 24 set, the two pixel words hold the handle and zero. The kernel
checks ownership, dimensions and level count. The descriptor supplies
the current filter and wrap modes. Image handles work with both
geometry handles and ordinary vertices. Without an image handle, each
draw captures its own pixels. The kernel captures UVs at geometry
registration or pointer submission. Each UV component must be finite
and in [-65536, 65536].

WGL caches two registrations per share group by texture object generation
and sampled level count. Texture edits, mip generation, mutable
framebuffer access and deletion invalidate that object's registrations.
`RELEASE_IMAGE` takes one handle. Switching between group members
invalidates the private texture-zero registration. Group teardown
releases cached handles and process exit retires any remaining ones.
Two handles per process and three per device leave at least one of the four image slots
available for pointer draws. WGL uses that path if registration fails.

An upload can share an existing slot with identical dimensions, level
count and bytes across every sampled level. On a miss the driver picks
the least recently used unpinned slot and writes complete rows in chunks
of at most 64 KiB. It replaces the view and resource if the level layout
changes. Shutdown releases all slots.

A stationary software cursor can remain over an otherwise eligible
direct client. Each pending frame captures the opaque pixels of the
visible glyph. After the whole client blit the driver draws the clipped
glyph directly on scanout. The private color target remains free of
cursor pixels. On restore the desktop copy receives the overlay and
the cursor saves the latest underlay.
The window and paint snapshot receive only the original client colors.

If another window covers the client, the desktop has pending damage
or the compositor is busy at `EndPaint`, the kernel
renders the captured batch offscreen and reads just the color plane
into the writable client. The normal paint publication then composites
the window and cursor. If a transfer fails during
[`EndPaint`](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-endpaint),
the driver reports the failure and the kernel invalidates the desktop.
USER still retires the paint clip or releases the DC as appropriate.
Partly off-screen clients, nested paints and swaps outside a paint
cannot use this path. WGL still resolves both color and depth when
it needs the framebuffer in application memory.

A clean desktop can keep the published client on the GPU across
queued keys and button-free pointer input.
The cursor can enter, move within and leave the client while a
[replacement paint is staged](../docs/audits/graphics.md#cursor-movement-during-a-staged-paint)
for the same owner, window and region. The driver queues the erase
and redraw against the last published color on the GPU. Rapid
movement can replace a pending cursor destination
before it reaches the screen. A new frame may render offscreen during
a cursor update. Its presentation follows the cursor flush and can
include the latest pending destination. This affects only the visual
update. Before CPU cursor operations resume, the driver finishes
queued work and the desktop restores the published color and
refreshes the saved pixels beneath the current glyph.
If a paint is staged before the first frame is published, both
endpoints must still leave room for every supported cursor shape.
Changing the shape restores the client before replacing the glyph.
Capture, drag, button transitions, lost input and pointer overflow
force a restore before dispatch.
If dispatch requests desktop composition, the kernel restores the
client before presenting the change.

A restore reads the published color into the desktop and window copies,
including an active paint snapshot. An interrupted replacement is
rendered separately into the writable client. Depth stays private to
the rendering path.

The [mesh diagnostic](../docs/DEADCTL.md#intel-offscreen-rendering) links
the shared renderer directly and opts its private surface into GPU
coverage. The diagnostic rejects a frame if any face used software
coverage.

The standard x64 runtime checks the private graphics service for WGL,
Direct3D 9 and the shared Direct3D 10, 10.1 and 11 device. On a
[supported system](../docs/HARDWARE.md#experimental-gen6-application-rendering)
it automatically offloads eligible rendering and compute operations.
The CPU handles the supported subset when the engine is unavailable or
the interface version is unknown. The 32-bit runtime has no GPU callbacks.
No application changes or development services are required.

`TILE_VERSION` takes no words and returns 1 for the current interface
or 0 when unavailable. `RENDER_TILE` takes five 32-bit words. The tag
and calling process's frame address each occupy two words, low word
first. The last word gives the exact input/output frame size. The
kernel captures the descriptor, rechecks engine availability, reads
the input from the frame, validates its geometry or word operations
and prepares the output range before submission. It reports success
only after verified readback and copy to the caller. The layout is
shared with the diagnostic protocol.
The graphics call admits a single small or wide triangle, a signed
raster tile, color planes, RGBA sampling or a scalar or paired word
request. There are no batch commands or caller-selected GPU addresses.
Failures leave the renderer's software path
available. This private operation does not change public adapter types.

The standard x64 provider can keep one immutable 16 by 16 BGRA8 window
per process. The first draw sends inline pixels. On a consecutive match
the provider calls `CREATE_TEXTURE_WINDOW` with the low and high words
of a pointer to 1,024 bytes. The kernel copies them into one zeroed page
and returns a process-owned handle. `RENDER_TEXTURE_WINDOW` appends the
handle to the five tile words and reads only the `LabShade` input from
the frame. Only RGBA sampling tags and the original full output size
are accepted. A changed window releases the handle with
`RELEASE_TEXTURE_WINDOW`. Process exit releases outstanding windows.
Competing calls can send inline data. If creation fails, the provider
keeps using inline tiles. A failed submitted draw is never retried.

The [resource manager](../kernel/src/graphics/memory/gpu.rs) reserves
up to 64 pages of system backing, at most 32 per process, with a
32-page working set for the texture service. Pinning validates the whole
request before displacing idle entries in least-recently-used order.
Eviction preserves the system copy. A closed handle immediately stops
resolving. Its storage and address stay reserved until the last pin
retires. The hardware reads only kernel-generated DMA data.
Vertex and index buffers, mip chains and color and depth/stencil targets
have internal backing layouts. They are not yet bindable as persistent
application resources. See [Gen6 mappings](../docs/HARDWARE.md#experimental-gen6-application-rendering).

The `gen6-coverage` diagnostic runtime adds reporting and exercises
request rejection even when the engine is absent. The standalone
DevLink benchmark retains the development service for older kernels.

Compact requests translate triangles to positive eighth-pixel positions
on a 32 by 32 or 64 by 64 target and exclude possible pixel-center ties.
Other triangles with exact 1/256-pixel positions can use a grid of 64
by 64 tiles. The grid covers up to 4096 pixels per axis from the
integer origin, within the driver's signed coordinate bounds. The
provider translates the original vertices for each tile and uses
the top-left rule at shared edges. All 64 by 64 paths need a 16-page
graphics reservation. D3D9 shifts integer sample centers by half a
pixel for the device and keeps its original interpolation convention.

The renderer also accepts opaque RGB gradients with constant
reciprocal W and exactly representable signed Q16 color planes.
The GPU computes a saturated RGB value per sample. WGL uses this
for smooth untextured colors and a vec4 varying with up to two
uniform additions or multiplications before the fragment output.
Scale and bias may come from ordinary uniforms or uniform blocks.
This path requires one output, exact vertex results and disabled
blending, alpha test and polygon offset. D3D9 can use these colors as fixed-function diffuse
inputs without textures or a pixel shader. The D3D10/11 provider
accepts one full output MOV or a varying times a uniform or literal
power of two with blending disabled. Application depth, stencil,
write masks and the D3D9 combiner remain in the calling renderer.
Nearest sampling accepts exact Q16 texel planes at constant W. At
varying W it requires positive reciprocal W and exact Q16 planes
for U/W, V/W and 1/W. Each source window is translated before
division by subtracting its origin times the reciprocal W plane.
The provider rejects windows near a tap boundary where reciprocal
roundoff could change the nearest texel. Fixed-function GL combines a constant primary
color with each source texel before sampling when Q is one. The
path also handles a direct GLSL texture read, a D3D9 texture
sample and a D3D10/11 point sample from a 2D view,
optionally multiplied by white. The D3D9 provider passes the sampled
bytes through its regular fragment path, including the combiner or
pixel shader, alpha and depth tests, write masks and blending.

Programmable GL and Direct3D 9 through 11 draws can also use up to two
point-sampled results as inputs to a longer fragment shader. Each
result belongs to a specific instruction. The GLSL path accepts
direct sampler uniforms and interpolated UVs before the first
control transfer in a straight-line main entry. D3D9 accepts direct
2D TEXLD instructions with independently declared texture coordinates
and samplers. Direct3D 10/11 accepts
implicit SAMPLE on non-array 2D views with direct input registers,
coordinate swizzles and immediate texel offsets. Neither readback
is used if the second one fails or its coverage differs.

The private renderer can evaluate a complete straight-line color
expression for one output. It accepts a point sample followed by up
to eight component-wise floating-point additions or multiplications.
The other operand can be a draw constant or a sample from the
same pair. Both samples can have their own chain of operations with
constants before a sum or product, for example `a * weightA + b * weightB`.
The two chains, the combining operation and any subsequent operations
share the eight-operation limit. The CPU gathers selected RGBA components, including
replicated lanes, and can negate a sample or constant before
submission. Subtraction uses addition of a negated operand. A
swizzle of an intermediate result reorders the entire chain,
including each constant and both sample selections. Repeated uses
of the second input must select the same signed components and
require an unmodified second input.
GLSL accepts scalar float literals, float and vec4 uniforms, copies
and vector arithmetic in a body of at most 12 instructions.
Direct3D can merge masked writes with matching sample instructions
and matching operation counts in each stage. D3D9 also resolves
local DEF constants.
Saturating instructions, negation of arithmetic results and
incompatible masked writes use the interpreter.
A multiply-add costs two separately rounded operations. Constants
are resolved from the current draw.

The renderer packs covered samples into 256-lane blocks. When the
Gen6 transport supports a second writable register, each channel uses
one request per block, even with separate weights on both samples.
Older transports and diagnostic builds use four additional requests
per block when they must transform the second input first. Every
request counts toward the limit of 4,096 per triangle. Results stay in binary32
until the ordinary output merger.
If a request fails, the whole expression runs in the interpreter
using the completed texture reads. Other programs, including dependent
texture reads, retain the interpreter. Uncovered Direct3D lanes can
still supply quad derivatives. Blending, depth, write masks and queries
remain in the calling renderer.

Bilinear filtering uses the same texture inputs. At constant W it
requires an exact 1/256-texel grid. At varying W it uses the same Q16
planes as nearest sampling. A covered coordinate within 1/262144
texel of a weight transition inside the window keeps the triangle
on the fallback path. The private sampler rounds the weights to the
nearest 1/256 for GL and D3D9 and truncates them for D3D10/11. The
Direct3D software samplers use the same respective rules. GL software
filtering retains floating-point weights. A window includes the extra
row and column needed for the four taps. GL excludes legacy CLAMP
for linear reads. Fixed-function GL accepts RGBA replacement or
modulation by white for linear samples. The Direct3D 10/11 provider
excludes border addressing. D3D9 uses the filter selected by the
triangle footprint for each read. Programmable D3D9 draws filter
bilinear samples in software to preserve fractional channels.
The provider applies address modes to a 16 by 16 source window.
Each RGBA sample retains its own alpha and coverage. GL alpha tests
and blending and D3D10/11 blending can consume direct nearest samples.
Filtered inputs to those operations stay on the CPU to avoid early
rounding. Each sampled level uses destination pieces from 8 to 64
pixels per side with at most 4096 requests per triangle.

The private sampler also generates lower texture levels for GL,
Direct3D 9 and Direct3D 10/11. Each 16 by 16 source window gives
up to 8 by 8 filtered pixels. Dimensions must be even or one, with
at most 4096 submissions per level. Odd reductions, point filtering
and larger jobs use the CPU. The provider checks coverage and the
shared completion sequence before accepting a tile. A failed tile
retires the reduction callback and recomputes the entire level in
software. See [automatic mip generation](../docs/audits/d3d11.md#automatic-mip-generation).

Fixed-function GL, direct GLSL reads, Direct3D 9 and the shared
Direct3D 10/11 path can use mipmapped textures at constant W.
The CPU selects levels and spatial filters from the texel gradients.
GL and Direct3D 10/11 require exact Q16 base-texel gradients.
GL requires a complete chain. Direct3D uses the visible mip range
and applies sampler bias and LOD clamps. Each selected level must fit
the device's texel-plane limits independently. A fractional LOD with
point filtering uses two readbacks with identical coverage. The CPU
interpolates their RGBA values before final quantization. Fractional
bilinear filtering, perspective-dependent LOD and other unsupported
cases keep the ordinary coverage or software path. The x64
Direct3D 11 provider also supports selected integer and binary32 compute tiles.

Named framebuffer draws share the window's completion sequence and
fallback state. A failed request retires that request type for the
drawable, D3D9 device or immediate context. A stale completion retires
all request types. A failed color tile discards all color tiles
before any application writes. A failed mask likewise discards the
whole mask and falls back to software coverage.
The separate `reference-coverage` feature always uses CPU masks
for testing. See [coverage verification](../docs/audits/d3d11.md#shared-triangle-coverage).

The x64 runtime exposes private process counters to `dxdiag`. They count
Gen6 tiles and VirGL triangle readbacks separately. Successful intermediate
VirGL submissions add no readbacks. Rejected submissions and failed
readbacks increment the rejection count. Counter 5 records successful
direct DXGI presents. Counters 6 through 9 cover retained device surfaces
used by D3D9 and WGL. They count accepted command streams, completed
color reads, direct surface presents and rejected submissions or plane
transfers. An extra depth read adds no color read. DxDiag reports
device frames separately from tiles and triangle batches. An interval
with multiple transports has no single counter result. Window
ineligibility adds no rejection. Desktop restoration and GDI copies
are outside these counters. A VirGL host can itself use a software renderer.
A later sequence check or a failed neighboring tile can still force software
rendering. These counts cannot establish GPU utilization or how many whole
frames ran on hardware. Older runtimes can run the tests without counters.

The `dxdiag` Benchmark tab runs two checked chevron views followed by 60
timed draws per graphics API. It measures draw and present calls, excluding
mesh construction and timer waits. DirectCompute runs one validation dispatch
and 60 timed dispatches with staging readback. The tab includes warm-up in
request counts. Text and CSV reports also give separate counts for measured
work. Successful results cover only the tested operations and device profile.

Run `dxdiag /auto` from an interactive desktop for all checks and benchmarks.
The preview windows open and close automatically. Use `/test` or `/benchmark`
instead of `/auto` to run a single phase. Append `/api` and a selector from
the table to run one test. Esc in a preview stops the suite and saves
partial results.

| Selector | Workload |
| --- | --- |
| `d3d9` | Direct3D 9 triangle list from user memory |
| `d3d9i` | Direct3D 9 indexed triangle list with 16-bit indices |
| `gl` | OpenGL fixed-function immediate mode |
| `gl2` | OpenGL 2.0 vertex and fragment shaders with a vertex buffer |
| `gl3` | OpenGL 3.0 vertex array object with indexed drawing and GLSL 1.30 |
| `gl3.1` | OpenGL 3.1 instanced drawing with GLSL 1.40 and two chevrons |
| `d3d10`, `d3d10.1`, `d3d11` | Windowed Direct3D shader draws with readback on the diagnostic device |
| `compute` | DirectCompute 4.1 integer dispatch with staging readback |

The GL version labels identify specific features tested in a WGL context.
They do not certify a complete context version. Programmable GL checks
require the fragment shader to restore red and blue channel order. The
instancing check samples the body and notch of each instance independently.
The indexed tests share 88 vertices and 132 indices for the 44 triangles.

The command reserves new `.txt` and `.csv` files before testing. The default
prefix is `dxdiag-<uptime-ms>-<pid>` at the root of D: when present, otherwise
C:. Set an explicit filename prefix with e.g. `/out "C:\run one"`. Both files
must be new. Progress and diagnostics go to the debug log and available stdout.
The CSV `gpu_activity` column distinguishes software, fallback, CPU reference,
mixed results, missing evidence, GPU readbacks and direct VirGL presents.
The CSV reports `gpu_presents` and `timed_gpu_presents` separately.
Benchmark activity requires a readback or direct present during measured
work. Warm-up rejections also trigger a warning.

Exit flags combine by bitwise OR. A zero result requires every selected test
to pass with GPU activity and no rejections, and both files to save.

| Bit value | Meaning |
| --- | --- |
| 1 | A test failed or the runtime did not support it |
| 2 | A passing test used software, had a rejection or lacked GPU evidence |
| 4 | The user stopped the suite |
| 8 | Report creation or writing failed |
| 16 | Invalid command line |

`opengl32.dll` exposes the Windows 1.1 entry points implemented by the
software renderer. The fixed-function subset supports immediate
geometry, indexed and sequential client arrays, compile-only geometry lists,
modelview, projection and texture matrices, fixed-function lighting, one user
clip plane, scissoring, face culling, alpha and depth tests, RGB masks,
blending and back-buffer readback. Each context owns its array descriptors
and texture bindings. The application owns the client array data until
the draw consumes it. Display lists retain the submitted vertex values.
Legacy state includes linear texture coordinate generation and
vertex fog (linear, exponential and squared exponential). The fog
parameter calls accept scalar and vector inputs. Fog color takes
four components. Fog is approximated at vertices. Layer buffer swaps
support the main plane only.

[Fixed-function lighting](../docs/audits/ioquake3.md#fixed-function-lighting-and-materials)
supports eight independent lights with ambient, diffuse and specular
colors, positional attenuation and spotlight cutoff and exponent.
Positions and directions are stored in eye coordinates at execution.
The model supports scene ambient, local or infinite viewing and
one-sided or two-sided lighting. Material calls set front and back
properties independently, including between vertices. Color material
tracking can override the selected properties of either or both
faces. Diffuse material supplies lit alpha. Clipping interpolates both
face colors before selection. Points and lines use the front color.
Light and material getters return one, three or four components
according to the selector. Color indexes are queryable state on
RGBA drawables. Color-index rendering and separate specular color
remain unsupported. Vertex lighting uses single-precision arithmetic
with approximate powers for specular highlights and spotlights.

[VirGL vertex lighting](../docs/audits/ioquake3.md#directional-lighting-for-immediate-and-array-draws)
can process up to eight directional lights on filled window primitives.
This includes rectangles, immediate vertices and array draws with
constant front material, no specular contribution and at most texture
unit zero. The device transforms normals, optionally normalizes them
and keeps floating-point color through interpolation. The CPU still
transforms positions. Clipping or a material update between vertices
returns the rest of the primitive sequence to CPU lighting. Two-sided
lighting, color material, fog and positional lights also use the CPU.

[Matrix operations](../docs/audits/ioquake3.md#fixed-function-matrix-operations)
load or post-multiply the top of the selected modelview, projection or
texture stack. Calls accept float or double inputs and store single-precision
matrices. Each stack holds up to 32 entries including its initial identity.
The conventional calls use column order. The OpenGL 1.3 transpose forms
and ARB aliases use row order with the same stacks. Queries accept either
order, including for the current server texture unit. The imaging subset
and color matrix remain unsupported.

[Immediate submission](../docs/audits/ioquake3.md#immediate-vertices-and-interleaved-arrays)
accepts the scalar and vector forms of glColor, glNormal, glVertex and
glRect. Vectors are copied at the call. A rectangle emits one quad and
cannot interrupt an open primitive, including on list replay. Conventional
state uses single precision. Floating-point current colors may be outside
the unit interval. glGetDoublev widens supported real state and converts
integer queries directly. glInterleavedArrays accepts all 14 Windows 1.1
layouts in client memory or a bound array buffer. It changes the vertex,
normal, color and selected client texture arrays together. Disabled fields
retain their descriptors and references. Edge flags, color-index arrays
and client attribute stacks remain unsupported.

[Fixed-function multitexturing](../docs/audits/ioquake3.md#fixed-function-multitexturing)
supports eight conventional 2D units. Each has a texture enable, current
coordinates, linear coordinate generation, a matrix stack and a texture
environment. `glActiveTexture` selects server state and the texture binding.
The additional eight shader image units have no conventional coordinate
sets. `glClientActiveTexture` selects the coordinate array for pointer,
enable and query commands. Each vertex array retains its captured buffers.
`glTexCoord` sets unit zero. `glMultiTexCoord` selects an explicit set.
The scalar and vector forms accept short, integer, float and double inputs
and store single-precision coordinates.

Complete enabled units run in increasing order. The environments support
REPLACE, MODULATE, DECAL, BLEND, ADD and COMBINE. The latter supports separate
RGB and alpha functions, scales, operands, environment constants, primary
and previous colors, and direct references to other enabled units' filtered
texels. DOT3_RGB and DOT3_RGBA use the RGB operands. The frame device can
draw two compatible unprojected 2D reads. The first stage can modulate
its texel by primary color before the second multiplies by its texel.
RGB replacement on a format without alpha preserves primary alpha.
Signed RGTC on the first stage uses software. When the first stage
supplies the texel alone, the second supports RGBA products, RGBA sums
and RGB addition with multiplied alpha. The latter covers
GL_ADD on RGBA and luminance-alpha textures and the equivalent
unscaled GL_COMBINE operations on TEXTURE and PREVIOUS.
General combinations, longer cascades and incompatible sampler states use
software. Whole-list device reuse is limited to unit zero.

With a current context, `wglGetProcAddress` resolves the OpenGL 1.3
multitexture commands and ARB aliases, selected OpenGL 2.0 commands and later
buffer, vertex array and framebuffer commands. The version strings report
OpenGL 2.1 and GLSL 1.20, both labelled experimental. The GL extension string
lists `GL_ARB_multitexture` and `GL_ARB_transpose_matrix`.
`GL_NUM_EXTENSIONS` and `glGetStringi(GL_EXTENSIONS, index)` enumerate
the same set. WGL reports its own extensions separately.
A linked program retains its compiled stages across shader deletion.
`glGetAttachedShaders` returns up to the requested number of currently
attached names, including shaders marked for deletion. Detachment
changes this list without changing the linked executable.
Deletion of a current program takes effect after the last context unbinds
the program or is destroyed.
Array pointers capture the array buffer binding. An element buffer makes
the indices argument a byte offset. Buffer-backed reads check the range
against the current storage at draw time. `glGetBufferSubData` supports
bounded readback. `glGetBufferParameteriv` reports size, usage, access
and mapping state. Indexed draws may reuse a transformed vertex within
the same instance of a draw call.

[Pixel buffer objects](../docs/audits/ioquake3.md#pixel-buffer-transfers)
use the ordinary shareable buffer storage. Pack and unpack bindings and
pixel store settings are local to the context. With a buffer bound, the
pixel pointer is a byte offset, including offset zero. The 1D and 2D image,
subimage, texture retrieval and framebuffer read commands check the full
range through the last pixel before transfer. A nonpersistent mapping,
misaligned datum or range beyond storage produces `GL_INVALID_OPERATION`.
Transfers use synchronous CPU access.

`glPixelStorei` and `glPixelStoref` control row length, skipped rows and
pixels, byte swapping and alignment of 1, 2, 4 or 8 bytes. Image height,
skipped images and bitmap bit order are queryable and have no effect on
these 1D and 2D transfers. Color transfers accept unsigned bytes for red, green,
blue, alpha, luminance, luminance-alpha, RG, RGB, BGR, RGBA and BGRA.
RGBA and BGRA also accept unsigned 8:8:8:8 words in either order.
Texture and framebuffer color readback accepts FLOAT for these formats
except luminance and luminance-alpha. A float pack buffer offset must
be divisible by four. Byte swapping applies to individual components.
`glGetTexImage` reads stored 1D and 2D levels before sampling. Compressed image
commands transfer contiguous blocks without compressed pixel store modes.
`glReadnPixels`, `glGetnTexImage` and `glGetnCompressedTexImage` and their
ARB aliases check the supplied byte limit. A negative limit produces
`GL_INVALID_VALUE` and a short buffer produces `GL_INVALID_OPERATION`.
These commands do not provide full context robustness support.

`glDrawArraysInstanced` and `glDrawElementsInstanced` repeat the primitive
sequence with a zero-based instance ID. `glVertexAttribDivisor` sets
per-array attribute stepping. All three commands have ARB aliases. When
the divisor is nonzero, the attribute index is the base instance plus the
integer quotient of the instance ID and divisor. The base instance defaults
to zero. Ordinary draws use instance zero. The [base and indirect draw
checks](../docs/audits/ioquake3.md#base-offsets-and-indirect-drawing)
cover the array and element base-instance commands and signed base
vertices on indexed, range, instanced and multi-draw commands.

`glMultiDrawArrays` and `glMultiDrawElements` submit separate primitive
sequences and skip zero counts. `glDrawRangeElements` rejects a reversed
range and uses the ordinary indexed storage checks. `glIsEnabled` reports
supported fixed-function capabilities, client arrays and primitive restart.
The restart enable and index belong to the context. A matching raw index
ends the primitive before addition of the signed base vertex or attribute
fetch. The resulting vertex index uses 32-bit unsigned arithmetic. DeadOS
rejects a negative result. Fixed restart takes precedence and uses the
maximum value of the element type. It ignores non-indexed draws. With
only custom restart enabled, non-indexed draws compare the index with
`first + n` as observed on the [tested Windows driver](../docs/audits/ioquake3.md#primitive-restart-and-multiple-draws).

Indirect array and element draws read four or five 32-bit words from
client memory or the context's draw indirect buffer. Indexed commands
require an element buffer and count the first index in elements. Multiple
draws accept packed records or a positive byte stride divisible by four.
The count variants and their ARB aliases read a four-byte count from
the context's parameter buffer and clamp it to the caller's limit.
Offsets into command and parameter storage must be four-byte aligned.
The CPU reads the commands before submitting the corresponding draws.
Nonpersistent mappings and active capture destinations cannot supply
commands or counts.
Nonempty commands require vertex counts, instance counts and non-indexed
starts that fit signed 32-bit values. Command records can share storage
with [compute output](../docs/audits/ioquake3.md#opengl-compute-dispatch).

The default vertex array and named arrays each store their element
binding, generic attributes and supported fixed-function array descriptors.
`glGenVertexArrays` reserves a name until its first bind.
`glCreateVertexArrays` creates initialized arrays immediately. The named
commands can edit or query inactive arrays, including array zero.
Deleting the current array restores the default. A named array rejects
non-null client pointers without an array buffer. Deleting a buffer
detaches it from the current array. Other arrays retain the old store
until their final binding is replaced or deleted, even if no attribute
uses it or the buffer name is reused.

[Separate vertex bindings](../docs/audits/ioquake3.md#separate-vertex-bindings)
support 16 attributes and 16 binding points, with byte strides up to
2048 and relative field offsets up to 2047. Each binding supplies one
buffer, base offset, stride and instance divisor. Attributes select
bindings independently. The multi-bind calls validate the complete
range before processing individual entries. An invalid entry leaves
that binding unchanged. A null buffer list restores buffer zero, byte
offset zero and stride 16 while preserving divisors.

A zero binding stride repeats one record. `glVertexAttribPointer`,
`glVertexAttribIPointer` and `glVertexAttribLPointer` instead derive a
tightly packed stride for zero and record the original arguments for
queries. Each restores the attribute's same-numbered binding and resets
its relative offset. `glVertexAttribDivisor` also restores the
same-numbered binding. Use `glVertexBindingDivisor` to change the rate
for all fields on a shared binding.

Generic formats include signed and unsigned 8, 16 and 32-bit components,
fixed 16.16, half, float, double, packed 2:10:10:10 and unsigned 10F:11F:11F.
BGRA component order requires normalized unsigned bytes or packed
2:10:10:10. Pure integer formats sign-extend or zero-extend each
component to 32 bits and fill missing components from (0, 0, 0, 1).
Long attribute descriptors and queries do not imply double-precision
GLSL support.

[Floating attribute setters](../docs/audits/ioquake3.md#current-attributes-and-attached-shaders)
supply context-wide values for disabled inputs. One through four
components accept short, float or double inputs in scalar and vector
forms. Four-component vectors also accept signed bytes and integers
and unsigned bytes, shorts and integers. The N forms normalize by
the positive maximum and clamp the signed minimum to -1, matching
current Windows drivers. This differs from the older signed mapping
in OpenGL 3.1. All forms store single-precision components.
[Pure integer inputs](../docs/audits/ioquake3.md#integer-vertex-inputs)
accept `glVertexAttribI1i` through `glVertexAttribI4i`, unsigned forms,
their vector forms and four-component byte and short vectors.
`glGetVertexAttribIiv` and `glGetVertexAttribIuiv` read the matching
signed and unsigned words. Attribute zero submits a vertex in immediate mode. The integer, float, double and
pointer attribute queries read descriptors from the active array. The
current-value query reads context state instead. Slot zero has no
queryable current position. Legacy attribute aliases on some Windows
drivers differ from this model. See the [vertex input checks](../docs/audits/ioquake3.md#vertex-input-checks).

[Indexed buffer bindings](../docs/audits/ioquake3.md#indexed-buffer-bindings)
support 16 shader storage and eight atomic counter slots with four-byte
offset alignment. Uniform buffers and transform feedback use the same
single and multi-bind calls. A single bind sets the general target too.
Multi-bind preserves the general target, validates the whole span first
and updates valid entries even when another entry fails. A null
buffer list detaches the selected slots.
A base binding tracks store replacement. A range retains its byte
offset and size independently of the current allocation. Indexed
64-bit queries preserve native-width ranges. These targets share the
existing CPU stores. Shader atomic operations remain unsupported.

[OpenGL compute dispatch](../docs/audits/ioquake3.md#opengl-compute-dispatch)
accepts a single GLSL 4.30 compute shader. Each invocation can read
scalar std430 runtime arrays and write one uint or float element.
Supported expressions include scalar uniforms and temporaries, 3D
invocation and work group coordinates, unsigned comparisons for one
early return, arithmetic and unsigned bit operations. Direct and
indirect grids allow up to 65,535 groups per axis, local dimensions
up to 1,024 by 1,024 by 64, at most 1,024 invocations per group and
1,048,576 total invocations. The indirect buffer supplies three packed
32-bit counts at a nonnegative four-byte-aligned offset.

On VirGL2, unmapped uint buffers of up to 65,536 words can stay
on the GPU across consecutive dispatches. The load and store each
traverse a contiguous, word-aligned range in linear global invocation
order with X varying fastest. The ranges may have constant offsets.
A linear uint expression can combine two independently offset ranges
in one dispatch. For a complete write, each source can be a resident
generation or host data. Both inputs may share the same generation or
use a single upload for the same host range. A [partial two-input
write](../docs/audits/d3d11.md#partial-writes-from-two-resident-views)
requires both input ranges and the destination to be resident.
Variable shifts may use the second input as the count. The GLSL
caller must keep counts below the word width. The original operands
and operations remain available for bounded device-loss replay.
Each generation permits 256 steps, eight nested loads in total and
up to 262,144 bytes of local replacement data. Each input view
retains only steps that intersect it. An edit drops steps with no
surviving words in the destination. Copies retain their own source
history, including copies within one buffer. Partly visible operations
keep their original lane indices. See [repeated range edits](../docs/audits/d3d11.md#repeated-range-edits).
A dispatch on disjoint ranges of one retained buffer can transform
the original words into the new range in a single submission.
Overlapping ranges in one buffer must coincide. An early unsigned
upper-bound check may discard a suffix of the grid if no load precedes
the check. A partial destination requires a retained generation so
inactive words can keep their previous values. The supported arithmetic
includes unsigned min and max, subtraction of a second uint expression
or a dispatch constant and multiplication by the flattened invocation
index. An explicit uint conversion of a comparison between two uint
expressions yields zero or one. VirGL lowers all six relations using
a mask and a low-bit extraction when the expression fits the existing
word program. Unsigned scalar plus, negation and bitwise complement
are supported. The planner folds dispatch constants, including
uniforms and group counts, on each dispatch. An unsigned comparison
can select between two uint expressions. Conditional storage reads
are unsupported. Either choice may refer to a value loaded before
the test. A following fixed-function triangle list can fetch tightly packed
RGBA8 colors from that result with a separate position array, identity
matrices, a full window viewport and simple raster state. A tightly
packed float4 position array in a second resident buffer also stays
on the GPU through clipping and perspective division. When the host
supports vertex shader storage, an element array in a third resident
buffer can supply aligned unsigned short or unsigned int indices.
This path requires a nonnegative base vertex and disabled restart.
With resident positions, a tightly packed float2 coordinate array can
replace the color array for one 2D texture on unit zero. This requires
an identity texture matrix, no generated coordinates and a complete
sampler whose environment replaces the entire fragment color.
This includes a complete RGBA level populated by a GPU window copy.
The copy path reverses framebuffer rows on a private surface before
sampling. CPU access can still require a later transfer.
Word-aligned subdata edits and eligible buffer copies can fork a new
GPU version while preserving bytes outside the destination range.
Releasing a name leaves other views of the original version valid.
Explicit CPU reads can suspend the caller while VirGL transfers only
the requested words. The driver checks the generation, destination
mapping and completion stamps before returning those words. After
device loss, a bounded history can reconstruct eligible buffer results
on the CPU. This recovery work is excluded from acceleration counts.

A resident pixel unpack buffer can also supply a whole level-zero
RGBA8 2D image on VirGL2 with compute image stores. The transfer
accepts unsigned RGBA or BGRA bytes with four-byte aligned offsets
after pixel skips. Rows can have padding when the stride is a whole
number of pixels and the selected rectangle fits the buffer. A full subimage update can
reuse the allocation. The driver also accepts up to 32 contained
rectangular updates per definition or whole-image replacement from
[successive resident sources](../docs/audits/d3d11.md#texture-updates-across-buffer-generations).
The base image has its own replay history. Additional donors share a
budget of eight source histories, counting nested loads. Fully covered
updates release their budget once the replacement succeeds. GPU barriers
order storage writes and texture sampling. The image keeps the original
input, operations and ordered rectangles for CPU access after the
buffer changes or disappears. Other pixel layouts, ineligible partial
updates and unsupported devices use the existing transfer path. This does not
expose GLSL image load/store.
See [resident buffer limits](../docs/audits/d3d11.md#resident-uint-buffers).

Other dispatches are synchronous. Reads use the original stores until every
address and result is ready. Missing storage, out-of-range accesses
and nonpersistent mappings fail without partial writes. The runtime
can offload eligible arithmetic to the graphics word provider, including
independent chains with literal or uniform operands on both inputs.
Both chains and their combination share an eight-operation limit.
Addressing and guards stay on the CPU. A device failure replays the
dispatch on the CPU. Shared work group memory,
shader barriers, general control flow, vector storage, graphics-stage
storage blocks and image load/store remain unsupported.

[Immutable buffer storage](../docs/audits/ioquake3.md#immutable-buffer-storage)
supports `glBufferStorage`, `glCreateBuffers` and direct state access for
allocation, transfers, copies, mapping, flushing and buffer queries.
Named calls require an existing object and preserve bindings. Immutable
stores reject reallocation. They permit direct subdata updates only with
`GL_DYNAMIC_STORAGE_BIT`. Readback and server copies do not require this
bit. Copies within one store require disjoint ranges.

Whole-store and range mappings point into 64-byte aligned CPU storage.
One mapping can be live per object across all bindings. It expires on
unmap, successful store replacement, deletion or final share group
destruction. Enable persistent access on both storage and range mapping
to use a buffer during a draw, capture, copy or pixel transfer while
mapped. Ordinary mappings block these operations. Explicit flush offsets
are relative to the mapping. The application must synchronize conflicting
accesses. `glMemoryBarrier` orders the synchronous CPU buffer operations.
The renderer copies draw inputs before device submission. GPU-resident
GL buffer storage and general shader memory writes remain unsupported.

Each context owns its query names. `glGenQueries` reserves names and
`glCreateQueries` creates typed objects with a zero result. A name keeps
its target except that the two Boolean occlusion targets can reuse each
other's names. Deleting an active query frees the name immediately.
Ending the old query discards its result even if the name has been reused.
Results are available synchronously at end through the 32-bit and 64-bit
client-memory getters. `GL_QUERY_RESULT_NO_WAIT` therefore returns the
completed value. Query result buffers and timer queries remain unsupported.

The three occlusion targets share one active slot. `GL_SAMPLES_PASSED`
counts samples surviving coverage, discard, alpha and depth tests even
with color and depth writes disabled. The two `ANY_SAMPLES_PASSED` modes
return zero or one. Occlusion queries require software rasterization.

[Conditional rendering](../docs/audits/d3d11.md#conditional-rendering-and-queued-frames)
uses the completed occlusion or feedback overflow result in the current
context. Wait, no-wait, regional and inverted modes use the whole result.
A discarded draw skips rendering, including clears, pixel rectangles,
framebuffer blits and compute dispatches. Ordinary state changes still
take effect. Display lists record the conditional commands and resolve
the query name at execution. The decision lasts until the matching end
even if the query name is deleted.

[Indexed primitive queries](../docs/audits/ioquake3.md#indexed-queries-and-compatibility-capture)
track generated primitives, complete primitives written and overflow
independently for each of four streams. Ordinary begin and end calls
select stream zero. Only stream zero receives vertex output. The global
overflow query covers every stream. An overflow result stays set until
the query ends, including across captures. Paused draws and incomplete
primitives cannot set it.

Transform feedback captures `gl_Position` and supported user vertex
outputs into CPU buffer storage. Selection takes effect on successful
link. Interleaved records allow 64 components. Separate records allow
four buffers with up to four components each. Indexed ranges require
four-byte alignment. Points, lines and triangles include expanded
strips, loops and fans. Triangle capture also tessellates quads, quad
strips and polygons. A primitive that would overflow any selected range
writes nothing and consumes no space. Vertex-only draws require
rasterizer discard, which also suppresses clears.

The default and named transform feedback objects are local to a context.
Each keeps its indexed buffer bindings, append offsets and the vertex
count from its last completed capture. Named buffer updates leave the
generic binding unchanged. Pausing lets callers switch objects and
programs. Resume requires the original program. Active objects, including
paused ones, prevent deletion of the object, changes to its indexed
bindings and relinking the program. Ending a paused capture commits
the count without resuming draws.

`glDrawTransformFeedback` and its stream and instanced variants use the
current vertex arrays and the last completed count, including during
a new capture. Geometry shaders and device-side capture remain
unsupported. Eligible replay draws use the same device path as array
draws. See the [replay checks](../docs/audits/ioquake3.md#transform-feedback-objects-and-replay).

Blend state supports constant colors,
separate RGB and alpha factors and equations, addition, both subtraction
orders, minimum and maximum. The RGB drawable treats destination alpha
as one and does not store the alpha result.

The GLSL interpreter accepts a subset of 1.10 and 1.20 including numeric
expressions, vectors, square matrices, constant-size arrays, functions,
conditionals, counted loops, 1D and 2D sampling and fragment discard.
Preprocessor conditions are 32-bit integer expressions with the C
operators. An undefined name counts as zero. Selected
1.30 and 1.40 syntax adds stage inputs and outputs, named vec4 fragment
outputs, `texture` for sampler1D, sampler2D and sampler2DShadow,
`gl_VertexID` and, from 1.40,
`gl_InstanceID`. Enabling GL_ARB_draw_instanced also provides
`gl_InstanceIDARB`. See the [instancing checks](../docs/audits/ioquake3.md#instancing-checks).
With `GL_ARB_shader_draw_parameters` enabled, vertex shaders can read
`gl_BaseVertexARB`, `gl_BaseInstanceARB` and `gl_DrawIDARB`. The draw ID
uses the original zero-based multi-draw slot, including skipped records.
It is zero outside multi-draw. Active built-ins appear in attribute
reflection without consuming generic locations. Integer shader inputs
share the interpreter's binary32 precision limits.

From GLSL 1.20, [rectangular matrices](../docs/audits/ioquake3.md#rectangular-matrices)
cover all combinations of two to four rows and columns. The first
dimension is the column count. The interpreter supports matrix and
vector products in both orders, transpose, outer products and
component-wise matrix multiplication. A matrix vertex input needs one
consecutive attribute location per column. From GLSL 1.50, vertex
input arrays use consecutive locations for all elements. For a matrix
array, the stride in locations is its column count. All nine float
matrix setters accept column-major or transposed input. `glGetUniformfv`,
`glGetUniformiv` and `glGetUniformuiv` read one default-block element in
column-major order, including an element of a uniform array.
The bounded `glGetnUniform*` forms require enough bytes for the whole
element. The float and signed getters also have ARB aliases.
The current-program setters and corresponding `glProgramUniform*` setters
accept one to four floats, signed integers or unsigned integers per
element, or a supported float matrix. A named update leaves the current
program unchanged. [Integer uniforms](../docs/audits/ioquake3.md#integer-uniforms)
preserve all 32 bits on upload and matching integer readback. A vector
array update starting at a valid location stops at the last element.

The compiler accepts selected [GLSL 3.30 interface declarations](../docs/audits/ioquake3.md#explicit-shader-locations)
with a plain, core or compatibility version directive. Vertex inputs
and named vec4 fragment outputs can specify `layout(location = N)`.
Earlier shaders can enable `GL_ARB_explicit_attrib_location` for their
supported input and output types. Source locations override API
bindings on each link. The linker reserves active ranges before placing
unbound variables. Overlaps and out-of-range active locations fail the
link. Location values are integer literals, including expanded macros.
These declarations do not change the WGL context versions or the
reported OpenGL and GLSL versions.

From GLSL 1.30 the scalar interpreter accepts `textureSize` and
`texelFetch` with an explicit level relative to the texture base.
The size and fetch coordinate use `int` for 1D and `ivec2` for 2D.
Selected GLSL 1.50 shaders and shaders enabling
GL_ARB_texture_multisample can use `sampler2DMS`. Here `textureSize`
takes no level and the last argument to `texelFetch` selects one sample.
A program cannot use different active sampler types on the same unit.
The interpreter supports
one compiled shader per stage, 16 generic attribute locations and 12
four-component varying slots. Compilation and linking have separate
status and diagnostic logs. Execution is bounded to 65,536 instructions
per invocation. A failed vertex invocation stops the draw and a failed
fragment invocation drops the fragment. Type checking and preprocessing
are partial. Derivatives, math functions, mip selection and line coverage
are approximate.

From GLSL 1.30 the vertex stage accepts signed and unsigned scalar and
vector integer inputs. Both graphics stages preserve 32-bit words through
swizzles, arithmetic, shifts, bit masks and comparisons. Explicit casts
convert between integer and floating values. Integer vertex outputs can
feed transform feedback. [Flat shader inputs](../docs/audits/ioquake3.md#flat-shader-inputs)
use matching `flat out` and `flat in` declarations for signed and
unsigned integers, floats, vectors and arrays of those types.
Integer fragment inputs require `flat`. The original provoking vertex
supplies the value even if clipping removes it. Only the default
last-vertex convention is supported. When fragment integer expressions
are constant over a triangle, the CPU can evaluate them before device
submission. Per-fragment integer operations run in the interpreter.

GLSL 1.40 accepts uninstanced uniform blocks with shared or std140
layout. Both use std140 offsets. GLSL 1.50 adds named instances and
one-dimensional instance arrays. Array access accepts literal indices
and, from GLSL 4.00, dynamically uniform integer indices. The interpreter
does not check uniformity across invocations. Members include bool,
float, int, uint, floating-point and integer vectors, square and
rectangular float matrices and fixed arrays of those types. Matrix order may be specified on a
block or member.
Each stage accepts up to 12 blocks of 16 KiB, subject to the compiler
limits. There are 24 indexed uniform buffer slots with 16-byte offset
alignment. Base bindings follow storage replacement. Explicit ranges
keep their offset and length. A draw needs a sufficiently large store
without a nonpersistent mapping for each referenced block. The provider reports
INVALID_OPERATION if data is unavailable. This is a local guard for
undersized ranges, whose rendering results are undefined in GL.

The program exposes block names, member indices, offsets, strides,
matrix order and per-stage references. Members have no uniform
location. Instanced members use `Block.member` in reflection. Array
elements share member indices and have separate block indices and
bindings. Packed layouts and structures remain unsupported.
See the [uniform buffer checks](../docs/audits/ioquake3.md#uniform-buffer-checks).

Selected GLSL 4.00, 4.10, 4.20 and 4.30 shaders use the same interpreter.
GLSL 4.20 or `GL_ARB_shading_language_420pack` (from 1.30) permits
[`layout(binding = N)`](../docs/audits/ioquake3.md#shader-resource-bindings)
on supported samplers and uniform blocks. The binding is an integer
literal, possibly from a macro. An explicit binding assigns consecutive
slots to array elements. A successful link restores the shader bindings
and initializes unqualified resources to zero. Applications can override
sampler units with `glUniform1i` or `glUniform1iv` and block slots with
`glUniformBlockBinding`. Invalid sampler units fail the entire update.

GLSL 4.30 and shaders enabling `GL_ARB_explicit_uniform_location` accept
[explicit locations](../docs/audits/ioquake3.md#explicit-uniform-locations)
on supported default-block uniforms. There are 4,096 locations shared
by both stages. A matrix occupies one location. Arrays use one per
element. The linker reserves explicit ranges before assigning automatic
ones, including ranges for inactive uniforms. These inactive uniforms
are absent from reflection. Writes to their reserved locations are
ignored. Reads and writes to unassigned gaps fail. Sampler locations
and texture unit bindings are independent. Subroutines, nested arrays
and full 4.x language and context support remain outside this subset.

Eligible fragment shaders run in groups of up to 16 covered samples
from one triangle. The compiler tracks individual components and drops
unused calculations. Partial groups flush before the next triangle.
Loops, indirect indexing, transformed texture coordinates and unsupported
batch operations retain the per-fragment interpreter. Both paths use
the same textures and final color and depth operations.

Surfaces and ordinary texture images are limited to 4096 per dimension.
Each of the 16 programmable units has independent bindings for
TEXTURE_1D, TEXTURE_2D, TEXTURE_RECTANGLE, TEXTURE_2D_MULTISAMPLE
and TEXTURE_BUFFER.
On each of eight fixed-function units, enabling 2D takes priority over
1D. Disabling 2D restores an enabled 1D target on that unit.

[Rectangle textures](../docs/audits/ioquake3.md#rectangle-textures)
have a separate binding, a single level and default linear filtering
with clamp-to-edge addressing. GLSL 1.40 sampler2DRect accepts pixel
coordinates for texture and level-free textureSize and texelFetch.
Eligible draws use the same normalized 2D device sampling path after
coordinate conversion. A resident RGBA8 unpack buffer can define or
update an image, including a subrectangle. Fixed-function rectangle
texturing, integer and shadow rectangle samplers and projected or
explicit gradient overloads remain unsupported.

[Buffer textures](../docs/audits/ioquake3.md#buffer-textures) expose a
whole buffer through `glTexBuffer` or `glTextureBuffer`. The `Range`
variants take a byte offset aligned to 16 and a positive byte count.
A view contains at most 16,777,216 complete texels. The generic buffer
binding and the active unit's texture binding are independent. Changing a store
updates its views. Deleting its name preserves existing views until
they detach or the texture is destroyed.

From GLSL 1.40, `textureSize` and `texelFetch` accept `samplerBuffer`,
`isamplerBuffer` and `usamplerBuffer` without a mip level. The formats
cover OpenGL 4.6 table 8.16. [Integer buffer reads](../docs/audits/ioquake3.md#integer-buffer-texels)
sign-extend or zero-extend 8- and 16-bit components and preserve all
32 bits of wider components in both graphics stages. Missing color
components are zero and missing alpha is one in the sampler's type.
Normalized and floating-point views return floating-point components.
The CPU reads vertex inputs and buffer texels. When a fragment address
is constant over a triangle, the device path can include the fetched
value in its submitted colors. Varying addresses use the interpreter.

[One-dimensional textures](../docs/audits/ioquake3.md#one-dimensional-textures)
use one row per level. Fixed-function sampling uses projected S and
ignores changes in T for mip selection. GLSL `texture1D` and the
`sampler1D` overload of `texture` take a scalar coordinate. A 1D
subregion read requires a zero Y offset and a height of one.
`glFramebufferTexture1D` attaches a level to a framebuffer.
Proxy targets, nonzero image borders, compressed 1D images, 1D arrays
and 1D shadow samplers remain unsupported.

Color textures accept unsigned-byte uploads, partial updates, framebuffer
copies, nearest and linear sampling and supplied mip levels.
[RED and RG](../docs/audits/ioquake3.md#red-and-rg-textures) use eight
normalized bits per stored channel. Sampling and RGBA readback supply
zero for missing color channels and one for missing alpha. These rules
also apply to border taps before filtering. The device sampler uses
expanded texels and falls back for borders it cannot represent.
Texture level queries report component sizes and types for uncompressed
R, RG, RGB and RGBA storage and for RGTC. Uncompressed R and RG color
storage does not yet support integer, signed normalized or floating-point
components.

[Framebuffer texture copies](../docs/audits/ioquake3.md#framebuffer-texture-copies)
support borderless glCopyTexImage1D and glCopyTexImage2D definitions
and bound or named subimage updates. The bound copy commands in a
display list use the texture binding and read framebuffer at execution.
The named copies execute immediately during list compilation.
Pixel pack and unpack buffers do not participate. Definitions require a symbolic
uncompressed format, a mutable destination and, for color, matching
linear or sRGB encoding. Copies can read color, depth or packed depth
and stencil from a single-sample source.

VirGL can keep an in-bounds window copy on the device when it
defines or replaces a whole linear RGB or RGBA level. Further window
copies can update rectangles in that level while it stays resident.
With BGRA sampling, a draw reads the window rectangle directly and
reverses its rows into a private color surface. Single-level samplers
can read that surface directly. A patch follows all earlier users of
the old contents. Deletion submits pending readers before releasing
the surface. Overlapping copies within the window still require an
independent snapshot.
CPU access, mip generation and framebuffer use resolve the captured
bytes. Other formats, framebuffer sources and unsupported devices
use the ordinary read path.

[Immutable texture storage](../docs/audits/ioquake3.md#immutable-textures-and-display-lists)
supports 2D R8, RG8, RGB8, RGBA8, SRGB8, SRGB8_ALPHA8, D16, D24, D32F,
D24S8, D32FS8, linear and sRGB S3TC and all four RGTC formats.
1D storage accepts the same uncompressed formats. Multisample 2D storage
accepts those uncompressed formats at one level. `glTexStorage1D`,
`glTextureStorage1D`, `glTexStorage2D` and `glTextureStorage2D` allocate
the specified levels together. The multisample forms use the existing
sample layouts.
An allocation failure preserves the previous images. Immutable storage
rejects a second allocation or image definition. Subimage edits and
framebuffer writes still update the corresponding levels.

`glCreateTextures` creates typed 1D, 2D or multisample objects immediately.
A name from `glGenTextures` needs its first bind before named access.
Named parameter and level queries, parameter setters, 1D and 2D subimage
uploads and copies, mipmap generation and bounded full or rectangular
reads preserve unit bindings. Compressed reads use complete blocks,
except for a dimension covering the entire level. Texture units accept
`glBindTextureUnit` and `glBindTextures`. Zero resets all three
targets. An invalid name in a valid range leaves its unit unchanged
while the other entries take effect.

TEXTURE_BASE_LEVEL and TEXTURE_MAX_LEVEL select the sampled levels. On
mutable storage a base above the maximum leaves the texture incomplete.
Immutable storage clamps both effective levels to the allocation and
raises the effective maximum to at least the effective base. Queries
return the requested values. For TEXTURE_1D and TEXTURE_2D,
glGenerateMipmap,
glGenerateMipmapEXT and glGenerateTextureMipmap replace the descendants
of the base through the 1 by 1 tail or effective maximum, whichever
comes first. Generation filters color from the previous level at
normalized destination centers.
Depth levels average the previous level's texels in each destination
footprint, then round to the destination precision.
The base and any levels beyond the tail survive. Existing framebuffer
attachments follow the new image at the same level. Generation is
explicit and unsupported during display-list compilation.
RGB window drawables have depth storage and optional stencil. Destination
alpha reads as one.

A context can bind separate read and draw framebuffers. Each named
framebuffer has eight color attachment points, an optional depth
texture level or renderbuffer and an optional stencil renderbuffer.
Color accepts R8, RG8, RGB8 and RGBA8 texture levels and renderbuffers,
including SRGB8_ALPHA8. Clears, draws and blits write only the channels
present in each destination.
RGBA targets retain destination alpha for masking, blending,
sampling and readback. Depth storage uses floats
with quantization for 16-bit and 24-bit targets. Both 32-bit depth
formats use the available float precision. Depth-only rendering requires
all color selectors set to `GL_NONE`. `glReadPixels` supports
`GL_DEPTH_COMPONENT` independently of the color selector.

[Offscreen triangles](../docs/audits/ioquake3.md#offscreen-color-draws)
can use the window's frame transport for single-sample framebuffer
draws up to 2048 by 2048. Up to eight [color outputs](../docs/audits/ioquake3.md#multiple-output-device-draws)
can target textures or renderbuffers. These can also supply [D16 or D32F depth](../docs/audits/d3d11.md#virgl-depth-formats)
or [D24 depth and eight-bit stencil](../docs/audits/d3d11.md#packed-depth-and-stencil).
The device must support the matching depth format. A stencil test
can run alone or with D24 depth, with separate masks, operations and
references for each face. Combining stencil testing with D16 or D32F
depth testing uses software. Eligible draws use
the same fixed-function and GLSL texture combinations as window draws, with
packed or floating-point vertex colors, masked channel writes and destination
alpha where present. Each writable draw slot gets a separate pass with
its linked color, blend state, write mask and original destination.
Every pass starts from the same depth and stencil values. Only the
last pass returns changes to that shared plane. The provider commits
all results together. A failed transfer or unsupported output replays
the projected triangles once against the original attachments.
Active sample queries, sRGB conversion, GLSL draws with alpha testing
and writable slots beyond zero, and offscreen clears use the CPU.

Named renderbuffers support STENCIL_INDEX8, DEPTH24_STENCIL8 and
DEPTH32F_STENCIL8. A combined attachment sets both points. Replacing
one keeps the other alive. For renderbuffers and packed textures, the
[component type query](../docs/audits/ioquake3.md#stencil-component-queries)
reports UNSIGNED_INT for stencil, UNSIGNED_NORMALIZED for 24-bit depth
and FLOAT for 32F depth. Querying the type of the combined attachment
raises INVALID_OPERATION. Separate front and back stencil state covers
the comparison, reference, read and write masks and all eight operations.
Discard and alpha rejection suppress stencil changes. Stencil failure,
depth failure and passage select distinct operations before color writes
and occlusion counting. Clears respect the front write mask and scissor.
`glClearBufferiv` currently supports the stencil selector only.
`glClearBufferfi` clears depth and stencil together.

`glReadPixels` accepts STENCIL_INDEX with unsigned byte, unsigned short,
unsigned int or float and DEPTH_STENCIL with UNSIGNED_INT_24_8 or
FLOAT_32_UNSIGNED_INT_24_8_REV. Packed reads require both planes.
See the [depth-stencil checks](../docs/audits/ioquake3.md#depth-and-stencil-renderbuffers).

Depth textures support DEPTH_COMPONENT16, DEPTH_COMPONENT24 and
DEPTH_COMPONENT32F. An unsized DEPTH_COMPONENT texture uses 24 bits.
TexImage2D, TexSubImage2D and ReadPixels accept depth as unsigned
bytes, unsigned shorts, unsigned integers or floats. CopyTexSubImage2D
reads the bound depth plane for a depth destination. Level queries
report depth size and type.

[Sampler objects](../docs/audits/ioquake3.md#sampler-objects) belong to
a share group. Names from glGenSamplers and glCreateSamplers can be queried
before binding. Each of the 16 programmable texture units can override
the sampling state of its 1D and 2D textures. Binding zero
restores the texture's own settings. Deletion restores them on every
unit using that sampler in the deleting context. Other contexts retain
their bindings until they are replaced. The active and indexed queries report
SAMPLER_BINDING. Multisample reads still address individual samples
directly.

glBindSamplers validates the full range before reading the names. An
invalid name leaves that unit unchanged and reports INVALID_OPERATION.
The other valid names still take effect. A null array clears the range.
The active unit stays unchanged.

Minification, magnification, S and T wrapping, border color, LOD limits,
bias and depth comparison use the effective sampler. Wrap R is stored but
has no effect on a 2D image. Base level, maximum level and depth mode stay
on the texture. Bias is clamped to 16 in either direction when sampling.
Signed and unsigned integer border colors can be stored and queried.
Integer color textures and anisotropy are unsupported.

Retained frames support repeat, mirrored repeat, edge clamp,
[mirror clamp to edge](../docs/audits/d3d11.md#mirror-once-addressing)
and [border colors](../docs/audits/d3d11.md#sampler-border-colors).
GL_MIRROR_CLAMP_TO_EDGE reflects the negative tile around zero.
Coordinates beyond that pair of tiles read the last texel.
VirGL receives the expanded RGBA border with each sampler and can
reuse the texture when only the color changes. Gen6 supports a zero
border. Legacy GL_CLAMP uses edge addressing for nearest filtering.
With two effective linear filters VirGL limits each GL_CLAMP coordinate
to [0, 1] before sampling the border. Mixed spatial filters and linear
GL_CLAMP on Gen6 use software. GL_CLAMP_TO_BORDER supports both filters
on the device. Bias must be exact in signed sixteenths from -8 to 7.9375.
Effective LOD limits within the uploaded range also use sixteenths.
Unrepresentable values fall back to software.
A base-only filter reuses an existing mip chain. A mipmapped filter
requires a copy of the complete visible chain. Content changes and
base or maximum level edits invalidate the copy. With texture LOD queries,
direct replacement and modulation without fog can use the
[shared mip filter](../docs/audits/d3d12.md#virgl-mip-filtering)
even when the two spatial filters differ. Two compatible texture
units can also [filter their mip levels independently](../docs/audits/d3d12.md#independent-mip-filtering-and-limits).

[Packed depth-stencil textures](../docs/audits/ioquake3.md#packed-depth-stencil-textures)
use DEPTH24_STENCIL8 (also for unsized DEPTH_STENCIL) or DEPTH32F_STENCIL8.
TexImage2D and TexSubImage2D accept DEPTH_STENCIL with UNSIGNED_INT_24_8
or FLOAT_32_UNSIGNED_INT_24_8_REV. The first places depth in the high
24 bits. The second uses a float followed by a word with stencil in the
low byte. A depth-only update preserves stencil. CopyTexSubImage2D to a
packed destination reads both planes. Level queries include stencil size.
Either plane can be attached separately or both through DEPTH_STENCIL_ATTACHMENT.
Sampling uses depth alone. Generated mip levels average depth and initialize
the undefined stencil values to zero.

Raw depth sampling uses luminance by default and supports red, alpha
and intensity modes. With COMPARE_REF_TO_TEXTURE enabled, the sampler
compares each depth tap before linear or mip filtering. Fixed-function
sampling uses the projected R coordinate. GLSL supports the two-argument
`shadow2D` and `shadow2DProj` calls and, from 1.30, scalar `texture`
and `textureProj` calls with sampler2DShadow.

On x64 the Gen6 point sampler can fetch depth from direct varying
coordinates. It transports the four bytes of each stored float and
returns coverage separately. The renderer expands the scalar after
readback, before mixing mip levels. The fragment interpreter compares
shadow samples against the interpolated reference, dividing by Q for
projected lookups. Linear depth filters, shadow comparisons across two
mips and unsupported coordinates use software. Fixed-function depth
reads require white modulation, a non-alpha view and comparison off
for device sampling.
See the [depth texture checks](../docs/audits/ioquake3.md#depth-textures-and-shadow-samplers)
and [Gen6 readback evidence](../docs/audits/ioquake3.md#gen6-depth-texture-reads).

GLSL fragment shaders can write `gl_FragDepth`. A static assignment
defers comparison until the scalar shader completes. The rasterizer
clamps the result to [0, 1] and tests it at attachment precision,
without reapplying the depth range. Discard, failed tests and the
depth write mask prevent storage. Sampled inputs can still come
from Gen6. The CPU runs the shader and performs depth testing and
writes. See [fragment depth checks](../docs/audits/ioquake3.md#fragment-depth-writes).

`glDrawBuffers` routes up to eight simultaneous color outputs. Fixed
function colors and `gl_FragColor` broadcast to all selected buffers.
Constant indices into `gl_FragData` select individual outputs. `glBindFragDataLocation` reserves locations for
named outputs on the next link. Output arrays occupy consecutive slots.
`glGetFragDataLocation` returns the linked location of the requested
element. `glGetFragDataIndex` returns zero for a linked single-source
output and -1 for a missing one. GLSL 3.30 permits an explicit index
of zero here. Active output collisions fail linking. Each slot
has a write mask, blend enable and separate RGB and alpha factors and
equations. [Indexed blending](../docs/audits/ioquake3.md#indexed-blending)
uses `glBlendFunci`, `glBlendFuncSeparatei`, `glBlendEquationi` and
`glBlendEquationSeparatei`, including the ARB aliases. The settings
follow the draw slot when attachments change. Non-indexed setters
update every slot. Non-indexed queries read slot zero. Indexed Boolean
and integer queries read one slot. The blend constant remains shared.
Dual-source blending is unsupported. `glClearBufferfv` clears one
color output or the depth buffer without changing the saved clear values.
[Offscreen depth comparisons](../docs/audits/ioquake3.md#offscreen-shader-depth-tests)
use the attachment's row layout, sample index and depth precision,
including when shading a batch of fragments.

`glBlitFramebuffer` copies single-sample color to every selected output
with nearest or linear filtering. Depth and stencil copies require nearest filtering
and matching formats. Scaling, reversed axes and destination scissoring
use the original rectangles. Missing planes are ignored. Overlapping
copies of the same image have undefined results.

[Multisample renderbuffers](../docs/audits/ioquake3.md#multisampled-renderbuffers)
and [2D multisample textures](../docs/audits/ioquake3.md#multisample-textures-and-shader-reads)
store two or four samples per pixel. A request for one or three rounds up.
Zero selects ordinary renderbuffer storage and is invalid for multisample
textures. Window buffers and ordinary 2D textures remain single-sample.
All attachments must have the same sample count and fixed-location setting.
Renderbuffers require fixed locations when mixed with multisample textures.
The two texture targets have independent bindings on each of 16 units
and share the same name space. A multisample texture has one level
and no filtering. Color supports R8, RG8, RGB8 and RGBA8, plus the
corresponding supported sRGB formats for RGB and RGBA.
Depth accepts 16, 24 and 32F with packed stencil on 24 and 32F.

The CPU rasterizer tests coverage, depth and stencil per sample. It
supports sample coverage and inversion, alpha-to-coverage and alpha-to-one.
GL_SAMPLE_MASK intersects the coverage with one 32-bit mask word.
`glGetMultisamplefv` returns positions for the current draw framebuffer
relative to the lower left of the pixel.
Disabling GL_MULTISAMPLE applies center coverage to every sample.
Clears affect all samples subject to scissoring and write masks.

Blits involving multisample storage require equal rectangle sizes and
matching counts when both sides are multisampled. They copy like-numbered
samples, replicate a single source or resolve to one destination sample.
Color resolves average the samples. Depth and stencil use sample zero.
ReadPixels and texture copies from a multisampled read framebuffer fail
with GL_INVALID_OPERATION. Resolve to a single-sample target first.

Named framebuffer attachments expose GL_FRAMEBUFFER_ATTACHMENT_COLOR_ENCODING.
GL_FRAMEBUFFER_SRGB defaults to disabled. When enabled, clears and draws
encode RGB separately for each sRGB destination. Blending decodes the
destination first. A blit decodes the sRGB source before filtering and
encodes each sRGB output after filtering. Alpha and linear attachments
keep their ordinary representation. ReadPixels returns stored color
bytes and texture sampling follows the texture format independently
of this switch. The default window pixel format remains linear.

The drawable area is the intersection of the attachment extents.
Redefining an image changes its storage for all attached framebuffers.
Deleting an attached object detaches it from the bound read and draw
framebuffers. Inactive framebuffers retain their references across name
reuse. Incomplete targets reject rendering and readback. Sampling an
image while rendering into it is unsupported. See the [two-pass
checks](../docs/audits/ioquake3.md#framebuffer-checks).

Precompressed S3TC uploads support RGB and RGBA DXT1 and RGBA DXT3
and DXT5 on TEXTURE_2D. [RGTC1 and RGTC2](../docs/audits/ioquake3.md#rgtc-textures)
support unsigned and signed normalized red and red-green textures.
The sampler preserves negative components through filtering. Floating-point
texture reads return signed values. Unsigned-byte reads clamp to [0, 1]
before conversion. CompressedTexImage2D, CompressedTexSubImage2D
and GetCompressedTexImage accept the core and ARB names. Subimages
start on block boundaries and can end in a partial block at the image
edge. Readback returns the supplied blocks. GetTexLevelParameteriv
and GetTexLevelParameterfv expose width, height, internal format,
border, compression and compressed size. COMPRESSED_TEXTURE_FORMATS
lists the four linear S3TC variants and their four sRGB counterparts.
The general-purpose list omits RGTC.
Compressed levels cannot serve as framebuffer targets. Automatic
compression, ordinary subimage writes into compressed levels and
generation of compressed mipmaps are unsupported.

SRGB, SRGB8, SRGB_ALPHA and SRGB8_ALPHA8 retain encoded bytes.
Sampling converts RGB to linear light before interpolation and leaves
alpha linear. Uncompressed mip generation uses the same conversion and
stores encoded RGB. The same formats support framebuffer attachment.

Texture uploads in display lists, stored border texels, other compressed formats,
general pixel transfer, multisample arrays, cube maps, GLX and installable
client drivers remain unsupported. See the [context sharing limits](../docs/audits/ioquake3.md#context-creation-and-sharing).
See the [Gears comparison](../docs/audits/gears.md) and
[ioquake3 renderer checks](../docs/audits/ioquake3.md#opengl-2-renderer).

The DirectDraw provider exposes the original IDirectDraw,
IDirectDrawSurface and IDirectDrawPalette interfaces. Software modes
include 640x480, 800x600 and 1024x768 in indexed 8-bit color or RGB565.
Exclusive mode applies to a virtual display inside the application's
window. A desktop-sized borderless popup is resized to the display
at the screen origin and restored on mode release. The physical desktop
mode stays unchanged. A primary surface can have one attached back
buffer. Off-screen surfaces use system memory. Locking, flipping and
equal-size copies between distinct surfaces of the same depth support
software drawing, including a single source color key. A surface retains
its attached 256-entry palette. Palette updates redraw an unlocked
primary and take effect on unlock otherwise. GDI presents converted
pixels to the client area. There is no physical display takeover,
vertical blank synchronization or stretching.

DirectDrawCreate followed by QueryInterface exposes IDirectDraw2 and
IDirectDraw4 on x86 and x64. DirectDrawCreateEx exposes IDirectDraw7.
In normal cooperative mode the original draw interface and versions 2,
4 and 7 support X8R8G8B8 off-screen
color images, single-level textures and one primary. Lock accepts a whole
off-screen image or a rectangle and returns the original pitch. Blt
supports equal rectangles on distinct color surfaces from the same parent. A primary Blt
takes a whole source image and a screen rectangle matching the window's
client area. An attached HWND clipper selects the window. Arbitrary
screen writes, primary locks, stretch, flip chains and exclusive modes
are unsupported. The returned surfaces implement their creation
version. Querying a surface for the other version is unsupported.

[Original Direct3D](../docs/audits/d3d11.md#original-direct3d-execute-buffers)
uses the x86 DirectDrawCreate path. Querying a video-memory 3DDEVICE
surface for IID_IDirect3DHALDevice returns a device that shares the
surface's lifetime. IDirect3DViewport accepts centered unit coordinates
with half-width and half-height scales. Materials supply the background
color. Execute takes an attached viewport and an unlocked buffer made
by that device.

Execute buffers use system memory with vertices starting at byte zero.
Supported instructions include render states from the shared renderer,
STATELIGHT for material handles and global ambient color, PROCESSVERTICES
with TRANSFORMLIGHT, TRANSFORM or COPY, independent solid triangles,
SETSTATUS for the status word, forward branches and EXIT. TRANSFORMLIGHT
reads D3DVERTEX positions and normals and uses the lights of the viewport
passed to Execute. Both execution flags accept the tested in-bounds
triangles. Clipping outside the view is unverified. Nonzero vertex and
homogeneous offsets, texture loads, picking, extents, Validate and
Optimize are unsupported.

[Matrix handles](../docs/audits/d3d11.md#execute-buffer-matrices) start
at identity and live on the device. MATRIXMULTIPLY computes source one
times source two, including an in-place result. STATETRANSFORM selects
world, view or projection by handle. SetMatrix updates every selection
of that handle. Deletion leaves its last transform installed. TRANSFORM
and TRANSFORMLIGHT use these matrices. COPY uses screen coordinates directly.
The tested Windows HAL copied a single MATRIXLOAD record and returned
E_FAIL. DeadOS reproduces this result and rejects multi-record loads.
A missing or deleted matrix handle returns E_INVALIDARG in DeadOS.

[Direct3D 2](../docs/audits/d3d11.md#windowed-direct3d-2) uses the x86
DirectDrawCreate path. The HAL takes an original IDirectDrawSurface
with 3DDEVICE in video memory. IDirect3DViewport2 supports SetViewport2,
GetViewport2, material backgrounds and Clear. Typed draws and immediate
batches accept D3DVERTEX, D3DLVERTEX and D3DTLVERTEX. Lighting uses the
shared fixed-function renderer. One opaque texture can be selected with
D3DRENDERSTATE_TEXTUREHANDLE. The supported texture blend modes are
MODULATE, DECAL and COPY. The handle is local to the device and does
not keep the texture alive.

IDirect3DMaterial, IDirect3DMaterial2 and IDirect3DMaterial3 store the color and power fields
of D3DMATERIAL. Background clears read the current diffuse color. Setting
D3DLIGHTSTATE_MATERIAL copies the material into the renderer. Material
texture handles, ramps, swapping texture handles and the original
viewport record on versions 2 and 3 are unsupported.

[Viewport lights](../docs/audits/d3d11.md#legacy-light-objects) on x86
Direct3D 1 through 3 support directional, point, spot and parallel point
sources. Each IDirect3DLight can belong to one viewport of the same
DirectDraw parent. AddLight retains it until DeleteLight or final viewport
release. NextLight enumerates members in insertion order and returns a
reference. An unset light contributes nothing. D3DLIGHT activates on set.
D3DLIGHT2 uses D3DLIGHT_ACTIVE and applies the point or spot range cutoff.
GetLight requires room for the stored record. Direct3D 2 and 3 draw with
the current viewport's lights. Execute and ProcessVertices light on the
CPU. Direct draws can use the [VirGL lighting path](../docs/audits/d3d11.md#virgl-directional-vertex-lighting)
described below. Specular highlights are unsupported.

[Direct3D 3](../docs/audits/d3d11.md#windowed-direct3d-3) uses the x86
DirectDrawCreate path. The HAL takes an IDirectDrawSurface4 color target
with 3DDEVICE in video memory. IDirect3DViewport3 supports attachment,
ordered enumeration, selection and removal. SetViewport2 accepts the
standard clip volume from (-1, 1) with width and height 2. Clear2 clips
to the receiving viewport even when another viewport is selected.

DrawPrimitive and DrawIndexedPrimitive share the Direct3D 7 fixed
function path. Begin copies each packed Vertex. BeginIndexed borrows
the vertex array through End and collects WORD indices. Indexed buffer
draws address the whole IDirect3DVertexBuffer. The HAL can bind an
IDirect3DTexture2 at each of two stages. Load copies a matching single-level texture
from the same DirectDraw parent. This version binds texture interfaces
directly. Texture handles are limited to the version 2 device.

[Direct3D 7](../docs/audits/d3d11.md#windowed-direct3d-7) requires x86,
DirectDrawCreateEx and a window. The HAL device uses one off-screen
3DDEVICE surface in the video-memory pool. The shared renderer handles
DrawPrimitive and DrawIndexedPrimitive with supported XYZ or XYZRHW
flexible vertex formats, WORD indices and zero draw flags. A read-only lock
or copy preserves the device image for presentation. A second device on
that target, switching targets, state blocks and the combined ADDRESS
selector on this interface remain unsupported.

The [two texture stages](../docs/audits/d3d11.md#direct3d-3-and-7-light-maps)
on Direct3D 3 and 7 have independent U and V addressing and filtering.
Both initially select coordinate set zero. Set TEXCOORDINDEX to 1 to use
the second set in a TEX2 vertex. Stage one starts disabled. The device
retains each binding, refreshes the image after writes and shares its
managed copy when both stages bind the same surface. Compatible pairs
use the same base-level device path as Direct3D 8 and 9.

[Direct3D 7 vertex buffers](../docs/audits/d3d11.md#direct3d-7-vertex-buffers)
hold 1 through 65,535 packed XYZ or XYZRHW vertices in CPU memory.
Lock returns the whole buffer. Nested locks must all be released before
Optimize can freeze the data and cache the layout. DrawPrimitiveVB and
DrawIndexedPrimitiveVB take a starting vertex and a vertex count. WORD
indices are relative to that start. The device retains the last drawn
buffer until a successful change of input or device destruction. The
strided draw methods accept separate XYZ, normal, color and texture
streams. Both input paths can submit eligible triangles to VirGL.

ProcessVertices and ProcessVerticesStrided transform XYZ to XYZRHW on
the CPU using the device transforms and viewport. They support diffuse
lighting, copying matching attributes and D3DPV_DONOTCOPYDATA.
Weighted positions, clip and extent operations, generated specular
lighting and hardware vertex processing remain unsupported.

[DirectDraw 7 depth surfaces](../docs/audits/d3d11.md#directdraw-depth-surfaces)
support D16 and D24S8 on both architectures. One matching depth surface
can be attached to a 3DDEVICE color surface. GetAttachedSurface and the
enumeration callback each transfer a reference. D16 locks expose WORDs.
D24S8 locks place stencil in the high byte, as observed on the Windows
reference driver. Depth blits are unsupported.

The x86 HAL captures the video-memory depth attachment at creation.
Deleting or changing the attachment leaves that device's plane in use.
Each depth surface supports one active device. Releasing the device
returns both planes to their original surfaces. Depth tests and writes
and [D24S8 stencil operations](../docs/audits/d3d11.md#packed-depth-and-stencil)
can use the retained device path. A depth-only clear preserves the
latest stencil and color values, including CPU writes.

[Direct3D 8](../docs/audits/d3d11.md#windowed-direct3d-8) is an x86
provider. The factory exposes one windowed HAL adapter and one 32-bit
back buffer. Applications must specify the back-buffer format and use
the default windowed presentation interval. The back buffer belongs to
the device. A held back buffer blocks Reset with D3DERR_DEVICELOST.
TestCooperativeLevel then reports D3DERR_DEVICENOTRESET until a successful
reset. Managed textures survive the resize.

D3D8 shares fixed-function drawing and frame submission with D3D9.
Both expose two simultaneous textures and two blend stages. Stage
zero starts with the diffuse color. Stage one can read the original
diffuse color, the preceding result, the texture factor or its own
texture. Both color and alpha use the preceding result before either
updates it. Disabling a color operation ends the cascade. An active
third stage exceeds the supported count. Temporary result registers
and generated coordinates remain unsupported.

SetVertexShader accepts supported flexible vertex formats. SetIndices
binds the unsigned base vertex with the index buffer. Texture stage
states include address and filter selection. SetRenderTarget changes
color and depth together. A null color keeps the current target and a
null depth detaches the depth surface. CopyRects supports full color
target readback to a same-size system image and unscaled 32-bit color
copies from system memory. Programmable shader handles, state blocks,
volume and cube textures, additional swap chains, multisampling and
exclusive mode remain unsupported.

The x86 and x64 D3D9 providers expose Direct3DCreate9 and Direct3DCreate9Ex
with one adapter and a windowed device. They support a single 32-bit back buffer,
fixed-function vertices, two texture stages, scissoring and alpha blending.

D3D7, D3D8, D3D9 and 9Ex support up to eight active directional lights,
point lights and [spotlights](../docs/audits/d3d11.md#direct3d-spotlights)
in total. Applications can store more definitions using
[nonconsecutive indices](../docs/audits/d3d11.md#direct3d-light-indices).
LightEnable on a new index defines a white directional light, including
when disabling it. Enabling another light at capacity fails without
changing the active set. Reset on 8 or 9 discards light definitions.
ResetEx preserves them.
The provider preserves the original light for GetLight and caches the
normalized spotlight direction and cone cosines separately. Theta and
Phi are full angles in radians. Ambient and diffuse contributions use
the distance attenuation and the cone factor. Emission is independent
of both. Inside the inner cone the factor is one. The tested Intel Windows
driver can extrapolate the transition beyond one in this region.

Direct3D 2, 3, 7, 8, 9 and 9Ex can send object-space normals to
[VirGL](../docs/audits/d3d11.md#virgl-directional-vertex-lighting) with
up to eight active directional lights and a constant material. The
vertex program applies the inverse transpose of the world transform,
optional normalization and diffuse lighting. The draw constants include
ambient and emissive terms. The device rounds each vertex color to
eight bits per channel before interpolation. The CPU still transforms
positions and selects triangles.

This path requires the directional lighting capability, finite bounded
inputs and a fixed-function vertex declaration with normals. Varying
material colors, positional lights, fog and two-texture draws retain
CPU vertex lighting. Eligible triangles can still use VirGL for
rasterization and readback. The CPU computes linear fog.
Specular highlights, range fog and table fog are unsupported.
Present tries a retained device frame when available and otherwise
copies the rendered image to the client DC through GDI. Read-only
render-target transfers through D3D8 CopyRects or D3D9 GetRenderTargetData
keep both copies current for repeated reads and device presentation.
CPU writes and locks take ownership. Device draws invalidate the CPU
copy, and reset detaches surviving planes before reuse. Frame pacing
uses a timer and does not synchronize with physical vertical blanking.

The [9Ex factory](../docs/audits/d3d11.md#windowed-direct3d-9ex)
exposes one progressive desktop mode and the graphics registry adapter
LUID. Devices created through either factory method on that object expose
IDirect3DDevice9Ex and an implicit IDirect3DSwapChain9Ex. The original
Direct3DCreate9 factory only exposes the base interfaces. Ex devices
reject managed textures, vertex buffers and index buffers. Ex surface
creation supports the ordinary single-sample color and depth formats
without sharing or additional usage flags.

On Ex devices Reset and ResetEx replace the implicit surfaces, select
the new back buffer and automatic depth if requested, and restore the
full viewport and scissor. Other state, bound textures, live queries
and external references to earlier surfaces survive. The old back
buffer keeps its own storage until the caller releases it. Reset
reserves replacement storage before dropping bindings and reads back
retained planes that still have callers.

PresentEx accepts a whole frame with zero flags. The synchronous
presenter keeps the requested maximum frame latency and has no
multi-frame queue. CheckDeviceState covers a valid window and
minimization. Partial occlusion, device removal, full screen, FLIPEX,
presentation statistics, GPU priority, resource residency, convolution
and ComposeRects are outside this subset.

Both D3D9 runtimes support full and partial 2D mip chains for
A8R8G8B8, X8R8G8B8, R5G6B5, X1R5G5B5, A1R5G5B5 and A4R4G4B4.
The four 16-bit formats are sampled textures only. Lockable levels keep
the original packed words. Unlock expands the modified area into BGRA
for sampling. Automatic mip generation is unavailable for these formats.
Zero levels without automatic generation requests the complete chain down
to 1 by 1. Each surface retains the texture and shares its level's
lock state. UpdateTexture copies matching levels from system memory
to the default pool, scaling the level-zero dirty region outwards.
The destination may omit the most detailed source levels. The device
accounts for all retained default and managed levels.

D3D9 triangle draws support point and linear spatial and mip filters,
sampler LOD bias, MAXMIPLEVEL and managed SetLOD. With mip filtering
disabled the tested HAL ignores MAXMIPLEVEL. On VirGL, compatible
two-stage draws can use [separate mip filters, bias and level limits](../docs/audits/d3d12.md#independent-mip-filtering-and-limits).
Two stages reading the same texture must agree on sRGB decoding.
A nonzero first level with different minification and magnification
filters requires software. Anisotropy, cube maps and volume textures
remain unsupported.

D3DSAMP_SRGBTEXTURE decodes RGB for A8R8G8B8, X8R8G8B8 and DXT1
through DXT5 before spatial and mip filtering. Alpha stays linear.
Fixed-function and programmable draws keep decoded samples in
floating point through blending. D3DRS_SRGBWRITEENABLE encodes
RGB for A8R8G8B8 and X8R8G8B8 clears and draws. When enabled,
blending reads the destination in linear light and encodes the
result before the write mask. Both switches default to false.
The device reports POSTBLENDSRGBCONVERT. LockRect still exposes
the original bytes. The sampler state does not change stored mips.

DXT1 through DXT5 textures accept explicit mip chains with top-level
dimensions divisible by four. Each tail level retains at least one
block. LockRect returns a byte pitch per block row. UpdateTexture
rounds dirty regions out to block boundaries at each level.
UpdateSurface accepts block-aligned rectangles including short
edge blocks. Lockable levels retain the compressed bytes. Sampleable
levels also count their decoded BGRA pixels against the device budget.
DXT2 and DXT4 keep the supplied premultiplied colors. Render targets
are unsupported. The format query for automatic mip generation returns
D3DOK_NOAUTOGEN and creation with that flag exposes just one level.

For A8R8G8B8 and X8R8G8B8, D3DUSAGE_AUTOGENMIPMAP accepts zero or one requested levels in
the default and managed pools. The texture exposes level zero.
Generated levels count against the same budget as explicit levels.
Point and linear generation are supported, with linear as the default.
Writes to the base or filter changes invalidate generated levels.
GenerateMipSubLevels or the next mip-filtered draw refreshes them.
UpdateTexture copies only the matching source level for these
destinations. See the [mip checks](../docs/audits/d3d11.md#direct3d-9-mip-chains).

Both the 32-bit and 64-bit D3D9 providers expose IDirect3DQuery9
for events, occlusion, timestamps, timestamp frequency and disjoint
intervals. A null creation output tests availability. Zero-byte
GetData calls poll status. End completes synchronously. Completed
results can be read repeatedly, including shorter low-byte reads.
Queries hold their device alive. Classic devices require release before Reset.
A reset blocked by live default resources or queries invalidates
query operations until a successful reset.

The D3D9 occlusion count includes samples surviving coverage, alpha,
depth and stencil tests, regardless of the color write mask. Each
Begin captures an independent baseline. End snapshots the difference
as a DWORD. The CPU counts samples during open intervals. Ending or
releasing the last open query permits device draws again. Event and
timestamp queries flush previously recorded device work before reporting
completion, without requiring color readback.
The [timing and visibility checks](../docs/audits/d3d11.md#direct3d-9-queries-and-command-timestamps)
cover ordinary rendering and the private coverage path.

D3D9 supports 16 vertex streams and 16-bit or 32-bit index buffers.
Each stream has independent offset, stride and binding state. Zero
stride repeats a single record. Indexed programmable draws use
`D3DSTREAMSOURCE_INDEXEDDATA` on stream zero for the instance count
and `D3DSTREAMSOURCE_INSTANCEDATA` on other streams for their divisors.
Each divided stream advances independently from its own byte offset.
Frequencies survive a stream rebind and reset to one on device reset.
The aggregate primitive limit is 0x00ffffff per draw. Nonindexed
frequency division and fixed-function instancing are unsupported.
User-pointer draws accept only stream zero with frequency one.
SetFVF and explicit declarations share one binding. The renderer reads
FLOAT3 or FLOAT4 positions, FLOAT4 transformed positions, packed diffuse
color and up to two selected sets of float texture coordinates.
Each fixed-function stage supports D3DTTFF_COUNT2 for two-component
coordinates on untransformed vertices. Explicit
declarations may include aligned gaps. The layout must fit in the
stream stride. An empty declaration cannot draw.
Indexed draws accept a signed base vertex and validate the index window
and the declared vertex range before rasterization. DrawIndexedPrimitiveUP
clears stream zero and the index binding. Default-pool resources held only by
a device binding are retired on successful reset.

Automatic and explicit depth surfaces accept D16, D24X8 and D24S8 with
one sample. They must cover the color target. D24S8 supports separate
depth and stencil clears, both winding directions, masks and all eight
stencil operations. Depth and stencil tests run after alpha rejection.

The CPU vertex stage accepts subsets of vs_2_0 and vs_3_0 with
POSITION0, NORMAL0, COLOR0/1 and TEXCOORD0 through TEXCOORD7 inputs.
It maps declarations by semantic and supports 256 float constants.
Shader Model 2 has 12 temporaries in each stage. Clip-space position,
diffuse color and the first two UV pairs feed the clipper and rasterizer.
Transformed positions require fixed-function processing.

Both stages accept DEF, MOV, ADD, SUB, MAD, MUL, DP3, DP4, MIN,
MAX, ABS, FRC, RCP, RSQ, LRP, CRS and NRM. The vertex stage also
accepts SLT, SGE and DST. The pixel stage adds CMP and DP2ADD.
The [shader arithmetic checks](../docs/audits/d3d11.md#direct3d-9-shader-arithmetic)
cover register masks, scalar swizzles and the Shader Model 2 limits
of 256 vertex and 64 pixel arithmetic instruction slots.

The ps_2_0 subset works with fixed vertex processing and vs_2_0.
It reads interpolated diffuse color and 32 float constants. A software
vertex processing device can also pair vs_3_0 with ps_2_0.

[Shader Model 3](../docs/audits/d3d11.md#direct3d-9-shader-model-3)
supports programs with 32 temporaries and 512 instruction
slots per stage. The pixel stage can read c0 through c223. Switching
shaders keeps device constants separate from local DEF values.
A ps_3_0 program needs a vs_3_0 partner. POSITION0 supplies clip
coordinates. The rasterizer links COLOR0 and TEXCOORD0/1 by semantic
and checks the requested component masks before a draw. COLOR0 can
carry negative values and values above one. Both stages support
absolute and negated absolute sources and saturation. The pixel shader
can write oC0 in multiple steps and must define all four channels.

Each stage has 16 Boolean and 16 four-component integer constants.
The device retains their values across shader changes. Local DEFB and
DEFI instructions override them within one program. Both 3.0 stages
support IF, IFC, ELSE, ENDIF, REP, LOOP, BREAK and BREAKC with matching
block ends. Static and dynamic branches each nest up to 24 levels.
REP and LOOP share four levels. The vertex stage accepts arithmetic
sources indexed by the loop counter, including signed strides.

The decoder requires initialized components on both sides of a branch
and allows a loop to run zero times. Draw validation limits each loop
to 255 iterations and conservatively bounds expanded code at 65,535
decoded operations per invocation, counting both arms and ignoring
early exits. Unsupported cases include packed semantics, predicates,
subroutines, general relative addressing and vertex texture fetch.

Up to two direct 2D TEXLD instructions can use t0 or t1 in ps_2_0
or an input declared as TEXCOORD0 or TEXCOORD1 in ps_3_0. Each uses
a declared sampler from s0 through s15. The reads can share coordinates,
samplers or textures. Both reads require
bound, unlocked resources distinct from the render target. Dependent
reads are unsupported. The shader receives interpolated diffuse
color without rounding it to bytes at each pixel. Shader colors
stay in floating point until the output merger.
The single color output goes through alpha, depth, stencil and blending.
Unsupported bytecode fails creation. Incompatible stage pairs fail
draw validation. The device does not advertise Shader Model 2 or 3.
Depth locking, W buffers, depth bias, full-screen swap chains and
multisampling remain unsupported. See the
[depth and index checks](../docs/audits/d3d11.md#direct3d-9-depth-and-indexed-draws),
[declaration and shader checks](../docs/audits/d3d11.md#direct3d-9-declarations-and-pixel-shaders)
and [two-sampler checks](../docs/audits/d3d11.md#direct3d-9-two-sampler-shaders).

The three DXGI creation exports accept factory interfaces through
`IDXGIFactory4`. Use zero flags with `CreateDXGIFactory2`. Enumeration
uses the boot graphics registry. `EnumWarpAdapter` selects BasicRender
and `EnumAdapterByLuid` uses the same identifiers as D3DKMT. Adapter
and adapter1 descriptions report zero PCI IDs and memory budgets.
Adapters retain their parent factory. Debug factories, hotplug and
notification registration, output interfaces, window association,
private data storage and hardware D3D drivers remain unsupported.
See the [graphics development plan](../docs/GRAPHICS.md).

#### Direct3D 10 and 11 devices

The [x86 and x64 providers](../docs/audits/d3d11.md#x86-and-x64-devices)
share a CPU test device. The native pointer width determines input layout,
stream output, initial data, mapping and swap chain record sizes. Resource
validation includes all slices, planes, mip levels and decoded copies in
the 512 MiB texture limit. Row and depth pitches must address the final
texel within the process address space.
For `D3D11CreateDevice` and `D3D11CreateDeviceAndSwapChain`, pass SDK 7,
a null software module and zero flags or any combination of
`D3D11_CREATE_DEVICE_BGRA_SUPPORT` and `D3D11_CREATE_DEVICE_SINGLETHREADED`.
Select the CPU device with either
a null adapter and `D3D_DRIVER_TYPE_WARP` or the enumerated software
adapter and `D3D_DRIVER_TYPE_UNKNOWN`. Display-only adapters remain unsupported.

By default, threads can share the D3D11 device and create resources
while the immediate context is rendering. Applications must serialize
commands on that context. With `SINGLETHREADED`, keep all calls on one
thread. `D3D11_FEATURE_THREADING` reports concurrent creation support
and no driver command lists. Deferred contexts remain unsupported.

A null level list with count zero selects 10_1. Explicit lists select
the first supported test profile in caller order (10_0 or 10_1).
The 10_0 profile accepts Shader Model 4.0 bytecode and rejects 4.1.
The combined entry point can return a context alone or create a device
and its windowed chain together. A failed chain creation leaves the
object outputs null.

The D3D11 device exposes `IDXGIDevice` for `GetAdapter` and `GetParent`.
The combined entry point uses the selected adapter's factory for the chain.
DXGI surface creation, residency queries, GPU thread priorities, private
data storage and later DXGI device interfaces remain unsupported.
The device does not implement a full feature level or run Microsoft WARP.
The optional `reference-coverage` and `gen6-coverage` builds are for
private test images.

On VirGL the standard runtime can combine adjacent opaque triangle
lists and strips into one offscreen batch for targets up to 512 pixels
per side. The CPU runs the vertex shader, clips and snaps
positions and evaluates affine pixel colors at the corners. Each
triangle requires equal reciprocal W, normalized colors, alpha one
and vertex depths that round-trip through signed clip space. The draw
requires a single linear RGBA8 or BGRA8 target, full unblended writes,
default rasterizer settings, a viewport inside the target with the
default depth range and writable D32 depth with strict LESS. Geometry
shaders, stream output, stencil and active occlusion or visibility
queries bypass this path. The plain VirGL fragment shader rounds each
interpolated channel to an 8-bit value before the UNORM store.

The immediate context copies the transformed vertices at draw time.
Vertex and index buffers can then change. The context resolves pending
work before changing the bound outputs, rasterizer state, viewports,
scissors, graphics shaders, pixel constants, the sampled view or sampler,
or output state. Copies, maps, texture updates, mip generation, compute dispatch, query
boundaries, `ClearState` and ordinary composition also resolve the
batch. Clears resolve it except for the paired clears after a direct
present described below.

`Flush` submits queued triangles and leaves both planes on the GPU.
Each packet holds up to 3,072 vertices. Additional triangles continue
on the same target. The context retains up to 12,288 clipped vertices
for replay and resolves before a draw would exceed that budget.
Larger draws use software. Resolution reads both planes once and
replaces the previous color and depth only where the nearest sample
passes LESS. A lost ticket, failed transport, excess vertices after
clipping or late incompatible triangle causes software replay of the
buffered triangles in draw order.

A windowed discard swap can present the bound back buffer directly
from VirGL when it matches the full client and has pending eligible
triangles. The opaque batch must start with uniform color and D32 depth
one. [Ordered blending](../docs/audits/d3d11.md#ordered-blending)
and [textured draws](../docs/audits/d3d11.md#ordered-texture-sampling)
can upload the original color and depth. Above 512 pixels on either
axis, [eligible opaque draws](../docs/audits/d3d11.md#large-retained-windows)
also use ordered frames up to 2,048 pixels per side, with or without a
depth buffer. The window must be visible, top-level, wholly on screen,
unobstructed and outside a paint transaction. If desktop drawing
is pending, every damage rectangle must miss the client and the last
published scene must show the whole client at the same origin with
no layer above it covering any part. Touching edges do not overlap.
Pending drawing stays queued. During a compositor publication VirGL
can replace the same retained client if the acquired scene protects
its exact region. Before acquisition this requires unchanged visible
layer footprints and retained display contents. The kernel rechecks
coverage on acquisition and restores the direct color before exporting
an overlapping scene. Other swaps resolve to the
CPU image and use GDI. A direct present retains replay data and depth.
For the opaque batch a subsequent matching color clear followed by a
full depth clear can replace both planes without fetching them. A read or binding change
between the clears resolves the previous draw before applying the color
clear. Desktop pixel access restores the published color separately.

The device also accepts native D3D10 and D3D10.1 WARP creation requests
through `d3d10.dll` (SDK 29) and `d3d10_1.dll` (SDK 32). Both require
`D3D10_CREATE_DEVICE_SINGLETHREADED`. The base
entry points select 10_0 and ignore the BGRA flag. The 10.1 functions
accept 10_0 and 10_1. The ID3D10Device1 interface shares the base device
identity. It exposes a subset of device commands for input layouts,
vertex and index buffers, constants, vertex, geometry and pixel shaders,
rasterizer state, viewports, scissor rectangles, render targets,
clears, draws, uploads and copies.
The resources implement their own 10.x Map, Unmap and GetDesc methods.
Keep resources and shaders alive while bound. The 10.x interfaces
support 2D, array, cube and volume shader-resource views, vertex, geometry and pixel samplers, depth
targets, depth/stencil state and single-source blending. The 10.1 methods
also accept extended shader-resource and blend descriptors. Unsupported
void commands latch a failure visible through GetDeviceRemovedReason.

The device supports ordinary vertex, index and constant buffers.
It accepts single-sample 2D textures in RGBA8 UNORM, BGRA8 UNORM, A8_UNORM,
R8_UNORM, R8G8_UNORM, R10G10B10A2_UNORM, R11G11B10_FLOAT, R16_UNORM,
R16_FLOAT, R16G16_UNORM, R16G16_FLOAT, R16G16B16A16_UNORM,
R16G16B16A16_FLOAT and R32_FLOAT.
These textures support initial data, staging maps, dynamic discard
writes, copies, default-resource updates and render-target clears.
CPU access resolves outstanding device work on the requested resource.

A windowed DXGI discard chain supports one to three RGBA8 or BGRA8
render-target buffers. The base D3D10 creation path rejects a BGRA8
chain. Only buffer zero is accessible. Successful `Present(0, 0)` rotates
the private storage on a multi-buffer chain while keeping existing views
of buffer zero usable. [Status-only presentation](../docs/audits/d3d11.md#discard-chain-status-and-presentation-counts)
with interval zero and DXGI_PRESENT_TEST checks the device and client
without submitting or rotating buffers. GetLastPresentCount starts
at zero, advances on successful real presents and survives resize.
Eligible depthless streamed draws can reuse
the corresponding VirGL surfaces. When an outstanding desktop
publication holds the shared triangle renderer, its client can
wait up to 64 guest milliseconds before revalidation and capture.
The renderer still requires the draw and final flush to retire. The provider can still present
through GDI when direct presentation is unavailable. Resize requires
release of the buffer and its views. A count of zero preserves the
current buffer count. Replacement allocation must succeed before the
old set is released. Flip effects and synchronized intervals remain
unsupported on this path.

Direct3D 10, 10.1 and 11 support [multisampled targets](../docs/audits/d3d11.md#multisampling-and-line-antialiasing)
with 2, 4, 8 or 16 samples per pixel. CheckMultisampleQualityLevels
reports one quality level for RGBA8, BGRA8, A8_UNORM, R8_UNORM, R8G8_UNORM,
R10G10B10A2_UNORM, R11G11B10_FLOAT, R16_UNORM, R16_FLOAT, R16G16_UNORM,
R16G16_FLOAT, R16G16B16A16_UNORM, R16G16B16A16_FLOAT, R32_FLOAT,
D16_UNORM, D32_FLOAT and D24_UNORM_S8_UINT.
Quality zero uses the standard pattern. The standard and center pattern
selectors are also accepted. Multisampled textures require default usage, one mip and
no initial data. Color textures support render-target and shader-resource
binding, separately or together. Bound outputs must agree on sample count
and quality.
Copies require whole matching subresources. ResolveSubresource
averages color into a same-size single-sample default subresource,
using linear light for sRGB. The swap chain stays single-sample.

Direct3D 10, 10.1 and 11 accept BC1, BC2 and BC3 UNORM and UNORM_SRGB,
[BC4_UNORM](../docs/audits/d3d11.md#bc4-unorm-textures),
[BC5_UNORM](../docs/audits/d3d11.md#bc5-unorm-textures) and
[BC4_SNORM and BC5_SNORM](../docs/audits/d3d11.md#signed-bc4-and-bc5-textures) for
single-sample shader inputs and transfers. CheckFormatSupport exposes
the implemented 2D texture, cube, sampling, shader load, mip and CPU access
flags for these formats. It also covers RGBA8 and BGRA8 UNORM and
UNORM_SRGB color targets, the other color targets described below,
their typeless storage formats and the depth families. It reports BUFFER
and IA_VERTEX_BUFFER for the supported [float and normalized](../docs/audits/d3d11.md#compact-vertex-inputs)
and [integer](../docs/audits/d3d11.md#integer-vertex-inputs) vertex formats.
Only R16_UINT and R32_UINT also report IA_INDEX_BUFFER.
On a base D3D10 device, queries for B8G8R8A8_UNORM and B8G8R8X8_UNORM
return E_FAIL and clear the flags.

[R10G10B10A2_UNORM color targets](../docs/audits/d3d11.md#packed-rgb10a2-color-targets)
store red in the low ten bits, then green and blue in ten bits each and
alpha in the high two bits. R10G10B10A2_TYPELESS storage requires explicit
UNORM render-target and shader-resource views. Shader loads, filtering,
blending and write masks preserve the component widths. The UINT variant
is available for vertex inputs and typed buffers only.

[R11G11B10_FLOAT color targets](../docs/audits/d3d11.md#packed-r11g11b10-float-color-targets)
store three unsigned floats in one 32-bit word. Red occupies the low
11 bits, green the next 11 and blue the high 10. Reads supply alpha 1.
Source alpha can weight the blend. Writes clamp negative values to zero,
truncate excess fraction bits and saturate finite overflow. Positive
infinity, NaNs and representable subnormals retain their classes.
Filtering, mip generation and resolve operate on the decoded channels.
Views must match the typed storage. Depth-stencil binding and comparison
sampling are unsupported.

[A8_UNORM color targets](../docs/audits/d3d11.md#a8-unorm-color-targets)
store one alpha byte per sample. Shader reads return
`(0, 0, 0, alpha / 255)`. The alpha write mask and alpha blend
equation control stores. Filtering, mip generation and resolve operate
on alpha. Views must match the typed format. R8_TYPELESS storage cannot
back an A8_UNORM view. Depth-stencil binding and comparison sampling
are unsupported.

[R8_UNORM color targets](../docs/audits/d3d11.md#r8-unorm-color-targets)
store one byte per sample. Single-sample rows have one byte per pixel
even at odd widths. Shader reads return `(red / 255, 0, 0, 1)`.
The red write mask controls stores. Mip generation and resolve average
the stored codes and round ties to even. R8_TYPELESS storage requires
explicit R8_UNORM views. Depth-stencil binding and comparison sampling
are unsupported.

[R8G8_UNORM color targets](../docs/audits/d3d11.md#r8g8-unorm-color-targets)
store two bytes per sample, red followed by green. Shader reads return
`(red / 255, green / 255, 0, 1)`. Write masks and blending operate on
each channel independently. Mip generation and resolve average the
two byte values separately and round ties to even. R8G8_TYPELESS
storage requires explicit R8G8_UNORM views. Depth-stencil binding
and comparison sampling are unsupported.

[R16_UNORM color targets](../docs/audits/d3d11.md#r16-unorm-color-targets)
store one normalized red component in two bytes per sample. Only the red
write mask enables a store. Source alpha can still weight the blend.
Mip generation and multisample resolve average the stored values and
round once to the nearest even integer on ties. R16_TYPELESS storage
requires explicit typed views. A texture can request color or depth
output binding. Requesting both returns E_INVALIDARG.

[R16_FLOAT color targets](../docs/audits/d3d11.md#r16-float-color-targets)
store one binary16 red component per sample. Shader reads return
`(red, 0, 0, 1)`. Filtering, blending, mip generation and resolve use
32-bit floats. Stores round toward zero and clamp finite overflow to
the largest finite value of the same sign. Signed zero, infinities,
representable subnormals and the NaN class survive conversion.
R16_TYPELESS storage accepts explicit R16_FLOAT color views. R16_FLOAT
does not support depth-stencil binding or comparison sampling.

[R16G16_FLOAT color targets](../docs/audits/d3d11.md#r16g16-float-color-targets)
store two binary16 components per sample, red in the low 16 bits and green
in the high 16 bits. Shader reads return `(red, green, 0, 1)`.
Write masks, filtering, blending, mip generation and resolve operate on
each channel independently using the R16_FLOAT conversion rules.

[R16G16_UNORM color targets](../docs/audits/d3d11.md#r16g16-unorm-color-targets)
use the same channel order and supply the same missing blue and alpha
components. Shader reads divide each code by 65,535. Writes clamp each
enabled channel to the unit interval. Mip generation and resolve average
the two channels independently, rounding once with ties to even.

R16G16_TYPELESS storage requires explicit R16G16_FLOAT or R16G16_UNORM
views. Typed resources require matching views. Neither color format
supports depth-stencil binding or comparison sampling.

[R16G16B16A16_FLOAT color targets](../docs/audits/d3d11.md#r16g16b16a16-float-color-targets)
store four binary16 components in RGBA order, eight bytes per sample.
All four channels support independent write masks and retain values
outside the unit interval. Filtering, blending, mip generation and
resolve operate in 32-bit floating point before conversion to binary16.

[R16G16B16A16_UNORM color targets](../docs/audits/d3d11.md#r16g16b16a16-unorm-color-targets)
use the same eight bytes per sample. Shader reads divide each stored
component by 65,535. Writes clamp each enabled component to the unit
interval. Mip generation and resolve average the stored codes separately
for each channel, rounding once with ties to even.

R16G16B16A16_TYPELESS storage requires explicit FLOAT or UNORM views.
The view selects the interpretation of the stored bits. Typed resources
require matching view formats. Neither color format supports depth-stencil
binding or comparison sampling. Swap chains remain limited to RGBA8 and BGRA8.

[R32_FLOAT color targets](../docs/audits/d3d11.md#r32-float-color-targets)
store the red component as a 32-bit float. Clears, draws and blending
preserve values outside the unit interval. Shader reads supply zero
for green and blue and one for alpha. Mip generation and resolve
average floating-point values. Single-sample color textures support
partial region copies. R32_TYPELESS storage accepts an explicit
R32_FLOAT color view or a D32_FLOAT depth view according to the bind
flags. Requesting both output bindings returns E_INVALIDARG.

For [shader-readable depth buffers](../docs/audits/d3d11.md#depth-textures-and-comparison-sampling),
use default usage and both depth-stencil and shader-resource bind flags.
Each view specifies its own typed format.

| Texture storage | Depth-stencil view | Shader-resource view |
| --- | --- | --- |
| R16_TYPELESS | D16_UNORM | R16_UNORM |
| R32_TYPELESS | D32_FLOAT | R32_FLOAT |
| R24G8_TYPELESS | D24_UNORM_S8_UINT | R24_UNORM_X8_TYPELESS |

[D16_UNORM](../docs/audits/d3d11.md#d16-depth-buffers) stores two bytes
per sample. A typed depth texture accepts a default depth view.
Use R16_TYPELESS for shader-readable depth or staging readback. The
R16_UNORM view returns the stored value divided by 65,535 in red, zero
in green and blue and one in alpha.

Depth reads return depth in the red component and ignore the stencil
byte. Multisampled views can load individual samples. Copies of depth
textures require whole matching subresources. Binding the depth
view as an output unbinds overlapping shader views. An overlapping
shader view bound while the depth output is active stays null.
Disjoint mips and slices remain available. Read-only depth views,
stencil shader views and depth resolves remain unsupported.

Typeless textures require an explicit typed view in the same family.
A typed texture retains its format. Maps and compatible copies preserve
stored bytes. An sRGB shader view converts RGB to linear light before
filtering. An sRGB target blends in linear light and encodes the result
on write, including clears. Uncompressed mip generation follows the
shader view format. Alpha stays linear. The swap chain still requires
an ordinary UNORM format.

The top level of a compressed texture must have both dimensions
divisible by four. Map returns the original blocks and a byte pitch
per block row. Subresource boxes start at block boundaries and can
end at the logical mip edge. Every nonempty mip occupies at least one
block. Dynamic textures have one slice and one level. Shader inputs
keep decoded texels alongside the compressed data. BC1 through BC3
decode to RGBA8. Each eight-byte BC4 block stores red for 16 texels.
BC5 adds an independent eight-byte green block. UNORM views preserve
16-bit precision through filtering. BC4_SNORM and BC5_SNORM compare
the signed endpoints before mapping both -128 and -127 to -1. They
preserve the exact interpolated fractions until conversion to shader
floats. Shader reads supply zero for missing color channels and one
for alpha.

BC4_TYPELESS and BC5_TYPELESS shader inputs support both UNORM and
SNORM views within their own family. Each interpretation uses a
separate four-byte decoded word per texel. Typed inputs keep only one
decoded chain. Writes refresh affected blocks in every chain before
shader access. The compressed bytes, decoded chains and padding all
count toward the 512 MiB limit. The device rejects compressed render
targets and automatic generation of compressed mipmaps.

The immediate context executes a subset of Shader Model 4.x DXBC vertex,
geometry and pixel programs. It decodes ISGN, OSGN and SHDR records.
The [graphics register limits](../docs/audits/d3d11.md#graphics-input-and-output-registers)
depend on the shader model. Vertex inputs, vertex outputs and geometry
inputs each have 16 registers in SM4.0 and 32 in SM4.1. Geometry
outputs and pixel inputs have 32 in both models. Pixel shaders can
write eight color registers and depth. SM4.1 also supports coverage.
Each stage has
[32 temporary registers](../docs/audits/d3d11.md#larger-graphics-programs).
The decoder accepts up to 4,096 executable instructions per stage,
excluding declarations and the final unconditional RET. Scalar and
vector immediates are stored with the program as needed. All three
stages support masked writes to temporaries and outputs.

Each stage has independent [constant buffers](../docs/audits/d3d11.md#graphics-constant-buffers)
at b0 through b13. Setting a range preserves the other slots. Each
buffer supports up to 4,096 four-component vectors. Slots are fixed.
Vector indices can be immediate or [computed by the shader](../docs/audits/d3d11.md#dynamic-constant-buffer-indexing).
Computed indices require a dynamic declaration and an initialized temporary
component, optionally added to an immediate base within the declaration.
Missing buffers and reads beyond the bound data return zero. An unknown
declaration length uses the same 4,096-vector limit. Indexable temporary
arrays and D3D11.1 constant buffer offsets remain unsupported.

Each graphics or compute program may also declare one
[immediate constant buffer](../docs/audits/d3d11.md#immediate-constant-buffers)
of 1 to 4,096 four-component vectors in the bytecode. The shader owns
the data independently of bound buffers. Reads accept a fixed index,
an initialized temporary component or their sum. Fixed indices and
immediate bases must be within the table. A computed index beyond
the table returns zero.

Vertex and geometry outputs can pass [packed fields](../docs/audits/d3d11.md#packed-floating-point-varyings)
of type FLOAT32, UINT32 or SINT32 to the next shader stage. Each scalar
or vector occupies one to four consecutive components of one register.
The semantic name, index, component type, register and component mask
must match across stages. Declarations may read just part of an input.
Vertex input elements still use separate registers and pixel color
outputs still require float4.

Integer pixel inputs require [constant interpolation](../docs/audits/d3d11.md#flat-shader-inputs)
(`nointerpolation`). Floating-point fields also support this mode.
All declared components of a pixel input register use one interpolation
mode, including any packed system values. Every pixel and sample gets
the exact bits of the primitive's first non-adjacent vertex, even if
clipping removes that vertex. With a geometry shader the order is the
emitted order. The three edges of a wireframe triangle share its leading
vertex. Stream output retains each vertex's individual values.

The [graphics arithmetic instructions](../docs/audits/d3d11.md#geometry-shader-arithmetic)
MOV, ADD, MUL, MAD and DIV accept negation, absolute value and negated
absolute value. All five and MOVC support result saturation. FTOI and
FTOU accept the same floating-point source modifiers, truncate toward
zero, clamp to the destination range and convert NaNs to zero.
ITOF and UTOF convert signed and unsigned 32-bit words to floats.
Only ITOF accepts two's-complement source negation. None of the four
conversion instructions accepts saturation.
The pixel stage supports DERIV_RTX, DERIV_RTY, LD, SAMPLE, SAMPLE_L,
SAMPLE_D and SAMPLE_B.
The [geometry stage](../docs/audits/d3d11.md#geometry-shader-primitives)
accepts points, lines and triangles. With
[adjacency](../docs/audits/d3d11.md#geometry-shader-adjacency), a line
has four input vertices and a triangle has six. Each input array must
match the declared primitive, which must also match the input assembler
at draw time. A geometry MOV inside a loop can read `v[rN.component][register]`
if validation proves every vertex index is within that primitive.
Other indices must be immediate.

The shader emits a point list, line strip or triangle strip independently
of its input topology. It must declare a maximum of 1 to 12 vertices and
write every output component before each EMIT or EMITTHENCUT. A cut
or the end of an invocation discards any incomplete primitive. CUT has
no effect on points. Validation checks container bounds, declarations
and operands. It does not check the DXBC checksum.

All three stages support [integer arithmetic](../docs/audits/d3d11.md#integer-shader-arithmetic).
IADD, INEG, IMAD and UMAD wrap at 32 bits. IMIN and IMAX compare
signed values. UMIN and UMAX compare unsigned values. IADD, IMAD,
IMIN, IMAX and IMUL accept two's-complement source negation.
IMUL and UMUL write the high and low words of signed and unsigned
64-bit products respectively. UDIV writes the quotient and remainder.
Both are `0xffffffff` for a zero divisor. Either result of a two-output
instruction may be null. The decoder requires distinct destinations
with matching masks when both are live. All components read their
original source values before either write.

All three stages support [bitwise instructions](../docs/audits/d3d11.md#bitwise-shader-instructions).
AND, OR, XOR and NOT operate on raw 32-bit components. ISHL shifts
left and USHR shifts right, filling with zeros. ISHR shifts right
and copies the sign bit. Shader Model 4.x uses the low five bits of
one shift count for all components. These operations allow swizzles
and masked writes and reject source modifiers and saturation.

All three stages support [integer comparisons](../docs/audits/d3d11.md#integer-shader-comparisons).
IEQ and INE compare all 32 bits. ILT and IGE use signed ordering.
ULT and UGE use unsigned ordering. Each selected component receives
all ones for true or zero for false. The operands accept swizzles
without source modifiers. Integer comparisons reject saturation.

All three stages support [floating-point comparisons](../docs/audits/d3d11.md#floating-point-shader-comparisons)
and MOVC. EQ, NE, LT and GE write all ones for true and zero for false
in each selected component. They treat both signs of zero as equal and
flush subnormal operands to zero without changing the source registers.
Only NE returns true when either input is NaN. MOVC selects its first
value when any bit of the corresponding condition component is set.
Both comparison operands and both MOVC values accept negation, absolute
value and negated absolute value. The MOVC condition accepts a swizzle.

All three stages accept [DP2, DP3 and DP4](../docs/audits/d3d11.md#graphics-shader-dot-products).
Each dot product reads the first two, three or four components after
swizzling both sources. Either source can use negation, absolute value
or negated absolute value. The interpreter accumulates in component
order, flushing subnormal inputs and intermediate results to signed
zero. The optional `_sat` modifier clamps the sum to [0, 1] and maps
NaN to zero. The result fills every selected destination component.
All three graphics stages can declare a nonempty subset of an ordinary
float4 input. Every component read must be declared.

Graphics and compute shaders support component-wise [SQRT, RSQ, MIN and MAX](../docs/audits/d3d11.md#shader-square-roots-and-normalization)
with the same floating-point source modifiers and optional saturation.
These operations flush subnormal inputs to signed zero. SQRT preserves
the sign of zero and RSQ returns infinity with that sign. Negative
nonzero inputs to either root produce NaN. MIN and MAX select the
numeric operand when only one input is NaN. For opposite signed zeros
MIN returns negative zero and MAX returns positive zero.

All graphics stages and compute support [EXP, LOG and SINCOS](../docs/audits/d3d11.md#shader-exponentials-logarithms-and-trigonometry)
with floating-point source modifiers and optional saturation. EXP
computes two raised to the input power. LOG computes the base-two
logarithm, returning negative infinity for either zero and NaN for
negative nonzero inputs after flushing subnormals. SINCOS takes radians
and writes sine first and cosine second. Either destination can be null.
Two live destinations must be distinct and use the same mask.
Saturation applies to both results. Without saturation, signed zeros
produce sine with the same sign and cosine equal to one. Infinite
angles give two NaNs.

All graphics stages and compute support [rounding and fractional parts](../docs/audits/d3d11.md#shader-rounding-and-fractional-parts)
with source modifiers and optional saturation. ROUND_NE rounds to the
nearest integer with ties to even. ROUND_NI, ROUND_PI and ROUND_Z round
toward negative infinity, positive infinity and zero. These four operations
preserve the sign of a zero result. FRC subtracts the floor, returning a
value in [0, 1) for finite inputs and NaN for infinities and NaNs.
Subnormal inputs flush to signed zero before all five operations.
Pixel shader MAD also accepts immediate scalar and vector operands.

All three stages support [nested branches](../docs/audits/d3d11.md#structured-shader-branches)
with IF_Z or IF_NZ, an optional ELSE and a matching ENDIF. The scalar
test examines all 32 bits of an immediate, input, initialized temporary
or constant buffer component. Geometry shaders can also test
SV_PrimitiveID directly.
IF, LOOP and SWITCH share a nesting limit of 16 levels. All three stages
support [early RET and conditional RETC](../docs/audits/d3d11.md#early-shader-returns).
RETC_Z and RETC_NZ use the same scalar tests as IF. Programs must end
with an unconditional RET. Calls remain unsupported.

All three stages accept [SWITCH and ENDSWITCH](../docs/audits/d3d11.md#graphics-shader-switches).
Each invocation selects a CASE by matching the original 32-bit word
against distinct immediate values. An optional DEFAULT can appear
anywhere. Without a match or DEFAULT, execution resumes after ENDSWITCH.
Adjacent labels may share code. A nonempty case cannot fall through
to another label. [Per-case returns with sample coverage](../docs/audits/d3d11.md#sample-frequency-returns-inside-a-switch)
have a known difference from the tested Windows WARP build.

[Bounded loops](../docs/audits/d3d11.md#bounded-graphics-shader-loops)
use LOOP and ENDLOOP. BREAK exits the innermost switch or loop.
CONTINUE targets the innermost loop. BREAKC and CONTINUEC use the
same zero and nonzero tests as IF.
The decoder tracks exact integer values through MOV, integer arithmetic,
comparisons, bitwise logic and shifts. It rejects loops unless it can
bound the program to 4,096 instruction steps, including repeated loop
tests. Inputs and constants from buffers may cause earlier exits.
They cannot supply the only bound. Geometry shaders must also stay
within their vertex limit across all iterations.

Vertex and pixel shaders must write every declared output component,
including depth and coverage, before each possible return. After
ENDIF, ENDLOOP or ENDSWITCH, a component counts as initialized if every path
reaching that point defines it. A returned pixel keeps its outputs
and skips all later instructions.

Within loops and varying branches, derivatives and implicit texture gradients
cannot use a temporary or a dynamically indexed constant as their
source. Validation treats a read through a varying index as a varying
value. A varying return extends the derivative
restriction to the rest of the program. Direct inputs remain available
for gradients, including values from neighboring pixels that returned.
Validation conservatively treats a vector result as varying if any
component depends on interpolated data.

Direct3D 10, 10.1 and 11 share stream output on both architectures.
`CreateGeometryShaderWithStreamOutput` accepts supported geometry
bytecode or vertex bytecode describing the preceding stage. Stream zero
captures complete primitives before clipping, including when the pixel
shader and render targets are unbound. Capture expands both pass-through
and geometry shader strips into lists. The odd triangle of each pair
keeps its leading vertex and exchanges the other two. StartComponent
is relative to the named field. A capture must fit in that field even
when another field shares the register. One buffer can combine
components, gaps and trailing padding. Multiple output buffers allow
one element per slot with inferred strides. The declaration uses at
most 64 components, four slots and a 2048-byte stride.

`SOSetTargets` replaces all output bindings. A byte offset resets the
buffer's filled size. UINT_MAX resumes appending across draws and
unbinds. If one required buffer is absent or full, none receives any
part of that primitive. Outputs displace conflicting inputs. After
unbinding, `DrawAuto` uses the filled size, input offset and stride of
the vertex buffer at slot zero. Capture runs on the CPU. Subsequent
draws use the same raster paths as explicit draws. Signature-only
blobs and multiple geometry streams are unsupported.

The Direct3D 10, 10.1 and 11 devices support event queries,
occlusion counts and predicates, stream-output statistics and overflow
predicates. The 10.x methods live on the asynchronous object. The
11 methods use the immediate context. On VirGL an event can remain
pending after End. GetData returns S_FALSE until the recorded batch
retires. Other queries still complete synchronously at End.
GetData accepts the exact result size or a zero-byte status poll.
Predicate hints are valid only on occlusion predicates and prohibit
GetData. Timestamp and timestamp-disjoint queries return a tick
count and a frequency with a discontinuity flag, respectively.
Pipeline statistics and per-stream query types are unavailable.

Direct3D 9 through 11 use the system performance counter for timestamps.
They record command completion, including CPU execution and any wait
for Intel or VirGL readback. The renderer reports
a disjoint interval if the frequency changes or the clock goes
backward. These timings do not isolate GPU execution time.

Stream statistics count complete primitives written and total primitives
requested before clipping. Occlusion counts samples that survive
coverage, the sample mask and depth and stencil tests. A bound depth target can
receive a depth-only pass with no pixel shader or color target.
Overlapping query intervals use independent baselines. Predication
skips supported draws, dispatches, copies, updates and clears when
the predicate equals the bound comparison value. ClearState drops the
binding. The query object retains its completed result until reissued.

`Draw`, `DrawIndexed`, `DrawInstanced` and `DrawIndexedInstanced` accept
point lists and line or triangle lists and strips with or without adjacency.
Without a geometry shader, stream output and rasterization use only
vertices 1 and 2 of each adjacent line or 0, 2 and 4 of each adjacent
triangle. A triangle strip with adjacency needs six vertices for its
first triangle and two more per subsequent triangle. A lone trailing
vertex cannot change the last triangle's neighbors.
The assembler accepts up to 16 attributes in SM4.0 or 32 in SM4.1 across 32 input
slots and optional R16_UINT or R32_UINT indices. In strips the all-ones
index restarts assembly before applying the base vertex. Each instance
starts a fresh strip. Incomplete primitives at the end of a draw or strip
are discarded. Each slot has its own stride,
offset and per-vertex or per-instance classification. Appended offsets
follow declaration order within each slot. All elements of a slot must
agree on the step rate. Per-vertex elements require rate zero. Per-instance
elements start at StartInstanceLocation and advance every InstanceDataStepRate
instances. Rate zero holds the starting record fixed. The device limits a
draw to 1,048,576 vertices or indices across all instances. Indirect draws
remain unsupported. At feature levels 10_0 and 10_1 the D3D11 device
rejects [indirect argument buffers](../docs/audits/d3d11.md#indirect-argument-buffers)
with E_INVALIDARG, including validation-only calls.

Each vertex attribute supplies one register. The vertex shader may
declare one through four float, uint or int components starting at x.
The input layout determines the stored width and how the assembler
expands each component to 32 bits.

| Vertex element type | Components |
| --- | --- |
| 32-bit FLOAT, UINT or SINT | R, RG, RGB or RGBA |
| 16-bit FLOAT | R, RG or RGBA |
| 8-bit or 16-bit UNORM, SNORM, UINT or SINT | R, RG or RGBA |
| Packed | R10G10B10A2_UNORM, R10G10B10A2_UINT and R11G11B10_FLOAT |
| 8-bit BGR on D3D10.1 and D3D11 | B8G8R8A8_UNORM and B8G8R8X8_UNORM |

Elements align to their byte width up to four bytes. Appended elements
round the previous end up to the new alignment. Each element must fit
within the first 2,048 bytes of its record. An unbound stream or a read
that extends beyond the buffer supplies zero for every stored component.
Missing components default to zero except w. Integer formats supply
the integer word 1 for a missing w. Other formats supply 1.0, including
BGRX, which ignores the stored X byte.

The assembler sign-extends SINT and zero-extends UINT. A shader
declaration with a different component type reinterprets the register
bits. Numeric conversion requires a shader instruction. Multiple
semantics sharing a vertex input register remain unsupported.

The vertex stage accepts scalar unsigned SV_VertexID and SV_InstanceID
in the x component of separate input registers. These inputs count toward
the vertex input limit and need no layout elements. A shader using only
generated inputs can run with a null layout and no vertex buffers.
SV_VertexID is the draw-local ordinal for a non-indexed draw and the
unadjusted index for an indexed draw. SV_InstanceID starts at zero for
each draw. StartVertexLocation, BaseVertexLocation and StartInstanceLocation
affect buffer addressing separately from these IDs.

The assembler supplies a 32-bit unsigned
[SV_PrimitiveID](../docs/audits/d3d11.md#primitive-ids) starting at zero
for each draw and each instance. Every complete primitive advances the
counter, including degenerate and culled triangles. Strip cuts preserve
the counter. Without a geometry shader the pixel shader receives this
ID unchanged across clipping, wireframe edges and samples.

A geometry shader can copy the generated ID from its dedicated
`vPrim` input with MOV. When a geometry shader is active, a pixel shader
reading SV_PrimitiveID requires a matching scalar output. It receives
the leading vertex's value for each emitted primitive. Stream output
captures the separate values written for all vertices.

Vertex, geometry and pixel shaders accept explicit
[typed buffer views](../docs/audits/d3d11.md#typed-graphics-buffer-loads)
on ordinary and raw-capable shader resource buffers. Each stage has
independent slots t0 through t127. The D3D11 context retains each
view and getters return caller-owned references.

The supported vertex element formats above also report SHADER_LOAD.
Buffer declarations use FLOAT for floating-point and normalized formats,
SINT for signed integers and UINT for unsigned integers. The return
type must be uniform across all four lanes. Typed graphics views do
not extend compute shader or unordered access view support.

LD reads the unsigned element index in the address's x component,
relative to FirstElement. NumElements must be positive and the
entire view must fit. An index outside the view zeros the stored
components and preserves the format's missing-channel defaults.
A null slot returns four zeros. Binding the buffer for compute writes
or stream output clears all its graphics shader views, even for
disjoint ranges. Rebinding them during output leaves those slots null.

All three graphics stages support unfiltered LD from the single-sample
color Texture2D views above. Integer x and y select a texel. The w lane
selects the mip relative to MostDetailedMip. A null view returns four
zeros. An invalid mip or texel position zeros the stored components
and preserves defaults for missing components, including alpha one
for BC4 and BC5 UNORM and SNORM. Binding an overlapping render target
clears the affected shader resource views. A conflicting read binding
stays null. Disjoint mip ranges can be read and written in one draw.

For [multisampled color views](../docs/audits/d3d11.md#multisampled-shader-reads-and-alpha-to-coverage),
Texture2DMS.Load selects one sample without resolving. Texture2DMSArray.Load
also takes a view-relative slice in the third coordinate. Pixel shaders
at model 4.0 use a fixed sample count and literal index. Model 4.1
vertex, geometry and pixel shaders also support a count determined by the view,
runtime indices and GetDimensions with a sample count. Fixed counts
must match the bound texture. Loads apply a signed texel offset before
checking bounds and decode sRGB through the selected view. Missing
views and out-of-range coordinates return zero. DeadOS also returns
zero for an invalid sample index, whose result Direct3D leaves
undefined. Filtered reads and compute access to these views remain
unsupported.

Texture2DArray storage supports up to 512 slices of RGBA8, BGRA8, A8_UNORM,
R8_UNORM, R8G8_UNORM, R10G10B10A2_UNORM, R11G11B10_FLOAT, R16_UNORM,
R16_FLOAT, R16G16_UNORM, R16G16_FLOAT, R16G16B16A16_UNORM,
R16G16B16A16_FLOAT, R32_FLOAT, BC1 through BC3, BC4 and BC5 UNORM
and SNORM or the
[depth formats](../docs/audits/d3d11.md#depth-texture-arrays) above.
Multisampled arrays support color and depth formats only.
The device limits the allocation to 512 MiB including subresource
padding. Single-sample color and compressed arrays support default
and immutable shader inputs and staging transfers. Each slice contains
a complete mip chain. Initial data, mapping, updates and region copies
use subresource index mip + slice * resource mip count. Whole-resource
copies require matching mip counts and array sizes. Multi-slice dynamic
textures remain unsupported.

Direct3D 10, 10.1 and 11 share [Texture1D and Texture1DArray](../docs/audits/d3d11.md#one-dimensional-textures)
storage for uncompressed formats. At feature levels 10.0 and 10.1 the
limits are 8192 texels and 512 slices. Each subresource is a single
row. Uploads ignore both pitches and D3D10 Map writes a single pointer.
Shader views select mip and slice ranges. Color and depth output views
select one mip and a range of slices. Automatic mip generation requires
a power-of-two width and the same creation flags as a 2D color texture.
Dynamic inputs require a single mip and slice. Block compression and
unordered access views remain unsupported.

The shader reads U and, for an array, a separate slice index. Texel
offsets and filtering apply along U. Array selection never affects the
LOD. GetDimensions returns the view-relative width, array count for an
array and visible mip count. The 1D and 2D resource interfaces remain
distinct even when both textures have a height of one.

Direct3D 10, 10.1 and 11 support [Texture3D](../docs/audits/d3d11.md#volume-textures)
for uncompressed color shader inputs, render targets and transfers. Each dimension is
1 through 2048 and the full allocation must fit the 512 MiB limit.
Each mip is one subresource. Width, height and depth halve independently
to a minimum of one. Zero requested levels selects the full chain.
Uploads, updates and maps distinguish row pitch from the byte distance
between depth planes. Region copies accept a source box and destination Z.
Default and immutable shader inputs, single-level dynamic inputs and
unbound staging volumes share the same layout.

A Texture3D shader view selects a contiguous mip range. GetDimensions
and Load use view-relative levels. Sampling uses normalized U, V and W,
independent address modes, signed texel offsets and point or linear
filtering. Linear spatial reads combine eight neighbors per mip.
Both implicit and explicit gradients include the depth axis. A render-target
view selects a mip and a contiguous range of W planes. The default view
covers mip zero. A WSize of UINT_MAX selects all remaining planes in the
chosen mip. Geometry shader layer indices are relative to the view.
Overlapping shader inputs conflict at mip granularity, including when
the output covers only part of that mip.

GenerateMips requires default usage, both shader-resource and render-target
bindings and the GENERATE_MIPS resource flag. The CPU filters successive
levels within the shader view, averaging along each axis that still has
more than one texel. The volume generator requires power-of-two dimensions.
Volume shader reads also use the CPU. Compressed volumes, comparison
sampling and volume unordered access views remain unsupported.

Direct3D 10, 10.1 and 11 support [cube maps](../docs/audits/d3d11.md#cube-map-textures).
Each cube uses six square, single-sample faces in +X, -X, +Y, -Y, +Z, -Z
order. Feature level 10.0 requires exactly six faces. At feature level
10.1, [cube map arrays](../docs/audits/d3d11.md#cube-map-arrays) fit up
to 85 complete cubes in the 512-slice limit. The default shader view
of a typed texture covers every mip of every complete cube. It uses
TextureCube for one cube and TextureCubeArray for two or more.
As observed on Windows build 26100, extra faces remain accessible
through Texture2DArray views.

An explicit TextureCube view selects the first six faces. A
TextureCubeArray view can start at any First2DArrayFace and spans
NumCubes groups of six consecutive faces, all with the same mip range.
UINT_MAX selects every complete group from that face onward. The
array dimension is preserved even for one cube. Texture2DArray views
can select subsets for reading or rendering. Binding a face for output
evicts a cube input only when both the face and mip ranges overlap.

Cube samples project a direction onto the face with the largest
absolute component, resolving ties in Z, Y, X order. Point sampling
stays on that face. Linear filtering reaches adjacent faces regardless
of sampler address modes and shares the missing corner tap equally
among the three meeting faces. Implicit and explicit gradients project
onto the selected face before mip selection. GetDimensions reports
the visible width, height and mip count. The array lane is zero for
TextureCube and holds the visible cube count for TextureCubeArray,
matching the tested WARP runtime. Shader Model 4.1 samples an array
using a fourth coordinate rounded to nearest even and clamped to
the view. Only the direction affects gradients. Filtering stays in
the selected cube. Both cube view types reject LD and static offsets.

Default-usage arrays accept render-target or depth-stencil views selecting
one mip and a contiguous range of slices. The default view of a typed
texture selects mip zero and every slice. ClearRenderTargetView and
ClearDepthStencilView clear all selected slices. Simultaneous targets
must match in width, height, visible slice count, sample count and
sample quality. Multiple outputs may use the same resource when their
subresources are disjoint.

The geometry shader can select a [render target array slice](../docs/audits/d3d11.md#render-target-array-index)
per primitive with SV_RenderTargetArrayIndex. The leading vertex selects
the same relative slice in each color and depth view. An absent or out-of-range
index selects the first visible slice. When a pixel shader reads the
index from the geometry shader, it receives the original value unchanged
across the primitive.

An array shader view selects a contiguous range of slices and the same
mip range on each slice. The array dimension remains present for a
single visible slice. All three graphics stages use the third coordinate
as a view-relative slice. Outside either range, integer LD uses the
same defaults as Texture2D, including alpha one for BC4 and BC5.
Filtered samples round the slice to nearest even and clamp it to the
view, independently of sampler addressing. Only U and V affect gradients
and filtering. Both mip contributions come from the same slice.

All three graphics stages can query a Texture2D view with GetDimensions
(RESINFO). The unsigned mip index is relative to MostDetailedMip.
The result holds width, height, zero and the view's level count before
swizzling. A mip outside the view returns zero extents while preserving
the count. A null binding returns zero extents and zero levels. The
interpreter supports unsigned, floating-point and reciprocal floating-point
results. Reciprocal mode inverts only width and height, yielding positive
infinity for zero extents. Texture2DArray queries return the visible
slice count in the third component for a valid mip and zero for an
invalid mip. Reciprocal mode leaves this count unchanged. Buffer queries remain unsupported.

Texture2D loads and samples accept one static signed offset from -8 to +7
on each axis. A load adds the offset before checking bounds. A filtered
read applies the offset in texels of each mip before address resolution,
including both levels of a trilinear sample. Buffer loads reject offsets.

All three graphics stages can use SampleLevel with normalized coordinates
and an explicit mip level relative to the view. Each stage has independent
sampler slots s0 through s15. GSSetSamplers and GSGetSamplers select
ranges of geometry slots. The D3D11 context retains the samplers, getters
return caller-owned references and ClearState releases the bindings.
A null sampler uses linear filtering across texels and levels with
clamp addressing.

D3D10 and D3D11 share the rasterizer. The default state
treats clockwise triangles as front-facing, culls back faces and clips
depth to the homogeneous volume. A rasterizer state can change the
winding, cull either face or neither, disable depth clipping, enable
scissoring and apply constant or slope-scaled depth bias with a signed
clamp. Wireframe triangles draw the surviving portions of their three
original edges. They retain the triangle's facing and depth bias.
Clip boundaries and internal edges from triangulation stay hidden.

Points cover a one-pixel square and aliased lines use the directed
diamond exit rule. Some fractional endpoints have [different coverage
on WARP](../docs/audits/d3d11.md#points-lines-strips-and-wireframes).
Aliased lines interpolate along the major axis. With MultisampleEnable
set, a line covers a 1.4-pixel-wide rectangle. Otherwise
AntialiasedLineEnable selects a center-based filter that scales the
source alpha before blending. Both modes also apply to wireframes.
Points and independent lines use front-face stencil operations, ignore
culling and receive no depth bias. Patch draws remain unsupported.

Multisampled draws use software coverage. Triangle coverage uses the
target's sample positions except at feature level 10_0 with
MultisampleEnable clear. In that case the center result applies to
all enabled samples. Depth, stencil, blending and writes operate on
each passing sample.

Shader Model 4.0 and 4.1 pixel shaders accept floating-point inputs with
[centroid interpolation](../docs/audits/d3d11.md#centroid-interpolation).
Triangles and quadrilateral lines use the pixel center when all samples
are covered. For partial coverage they use the lowest covered sample
index after applying the state sample mask, before depth, stencil or
shader coverage tests. An uncovered helper pixel uses the center with
a full state mask and the first enabled sample otherwise. The centroid
stays fixed across sample invocations. Center and centroid inputs
support both perspective correction and noperspective interpolation.

The [SV_Position pixel input](../docs/audits/d3d11.md#pixel-shader-position)
provides render-target X and Y, including the viewport origin, at the
pixel center or centroid. Shader Model 4.1 also supports evaluation
at the current sample. Center coordinates have a half-pixel offset.
Z includes the viewport depth transform and applicable depth bias
before depth-buffer quantization. W is the reciprocal of the
screen-linear interpolation of 1/W. All four components use the
same evaluation point. Helper pixels receive their own coordinates
for derivatives.

The [SV_Depth pixel output](../docs/audits/d3d11.md#pixel-shader-depth-output)
replaces rasterized depth before depth and stencil tests. Shader Model
4.0 and 4.1 accept this scalar alone or alongside color. The shader must
write every declared output. Direct writes to `oDepth` support MOV,
MOVC, ADD, MUL, MAD, DIV, SQRT, RSQ, MIN, MAX, ITOF, UTOF, FRC, EXP,
LOG, SINCOS and the four ROUND instructions with scalar operands.
DP2, DP3 and DP4 can also write their scalar result directly to `oDepth`.
The output merger clamps depth to the selected viewport's depth range
before conversion to D16_UNORM, D32_FLOAT or D24_UNORM_S8_UINT. The depth write
mask still applies. At pixel frequency one value applies to all covered
samples. Sample-frequency invocations can supply distinct depths.
Coverage and the resulting depth and stencil tests determine occlusion.
Conservative depth outputs remain unsupported.

Pixel shaders support [DISCARD](../docs/audits/d3d11.md#pixel-shader-discard)
with a scalar zero or nonzero bit test, including shaders that declare
no outputs. Any matching test suppresses all color, depth, stencil and
occlusion changes for that invocation. The lane continues executing
to supply derivatives to adjacent pixels. At sample frequency the
discard affects only the current sample. This supports scalar and
vector HLSL `clip()` within the supported instruction subset.

The [SV_IsFrontFace pixel input](../docs/audits/d3d11.md#pixel-shader-facing)
is an unsigned scalar with all bits set for a front face and zero
for a back face. Solid and wireframe triangles use the same winding
and FrontCounterClockwise state as culling and stencil tests. Points
and independent lines always face front. Facing stays constant across
the primitive, including when packed alongside SV_SampleIndex.

At feature level 10_1 a Shader Model 4.1 pixel shader can request
[sample-frequency shading](../docs/audits/d3d11.md#sample-frequency-shading)
by declaring the unsigned SV_SampleIndex input or a sample-qualified
floating-point varying. The index starts at zero, even on a single-sample
target. Sample-qualified inputs use the target sample position with
perspective correction unless marked noperspective. Ordinary inputs
stay at the pixel center. Each active sample index uses a separate
2 by 2 pixel group for derivatives and can write only its own sample.
This covers triangles, points and quadrilateral lines.

A Shader Model 4.1 pixel shader can write an unsigned
[SV_Coverage mask](../docs/audits/d3d11.md#pixel-shader-coverage-output)
alone or alongside color outputs. The scalar output accepts MOV, MOVC,
integer arithmetic, bitwise instructions, integer comparisons and
floating-point comparisons. These instructions require scalar sources
when writing coverage. Either result of IMUL, UMUL or UDIV can supply the mask.
Its bits intersect primitive coverage and the sample mask before depth,
stencil and occlusion tests. All color targets share the result.
At sample frequency only the bit for the current index applies.
Writing SV_Coverage disables alpha-to-coverage.
SV_Coverage as an input requires Shader Model 5.0 and remains unsupported.

AlphaToCoverageEnable uses the alpha of pixel shader output zero
to select a mask shared by all targets. It intersects that mask with
primitive coverage and the sample mask before depth, stencil and
occlusion tests. The original source alpha remains available for
blending. Intermediate values use a 4 by 4 spatial dither. At sample
frequency each invocation tests its own bit of the resulting mask.

The context stores up to 16 viewports and 16 scissor rectangles.
Each setter replaces its array as a unit. At feature levels 10_0 and
10_1 viewport origins and dimensions truncate toward zero. Negative
origins are allowed. With no viewport, or with scissoring enabled and
no rectangle, no samples pass.
Scissors exclude the right and bottom edges. A null output array
queries the count. Otherwise getters copy the available prefix, return
its length and zero any remaining entries within the 16-slot limit.
`ClearState` unbinds the rasterizer object and clears both arrays.

The leading vertex of each emitted primitive can select a
[viewport and scissor](../docs/audits/d3d11.md#viewport-array-index)
with SV_ViewportArrayIndex. Its unsigned value selects the same slot
in both arrays, including the viewport's depth range. An omitted index
or a value of 16 or greater selects slot zero. An unbound slot within
the 16-slot limit stays disabled. The pixel shader sees the original
index with constant interpolation. The viewport and render target
indices may occupy separate components of one register. Stream output
addresses each scalar by semantic and component zero.

The device supports homogeneous clipping and perspective interpolation.
The output merger accepts [eight simultaneous render targets](../docs/audits/d3d11.md#eight-simultaneous-render-targets).
SV_Target0 through SV_Target7 select the corresponding slots. Any slot
can be null. OMSetRenderTargets replaces all slots and clears conflicting
shader resource views. OMGetRenderTargets returns a caller-owned reference
for each non-null view it retrieves.

[Ordered device passes](../docs/audits/d3d11.md#device-passes-for-multiple-render-targets)
can draw to disjoint single-sample color views in any of the eight
slots. They support the frame transport's linear eight-bit formats.
The pixel shader must write its outputs independently using full
registers. Supported sources include literals, constant buffers,
perspective inputs, power-of-two scales and direct component-wise
products of two inputs. Each writable output gets a separate pass
with its own mask and blend state. The original depth and stencil apply to every pass.
The draw resolves before returning. Only a complete set of results
can update the application views. A late failure replays the clipped
triangles once on the CPU. Sampling, discard, shader depth, active
occlusion queries and multisampling use software for these draws.

The pixel stage samples multiple uncompressed or BC1 through BC5
Texture2D views with normalized coordinates.
PSSetShaderResources and PSGetShaderResources operate on ranges of t0
through t127 independent of vertex and geometry bindings.
Each binding retains its view and getters return caller-owned references.
Each sample selects its own texture, sampler and coordinate pair. Each
axis independently supports wrap, mirror, clamp, border or mirror-once
addressing. Mirror alternates direction on successive tiles. Mirror-once
reflects at zero and clamps at the far edge. Each out-of-range tap uses
the [linear sampler border](../docs/audits/d3d11.md#sampler-border-colors)
before filtering. The typed view supplies zero for absent RGB channels
and one for absent alpha. An unbound view still reads as zero.

Minification, magnification and mip filtering independently support
point or linear sampling. After bias and sampler limits, a positive
LOD selects minification and zero or a negative LOD selects magnification.
This choice precedes restriction to the view's mip range, even for
a single visible level. Mip selection then uses the nearest level or
interpolates between levels with the same spatial filter on both.
Minimum and maximum filters remain unsupported.
All three graphics stages accept explicit LOD from a scalar literal or
a component of a constant, input or temporary register. A geometry input
uses an immediate vertex and register index. Pixel shaders can use SampleBias
to add a per-pixel scalar to the gradient-derived LOD. The sampler bias
also applies before the sampler and view limits.

The pixel shader runs in even-aligned 2 by 2 groups. Uncovered and
depth-rejected pixels supply values for derivatives without writing color.
Each implicit sample derives one pair of gradients from the current UVs
across the top row and down the left column. UVs may be calculated by
arithmetic or an earlier texture read. SampleGrad takes two normalized
gradients per pixel. Both paths estimate isotropic LOD from the larger
gradient length in texels. Anisotropic filtering remains unsupported.

GenerateMips accepts power-of-two UNORM, R11G11B10_FLOAT, R16_FLOAT,
R16G16_FLOAT, R16G16B16A16_FLOAT and R32_FLOAT color textures with default usage,
render-target and shader-resource binding and the generation flag.
It processes each visible array slice independently, from the most
detailed mip in the view to the last visible level.
UNORM four-tap averages round ties to even per component, including
the two-bit alpha in R10G10B10A2_UNORM.
Only one subresource can be mapped at a time.
Binding an output clears every overlapping input view. Attempts to bind
a conflicting input leave that slot null. Views of a single resource
conflict only if both their mip ranges and slice ranges intersect.

Comparison samplers use point or linear filtering on single-sample
R16_UNORM, R32_FLOAT and R24_UNORM_X8_TYPELESS views. Pixel shaders can use
SampleCmp with implicit gradients. All three graphics stages can use
SampleCmpLevelZero. Each tap compares the reference against the
stored depth or border red before filtering the pass values.
The 16-bit and 24-bit paths quantize the reference like a depth test. The float
path preserves references outside the normalized range.

The output merger supports one matching D16_UNORM, D32_FLOAT or
D24_UNORM_S8_UINT buffer, depth comparisons, optional depth writes,
sample masks and channel write masks. D24_UNORM_S8_UINT supports
independent depth and stencil clears and masked two-sided stencil
operations. Each color slot has its own blend enable and
write mask. D3D10 shares factors across slots. D3D10.1 and D3D11 also
support independent factors. [Single-source blending](../docs/audits/d3d11.md#ordered-blending)
supports separate RGB and alpha operations. Add, subtract and reverse
subtract use zero, one, source and destination alpha, constant factors
and their inverses. RGB also accepts source and destination color, their
inverses and saturated source alpha. Minimum and maximum ignore factors.
The device reuses identical live state descriptors per device. A
single-sample D16_UNORM or D32_FLOAT staging texture with CPU read
access and no bindings can receive a matching depth copy for readback.
R24G8_TYPELESS staging textures can receive packed D24_UNORM_S8_UINT copies.

[Color copies after an ordered draw](../docs/audits/d3d11.md#retained-color-copies)
can stay on VirGL through `CopyResource`, `CopySubresourceRegion`,
`Flush` and direct presentation. This requires distinct, same-format
default 2D textures with one level, slice and sample, using R8, R8G8,
A8, RGBA8 or BGRA8 UNORM. The device keeps the original border on partial
writes. Depth and stencil remain with the source. Staging and later
draws synchronize live copies to CPU storage. Other copies use the
ordinary memory path. An empty source box leaves the destination
unchanged. The tested Windows WARP build removed the device for a
reversed horizontal range.

VirGL can draw ordered triangles into one single-sample R8, R8G8, A8,
RGBA8 or BGRA8 UNORM target, optionally testing and writing D32_FLOAT,
[D16_UNORM](../docs/audits/d3d11.md#virgl-depth-formats) or
[D24_UNORM_S8_UINT](../docs/audits/d3d11.md#packed-depth-and-stencil).
Fixed-point depth requires the matching device format. Packed depth
supports masked stencil tests with separate front and back operations,
including draws with depth testing disabled.
[Packed targets](../docs/audits/d3d11.md#packed-color-targets-and-compressed-sampling)
retain only the stored components. Missing RGB components read as zero
and missing alpha reads as one, including during blending. The pixel
shader can supply affine colors for blending or masked writes, or
multiply two [perspective inputs](../docs/audits/d3d11.md#fragment-color-products)
after interpolation. A full-register MUL can use swizzles and uniform
factors. A second MUL can scale a full temporary by a constant power
of two or zero if the factors remain representable. Three independently
varying factors use software.
The shader can also add or multiply two full RGBA
[texture samples](../docs/audits/d3d11.md#two-texture-draws) with independent
perspective coordinates. A product can also multiply one sample or
the completed product by an interpolated input, literal or draw
constant in [0, 1]. VirGL supports
[independent samplers](../docs/audits/d3d11.md#independent-samplers)
with [separate borders and mirror-once](../docs/audits/d3d11.md#independent-addressing-on-two-textures).
Each can use a
single level, select the [nearest mip](../docs/audits/d3d12.md#nearest-mip-selection-with-two-textures)
or [blend adjacent mips](../docs/audits/d3d12.md#independent-mip-filtering-and-limits).
The same bias and LOD limits apply per sampler as for a single
lookup. [Gen6](../docs/audits/d3d11.md#independent-samplers-on-gen6)
also accepts two samplers with separate filters, mirror-once axes and
LOD limits on supported formats. Both borders must be zero. Devices
with only the original two-texture feature need one visible level
per view and matching sampler state. Each context can cache a
separate immutable image per read. Changing either view or
either sampler resolves queued draws before releasing the binding.

A direct SAMPLE can use perspective coordinates from an interpolated
input for a single texture or each of the two reads. The
[1D path](../docs/audits/d3d11.md#one-dimensional-sampling-on-virgl)
uses the selected component as U and samples the center of the only
row. Other input components have no effect on mip selection. A
Texture1DArray still requires software sampling.

A component-wise multiply after sampling may use an interpolated input,
a literal or a draw constant. Vertex colors and factors must be finite
and in [0, 1]. Each triangle uses [floating-point inputs](../docs/audits/d3d11.md#floating-point-vertex-colors)
unless all channels round-trip through UNORM8. The device filters
the texture before multiplying. [Target alpha](../docs/audits/d3d11.md#target-alpha-and-texture-modulation)
survives uploads, sampling, destination-alpha blending, write masks and
readback. Flush retains both planes on the device. Readback commits
color, depth and stencil together. An incompatible triangle or failed
transfer can replay the saved sequence in software from the original planes.

The [texture path](../docs/audits/d3d11.md#ordered-texture-sampling)
accepts single-sample views of those five formats and decoded
BC1, BC2 and BC3 UNORM views up to 2,048 per side. VirGL can also
sample the sRGB variants of RGBA8, BGRA8 and these three compressed
formats when its sampler supports sRGB. For [BC4 and BC5](../docs/audits/d3d11.md#virgl-bc4-and-bc5-sampling),
the CPU decodes the blocks. VirGL can filter the decoded channels as
R16G16_UNORM for unsigned data and R32G32_FLOAT for signed data.
For [uncompressed inputs](../docs/audits/d3d11.md#virgl-r16-and-r32-sampling),
R16_UNORM and R16G16_UNORM use R16G16_UNORM. R16_FLOAT, R16G16_FLOAT
and R32_FLOAT use R32G32_FLOAT. Single-channel inputs have a zero green
channel. VirGL samples [R16G16B16A16_UNORM, R16G16B16A16_FLOAT,
R10G10B10A2_UNORM and R11G11B10_FLOAT](../docs/audits/d3d11.md#virgl-packed-and-rgba16-sampling)
in their original formats. Each requires the matching sampler
capability. Other devices use software.
[Minification and magnification](../docs/audits/d3d11.md#device-minification-and-magnification)
independently support point or linear filtering. With [VirGL texture
LOD queries](../docs/audits/d3d12.md#virgl-mip-filtering), linear mip
filtering uses two explicit samples. Each axis can wrap, mirror,
[mirror once](../docs/audits/d3d11.md#mirror-once-addressing), clamp
to the edge or use a border. VirGL supports finite RGBA borders and
Gen6 requires zero after format expansion. Point and linear mip filtering support
[MinLOD and MaxLOD](../docs/audits/d3d11.md#sampler-lod-limits) relative
to the view. Limits inside the view must be exact in sixteenths. When
bias affects the sampled level or spatial filter, it must be exact in
signed sixteenths from -8 to 7.9375. Other combinations use software.
The context compares the dimensions, mip count, device format and
converted texels of every visible level before reusing a device image.
Replacement, ClearState and teardown release the cached images.

The device accepts up to 256 executable SHEX compute instructions and 16
temporary vectors. Bound compute constant buffers occupy slots b0 through b13
and support up to 4,096 immediately indexed vectors each. A missing
buffer or a read beyond its bound data returns zero. Setting a range
preserves the other slots. The separate [immediate constant buffer](../docs/audits/d3d11.md#immediate-constant-buffers)
also supports relative indexing.

Scalar and vector operations include MOV, MOVC, IADD, IMAD, UMAD, INEG,
AND, OR, NOT, XOR, ISHL, ISHR, USHR, IEQ, INE, ILT, IGE, ULT, UGE,
IMIN, IMAX, UMIN and UMAX. IMUL and UMUL write high and low product
words. UDIV writes quotient and remainder, both 0xffffffff on a zero
divisor. Either output may be null. Two live destinations must have
identical masks and distinct temporary registers. All swizzles read
the original values before either result is written.

Single-precision operations include ADD, MUL, unfused MAD, DIV, SQRT,
RSQ, MIN, MAX, EXP, LOG, SINCOS, EQ, NE, GE and LT. Floating-point
arithmetic flushes subnormals to signed zero. Data movement preserves
the underlying bits. ITOF and UTOF convert signed and unsigned
32-bit integers to floats. FTOI and FTOU truncate toward zero,
clamp overflow and map NaN to zero. Scalar and four-component
immediate literals are supported.

DP2, DP3 and DP4 multiply and accumulate in component order and copy
the result to the selected destination components. FRC and the four
ROUND instructions follow the same rules as in graphics shaders.
Floating-point source modifiers support
negation, absolute value and negated absolute value. Saturation clamps
supported floating-point results to [0, 1] and maps NaN to zero. Double
precision and relative constant-buffer indexing remain unsupported.

Structured IF/ELSE and LOOP blocks can nest eight levels. BREAK and
BREAKC exit the innermost loop. Each loop needs an exit. A nested RET
terminates the current invocation if no later group barrier exists.
Only components written on all paths may be read after a branch.
Values first assigned inside a loop are unavailable after that loop.
The interpreter limits execution to 4,096 steps per thread and
33,554,432 per dispatch. Exceeding
either budget faults the context and may leave earlier writes visible.

The t0 through t127 inputs and u0 output accept views of default structured
or raw buffers. Structured accesses use element indices, immediate
word-aligned field offsets and records of one to four words. Raw accesses
use word-aligned byte addresses relative to explicit R32_TYPELESS views.
Raw inputs start on 16-byte boundaries and raw outputs on 256-byte
boundaries. Reads beyond a view or from a null input return zero. Stores
beyond a view have no effect. Binding u0 removes every input from the
same buffer. A conflicting input binding leaves that slot null.

The same compute input slots accept Texture2D, Texture2DArray, TextureCube
and, with cs_4_1, TextureCubeArray
views of RGBA8, BGRA8, BC1, BC2 and BC3 UNORM or UNORM_SRGB textures
as well as BC4 and BC5 UNORM and SNORM textures. CSSetSamplers and
CSGetSamplers manage s0 through s15 independently of graphics bindings.
RESINFO, SAMPLE_L and SAMPLE_D use view-relative levels. Texture2D
and Texture2DArray also support LD and signed X and Y texel offsets.
Array indices are relative to the view. Cube samples take a direction
and, for arrays, a cube index.
Out-of-range loads preserve missing component defaults. Unbound
textures return four zeros. Explicit LOD and gradient samples use
the graphics sampler's addressing and filtering rules. A render
target or depth attachment evicts
overlapping compute inputs. Binding a conflicting input yields a
null slot. Disjoint slices and levels can stay bound together.

Raw buffers can also supply vertex, instance and index streams.
After unbinding u0, DrawIndexed can read both ranges of the same buffer
directly. IAGetVertexBuffers and IAGetIndexBuffer return the current
bindings with references for the caller. Binding a buffer for compute
output clears matching vertex and index bindings and their metadata.
Requesting those inputs while the output is bound leaves their pointers
null and sets the requested stride, offsets and index format. ClearState
preserves the vertex stride and offset if the slot was already null.
These metadata rules follow the tested Windows 10.0.26100.8457 WARP device.

Dispatch executes synchronously in one or two dimensions with up to 768
threads per group, 65,535 groups per axis and 1,048,576 total threads.
SV_DispatchThreadID gives global coordinates. SV_GroupID selects the
group, SV_GroupThreadID gives local coordinates and SV_GroupIndex
is the flattened local index. One structured g0 array holds one record of
one to four words per thread. Each thread may write its own record and
read any record within the group. GroupMemoryBarrierWithGroupSync
completes a phase for all threads before any continue. Barriers inside
branches or loops, other synchronization scopes, counters and indirect
dispatch remain unsupported. The device answers the
D3D10.x hardware options query with the optional compute flag clear.

Fullscreen, synchronization intervals and explicit hardware adapter
selection remain unsupported.
The standard provider can offload triangles and selected RGB and
texture expressions to an active Gen6 engine.
Compute LD requests can fetch a 16 by 16 block from the nearest
sampler. Each slot caches one block for the duration of a dispatch,
keyed by origin, mip and slice. All 256 coverage bits and the shared
device sequence must pass before any texel is used. Up to 4096
blocks may be submitted per dispatch. A rejected request retires
the fetch callback and falls back to CPU reads. Format conversion,
filtered compute samples and dimension queries remain on the CPU.
See [DirectCompute image inputs](../docs/audits/d3d11.md#directcompute-image-inputs).

The shared compute compiler recognizes one- and two-dimensional
cs_4_0 and cs_4_1 dispatches over structured or raw records of one
to four words. The x64 Gen6 and [x86 and x64 VirGL2](../docs/audits/d3d11.md#virgl2-compute-dispatch)
paths support integer and restricted binary32 chains. Each device
submission uses 256 lanes. VirGL2 requires a compute shader, a storage
buffer and memory barriers. A VirGL host can provide these through a software
renderer. The provider keeps the optional D3D10.x compute flag clear
on both backends.
Buffer offsets may be nonnegative affine functions of
`SV_DispatchThreadID.xy`, `SV_GroupID.xy`, `SV_GroupThreadID.xy` and
`SV_GroupIndex` with coefficients from literals or constant buffers.
Local indices use the declared group shape even at clipped edges.
Input views have independent layouts. Output stores must use one
disjoint layout, optionally tiled, transposed or padded. Raw byte
addresses must be word-aligned, fit in 32 bits and keep stores within
a single record. The CPU gathers input columns and scatters successful
results. A linear thread index can use the device lane ID. Other
supported coordinate expressions consume an input column.

A leading unsigned bounds test may restrict work to a rectangle at
the origin by enclosing the body or returning outside it. The compiler
preserves the original coordinates and buffer pitches when packing
surviving threads. A conditional return before a later thread-group
barrier is unsupported. Empty rectangles and unrecognized control
flow use the interpreter when supported by the decoder.
See the [2D dispatch checks](../docs/audits/d3d11.md#two-dimensional-compute-dispatches).

A straight-line shader with complete groups can use a single
`GroupMemoryBarrierWithGroupSync` between shared writes and reads.
Each thread writes its own `SV_GroupIndex` slot. For each read the
compiler must identify one in-range writer in the same group and a
defined component. The CPU gathers that writer's input words and the
GPU evaluates the expression for the reader. This also handles a
group that spans two packets. It does not issue a GPU barrier. See
[thread groups and shared memory](../docs/audits/d3d11.md#thread-groups-and-shared-memory).

Each output component may use up to eight
integer or binary32 operations on one input component with an optional second
component from the same or another input view. Both components can
undergo independent operations with constants or supported thread ID
operands before they are combined. Both branches and the operations
that follow share the eight-operation limit. The second branch, if
needed, runs first on the same thread IDs. The standard provider
queries support for a writable second register separately from device
availability. On supporting kernels both branches execute in a single
submission. Older kernels and diagnostic transports retain the split
path. Repeated reads of the second
component must use the same source, modifier and operations. The
provider handles component reordering, masked register updates and
stores to a subset of a record. It resolves literal and constant-buffer
operands at dispatch time. Signed and
unsigned low products wrap modulo 2^32. On VirGL, ISHL and USHR
can take a literal, a thread index or a second data operand.
The device and recovery replay use the low five count bits.
VirGL also accepts IEQ, INE, ILT, IGE, ULT and UGE, preserving the
operand order and the full 32-bit mask. These comparisons remain
outside the Gen6 word program.
The floating-point path
accepts ADD, MUL and MAD on normal values and signed zero. MAD
uses a separately rounded multiply followed by an add. The CPU applies
a supported source modifier to each direct input during gathering or
to a resolved constant before submission. This includes float negate,
absolute value, negated absolute value and wrapping integer negation.
Modifiers on intermediate results, mixed integer and floating-point
steps in a single component and saturation stay on the interpreter.
Scalar and paired float requests retire independently of the integer paths.
The output view must be disjoint from all input buffers.
Direct3D 11 can queue [resident uint buffers](../docs/audits/d3d11.md#resident-uint-buffers)
on VirGL2. A dense grid reads one or two raw or structured uint views
and writes a disjoint view, up to 65,536 words. Each input may start
at a nonzero element and may be larger than the dispatch. For a whole
output each input can be a retained view or a contiguous host range.
Only host inputs require an upload. Both single-input and two-input
dispatches accept a nonzero output offset into a retained destination.
A [partial two-input write](../docs/audits/d3d11.md#partial-writes-from-two-resident-views)
requires both inputs to be resident. One dispatch transforms the source
ranges into a new destination generation, keeping all words outside
the written interval. The inputs can include an integer negation
when the extra multiply fits the eight-operation limit. Bitwise NOT
and [conditional MOVC](../docs/audits/d3d11.md#resident-conditional-selection)
can also fit the same limit. The resident MOVC path requires a
data-dependent condition and at least one constant choice. Other
programs still require separate eligibility checks. Index
operands are relative to the dispatch even when the underlying view
has a nonzero offset. A leading bounds check can clip the dispatch
to a rectangle anchored at the origin if both word addresses are
dense in active row order. The original grid still bounds the work.
The device index can serve as an unsigned multiplier.
A later dispatch can consume that immutable result directly. Compatible
CopyResource calls and four-byte-aligned CopySubresourceRegion calls
that fill a destination buffer retain the source generation and offset.
A narrower compute input reads the range directly, with invocation
indices starting at zero. A staging map transfers only its view.
Replacing the source leaves copies valid. A word-aligned partial
destination write can use a compute pass to merge replacement bytes
or a resident source with the old result. Ineligible copies, exhausted
device slots or an exhausted replay budget can require CPU resolution.
Indexed vertex fetch checks the logical bounds of each position,
varying and index view even when several views share a generation.

A D3D11 triangle list can consume resident RGBA8 UNORM colors
with a four-byte stride and a separate position stream. With a full
target viewport a resident R32G32B32A32_FLOAT stream with a 16-byte
stride uses device clipping, face selection and perspective division.
CPU positions must be unclipped with W equal to one. The color paths
require pass-through vertex and pixel shaders. With vertex shader
storage and resident positions, a tightly packed R32G32_FLOAT stream
can instead supply [texture coordinates](../docs/audits/d3d11.md#resident-texture-coordinates)
through a pass-through vertex shader. The pixel shader must sample
one 2D texture at the unmodified XY coordinates and return the full
sample. All paths require one single-sample RGBA8 or BGRA8 target and
no depth, geometry shader or active measurement.
[Indexed draws](../docs/audits/d3d11.md#indexed-vertex-fetch) require
vertex shader storage, a nonnegative base vertex, resident positions,
resident colors or coordinates, and a resident R16_UINT or R32_UINT
index buffer. The starting offset must
be aligned to the element size. The limit is 8,192 submitted vertices
or indices. Adjacent compatible draws share the target until a state
change, CPU access or incompatible draw requires resolution.
A full clear of the same view discards the previous contents without
a color readback. A direct
DXGI present can display the frame before any CPU read of the result.
Failure to recover a streamed frame reports device loss.

A retained color draw can feed [subresource copies](../docs/audits/d3d11.md#resident-color-subresources)
on VirGL. Default-usage, single-sample 2D textures can retain
separate levels and array slices for subsequent copies when their
formats match exactly and are RGBA8 or BGRA8 UNORM. The first
partial overwrite of a CPU-owned level requires its prior pixels.
Whole-resource copies between matching mip chains or arrays can share
the retained levels. A later partial write to a shared level preserves
its border on the GPU. Levels that are already in host storage use a
memory copy. Staging and incompatible operations resolve the chain.

On VirGL2, switching to a disjoint render target without depth can keep
one streamed output available for [sampling by the next pass](../docs/audits/d3d11.md#sampling-a-rendered-surface).
The source must be a default-usage RGBA8 or BGRA8 texture with one
sample, mip and slice, bound for rendering and shader access. The
views must agree with the resource format. The context pins the original
color surface and the pixel shader samples it directly. The driver
requires BGRA sampling and rejects reads from the active target.
A full clear can replace the source. CPU
access, incompatible work and further target changes can require a
readback. This path does not support arbitrary texture UAV writes.

On eligible resident DXBC streams, [signed right shifts and integer
clamps](../docs/audits/d3d11.md#signed-shift-and-clamp) also run on
VirGL2. These operations remain outside the Gen6 word encoder.

The [tiled VirGL2 word path](../docs/audits/d3d11.md#paired-registers-and-resident-compute-results)
reads back only the 256 results and their completion stamps. If an
input column exactly matches the immediately preceding completed
output of the same live process, the shader reads that result in place.
The comparison includes padding. The CPU still gathers the inputs and
the runtime still waits for each tile.
The provider stages all components and tiles before updating the UAV.
A failed tile discards the pending output and reruns the dispatch on
the CPU. Other shader stages and more complex compute kernels,
including multiple synchronization phases, stay on the CPU when
supported by the interpreter.
Unsupported drawing commands latch an error visible to
`GetDeviceRemovedReason`, `Map` and `Present`. This diagnostic behavior
has no Windows compatibility claim. See the [comparison procedure](../docs/audits/d3d11.md).

### Direct3D 12 software device

The x86 and x64 `d3d12.dll` providers expose
[`D3D12CreateDevice`](../docs/audits/d3d12.md#software-command-queues).
Select the software adapter with DXGI. A null adapter selects adapter
zero, which is display-only in the standard configuration. One device
is shared per process while it or its children remain live. Creation
accepts the 1_0_CORE and 11_0 requests for this experimental subset.
Feature queries cover architecture, command queue priority and the
plane count of supported texture formats.
The provider has no complete feature level or shader model.

Normal-priority direct, compute and copy queues support closed lists of
copy commands, ordinary transition barriers and 64-bit fence signals and
waits. Queue waits defer subsequent work. A null completion event blocks
the caller. Submitted lists keep their recorded commands across list
reset. Keep the queue, resources and associated allocator alive until
the submission completes. Reset the allocator only after completion.
A recording failure is reported by `Close`. Invalidated allocators or
inconsistent states at submission can remove the device. Error handling
outside the Windows comparison is specific to this provider.

Committed buffers support default, upload and readback heaps. Upload
and readback mappings can be nested and persist across submissions.
Default resources are unmappable. `CopyBufferRegion` and `CopyResource`
validate complete spans. The provider handles common, generic read, copy
source, copy destination, vertex and index buffer reads, pixel and
non-pixel shader reads of buffers and 1D or 2D textures, unordered access
to eligible default buffers and eligible render target states.

[Texture transfers and clears](../docs/audits/d3d12.md#texture-transfers-and-clears)
cover single-sample, single-slice 1D and 2D R8, R8G8, A8, RGBA8 and BGRA8
UNORM textures on default heaps. Use unknown texture layout. Color
and depth targets support one level. Buffer footprints use 512-byte
placement. Row pitches align to 256 bytes for single-plane formats
and 512 bytes for each D24S8 plane. For [packed color
targets](../docs/audits/d3d12.md#packed-color-targets), the row size
is one byte per texel for R8 and A8 or two for R8G8. Copy boxes and
texture offsets use texels. Direct lists support full or
rectangular clears through CPU render target descriptors. The recorder
captures the view before the descriptor can be overwritten or released.

[Texture1D resources](../docs/audits/d3d12.md#one-dimensional-textures)
have a width of 1 through 16,384 and height one. Use the uncompressed
formats below. Each level occupies one row in a placed footprint.
The maximum level count includes the base and each halving of the
width down to one. For example, width eight permits four levels.
Texture1D arrays remain unsupported.

On VirGL, [color copies](../docs/audits/d3d12.md#retained-color-copies)
between distinct, resident, single-level targets of the same format
can use the device for both `CopyTextureRegion` and `CopyResource`.
The destination keeps its depth attachment. Copying invalidates cached
samples of that destination. Buffer footprints, mip chains and copies
with a CPU-only endpoint still use the host-visible resource bytes.

Textures without resource flags support [mip chains and block
compression](../docs/audits/d3d12.md#mip-chains-and-block-compression).
Use an explicit level count or zero for a full chain. Additional input
formats are BC1 through BC3 UNORM, the sRGB variants of RGBA8, BGRA8
and BC1 through BC3, and [BC4 and BC5 UNORM and SNORM](../docs/audits/d3d12.md#bc4-and-bc5-textures).
Copies and sampling also support [R16_UNORM, R16G16_UNORM, R16_FLOAT,
R16G16_FLOAT and R32_FLOAT](../docs/audits/d3d12.md#r16-and-r32-textures)
and [R16G16B16A16_UNORM, R16G16B16A16_FLOAT, R10G10B10A2_UNORM and
R11G11B10_FLOAT](../docs/audits/d3d12.md#packed-and-rgba16-textures).
Render targets remain limited to the five linear byte formats. Use
typed views matching the resource. Compressed base dimensions must be
divisible by four. Copies use complete 4 by 4 blocks, including the
padding of smaller mips. Sampling sees the logical dimensions.
Transition one mip at a time or all subresources together. A whole
resource copy requires matching format, dimensions and level count.

[Graphics pipelines](../docs/audits/d3d12.md#graphics-pipelines-and-draws)
require an explicit root signature. Supply a DXBC container with an
`RTS0` version 1.0 or 1.1 signature. The 64 DWORD budget counts one
DWORD per descriptor table, two per root CBV, SRV or UAV and one per
inline constant. Empty signatures are valid. Allow input
assembler access for a nonempty layout. Only precompiled
DXBC vertex and pixel shaders in the shared interpreter's instruction
subset are supported, including selected Shader Model 5.0 programs.
The provider has no runtime root signature serializer.

[Constant buffer views](../docs/audits/d3d12.md#constant-buffer-views)
and inline constant blocks use b0 through b13 in register space zero.
Use vertex, pixel or all-stage visibility. Two parameters can share a
register if their stages are disjoint. Each inline block supports
partial updates. Supply a root GPU address or a CBV in a descriptor
table for buffer data. Use a committed buffer in a state that includes
`VERTEX_AND_CONSTANT_BUFFER` and a 256-byte-aligned address. Table
view sizes are multiples of 256 bytes up to 64 KiB. A null description
or a zero size gives a null table view that reads zeros. Root views
carry no size. Keep reads within the buffer and the 64 KiB shader limit.

[Descriptor tables](../docs/audits/d3d12.md#texture-sampling-and-descriptor-tables)
support finite ranges of CBVs, buffer, 1D and 2D shader resource views
(t0 through t127) and samplers (s0 through s15) in register space zero.
Each range can be visible to either stage or both. Register ranges can
overlap when their stages are disjoint. Samplers may also be static.
Use point or linear filters without comparison or anisotropy.
A default view covers the whole texture. An explicit texture view
can select a first mip and a count or all remaining levels. Match
the view dimension to the resource and the shader declaration, even
for a Texture2D with one row. Use the resource format, default component
mapping, a zero minimum LOD clamp and, for Texture2D, plane zero.
A null resource with a typed view reads zeros. Texture1D loads use
an integer texel index and view-relative mip. GetDimensions reports
the visible width at the requested level and the visible level count.

[Typed buffer SRVs](../docs/audits/d3d12.md#typed-buffer-views) require
an explicit table view with the default component mapping, zero stride
and no flags. Use an upload or default buffer. FirstElement and
NumElements select a nonempty range in units of the view format.
The shared vertex element decoder supports float, normalized, signed
and unsigned formats. Match the shader's return type. A null descriptor
reads four zeros. Loads beyond the view preserve missing component
defaults and zero the stored components. Use volatile descriptors for
bounds checks with a version 1.1 root signature.

[Raw and structured buffer SRVs](../docs/audits/d3d12.md#raw-and-structured-buffer-views)
support Shader Model 5.0 vertex and pixel reads. Use an upload or
default buffer with the shader resource state for each consuming
stage. Set a GPU address with `SetGraphicsRootShaderResourceView` or
create a buffer descriptor with default component mapping. Table
views can be null. Root addresses must point inside a live buffer.
Keep root reads inside that allocation.

* `ByteAddressBuffer` reads from DWORD-aligned byte offsets. Use a
  16-byte-aligned base. Set R32_TYPELESS, RAW and zero stride for
  table views. FirstElement and NumElements count DWORDs. With
  volatile descriptors each component outside the view reads zero.
* `StructuredBuffer` uses a record index and a DWORD-aligned byte
  offset within the record. Use an UNKNOWN format and no flags for
  table views. FirstElement and NumElements count records. Match the
  declared stride, a multiple of four from 4 through 2048 bytes.

Use CPU heaps for descriptor copy sources. Bind up to one shader-visible
CBV/SRV/UAV heap and one shader-visible sampler heap. CBVs, SRVs
and buffer UAVs can share a table. Changing heaps invalidates table
bindings for graphics and compute. Setting the same heaps again
preserves them. Submission resolves the descriptors and retains
the selected resources through queue waits. Finish static descriptors
before binding. Volatile descriptors can change until submission.
Keep heaps and resources live and leave submitted descriptors
unchanged until completion.

Direct lists support `DrawInstanced` and `DrawIndexedInstanced` with
solid triangle lists and strips, per-vertex and per-instance inputs,
16-bit or 32-bit indices, one viewport and one scissor. Set the graphics
root signature, constants and views before drawing. Each draw captures
the pipeline, inline constants, root addresses and table offsets.
Buffer contents are read at execution, after preceding copies.
Keep the pipeline, root signature and resources alive until
completion.

[Multiple render targets](../docs/audits/d3d12.md#multiple-render-targets)
support one to eight slots in the five uncompressed linear UNORM formats
above. Match the count and formats to the pipeline. Use distinct 1D
or 2D resources of equal size, with at least one real color target.
A typed null render target view can fill a hole. A shader can write a subset of the
slots, including just SV_Target7. Avoid sampling any bound target.
`OMSetRenderTargets` captures the CPU descriptors during the call, using
the first handle of a contiguous range or an array of individual handles.
The application can immediately reuse the descriptors or release their heap.

[Depth and blending](../docs/audits/d3d12.md#depth-and-blending) support
one matching single-sample D16_UNORM, D32_FLOAT or D24_UNORM_S8_UINT
attachment. Use a default heap with ALLOW_DEPTH_STENCIL and optionally
DENY_SHADER_RESOURCE. A CPU descriptor heap holds default or explicit
Texture1D or Texture2D views at mip zero. Transition each plane explicitly or use
ALL_SUBRESOURCES. Clear the full plane or rectangles in DEPTH_WRITE
with a writable view. For a read-only plane use DEPTH_READ and
disable its writes. Depth and stencil copies require the entire
subresource and zero destination offsets. The typed depth texture
cannot serve as a shader input. [D16_UNORM](../docs/audits/d3d12.md#d16-depth)
stores two bytes per pixel. Switching depth formats preserves color.
Without matching device depth support these draws use software.

[D24_UNORM_S8_UINT](../docs/audits/d3d12.md#packed-depth-and-stencil)
uses subresource zero for depth and one for stencil. Copy depth
through an R32_TYPELESS footprint with the code in the low 24 bits
and stencil through an R8_TYPELESS footprint. A whole-resource copy
transfers both. Each draw captures the eight-bit stencil reference
set by `OMSetStencilRef`. The pipeline supports separate front and
back operations, read and write masks, and independent tests and clears.

Depth testing supports all eight comparisons. With independent blending
disabled, all outputs use slot zero's blend state. Otherwise each slot
has its own RGBA write bits and separate RGB and alpha operations
for add, subtract, reverse subtract, minimum and maximum. Use single-source
blend factors. The recorder snapshots the four components set by
`OMSetBlendFactor` with each draw. A null factor restores all ones.

[Windowed flip chains](../docs/audits/d3d12.md#windowed-flip-chains)
support `CreateSwapChain` and `CreateSwapChainForHwnd` on a direct
queue. Use one flip chain per window, 2 to 16 single-sample RGBA8 or
BGRA8 UNORM buffers, render target output usage, stretch scaling,
unspecified or ignored alpha and zero flags. Both flip sequential and
flip discard support `IDXGISwapChain3`. Buffer indices stay fixed.
`GetCurrentBackBufferIndex` advances on an accepted present. Transition
the current buffer to PRESENT (COMMON) first. Use sync interval zero,
with no dirty rectangles or scrolling for `Present1`. TEST leaves the
index and count unchanged. DO_NOT_WAIT can report still drawing when
the queue is blocked. Finish queued work and release buffer references
before resizing. `ResizeBuffers1` accepts the same queue and node mask
one for every buffer. A zero width or height uses the client dimension.

A full clear can create a retained device surface up to 2048 by 2048.
Further clears, including rectangles, execute there. [Clears and
draws](../docs/audits/d3d12.md#alpha-and-texture-modulation) preserve
the stored channels. Missing RGB components read as zero and missing
alpha reads as one. The device can sample the five linear color
formats and BC1 through BC5 UNORM or BC4 and BC5 SNORM after CPU
block decoding. It uploads the visible mip range of each view.
Writing to the resource invalidates all its cached images. VirGL
can decode sRGB before filtering. BC4 and BC5 use R16G16_UNORM for unsigned data and
R32G32_FLOAT for signed data. R16_UNORM and R16G16_UNORM use the
same unsigned sampler format. R16_FLOAT, R16G16_FLOAT and R32_FLOAT
use R32G32_FLOAT. The two RGBA16 formats, R10G10B10A2_UNORM and
R11G11B10_FLOAT retain their storage format on upload. Each requires
the corresponding device sampler. Other devices use software for these
views.
VirGL devices with texture LOD queries use the same [mip
filter](../docs/audits/d3d12.md#virgl-mip-filtering) as Direct3D 10 and 11.
Vertex shading runs on the CPU. In-bounds triangles can use device
rasterization when the pixel shader reduces to perspective interpolation
of vertex colors, the same [fragment color products](../docs/audits/d3d11.md#fragment-color-products)
as Direct3D 10 and 11, a direct sample of one texture, or a component-wise
sum or product of [two samples](../docs/audits/d3d11.md#two-texture-draws)
from 1D or 2D views. For a Texture1D view, VirGL uses U and holds V at
the row center for filtering and mip selection. VirGL can use independent
wrapping, spatial filters and bias, including [two different static samplers](../docs/audits/d3d11.md#independent-samplers)
on one image. Either sampler can select the [nearest mip](../docs/audits/d3d12.md#nearest-mip-selection-with-two-textures).
Each can also [interpolate between mips](../docs/audits/d3d12.md#independent-mip-filtering-and-limits)
and restrict its own LOD range in sixteenths of a level.
Each can use its own [border color and mirror-once axes](../docs/audits/d3d11.md#independent-addressing-on-two-textures).
The [Gen6 encoder](../docs/audits/d3d11.md#independent-samplers-on-gen6)
supports independent sampling of RGBA8 textures with transparent
black borders. Physical validation is pending.
A typed null descriptor in a sum contributes zero. Two reads from the
same resource can use [different mip ranges](../docs/audits/d3d12.md#two-mip-ranges-of-one-resource).
Equal ranges share an upload. Each resource can retain up to two
images so reversing the two views preserves both handles.
A single sampled color or a product of two samples may be multiplied
by an interpolated color, literal or root constant. As in Direct3D 10
and 11, the factor may also multiply one sample before the other.
Vertex colors and multipliers must be finite and in [0, 1]. They retain
[floating-point precision](../docs/audits/d3d12.md#fractional-texture-modulation)
when a component cannot round-trip through UNORM8. Device
depth testing requires unbiased geometry with representable viewport
depth. A change of color surface or a software draw resolves
a modified depth plane before reuse. Switching depth formats can
reissue a full color clear on the replacement surface. A rectangle
or draw invalidates that shortcut. The original surface stays live
until color transfer and depth resolution succeed.
Device sampling supports wrap,
mirror, [mirror-once](../docs/audits/d3d11.md#mirror-once-addressing),
clamp and [border addressing](../docs/audits/d3d11.md#sampler-border-colors)
with independent point or linear filters for
[minification and magnification](../docs/audits/d3d11.md#device-minification-and-magnification).
For mip filtering the [sampler limits](../docs/audits/d3d11.md#sampler-lod-limits)
are relative to the view. Limits inside the view must be exact in
sixteenths and bias in signed sixteenths from -8 to 7.9375. Other
supported draws resolve outstanding device writes and use the
software rasterizer.

For multiple outputs the device can draw independent full-vector
colors from literals, inline or buffer constants and supported interpolated values.
Each writable output needs a resident surface. The provider prepares all
passes before submission and starts each with the same depth and stencil
contents. Unsupported combinations use one software draw for all outputs.
Copies also resolve device writes. Equal-size windows can present
directly through the device. Other windows use the shared DXGI
software transfer. Without a device frame backend these operations
use CPU storage throughout.

The vertex shader can fetch typed elements, raw words and structured
records before device rasterization.
For a buffer pixel shader without fragment inputs, textures or discard,
the provider can evaluate the uniform color once and submit it to
VirGL. A direct load indexed by the unsigned integer part of
SV_Position.x or .y can use a point-sampled lookup image if all
reachable values survive RGBA8 conversion and clip W is constant per
triangle. This includes a constant structured field and a raw byte
address computed by shifting the index by a constant. Other per-pixel
buffer indexing uses software rasterization.

[Compute dispatch](../docs/audits/d3d12.md#compute-pipelines-and-buffer-dispatch)
requires an explicit root signature and `cs_5_0` DXBC on direct and compute
lists. Graphics and compute have independent root arguments and share
the current pipeline and descriptor heaps. Use space zero and ALL
visibility. Bind constants inline or through root or table CBVs.
Raw and structured buffer SRVs and one writable buffer at u0 support
root addresses or descriptor tables. The compute shader can declare
one to four DWORDs per structured record. Use DWORD-aligned structured
addresses and a 16-byte-aligned base for raw views. Raw instructions
use byte offsets. Null table descriptors read zero and discard stores.

Create writable buffers on a default heap with ALLOW_UNORDERED_ACCESS.
Use UNORDERED_ACCESS for dispatch writes. A writable allocation must be
distinct from every input. A UAV barrier orders accesses to one buffer
or all buffers. Transition the resource before reading it as a vertex,
shader or copy input within the submission. Buffers can promote from
COMMON and decay at the end of the submission.

`Dispatch` supports three axes of up to 65,535 groups each, up to 1,024
threads per group with at most 64 along Z, and up to 1,048,576 total
threads per dispatch. A zero group count skips execution. The bounded
interpreter supports group synchronization on one shared structured
record per thread. Eligible [three-dimensional buffer transforms](../docs/audits/d3d12.md#three-dimensional-compute-on-virgl2)
can use the same x64 Gen6 or [x86 and x64 VirGL2](../docs/audits/d3d11.md#virgl2-compute-dispatch)
backend as Direct3D 11. The CPU resolves thread and group coordinates
and checks that output records are disjoint. A single uniform barrier
can forward a unique writer to each reader, including XOR exchanges
of flattened indices in complete power-of-two groups. VirGL2 supports integer operations and
[binary32 add and multiply](../docs/audits/d3d11.md#virgl2-floating-point-compute)
on raw and structured buffers. The SM5 decoder accepts precise masks
on supported address calculations, moves, buffer loads, add, multiply
and multiply-add. An explicit multiply rounds before the following
add. Other supported kernels run on the CPU.
The resulting buffers can feed device draws in the same list.

[Command signatures](../docs/audits/d3d12.md#indirect-draws-and-dispatch)
support a final draw, indexed draw or dispatch with optional inline
root constants before it. Direct lists accept all three actions.
Compute lists accept dispatch. Supply the matching root signature for
constant updates only. Updates to one parameter must be in increasing
order without overlap. Each record packs the constant words and action
together, with optional trailing padding to the declared stride.
The stride and both buffer offsets must be multiples of four. The
readable argument buffer must fit the maximum number of full records.
The optional count buffer supplies a 32-bit upper bound. Both reads use
the indirect argument state, included in generic read.

The CPU decodes records in queue order after preceding copies and
dispatches. Each action uses the ordinary draw or compute path with
the same limits and acceleration options. After recording the command,
the list resets just the affected root words to zero. Keep the signature
and buffers alive through completion. Indirect vertex and index views,
root addresses, ray dispatch, mesh dispatch and bundles remain unsupported.

Compute texture inputs, typed or multiple UAVs, counters, atomics,
multi-level render and depth targets, texture arrays,
dual-source blending, logic operations, multisampling, geometry and
tessellation stages, DXIL, fullscreen, composition, stereo and vertical
synchronization remain unsupported. GPU addresses are process-local to
this software device.

### Adapters and memory

The session registers one display-only adapter and one software
render-only BasicRender adapter. Locally unique identifiers stay stable
across mode changes. Opening an adapter creates a process handle. A
device keeps its adapter identity after that handle closes. Contexts,
allocations and fences belong to a device. Handles have checked kinds
and owners. A session never reissues a retired value. The private
graphics service captures scalar requests for the calling process and
resolves every handle before use.

The [display miniport](../docs/HARDWARE.md#desktop-display) owns source
zero, target zero and the framebuffer segment, including the primary
plane. This segment is supervisor-only. BasicRender allocations use
exclusive contiguous runs of 4 KiB RAM pages in the kernel window.
Pages are initialized before use and stay resident through the last
reference. A fragmented system can refuse an allocation even with enough
total free memory. Framebuffer, back buffer and WIN32K storage are
separate from the BasicRender budget.

| Resource | Session default | Per-process ceiling |
| --- | ---: | ---: |
| Page-rounded BasicRender storage | 64 MiB | 32 MiB |
| Allocation backings | 64 | 32 |
| Graphics handles, including mappings | 256 | 128 |
| Contexts | 16 | 8 |

The engine accepts byte budgets and a stall interval at construction.
The creator retains the memory charge for a shared allocation. An
explicit grant from the creator to a target device gives that process
an independent reference with read or read/write access. A CPU mapping
is an exclusive bounded kernel view. It excludes queued users, hides
page slack and never returns a physical address. Resize requires a
unique idle allocation, charges both blocks during the copy and preserves
their intersecting pixels. Failed admission leaves the original intact.
Device destruction cancels queues, removes CPU views and releases
references. Process exit applies the same teardown to every device.
Sharing, mapping and resize are currently internal interfaces.

### Rendering and scheduling

BasicRender accepts BGRX8888 or premultiplied BGRA8888 surfaces with
dimensions from 1 to 8192, four-byte-aligned byte pitch covering every
pixel, and power-of-two allocation alignment between 4 and 4096 bytes.
Source rectangles must fit. Signed half-open destinations are clipped
without shifting the nearest-neighbor sampling grid. Copies, AND, OR,
XOR and source-over are available. Overlapping copies traverse in safe
order. Scaled self-copies reserve a charged snapshot before mutation.

Each context accepts eight packets, including at most two pending
presents. Submission validates and pins the referenced allocations.
Full queues return a busy status. The session services runnable queues
in round-robin order with an eight-packet budget per service call.
Completion numbers advance only after execution. A fence signal writes
a 64-bit value in queue order. A wait parks that queue until the value
reaches the requested threshold. A wait still blocked after two seconds
at the head faults the context, cancels remaining packets and releases
pins. A client can recreate the context. The watchdog covers dependency
stalls. CPU operations themselves run to completion without preemption.

Windowed presents resolve the destination again at execution, enforce
process ownership and update only the retained client area. A successful
queued submission does not guarantee physical refresh.

### Desktop compositor

The normal desktop starts [dwm.exe](dwm/src/main.rs) as an independent
AMD64 process. The boot manifest selects one immutable compositor module.
The session binds the channel to the process it starts and its primary
thread. The session starts this process at above-normal priority.
Running another copy grants no authority. The private
`DeadOSCompositor` import lives in `deados_runtime.dll`. It exposes no
public DWM API. Foreign process handles are limited to query, synchronize
and terminate rights. The compositor reserves 32 MiB of private address
space. It commits a 64 KiB prefix and grows it in 64 KiB increments as
needed for the snapshot and any output scratch space. Commitment stays
at the high-water mark until process exit. If a snapshot would exceed the
committed prefix, acquisition returns the required word count without
publishing a fence. The session keeps the original wakeup time and damage
while the compositor grows the buffer and retries.

WIN32K tracks up to 16 disjoint damage rectangles, including the previous
and current footprints of moved, reordered or hidden windows. It wakes
the waiting compositor and exports clipped layers in stacking order while
the boot processor owns the session. For each rectangle the session skips
layers below the highest opaque layer covering the entire rectangle.
An unfinished paint contributes its last published client pixels. The
[private stream](../crates/abi/src/compositor.rs) contains only checked
descriptors and packed BGRX copies. Neither the live
arena nor the framebuffer is mapped into the compositor. The compositor
places opaque layers over the desktop background. For a single rectangle
with a complete opaque base, it composes in that private copy. Otherwise
it packs the completed rectangles after the snapshot. Only completed
damage pixels are returned. The kernel retains the destination rectangles,
updates the cursor underlay and copies changed spans to the display.

Each window publication is identified by its window ID and a 64-bit frame
fence. The session keeps the owner and window IDs until the frame retires.
One frame can be outstanding. Later changes coalesce into the next wakeup.
A wrong or repeated fence cannot publish. Destroying a contributing window
or switching modes invalidates the corresponding frame and forces a
complete redraw. Presentation returns the matching fence after CPU
publication, zero for discarded work, or an error on an invalid transfer.
This feedback is independent of BasicRender command completion and
provides no vertical blank or physical refresh guarantee.

The back buffer holds 2,304,000 pixels across at most 2048 rows, enough
for a 1920 x 1200 desktop. Larger surfaces use kernel composition with
direct row writes. The front buffer retains unchanged regions between
frames. Cursor underlay reads use the active surface. A mode change or
aborted frame invalidates retained contents and forces a complete repaint.
If the compositor exits or leaves pending work or a borrowed frame stalled
for five seconds of boot processor user or idle time, the session
discards the frame, repaints synchronously and attempts one restart per
session. The watchdog excludes kernel service time when the desktop
cannot run. Startup failure or a second exit leaves the kernel compositor
active. Shutdown suppresses restart.
See the [guest verification results](../docs/audits/compositor.md)
and [performance checks](../docs/audits/compositor-performance.md).

### Windows ABI subset

GDI32 forwards the following calls on AMD64 and I386. The
[ABI declarations](bindings/src/d3dkmt.rs) include size, alignment and
offset checks against SDK 10.0.26100.0. The provider handles native
pointers and uses the same private scalar transport on both architectures.

| Entry points, all prefixed with `D3DKMT` | Admitted behavior |
| --- | --- |
| `EnumAdapters`, `EnumAdapters2`, `OpenAdapterFromLuid`, `CloseAdapter`, `QueryAdapterInfo` | Enumerate and open handles, query adapter type only. A null array in EnumAdapters2 requests registry capacity. |
| `CreateDevice`, `DestroyDevice`, `CreateContext`, `DestroyContext` | BasicRender, explicit contexts, node zero, default or first engine, no flags or private context data. |
| `CreateAllocation`, `DestroyAllocation` | One standalone allocation per call. No resource group, preallocated system memory or global handle. |
| `CreateSynchronizationObject2`, `SignalSynchronizationObject2`, `WaitForSynchronizationObject2`, `DestroySynchronizationObject` | One unshared D3DDDI_FENCE per operation, no broadcast or CPU event. |
| `Render`, `Present` | One BasicRender command at offset zero or a windowed Blt with explicit source and destination rectangles and at most one matching source subrectangle. |

Driver-private allocation data consists of six little-endian 32-bit
words, starting with the four bytes `BR01`, then width, height, pitch,
format (0 for BGRX or 1 for BGRA) and alignment. The context exposes a
52-byte command buffer in process memory. A fill contains opcode 1,
destination handle, packed color and four rectangle coordinates. A blit
contains opcode 2, source and destination handles, operation (0 copy,
1 AND, 2 OR, 3 XOR, 4 source-over), opacity (0 through 255 for source-over,
zero otherwise), source rectangle and target rectangle. Coordinates are
left, top, right and bottom. Unsupported flags, patch lists, hardware
flips and other driver payloads are refused. The
[graphics probe](tests/modules/graphics.rs) uses public calls by default.
Run it with argument `b` only in DeadOS to test the private driver.

### Remaining work

The desktop path currently supports a single display and opaque window
layers. Shared GPU textures, public DWM effects and hardware-timed flips
remain outside this profile. The [Gen6 copy path](../docs/HARDWARE.md#experimental-gen6-desktop-copies)
only transfers pixels after composition. It exposes no new application
commands or GPU handles. General GPU rendering still requires a user-mode
driver interface, GPU address spaces, pageable
residency, DMA validation, interrupts, preemption, device reset and
hardware-specific timing support.

## Process and system information

OpenProcessToken records requested token rights for the caller's own
process. Other processes require query rights and the same user and
provide read-only token handles. A duplicate retains the token after
closing the original. AllocateLocallyUniqueId shares the kernel token
identifier allocator. The LocalSystem profile uses its user SID for the
default owner and primary group. TokenOwner and TokenPrimaryGroup
return pointers into the caller's buffer.
GetTokenInformation also exposes the user SID, groups,
assigned privileges, default DACL, token statistics, primary type, session, logon SID,
unsplit elevation type,
elevation, filtering status, restricting SIDs, UI access, AppContainer
status and AppContainer SID on the desktop profile. The desktop token
includes the logon SID and Everyone as enabled groups. Its group and
privilege set is smaller than the Windows set. TokenStatistics
reports stable instance and logon IDs, group and privilege counts,
the default ACL storage budget and an ID for token modifications.
The user environment provider cannot create AppContainer profiles or
derive their SIDs. Neither operation grants isolation.

CreateRestrictedToken derives a separate primary token from a handle with
TOKEN_DUPLICATE. It supports up to 17 SIDs to disable, eight restricting
SIDs and 64 privilege deletions or DISABLE_MAX_PRIVILEGE. A second
filter can only reduce the original restrictions' allowed SID set.
Disjoint intersections and other filter flags are unsupported. Discretionary
access checks intersect ordinary and restricting grants.
CreateProcessAsUserW supports a filtered primary token derived from the
caller's own process with query, duplicate and assign-primary rights.
The child receives a copy of the subject and default DACL. The creator
receives full initial process and thread handles. Subsequent opens check
the new descriptors. Cross-account launches remain unsupported.
A child on the interactive desktop needs at least low integrity. Lower
tokens fail with ERROR_ACCESS_DENIED there.

The creating thread's effective token must allow the executable open.
DeadOS captures and binds static dependencies with the image before
publishing the process. The initial thread also needs read and execute
access under the common volume file policy. For a suspended launch this
check occurs on the first resume that clears the suspension count, with
any initial thread token assigned by then. If the check fails, the child
exits with STATUS_ACCESS_DENIED before running user code. The returned
handles remain valid. Later DLL opens use the loading thread's effective
token. The check assumes a shared file descriptor policy across the volume.
Per-file ACLs and deferred resolution of individual imports are unsupported.

Filtered tokens permit privilege removal with TOKEN_ADJUST_PRIVILEGES
and no previous-state buffer. AdjustTokenPrivileges reports
ERROR_NOT_ALL_ASSIGNED when a requested privilege was already absent.
SetTokenInformation supports clearing or replacing the default DACL on
filtered tokens with TOKEN_ADJUST_DEFAULT. Ordinary access lists up to
1,024 bytes are copied into kernel storage. An ordinary allow or deny
entry for OWNER RIGHTS (S-1-3-4) with no ACE flags replaces the implicit
READ_CONTROL and WRITE_DAC grant to the owner. The access check still
requires a separate restricting grant on restricted tokens. The desktop
token's default DACL grants full access to its user and Administrators.
New processes, their threads and their tokens take their DACL from it. A filtered
token keeps this list, so a process whose token disables or restricts
those SIDs cannot open its creator.

TokenIntegrityLevel reports a mandatory label. TOKEN_ADJUST_DEFAULT
allows lowering it on derived tokens and on the caller's own live token.
The process, its threads and its token keep their original label, so
other processes at the new level do not gain access. The shared
discretionary check limits lower-integrity callers on unlabeled objects
to read and execute rights. Processes and threads also refuse reads from
below. A lower caller keeps only terminate, limited query and synchronize
rights on a process that grants them. This is a subset of mandatory
integrity control. Other changes to live primary tokens, AppContainer and
the restricting-SID checks of the object namespace remain unsupported.
CheckTokenMembership with a null token tests the effective user and
enabled groups, subject to implicit thread token query access. Explicit primary token handles fail with
ERROR_NO_IMPERSONATION_TOKEN. DuplicateTokenEx with default security
attributes supports independent primary and impersonation token objects.
Explicit impersonation handles can be queried for membership and level.
SetThreadToken accepts a SecurityImpersonation token of the caller's own
origin for its threads or a direct child's suspended initial thread.
The kernel retains the token through handle closure until replacement,
reversion or thread retirement. OpenThreadToken allows read-only queries
within a process and by its parent. OpenAsSelf uses the caller's process
identity for the check. Impersonation token queries require the originating
user SID to pass both the enabled and restricting SID checks. This is a
limited token policy. Arbitrary token security descriptors, delegation and
client impersonation over a pipe remain unsupported.

KERNEL32 owns process-only Toolhelp snapshots (TH32CS_SNAPPROCESS), with
kernel-retained records, independent enumeration cursors, CloseHandle and
process-exit cleanup. OpenProcess opens the real live process object with the
requested rights and the existing access check. GetSystemTimes sums the BSP
and online AP user, kernel and idle intervals in 100-ns units (kernel
includes idle). AP user slices and kernel
staging work are accounted separately. Processor counters are totals, not wall time.
GlobalMemoryStatusEx reports physical RAM and free pages from the allocator;
commit availability is bounded by admitted RAM and disk commitments and the caller's
mapping capacity, and virtual availability by its real reservation table.
GlobalMemoryStatus writes the legacy record size and the same six byte
counts, saturating each at SIZE_T_MAX. The x86 profile does not emulate
historical application-specific memory limits.
Task Manager displays the actual allocator commit charge and physical availability.

Task Manager is an ordinary `taskmgr.exe` PE with resource menus for each page,
two shared COMCTL32 report list views and a three-part status bar, selectable process columns, sorting,
Switch To, End Task, New Task, confirmed End Process, update-speed and CPU
history controls. K32GetPerformanceInfo reports the allocator's actual
physical pages/commit/peak, open handles and live processes/threads.
GetProcessTimes tracks scheduled CPU time and creation/exit times on the
retained process object; K32GetProcessMemoryInfo tracks resident working-set pages, private commitment, peaks and page faults.
The current profile has no separately managed NT pools or
general pageable Cache Manager. Data-section backing is counted as shared
physical frames; the NT pool/cache counters remain zero. Unavailable
queries are labeled N/A.
Report views support text columns, column widths, vertical and horizontal
scrolling, and per-row selection with one focused row. LVS_SINGLESEL
keeps selection exclusive. Other report lists support Ctrl-click, Shift
ranges and Ctrl+A. LVM_SETITEMSTATE can adjust individual items or set
and clear selection across all rows in a multiple-selection list.
LVIS_DROPHILITED marks a drop target independently of that selection.
LVM_SUBITEMHITTEST with zero wParam identifies report cells within the
visible body. The text-only control reports label hits for the cell.
Group queries and image hit regions are unsupported.
COMCTL32 icon modes, owner-data/owner-draw and header images remain
unsupported. Task Manager shows active titled windows. Its UI does not
yet support changing priority
classes, diagnosing hung windows, task tiling or session/logon/tray actions.
The Processes report supports Set Affinity through its context menu and View menu.

## Initial multi-processor support

The AMD64 BIOS/QEMU profile discovers enabled processors from the checksummed
ACPI MADT and starts up to 16 addressable xAPIC CPUs via separate retained
low-RAM trampolines and INIT/SIPI/SIPI. APs have individual stacks, GDTs,
TSS/IST state and atomic work mailboxes. The shared IDT is immutable after
boot; APs wake on a fixed-vector IPI, halt when idle and park on shutdown.
The `nosmp` boot option keeps the boot processor only. Invalid or unsupported
topology leaves the machine in the BSP profile, not a guessed core count.

Large file/resource staging fills can lend disjoint kernel-RAM ranges to
multiple CPUs and synchronously join them before publication. User address
spaces, device I/O and the GUI retain a single BSP owner.
APs can independently execute admitted CPL3 contexts with per-CPU syscall
stacks, GS and trap state. The scheduler prefers primary GUI threads on CPU 0
when permitted and workers on APs. File, virtual memory, section, registry,
handle and GUI services run on the BSP while AP slices continue; they read
and write user buffers as another thread would.

One lock guards the shared kernel state. The BSP holds it from each kernel
entry until it returns to user mode or halts. An AP takes it to perform a
dispatcher service: set, reset or signal an event, release a mutex or
semaphore, set or cancel a timer, wait for objects, wait on or wake an
address, or yield. The AP completes the waits that its signal satisfies,
unless they include a process, thread or port, and starts woken threads on
idle processors. If its own thread blocks, it selects the next one. These
services change no mapping and need resident user memory. An AP sends the
call to the BSP instead if the memory is not resident, the call creates an
object or returns a previous count, the AP's TSC differs from the BSP's, the
lock stays busy for 2 ms, or the BSP asks for the slice. The BSP performs the
same services without its device pass if the last pass ended less than 1 ms
ago. `user/tests/smp_waits.rs` is the native/guest PE check.

Before the BSP edits an address space, a fixed-vector IPI parks the AP
slices using that root and reloads their boot CR3. With PCID disabled and
non-global user mappings, this retires cached user translations before a
page can be unmapped or reused. A first touch of a demand-zero page only
makes its nonpresent leaf present and parks no slice. Section writeback,
paging and other access to pages that user roots may map park every AP
slice. Thread control, exception dispatch, module loading, process exit and
other services join every AP slice first. An AP entering any other syscall
saves the unexecuted service context and interrupts the BSP, which
dispatches it at once, even from user mode, without replaying the user
instruction. Stack faults are
resolved by the owner before the exact faulting context retries on an
eligible CPU; terminal exceptions are disposed of by the owner. Processor
number, tick count, performance counter and UTC time queries need no shared
kernel owner, so the calling CPU answers them without ending its slice. Boot
and S3 wake compare each AP's TSC with the BSP's. An AP whose counter differs,
or a processor without an invariant TSC outside a hypervisor, sends its clock
queries to the BSP. So do 32-bit performance counter and UTC time queries,
whose operation is in user memory. `user/tests/clock_services.rs` is the
native/guest PE check. This deliberately
serializes general kernel services on the BSP and dispatcher services on one
lock; it is not a fine-grained SMP kernel or asynchronous shootdown
implementation. The PIT tick preempts BSP
CPL3 approximately every 10 ms. An AP slice runs until it enters the kernel,
is parked, or has run 20 ms while other work eligible for that AP is ready.

PEB NumberOfProcessors and KUSER_SHARED_DATA ActiveProcessorCount describe
successfully started processors. KERNEL32 GetActiveProcessorCount and
GetActiveProcessorGroupCount expose the single admitted group.
GetSystemInfo describes the caller's architecture and address bounds.
GetNativeSystemInfo reports AMD64 through both ABIs. Processor family,
model and stepping come from CPUID. IsProcessorFeaturePresent reads
the shared processor feature table. It reports the selected CPU and
OS-enabled subset, leaving unsupported features including AVX clear.
GetCurrentProcessorNumber observes the executing logical CPU, with contiguous
group-relative numbers even if a firmware AP failed startup.
GetProcessAffinityMask, SetProcessAffinityMask and SetThreadAffinityMask
expose real single-group placement masks. Child processes inherit the
parent process mask; new threads inherit their process mask. Changing a
process mask replaces the masks of its live threads. A thread restricted
to APs can run even while no BSP user context is ready. The
`user/tests/affinity_services.rs` native/guest PE checks access rights,
invalid masks, migration, stack recovery, allocation and worker execution.
Task Manager
can switch between aggregate history and per-CPU history using the real
NTDLL `NtQuerySystemInformation(SystemProcessorPerformanceInformation)`
records. This is the only admitted class of that native query, including
whole-record partial buffers and checked return length. AP user execution
time contributes to per-processor and process user accounting; kernel staging
work contributes to AP kernel time. AP idle time excludes both.

## Native accessories

`notepad.exe`, `calc.exe` and `winmine.exe` are separate imported-API Rust
processes, launched through Explorer's Programs menu or Run. The text editor
uses USER32's shared multiline Edit (CRLF hard lines, selection, undo,
clipboard, line queries, caret, word-wrap layout and measured scrolling);
COMDLG32 owns the file chooser. The editor can switch between hard-line
and wrapped presentation, preserving document text and selection (changing
wrap recreates the control, which clears its undo buffer). Its status bar
is the shared three-part COMCTL32 control with the sizing grip. Notepad reads UTF-8 with/without BOM and BOM-marked UTF-16 LE/BE,
preserving the encoding and the first encountered newline convention on save.
New documents use UTF-8/CRLF. Invalid text and documents over 131,072 UTF-16
units are rejected; unsupported legacy encodings, printing and
search/replace remain future work. The common Edit control supports
hard line breaks and soft wrapping, but not the complete Windows EDIT
message set.

Calculator implements standard immediate arithmetic, decimal keyboard
entry, repeated equals, percentages, reciprocal, square root, memory and
clipboard. It retains binary64 intermediate values rather than rounding to
the display string. Scientific/programmer modes and exact decimal arithmetic
are not implemented. Buttons use USER32's owner-draw callback and
standard focus/capture/click semantics; the application supplies key
colors and labels.

The shared scrollbar renderer uses a classic stippled track with
proportional thumbs, disabled arrows when there is no scrolling range,
and multiline Edit handles page clicks and thumb dragging.

WIN32K retains window pixels in its session arena. A paint transaction
keeps the previous packed client image visible until the last paint DC
is released. Ordinary read-only DCs do not request a refresh. The
[graphics presentation path](#graphics-kernel-and-gdi32-thunks) also
accepts owned client updates from the software renderer.

A borderless WS_EX_TRANSPARENT child that has never drawn leaves the
underlying scene visible. Input, clipping and descendant windows remain
active. Its first published drawing enables the retained surface as a whole.
Partial transparency and general sibling paint ordering remain unsupported.

CreateIconFromResourceEx accepts owned 16x16 32-bpp RT_ICON images.
CreateIcon accepts 32-bpp sources from 16 through 256 pixels per dimension.
The classic desktop retains a 16x16 rendition with binary transparency,
sampling pixel centers and thresholding alpha at 128. WM_SETICON and
WM_GETICON track separate large and small handles. For the caption and task
button, USER tries the window's small icon, its large icon, then the class's
small and large icons in that order. Full-size drawing and partial alpha are
unavailable.
DestroyIcon rejects handles still assigned to a window.

Minefield is an independent mine-clearing puzzle with original artwork:
three board sizes, delayed first-safe placement, flood reveal, flagging,
adjacent-square reveal, win/loss, elapsed time and keyboard control.
The application owns its board and actions; the shell only launches it.

## My Computer and additional disks

Right-click My Computer on the desktop and choose Properties to open
System Properties. Refresh reads the processor identity and logical count,
usable and available physical memory, primary display adapter and mode,
and logical drive capacities again. Memory reflects the OS memory manager's
usable pages. Storage reflects volume capacity and free space where reported.
The Device Manager button opens the device inventory.

Open File Explorer with Win+E or Start > Programs > File Explorer. My
Computer and the Recycle Bin use this same window. With the desktop
running, `explorer.exe` opens an independent browser and accepts an
optional absolute folder path. Ctrl+N opens another window at the current
location. Selection, history and file transfers are local to each window.

The browser shows live logical drives, filesystem names, mount status
and directory listings. Enter a path in the address bar or double-click
to open subdirectories, text files or executables. Explorer
passes a selected executable's quoted path to CreateProcessW. This also
works on mounted [USB volumes](../docs/HARDWARE.md#usb-mass-storage)
and [native SD cards](../docs/HARDWARE.md#native-sd-cards).

The Folders pane follows navigation and loads subfolders on expansion.
Drag the divider to resize it. The shared tree holds up to 512 items at
32 levels. Use the address bar or file view for paths outside those limits.
F5 rebuilds the tree and refreshes the listing. My Documents opens the
profile's Documents folder, requesting creation on first use. Its tree
shortcut appears when the directory exists. A profile without writable
storage may be unable to create it.

Large Icons is the default view. Turn off View > Folders to show the
information pane in this view, including drive capacity when available.
Both views share the same selection and order. Click a Details heading
to sort, click again to reverse, or use the View menu in either view.
Drives, folders, Control Panel and the Recycle Bin keep separate orders
and column widths until the window closes. Drives default to drive letter order.
Folders precede files in either direction. Sizes and modification times
sort by their underlying values. Name comparisons fold ASCII case only.
Details shows up to 4,096 rows. Use Alt+Left/Right for history, Backspace
for the parent, Ctrl+L or Alt+D for the address, and F4 for locations
and recent paths. Tab and F6 cycle through the address, tree and file
view. Ctrl+F searches visible names in the current folder. Press Enter
to select a match, F3 to find the next and Escape to restore the address.
See the [File Explorer checks](../docs/audits/file-explorer.md) for
guest coverage and the Windows tree view comparison.

View > Show Hidden Files (Ctrl+H) toggles hidden files and folders for
this browser window. They start hidden and are omitted from Select All.
Copying or measuring a folder still includes its hidden descendants.
The Recycle Bin lists recoverable items regardless of the filter.
The Attributes column uses R for read-only, H for hidden, S for system
and A for archive.

Alt+Enter, File > Properties and the selection context menu open a
selection summary. A file or folder shows its location, logical size,
attributes and available creation, modification and access times. FAT
access times show only the date. A recycled item shows its original
location. A drive shows filesystem and status, with a capacity breakdown
when the volume provider supplies it.

For a single regular file on writable FAT32 or DeadOSFS, Properties
offers Read-only, Hidden and Archive when no other attribute is set.
Apply commits the change and keeps the dialog open. OK saves and closes.
Cancel discards changes since the last save. A changed drive assignment,
creation time or attribute set blocks a stale update. Read-only volumes,
folders, recycled items and multiple selections have no attribute editor.
Closing Properties refreshes the listing when saved flags have changed.

Folder totals exclude the selected folder itself. For multiple items in
a directory, totals include the selected items and all descendants.
Top-level file sizes in a multiple selection come from the current view.
The dialog scans folders in batches and stops on dismissal, an enumeration
failure or a device change. It does not follow directory reparse points.
These summaries are snapshots and do not load shell property sheet
extensions.

Ctrl-click toggles individual items, Shift extends a range and Ctrl+A
selects all. Ctrl+C and Ctrl+X keep the selected paths in this browser.
Ctrl+V copies files and folder trees or moves items on the same drive.

In a writable directory, drag selected items to a visible folder or
the Up button to move them within that drive. Hold Ctrl at release to
copy. The status bar shows the action and destination. Escape cancels
before release. Dropping on empty space, a selected folder or a file
does nothing. The gesture is local to My Computer. It does not provide
OLE drag and drop, cross-window transfers or automatic scrolling.
Up and Backspace select the previous directory in its parent.

Explorer enumerates a copy before creating entries. It refuses to merge
folders, overwrite an existing destination or paste a folder into itself
or its descendants. Planning, rename and deletion run on the Explorer
thread. A worker runs paste and drop operations. A transfer that takes more than
120 ms opens a modal progress dialog showing the current item and
destination. Copy progress uses the total file bytes. Moves and batches
without file data use the item count.

Cancel, Escape and the dialog close button stop a copy at a chunk
boundary or a move between items. Explorer keeps completed entries,
including created folders, and requests removal of an incomplete copy.
A failed batch reports how many operations finished. A cut retry applies
only to remaining paths. Closing My Computer or receiving a drive change
requests cancellation and clears the transfer. There is no system-wide
file clipboard.

Ctrl+Shift+N creates a folder. F2 requires a single selected item. Delete
moves files and whole folders to the Recycle Bin on their original volume.
If the drive cannot store the record or move the item, Explorer reports
the failure without falling back to permanent deletion. Shift+Delete
bypasses the bin for files and empty folders. A non-empty folder blocks
the entire Shift+Delete request. Confirmation defaults to No.

Open the Recycle Bin on the desktop or from Go. Restore returns selected
items to their original folders on the currently assigned drive letter.
A missing parent or occupied destination blocks the move. Delete inside
the bin permanently removes the selection, including nested contents.
Empty Recycle Bin applies to all listed items across mounted volumes.
Read-only items can be viewed but block actions that would modify them.
Batches stop on error and retain completed changes. A failed tree removal
can leave a partially emptied folder.

Explorer uses its own per-volume `DEADOS.BIN` directory. A `FORMAT` marker
identifies the store. A versioned UTF-8 record stores the type and relative
path for each same-volume payload. Explorer flushes the record before the
move and removes it after restore or permanent deletion. Unpaired or
malformed records are skipped. This is an Explorer feature only, with no
Windows bin format interchange, per-user separation or automatic expiry.

USB volumes are read-only by default. The experimental FAT32 boot option
allows saves on eligible whole-device and partitioned USB volumes.
My Computer and the file dialogs use the resulting mount permissions.
The writable FAT32 profile supports nested files, folder creation and
empty folder removal. Individual files can grow to 32 MiB. A writable
FAT32 volume can hold up to 2,048 files and folders across its tree,
subject to available memory and shared capacity across drives. Each
directory can hold up to 128 KiB of records. Long names consume extra
slots within that 4,096-slot limit. At capacity, creation fails. Existing
files can still be edited if there is sufficient disk space for the
replacement allocation. On writable FAT32, files and folders can move
to unused names on the same volume. Open file handles remain valid if
sharing permits the move. A folder move fails if a descendant is open,
the destination is inside the folder, or any resulting native path
exceeds 512 UTF-16 units.

On writable FAT32, `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING` can
replace a closed, writable regular file in the same folder or another
folder on that volume. The source must also be a regular file. The
source data and identity move to the destination name. Without the
flag, a name collision fails. Replacement with backup must stay in
one directory.
FAT32 long names are canonical. The wide file APIs preserve Unicode
spelling, including surrogate pairs, up to 255 UTF-16 units per component.
Case-insensitive FAT32 lookup and wildcard searches compare single-unit
uppercase mappings without normalization or expansion. Search expressions
accept up to 255 UTF-16 units. Generated ASCII short aliases
are checked for collisions within the parent folder. Both writable
and read-only FAT32 accept these stored 8.3 aliases in file and folder
paths. Long and short names identify the same object for sharing and
deletion. A new file can be created through an existing folder alias.
Standard FindFirstFileW/FindNextFileW searches match either spelling
and return the long name and its stored alias together. A standalone
8.3 name has an empty alternate field.
See the [writable volume limits](../docs/HARDWARE.md#writable-foreign-volumes-and-paging).

My Computer offers Eject for the selected drive or the drive being
browsed. SHELL32 implements the DeadOS verb `eject` through ShellExecuteExW
for explicit drive roots with no arguments. A successful request starts
no process. It removes all letters on the same USB device or SD card after checking
open references and flushing writable volumes. Errors include
ERROR_SHARING_VIOLATION for busy volumes, ERROR_NOT_SUPPORTED for fixed
drives, ERROR_NOT_READY for a lost attachment and ERROR_IO_DEVICE on a
failed flush. The command leaves USB ports powered and turns off native SD slot power.
The shared Open and Save As dialogs use the same drive assignments and
support editing the directory path. Unsupported volumes return
ERROR_UNRECOGNIZED_VOLUME (1005).

USB storage and native SD changes queue WM_DEVICECHANGE with DBT_DEVNODES_CHANGED
and a zero lParam for top-level windows. My Computer refreshes the
current directory and returns to the drive list if the directory has
disappeared. This path does not send per-volume or device-interface
arrival and removal records.

## Additional classic control and drawing limits

An initially empty, noncaptioned child window can have a border. Popups
can have a caption taller than the window. Their client extents stay
nonnegative and resizing restores their full frame insets.
Horizontal rebars accept up to 32 bands. Unicode toolbars support one row
of up to 64 buttons with inline labels, a caller-owned image list and
parent command notifications. Drag customization and string pools are
unsupported. Standard scroll positions and ranges belong to the owning
thread's window record. They do not provide interactive nonclient thumbs.

Memory DCs support up to 64 saved states per DC. Saved selections retain
their objects until a restore or DC deletion. Window DC snapshots and
nonzero mapping origins are unsupported. LPtoDP uses the identity mapping.
FrameRgn accepts rectangular regions. GradientFill handles horizontal and
vertical rectangles. GDI+ version 1 supports independent startup tokens, notification
hooks, caller-owned HDC graphics, clears, solid pixel or world pens and
line segments with optional sampled smoothing. A process can hold 256
sessions, hooks, graphics and pens in total. Image codecs, bitmap locks,
transforms and image drawing remain unsupported. DDEML, shell hook registration, clipboard format
name retrieval and icon metadata extraction remain unsupported.
