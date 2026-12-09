# User application contracts

These are the current user-mode services for DeadOS's NT 10 compatibility
attempt, not a complete implementation of the Windows API.

Applications are ordinary PE executables importing NT/Win32 DLLs. A program
owns its content, resources, commands and application state. Shared providers
own controls, input, dialog lifetime and Shell services. Extend a provider when
an API is missing; do not make every application implement a substitute.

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
submenus, selection notifications, focus and lifetime. Keep app-specific
actions out of that implementation.

## DLL initialization belongs to the loader

The kernel captures and maps the complete image graph. The first user-mode
entry is the owned NTDLL `DeadosProcessStart` bootstrap, which initializes DLLs
in dependency order before calling the executable's actual PE entry. This is
an internal DeadOS loader contract, not an implementation of a differently
shaped Windows entry-point signature. It applies to every admitted NT/Win32
process, independently of its executable name.

LoadLibraryExW runs actual DLL entry callbacks before returning a new handle.
Repeated retained loads do not repeat initialization. Final FreeLibrary calls
detach in reverse initialization order before unmapping. Failed dynamic
initialization returns error 1114 and rolls back the new graph while retaining
existing references and state. A failed static process attach exits with
status C0000142 without entering the application or running a detach pass.
ExitProcess notifies DLLs before handle and mapping cleanup; NtTerminateProcess
ends the process directly. Authored native/guest traces check these differences.

The private module transport and statically linked verification clients move
together; applications should use the stable DLL contracts. Loader callbacks
are serialized. Loading or freeing another DLL from a callback is unsupported
and reports error 50. TLS directories, delay imports and new-thread callbacks
remain outside the current profile.

## Stack growth and selected C runtime contracts

Each thread retains its PE reservation and initial commitment separately. A
user-mode nonpresent read/write of the next adjacent stack page can commit one
zeroed RW/NX page and update TEB.StackLimit before retrying the instruction.
Recovery saves every general register, FPU/SIMD state and interrupted flags.
Growth retains an inaccessible bottom page. Skipped-page, protection, execute,
foreign-stack and exhausted-reservation faults do not enter this recovery path.
General user exception dispatch and user-created PAGE_GUARD mappings are not
implemented by this stack mechanism. Syscall buffers must be logically committed;
demand-zero destinations are materialized by the stopped kernel owner.

The owned msvcrt DLL exposes actual writable `_commode`, `_fmode` and
`_wcmdln` data in its own mapped image. It has a genuine DLL
entry that initializes `_wcmdln` from this process's command line before client
entry and clears it during detach. The raw zero defaults for the two mode
globals match the selected native legacy msvcrt contract, tested with a fresh
authored PE. CRT stream/file functions are not yet exported.

`_initterm` invokes non-null constructors in the caller's half-open table.
`_initterm_e` also stops and returns the first nonzero initializer result.
The provider shares the existing real `memset`. `__wgetmainargs` builds actual
wide argument arrays, with legacy MSVCRT program-name and doubled-quote rules.
It expands real wildcard matches, including quoted patterns and directories,
keeps unmatched patterns, and preserves each path prefix. Sorting follows the
file provider's selected ASCII case-insensitive namespace. Repeated calls
replace argv and retain the owned first-call environment snapshot. Returned
arrays are NUL-terminated pointer tables; allocation failures report errno.
The startup descriptor sets the queryable new-handler mode. CRT malloc/new
and their failure-handler policies are not yet exported.

`atexit` and `_onexit` own a fallible, heap-backed callback queue. Full cleanup
runs it in reverse registration order and accepts registrations during a
callback. `_cexit` returns; `exit` then invokes ordinary process exit. Quick
cleanup suppresses callbacks during later DLL detach while retaining them for
a later explicit full cleanup. `_c_exit` returns; `_exit` terminates. Direct
Win32 ExitProcess can run pending CRT callbacks during CRT DLL detach,
after other DLLs have received detach notifications. Authored native/guest
traces check the different observable states and actual exit codes.

CRT objects and code live in their own DLL. It imports ordinary Kernel32 heap,
file and environment APIs; it shares the process heap with its clients. Final
FreeLibrary runs pending callbacks before unmapping; a subsequent load starts
with fresh mode/error data and initialized command-line state. Its arguments,
environment snapshot and callback queue are released by CRT detach. USER/Shell
and core loader state remain with their providers. Authored native/guest tests
check retained references, final release and reload without a static CRT import.

GetEnvironmentStringsW returns an independently allocated snapshot which remains
valid across environment changes, and FreeEnvironmentStringsW releases it. CRT
startup uses those ABI calls rather than private process-parameter access.
See [the CRT provider](msvcrt/README.md) for its build and ownership boundary.
CRT buffered streams and general C/C++ exception contracts remain unimplemented.
These conventional DLL contracts are independent of opt-in Rust startup helpers.

## Current compatibility profile

GetModuleFileNameW returns the actual retained module path, including the main
executable, with bounded output and native truncation errors. The current
namespace reports canonical DOS paths for the mounted C drive.

LoadLibraryExW supports exclusive raw-data (0x40) and image-resource (0x60) views
in a distinct kernel catalogue. ResourceFile accepts PE32 and PE32+ data layouts;
normal executable admission remains AMD64-only. Views have real read-only NX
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

VirtualQuery/VirtualQueryEx and NtQueryVirtualMemory (MemoryBasicInformation)
return the real free/reserved/committed runs, initial reservation protection,
current page protection, and mapping type. Cross-process protection changes
require PROCESS_VM_OPERATION. Queries require PROCESS_QUERY_INFORMATION as
specified by the public VirtualQueryEx contract; query-limited-only handles
are not admitted by this initial profile. This profile does not allow
protection changes to loader-owned images, managed stacks, resource views or
system data. Loader-owned image allocation protection reports DeadOS's
loader policy; native SEC_IMAGE views report PAGE_EXECUTE_WRITECOPY. Guard, private-memory
PAGE_WRITECOPY protection and cache modifiers remain unsupported; data-section
copy-on-write views and optional private paging are described below.
The lower virtual address range is not available to the private allocator. The `vm_protection_services.rs`
native/guest test covers the private region ABI, protection transitions,
rollback, decommit, child-process access and terminal access violations.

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
file handle. The supported x64 classes are:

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
before committing to power-off. A successful complete-cache write or flush
retires those deferred references. Truncation (SetEndOfFile and overwrite),
rename and deletion are still rejected while a data-section lease exists.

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

Nonresident persistent file-backed pages now read their actual byte ranges
from the storage device. The boot data store resolves the current published
bank; FAT resolves its validated cluster chain, exFAT its admitted
contiguous extent, and NTFS its current resident or nonresident data
attribute. The range reader clips at EOF. With an exact resident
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
charges and residents. Foreign file-backed sections admit entire backings
and views up to 8 MiB (DOSFS and anonymous sections remain at 1 MiB).
There are eight live section objects, up to eight backing objects, 32
views per process, and 8192 global shared-record slots including system
data. Reservations consume a shared-record slot and RAM commitment but
not a resident PFN; an admitted full view still needs available page-table
space, and COW views need their own private commitments.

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

The current owner-directory ceilings are 512 hardware table descriptors
and 2048 logical metadata groups (at most 131072 leaves, or 512 MiB,
including process startup/image mappings). They are descriptor limits,
not preallocated physical tables. Sparse layout, available ordinary RAM,
commitment and region capacity can reduce admission earlier. Both
hardware table and metadata PFNs are charged against ordinary RAM.
The bootstrap verification path retains its fixed test-table profile.
The table encoding and retirement rules follow the published AMD64
Architecture Programmer's Manual, Volume 2, and Intel SDM Volume 3A
paging-structure invalidation contract.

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

The optional dedicated private paging device is a raw 512-byte-sector
VirtIO block image, not a mounted user volume or NT pagefile.sys. Create a
new image with `python scripts/paging_image.py target/paging.raw` and attach
it as the fifth VirtIO block device, after the four data-volume slots.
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
validates wrapping indices, returned heads, lengths and status, drains
every chain on normal I/O errors, and resets/disables bus mastering on
malformed completion or timeout. Small queues fall back to a smaller
batch, including one request. This path is synchronously drained by its
owner; asynchronous application I/O and interrupt-driven submission are
not implied. The five statically retained DMA arenas cost 80 KiB each
(previously 20 KiB); small reported queues use fewer records without
changing this allocation. Queue and ordering rules follow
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
An unresolved permitted user paging fault terminates with
STATUS_IN_PAGE_ERROR rather than returning fabricated data. This is not
yet a complete user-mode NT exception dispatcher.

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
from their retained GRUB modules; mutable memory-backed sources retain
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
needs no disk read. A failed permitted fault takes the existing default
STATUS_IN_PAGE_ERROR path (not a complete user exception dispatcher).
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

The previous 1 MiB executable-image and 2 MiB aggregate-source/DLL
image ceilings remain removed. Executable mapping capacity is now
independent of a contiguous full-image allocation; file parser, module,
mapping, ordinary RAM and filesystem limits still apply. Persistent
source snapshots also no longer require adjacent physical pages. The
source aperture has a 1 GiB virtual slot per snapshot; the authored
C: persistent store limits each file to 1 MiB, and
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
remain eager in loader-bound images, BSS pages remain private on first
touch, and image VirtualProtect is not implemented. Raw SEC_IMAGE views
use the original source layout without applying loader patches.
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
chain in its donated storage (at most 64 KiB per volume slot). A hit
for the same file identity, first cluster and length reuses only the
allocation geometry; it still reads and checks actual file data.
On a miss, the full chain, mirrored FAT entries, expected length and
admitted occupancy are checked before publishing the cache key. Every
mutation attempt that can change allocation, raw-device borrow, failed
reader callback or remount invalidates the geometry. Destructive
allocation admission checks the actual FAT even on a previous hit.
The cache assumes exclusive device ownership and does not support
external edits to a live mounted image.

Writes and EOF changes stream a candidate allocation with a 4 KiB
output window. Unchanged data comes from the old resident cache or the
admitted old disk extent, with cold pages checked against published CRCs.
Fully overwritten pages and new zero-filled gaps require no old reads.
Within each output window, consecutive physical sectors are staged as
one run; a fragmented FAT chain splits at the actual discontinuity.
VirtIO copies these runs into its bounded request queue and retires them
in batches. An old-data read first completes staged candidate writes,
so a failed completion is a device mutation failure rather than a
recoverable source refusal. NTFS aligned metadata writes and exFAT
cluster writes also use the contiguous transfer contract. FAT16/32
allocation and release edit consecutive logical-chain entries sharing
a FAT sector together, check all mirrors and preserve unrelated entries
and FAT32 reserved bits. FAT12 keeps its packed-entry path. The ATA
fallback completes each sector synchronously.
DOSFS retains the alternate-bank root protocol; FAT, exFAT and NTFS
retain their allocate/flush/publish/retire order and dirty-volume policy.
A source refusal before allocation metadata publication retires the
candidate writes and leaves the previous file usable. A failed device
write/flush or uncertain metadata publication still poisons the mount.
This is transaction-local write staging, not a lazy dirty-file cache:
all data must complete and flush before publishing new allocation
metadata, and successful ordinary writes remain durable.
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
patch and bounded page windows are staged in RAM. Foreign FAT12/16/32,
exFAT and NTFS regular files can grow to 8 MiB; the DOSFS v1 fixed 1 MiB
bank geometry is unchanged, with no disk format migration. The resident
volume cache has a global 4096-page (16 MiB) slot budget, independent of
per-file logical page stamps. Mount/import and cold reads resolve the
file allocation once per reader scope; imported data is checked page by
page without warming the cache. Synchronous transfers above 1 MiB use
temporary, independently owned physical-frame snapshots, released on
success or failure. Source capture completes before publication; reads
stage every byte and admit the destination before copying. These are
bounded by available physical memory and process address space, not a
promise of a single 8 MiB user buffer. Large ordinary transfers also
work against live mapped files: resident shared data takes precedence over
published bytes, cold runs use scoped readers, and post-commit alias refresh
uses the retained patch snapshot rather than allocating new shared PFNs.
Loader and resource staging limits are unchanged.
SEC_IMAGE_NO_EXECUTE, inherited views and custom security descriptors
are also unsupported. No third-party
dependency is used.

`user/tests/section_services.rs` checks named and unnamed lifetime, duplicate
names, cross-process coherence, native remote views, errors, offsets and
read-only files. `user/tests/section_writeback_services.rs` checks writable
file extension, independent mapping objects, access rights, flush ranges,
read-after-flush, handle lifetime, unmap and process-exit persistence.
`user/tests/file_cache_services.rs` checks ordinary I/O against dirty mapped
data, writes observed through read-only and read-write aliases, a separate
process's buffered reads/writes, sparse growth, independent section sizes,
truncation rejection with views live, and byte-exact readback after reboot.
`user/tests/copy_view_services.rs` compares protection queries, duplicate
private views, cross-process isolation, concurrent COW faults, kernel-buffer
writes, file offsets, unmap/exit and byte-exact persisted data.
`user/tests/demand_section_services.rs` checks nonresident committed views,
working-set growth on access, anonymous and file-backed sharing, pending
source and destination buffers crossing page boundaries, dirty writeback,
COW isolation and byte-exact persistence after reboot.
The `user/tests/range_write_services.rs` probe checks cross-page edits,
full-page overwrites, sparse extension, truncation, invalid input and
resident/nonresident transitions with byte-exact reopen/reboot validation.
Its DeadOS-specific pressure mode verifies a 13-byte write does not warm
the entire cold 65-page file, and a 128 KiB extension gap stays uncached.
The fault modes abort a stream on an old extent read error after a
candidate page has been written. They verify unchanged size, position
and data for ordinary writes, retained dirty aliases for mapped flushes,
and successful retries through the existing owners.
The `user/tests/large_file_services.rs` probe checks byte-exact 2 MiB+
synchronous I/O, a single unaligned replacement above 1 MiB, position
and size, zero-filled write gaps, invalid-buffer errors, truncation,
reopen and reboot. The strict mode separately checks DeadOS's stronger
capture-before-publication guarantee: Windows 11 x64 (build 26100,
non-elevated) was observed to modify the accessible prefix of a failed
write; its common mode supplies an unchanged prefix. Boundary modes
check the 8 MiB foreign and 1 MiB DOSFS limits, including failed
extensions. Its disposable-guest fault mode injects one read error after
the first MiB and verifies no output bytes or file position change,
followed by a byte-exact retry. FAT12 additionally has an in-memory
floppy-format remount test above the former file-size limit.
The `user/tests/large_section_services.rs` probe extends a 2 MiB+ file
to a 3 MiB+ mapping, verifies full and nonzero-offset views, an
independently created cross-process mapping, COW isolation, large
ordinary reads and writes against dirty aliases, extension beyond
the original section size, trimming/refault and byte-exact reboot
readback. The same common PE runs on Windows 11 x64 build 26100
without elevation. The DeadOS-specific boundary mode admits a complete
8 MiB foreign view and rejects a larger section; DOSFS remains capped
at 1 MiB. The alias mode checks snapshot semantics for overlapping
mapped I/O buffers, and the disposable FAT fault mode verifies retry
and retention of dirty aliases after an old-extent read fails during
a >1 MiB replacement. The common test frees its private scratch buffer before working-set
trim to exercise file-backed refault independently of private paging.
The `user/tests/growing_memory_services.rs` probe reserves and commits
32 MiB, touches both ends of every page, decommits an 8 MiB middle
range, verifies adjacent contents, recommits and checks zero-fill,
changes protections, verifies failed range protection, and releases
and reuses the allocation. Its strict mode checks that commit allocates
only metadata PFNs before access and that the metadata returns after
release. Its elastic mode trims a 3 MiB+ private file buffer and checks
two single-call ReadFile restorations spanning more than the old
256-page resident pool. The same functional PE runs on native
Windows 11 x64 build 26100 without elevation.
The `user/tests/dynamic_table_services.rs` probe commits 96 sparse
leaves separated by 2 MiB, decommits alternate leaves and verifies
their surviving neighbors, zero-filled recommit, release and repeated
use in three distinct PML4 branches. Strict mode checks reclamation
of data, metadata and the last hardware leaf-table PFNs. Dense mode
commits 128 MiB, touches every 256 KiB group and the final byte,
decommits/recommits a 32 MiB hole and checks protection/query behavior.
The common modes use the same ordinary PE on Windows 11 x64 build
26100 without elevation. Host tests exercise noncontiguous table
ownership, placeholder preservation, detached build rollback,
partial table allocation failure and root retirement.
The `user/tests/volume_cache_services.rs` probe exercises partial
cache population, selective ageing with an open handle, file length,
close/reopen, byte-exact readback after reboot, truncation, delete-pending
lifetime, old identity retention across DOSFS replacement, and executable/
resource loading. Its DeadOS-specific pressure mode checks that opening
a cold file allocates no file-data pages, one 128 KiB read fills only its
32 pages, and cold pages retire while two hot pages are repeatedly read.
The native mode checks functional I/O without assuming caching policy.
The QEMU fault mode verifies a failed ordinary cold-page read allocates
no PFN and can be retried through the same description.
The `user/tests/working_set_services.rs` probe checks actual handle rights,
self and remote trim, working-set reductions on a 1 MiB mapping, repeated
refaults, private COW isolation, handle lifetime and byte-exact persisted
data. Observed local NT 10 behavior is compared with the same PE on Windows;
the public MapViewOfFile contract does not guarantee ordinary I/O coherence.
The `user/tests/cache_pressure_services.rs` probe populates three files,
keeps a nonzero-offset alias active in another process, retains dirty final
partial pages and private copies, checks byte-exact refaults and validates
persistence. Its DeadOS-specific pressure mode additionally checks physical
availability against the pre-population baseline, working-set reduction
and page faults without explicitly requesting a trim. Direct disk faults
can span multiple sweeps, so the test does not require all reclamation to
occur after the gap begins. Those policy thresholds are not Windows guarantees.
The `user/tests/private_paging_services.rs` probe exercises private-memory
trim, disk refault, cross-page kernel input/output, nonresident protection,
decommit/recommit, slot reuse, remote process trim and durable file output.
Its explicit paging mode requires a mounted paging device and checks
physical availability and working-set effects as a DeadOS policy test.
The `commit_pressure_services.rs` probe uses two processes on a low-RAM
guest to commit beyond the managed RAM limit, check exhaustion, verify
automatic cold-page eviction, exercise full-pool replacement and
cross-page kernel output, and check all private bytes after refault.
The native mode verifies the same allocation and data contracts without
assuming DeadOS's internal commit or replacement policy.
The `large_paging_services.rs` probe checks a 6 MiB + 17 byte file read
into trimmed private memory, a write captured from trimmed memory, and
byte-exact durable reopen. Its strict mode requires a working-set drop
beyond the old device capacity. Its low-RAM pressure mode also checks
16 MiB of private commitment, refaults, and high-range decommit/recommit
without assuming the same physical-memory threshold on native Windows.
Its trim-only mode writes and checks both ends of each page of a 16 MiB
allocation through two explicit trims/refaults. The common mode applies
the same data checks without DeadOS-specific working-set thresholds.
Its rollback mode requires a one-shot write or flush I/O error in the
first batch on a separate disposable QEMU paging image. It checks that
the failed trim leaves all bytes and resident PFNs intact, rewrites the
data and verifies a successful trim/refault. A one-shot page-read error
on the demanded page instead terminates the common rollback probe with
STATUS_IN_PAGE_ERROR; the next invocation verifies reuse without the
error. A one-shot error on a speculative neighbor leaves the demand
intact and the subsequent real access retries the slot. The read-ahead
mode verifies forward and backward groups, no-access and uncommitted
boundaries, sparse access without extra residents, and full data
preservation. The output-fault mode verifies that an injected failure
in a required grouped read leaves the complete user destination
unchanged, and retries a successful ReadFile. The common modes run
without injection or DeadOS-specific working-set assertions on native
Windows. Do not use the injection profile on a user disk.

The page-sized request and 16-page flush policy were originally measured with the
same release PE (6 MiB + 17 bytes, NTFS), on QEMU 11.0.2 TCG with one
vCPU, 256 MiB RAM and the 256 MiB paging image. Across three runs the
median probe time fell from 30.631 s to 13.236 s. The dedicated paging
device reported identical read/write byte totals, with 36,896 to 4,612
read requests, 24,600 to 3,075 write requests, and 3,075 to 194 flushes.
This measures that workload, not a general filesystem or fault latency
guarantee.

The subsequent multi-request transport was compared with the single
outstanding-request build using the same QEMU configuration and PE
inputs. Three NTFS workload runs had median times of 13.432 s and
12.333 s (overlapping run ranges, so no general speedup claim).
Across three new runs the paging device retired 23,645 chains with
15,002 notifications, including mount and shutdown, and reached 16
outstanding requests. The NTFS device completed more than 115,000
requests, exercising the 16-bit ring index wrap. Three memory-only
16 MiB trim/refault runs had median times of 9.686 s and 7.788 s, with
identical transferred bytes and 16,898 chains per run; notifications
fell to 9,218 per run. A disposable paging device with QEMU request
merging disabled injected an error into one chain of a submitted group;
the failed trim and successful retry preserved data while the device
returned all 152 chains at shutdown, including out-of-order completions.
The legacy 4 MiB image also passed on a four-descriptor queue (depth one).
Read-ahead was measured with the same memory-only PE and QEMU
configuration, against the immediately preceding multi-request build.
Three runs produced median times of 7.849 s and 3.644 s, with identical
read/write bytes and chain counts. Per run, individually resolved
stored-page faults dropped from 8,192 to 1,026, with 1,024 additional
group reads. Paging queue notifications fell from 9,218 to 3,076.
The strict boundary probe failed at the expected first working-set
check before the change and passed afterward (also with the depth-one
legacy paging image). The four-core exFAT transfer, 80 MiB pressure,
and demanded/speculative/output failure modes passed; the low-RAM
pressure trace had no speculative groups. Common boundary and output
checks passed on Windows 11 build 26100 x64, non-elevated.

The `grouped_file_services.rs` probe seeds a 2 MiB + 17-byte file
separately, verifies forward and backward mapped reads around a working-set
trim, then verifies a cold ordinary file read. Strict mode checks bounded
read-ahead attachment after adjacent demands, not a Windows working-set
guarantee. On the same QEMU 11.0.2 TCG one-core, 256 MiB guest and identical
release PE, three NTFS runs had median times of 5.056 s before and 1.637 s
after grouping. Device read requests fell from 14,349 to 1,800 per run and
read bytes from 7,346,688 to 6,560,256 (including filesystem metadata).
Strict mode failed at the first grouping assertion on the prior build and
passed afterward. Separate FAT16 one-shot EIO profiles verify that speculative
failure preserves the demanded page and buffered failure leaves the destination
unchanged; both exercise successful retry. FAT32 strict mode, the existing
four-core exFAT large-section dirty/COW alias probe and the 80 MiB NTFS common
probe also passed. Common mode passed on Windows 11 build 26100 x64,
non-elevated. Fault injection must use disposable images only.

For grouped filesystem writes the same probe's seed operation creates
a 2 MiB + 17-byte file and calls FlushFileBuffers and CloseHandle.
Each measured run starts without that file; common-mode verification
and deletion follow outside the measurement. With identical release
PEs and QEMU 11.0.2 TCG guests (one core, 256 MiB), three runs per
filesystem produced NTFS median times of 1.626 s and 0.735 s and FAT32
times of 4.307 s and 0.820 s. NTFS write requests fell from 4,156 to
527 with identical write bytes (2,127,872) and 14 flushes. FAT32 write
requests fell from 12,305 to 593, write bytes from 6,300,160 to 2,138,624
and read requests from 4,113 to 82, with 12 flushes in both builds.
The counters include allocation and namespace metadata. All common
verification and cleanup operations passed; this write-only optimization
did not accelerate the repeated FAT32 chain-validation workload.
The seed/common/cleanup modes passed on Windows 11 build 26100 x64,
non-elevated, using the identical PE.
The `fault-write` mode runs on a separate, previously seeded FAT16
image with a one-shot error on a new candidate's first write. A later
cold source-page read would force that staged write to complete. The
probe checks a failed WriteFile, zero bytes reported, unchanged
file position and size, and refusal of FlushFileBuffers on the poisoned
mount. Independent offline inspection confirmed the original data hash,
root record, and all 1,025 original chain entries were unchanged with
the dirty flag set. Only disposable images are suitable for this test.
Four-core exFAT large-section create/verify and 80 MiB DOSFS range
write/create/verify (including mapped aliases) passed. Both of those
common probes also passed on Windows 11 build 26100 x64, non-elevated.
At 80 MiB, the large NTFS write/patch/extend probe passed, but its
separate full-file reread failed at assertion 31 on both the build
preceding grouped writes and the grouped-write build. The read path
could allocate cache frames in addition to the transfer snapshot.
After rebooting the updated volume in a 256 MiB guest the same verify
probe passed, including byte-exact persistence and truncation.

The subsequent FAT geometry-cache benchmark used the identical release
PE on the same one-core 256 MiB QEMU 11.0.2 TCG configuration and cloned
FAT32 images. After separately seeding the file, three common-mode
forward/trim/backward/buffered-read runs had median times of 5.801 s
and 1.615 s. All prior runs issued 18,765 reads and read 15,112,704
bytes; the first cached run issued 1,605 reads and read 6,326,784
bytes, including initial chain admission. The next two issued 1,539
reads and read 6,292,992 bytes. File content verification and deletion
passed in both builds. The unit probe checks that a warm geometry hit
still issues data reads, that file switches and same-size replacements
refill the chain, and that transport and mirror failures are propagated.
The 80 MiB NTFS `large-file-services` strict/create and separate verify
probe now passes at its former failing assertion and verifies the
remaining bytes and truncation. The serial trace shows 515 mandatory
snapshot pages admitted with only 694 ordinary pages available and no
optional cache fill. Under pressure, extra disk reads are preferable to
exhausting the required snapshot. The 80 MiB FAT16 `fault-buffered`
probe passed with exactly one injected read error, unchanged destination
and successful retry through the nonwarming path. The four-core FAT32
large-section create/verify probe also passed (dirty aliases, COW,
nonzero view offsets, child process, ordinary I/O and durable reopen).
The unchanged common and large-section probes previously passed on
Windows 11 build 26100 x64, non-elevated.

The `cache_demand_services.rs` probe holds three linked 1 MiB file
caches open, a dirty mapped page, a private copy-on-write page and an
unlinked DOSFS replacement's original open description. In separate
80 MiB one-core guests, the preceding build failed assertion 20 both
for a 2 MiB + 17-byte buffered read (only 261 ordinary pages available
for the 513-page snapshot) and for a larger file-backed section.
The same release PE succeeds on the demand-reclaim build in both modes.
The read run reclaimed 136 pages (128 cold, 8 hot) to reach exactly
513 available snapshot frames; the section run reclaimed 225 toward
its mandatory backing growth. Both verify original cached file bytes,
dirty and COW contents, the retired identity's original data, the
replacement's data, and clean handle/file teardown. The common read
and lifetime workload passed natively on Windows 11 build 26100 x64,
non-elevated. The section pressure size is DeadOS-specific, not a
Windows caching-policy guarantee.
The low-RAM injected buffered-read error still leaves the destination
unchanged and permits a successful retry. The separate four-core
periodic-pressure probe initially hit its old minimum of 64 refaults
after read-ahead was introduced, even though 384 shared pages were
reclaimed. The corrected pressure-specific assertion allows at most
eight attached pages per demanded fault (at least 16 demands for the
required 128-page retirement); the working-set, dirty/COW, hot
cross-process alias and byte-exact persistence assertions are unchanged.
Both the prior and current builds passed the corrected pressure and
verify modes with identical device I/O counters.

The `loader_demand_services.rs` probe uses a 1 MiB committed initial
PE stack (/stack:1048576,1048576) and three open 1 MiB file caches.
Its independently authored `tests/modules/loader_pressure.rs` DLL
fixtures are built as native x64 cdylibs with /entry:initialize,
/nodefaultlib and the normal Windows subsystem. Their 1.5 MiB BSS
variant exercises eager executable mapping, the loader_fail cfg rejects
process attach, and loader_resource cfg selects a 960 KiB BSS resource
image. With the same release PEs and 80 MiB one-core guests, the prior
build failed process creation (21), DLL loading (30) and image-resource
loading (50). The new build passed all three, reclaiming 261, 64 and
33 clean pages respectively during preflight. The failed initializer
also returned the expected ERROR_DLL_INIT_FAILED and left no catalogue
entry; a subsequent valid DLL could load twice at the same base and
prove both ends of its BSS were freshly zero-initialized.
Separate retry-process and retry-library modes leave enough ordinary
frames for image data but not mapping metadata. They failed on the
prior kernel, then passed using the identical probe on the new kernel.
The trace records physical-exhaustion rollback followed by a successful
retry, reclaiming 70 and 18 pages respectively. All pressure modes read
and verify the original cache files after releasing the commitment.
The common probe passed on Windows 11 build 26100 x64, non-elevated,
and on a four-core 256 MiB guest; an independent four-core persistent
executable/resource load and deletion probe passed as well.

The `image_sharing_services.rs` probe and independently authored
`tests/modules/image_share_fixture.rs` fixtures exercise simultaneous
loads of the same DLL, a 512 KiB read-only payload, relocated code
pointers and distinct writable state. Build the DLLs as native x64
cdylibs with /noentry, /nodefaultlib, /base:0x1b8000000; the
image_conflict cfg produces the smaller conflicting image.
The strict test failed at assertion 11 (nonprivate working-set
accounting) on the preceding build and passed afterward.
The identical measurement PE on one-core 256 MiB QEMU 11.0.2 TCG
guests recorded a second process's additional system commitment
of 521 pages before and 254 after in all three repetitions. Serial
counts identify 134 executable/provider pages and 133 DLL pages
reused, for 267 fewer committed frames (1,068 KiB, 51.2% of the
measured increment). The child's working-set excess over private
commitment changed from zero to 253 pages; this is not a general
Windows working-set formula. A conflicting image at 0x1b8000000
forced the child DLL to 0x1b8010000: 132 identical pages were reused
and one different relocation page was created. Strict relocation
passed on one and four cores, including independent writable state
and reload after the other process exited. Both common modes passed
on Windows 11 build 26100 x64, non-elevated. The 80 MiB loader
process and attach-failure rollback regressions still passed.
The host unit test checks identical physical translations,
write-protection refusal, failed loan rollback and final-frame
retirement. Guest shutdown checks the index is empty.

For initial image demand paging, the fixture exports an aligned 512 KiB
patterned read-only payload. The sharing modes explicitly touch all
payload pages before testing concurrent sharing/relocation. The
`demand-common PATH` mode verifies MEM_IMAGE/MEM_COMMIT/read-only
VirtualQuery results, a cross-page file write from the untouched image
buffer, byte-exact readback, a first access to each page and DLL
unload/reload. Supply a disposable writable file path. The common demand
and both sharing modes passed unchanged on Windows 11 build 26100 x64,
non-elevated. The `demand-strict PATH` mode checks DeadOS residence and
fault accounting; the previous eager-sharing kernel failed assertion 33,
and the new kernel passed. In three measurements on one-core 256 MiB
QEMU 11.0.2 TCG guests, `demand-measure PATH` reported the following
incremental working-set pages (after LoadLibrary, GetProcAddress and
VirtualQuery, then after touching the payload):
| Metric | Eager sharing | Demand materialization |
| --- | ---: | ---: |
| Added resident pages during load and query | 135 | 4 |
| Added resident pages when touching all 128 payload pages | 0 | 128 |

The first measurement is 131 fewer resident 4 KiB pages (524 KiB,
97.0% of the measured increment); touching the payload restores its
full resident working set. These are per-process working-set increments,
not a general whole-system RAM saving. The strict page-in test confirms
that the 128 payload pages were still pending after the kernel-only
capture. Relocated and unrelocated concurrent loads passed, including
independent writable state and final image-owner retirement.
Host unit tests cover complete prefix/padding comparison, denied write,
failed attach preserving the placeholder, immutable private fallback and
retirement of both attached and untouched pages.

The image reclaim modes extend the same fixture. `trim-common PATH`
loads a conflicting image and then the payload DLL, touches every
payload page, trims the working set and verifies retained MEM_IMAGE
commitment/protection, kernel capture across two evicted pages, every
payload page on refault, the relocated call target, writable state
and unload/reload. `trim-alias-common` trims a live child's working
set while the parent's shared bytes remain resident; both common
modes passed on Windows 11 build 26100 x64, non-elevated.
The previous demand-only kernel failed the stricter image trim at 44.
The new kernel passed, and three identical measured probe runs
(`trim-measure PATH`, one core, QEMU 11.0.2 TCG, 256 MiB, no paging
device) produced:
| Incremental reduction after the trim call | Demand-only kernel | Clean-image trim |
| --- | ---: | ---: |
| Resident pages in target working set | 0 | 138 |
| System committed pages | 0 | 131 |

The 131-page reduction is 524 KiB; serial identifies 140 detached
image leaves and 132 released physical frames at the trim boundary.
The return path refaults a few code pages; existing aliases account
for the difference between detached leaves and released frames.
When trimming the child, 142 image leaves were removed but only
one unique image frame was released, and the parent still read the
shared payload without refaulting it. Strict trim/alias, original
demand materialization and ordinary file-view working-set probes
passed on the four-core guest. The 80 MiB attach-failure rollback
regression passed.

The `pressure-noswap` and `pressure` modes use an 80 MiB disposable
guest without and with the 65,535-slot paging device respectively.
They wait for launcher retirement, consume ordinary commitment to
leave less than the low watermark, then keep a sentinel image page
active while the remaining payload ages. There is no explicit trim
call. The no-swap mode failed assertion 85 on the prior kernel and
both modes passed on the new one. The no-swap trace shows five
bounded sweeps releasing 57, 63, 64, 16 and 14 image PFNs
(214 total reclaim events, not a net memory measurement) and no
paging device I/O; the swap run also exercised existing private
pageout separately. The probe validates the written private byte
and refaults the image payload after releasing the pressure charge.
Host tests cover stopped-root refusal, accessed-bit sampling,
physical identity/protection checks, independent alias references,
bounded trim, unchanged eager mappings and final-owner retirement.

The `image_source_services.rs` probe checks removal of fixed loader
arenas. Build `large-image-services.exe` and `image-large.dll` (the
`tests/modules/image_source_fixture.rs` cdylib with /noentry,
/nodefaultlib, /base:0x1b9000000). Build the same fixture with
`small_image` and with both `small_image` and `alternate` for
image-source-a.dll and image-source-b.dll. The first two have 3 MiB
read-only payloads (PE files 3,148,288 and 3,147,776 bytes respectively).
Both large-image modes failed before the change at CreateProcess/
LoadLibrary admission (70/80) and passed after, including working-set
trim/refault. The identical measurement PE (`memory`, one core,
256 MiB QEMU 11.0.2 TCG, launcher retired) reported 45,413 available
pages before and 50,530 after on each of three runs, a gain of 5,117
pages or 20,468 KiB (19.99 MiB). ELF load segment inspection shows the
permanent kernel BSS shrank by almost exactly 20 MiB.

The `persistent C:` test inside a disposable guest copies the small
EXE and DLL into writable files; on native Windows supply an empty
writable directory instead. Parent and two child processes load the
same DLL, and the two children execute from the same persistent EXE.
Before metadata compaction, the serial trace recorded one 65-page DLL capture and two reuse events,
one 3-page executable capture and one reuse event. While mappings
live, writes are refused; after exit, with both process handles still
open, their source snapshots retire. Replacing the DLL under the same
file identity returns the new payload. A malformed 17-byte replace
allocates and then retires one source page on parse failure; a valid
replacement reloads successfully. Both large-image modes and the
persistent test passed on Windows 11 build 26100 x64, non-elevated,
and on one-/four-core DeadOS guests. The 80 MiB process, attach
rollback and resource loader pressure regressions passed. The
contiguous-run unit test exercises cross-word allocation, foreign
owner refusal, fragmented exhaustion without mutation, commitment
admission and complete release; shutdown asserts the source pool
is empty.

The `image_page_services.rs` probe loads `bss-image-services.exe`
and `bss-image.dll` (from `tests/modules/bss_image_fixture.rs`,
build as x64 cdylib with /noentry, /nodefaultlib,
/base:0x1ba000000). These contain 16 MiB of writable virtual zero-fill
with only 2,560 and 2,048 raw file bytes respectively. Checks touch the
first, middle and final bytes, verify initial zero-fill, trim and
refault code, confirm writable state survives, and reload a DLL
with freshly initialized data. Both modes passed on Windows 11 build
26100 x64, non-elevated. On an 80 MiB guest the previous full-scratch
kernel refused the executable/DLL at admission (10/20), and the
page-wise kernel passed both. The low-memory DLL rollback test passed
as well. On one-core 256 MiB QEMU 11.0.2 TCG, three fresh boots per
build and the identical `measure` PE reported:
| System commitment observation (4 KiB pages) | Full scratch | Sparse pages |
| --- | ---: | ---: |
| Increase in historical peak during DLL load | 7,792 | 3,926 |
| Increase in current commitment after load | 4,171 | 4,171 |

This is a reduction of 3,866 pages (15,464 KiB, 15.10 MiB) in the
increment of the historical high-water mark, not a direct subtraction
of absolute peak resident memory; previous loader work sets different
pre-load peak values. At that milestone steady image commitment was unchanged because
writable sections were initialized eagerly. Four-core large executable,
DLL, relocated-image sharing, shared-alias trim and demand-refault
probes passed. The PE unit test compares all initialized bytes against
the full-buffer mapping, including cross-page and overlapping fixups,
IAT overwrite, virtual zero-fill, malformed layout and failure during
patch allocation. The mapping unit test verifies rollback of partial
patch allocations, rejected resident loans, pending leaves and complete
retirement without a full image allocation.

Demand-zero image paging extends the BSS fixture with an aligned `Buffer`
export. `image-page-services residency <temp-file>` verifies untouched
MEM_COMMIT/MEM_IMAGE BSS, cross-page kernel reads synthesizing zeros,
kernel writes into new pages, contiguous output bytes and adjacent zeros,
trim/refault persistence, unload and clean state after reload. The ordinary
mode and executable test passed on Windows 11 Pro build 26100 x64,
medium integrity, and DeadOS; DeadOS strict mode additionally verifies
private commitment and a bounded resident working set. The 16 MiB DLL
`resident-measure` mode measures the process before load and after
querying exports/VirtualQuery, before touching its BSS. One fresh
single-core 256 MiB QEMU boot per build with identical fixture/probe
binaries reported:

| Load-related process accounting (4 KiB pages) | Eager BSS | Demand BSS |
| --- | ---: | ---: |
| Resident working-set increase | 4,098 | 2 |
| Private commitment increase | 4,096 | 4,096 |

The measured resident reduction is exactly 16 MiB, not a reduction in
private commit. Build the same DLL with `--cfg huge_bss` as `bss-huge.dll`
and build `bss-image-services` with provider-probe feature `huge-bss`
as `bss-huge-services.exe`. The 64 MiB zero-fill DLL failed on the old
80 MiB guest at load (probe status 51) but passed on one- and four-core
80 MiB guests with the 65,535-slot paging device. The one-core run
recorded six 4 KiB paging writes, six reads and one flush after touching
and trimming the image pages. The large executable passed on four cores.
With paging absent, two oversized DLL loads failed and left the process
commit unchanged; the 16 MiB DLL then loaded normally. Four-core
persistent parent/child sources and eager relocated writable sections
also passed. The host owner test checks the partial initializer page,
DIR64 patch in a zero-tail page, deferred untouched pages, non-executable
protection, RAM/disk charging, first-zero materialization, pageout/refault,
rollback after charge exhaustion and exact return of all capabilities.

The `fragmented_source_services.rs` probe uses the same source fixture
built with `--cfg fragment_image` (768 KiB read-only payload); save it
as `fragment-source.dll` alongside `fragmented-source-services.exe`.
The 788,480-byte DLL is copied to a writable volume, loaded, trimmed,
refaulted, unloaded and reloaded twice, with fresh writable DLL state.
The `common` mode passed on Windows 11 Pro build 26100 x64, medium
integrity. On an 80 MiB single-core QEMU guest with no paging device,
`fragment c:` first touches most free memory, leaves at most 128
available pages, and decommits alternate 32-page groups. The old
contiguous-source kernel refused DLL admission (probe status 20); the
new kernel passed (status 0), capturing 193 data pages spread over 18
and 16 physical runs on successive loads. Retained pressure bytes
verified intact; both sources retired and clean shutdown completed.
The independent allocator unit test admits 129 data frames while even
a two-page contiguous run is unavailable, verifies exact bookkeeping
charge and releases all data/metadata after failed admission. The same
fragmentation test passed on four cores (12 physical runs per capture),
and the four-core `common` mode matched Windows. Four-core persistent
image sharing, malformed-source rollback, replacement and refault also
passed with complete source retirement.

Disk-backed image paging extends `fragmented_source_services.rs`
with the `Payload` export in the fragment fixture. The `common` mode
writes 32 bytes from two previously untouched read-only image pages
through the file API, reads them back byte-for-byte, checks the ordinary
DLL export, trims/refaults and reloads. It passed on Windows 11 Pro
build 26100 x64, medium integrity, and DeadOS. The four-core 80 MiB
no-paging guest also passed the fragmentation mode with these checks.
Before streaming admission, the full 193-page capture retired
immediately after publication, leaving a three-page packed metadata source. The trace records direct
reads at unaligned raw offsets and the packed source's final retirement.
Four-core persistent parent/child image leases, replacement and malformed
capture rollback passed; a 65-page DLL compacted to three pages.

For `measure c:` the identical PE reports the change in system commitment
between the post-copy idle sample and the loaded DLL before touching its
payload (tagged exit code 0x40000000 plus pages). On single-core 256 MiB
QEMU, one fresh boot per build observed 204 pages before compaction and
13 pages after (191 fewer 4 KiB pages, 764 KiB). This is an observed
commitment delta, not a general throughput or peak-memory claim.
The parser test compares retained import/ordinal/name/forwarder metadata,
rejects sparse raw ranges and attempts to map a compact source, and checks
unaligned raw offsets, corruption and malformed metadata fallback.
The `image-source-services disk-exe c:` mode copies the 788,992-byte
`disk-executable-services.exe` fixture to C:, launches it twice, checks
first/middle/last payload bytes before and after trim, and deletes it
once both children have exited. The same mode passed on Windows and
four-core DeadOS. Each executable capture compacted from 193 to three
pages, the payload was reread from disk, and shutdown retired the pool.

For the `fault c:` mode, preseed `fragment.dll` in a **new disposable**
DOSFS image before boot. In the QEMU blkdebug layer, advance states on
12 `flush_to_disk` events and inject one `read_aio` EIO at the sector
containing the middle read-only payload (file offset 394752 for this
fixture). The probe makes 16 single-byte writes to a separate `arm.bin`
after loading the DLL to arm the fault. This produced status 0xc0000006
with complete process/mapping/source retirement. Before correcting the
ATA pre-command status check, the stale ERR bit also prevented shutdown
flush and caused a panic. ATA command-ready polling now accepts a stale
ERR only with BSY and DRQ clear and no device fault, while the new
command's completion status is still checked. Retrying the same probe
after the one-shot fault passed and the guest shut down cleanly.
See [QEMU blkdebug](https://qemu.readthedocs.io/en/v11.0.0/devel/testing/blkdebug.html)
and the [ATA/ATAPI draft status register contract](https://courses.cs.washington.edu/courses/cse451/20wi/readings/ata.pdf#page=88).

Streaming admission adds `fragmented-source-services admission c:`.
In an 80 MiB no-paging single-core guest, the same probe touched most
ordinary RAM and kept every pressure page resident, verifying no more
than 80 physical pages available immediately before DLL loading. The
prior complete-capture loader failed at load (status 20); the streaming
loader passed (status 0), preserved the held bytes and then exercised
cross-page capture, trim/refault and reload. The 788,480-byte source
contains 193 raw pages; discovery read two and retained three pages
(including packed bitmap/padding). Four-core parent/child DLL and
persistent executable tests also passed. The serial trace shows the
same metadata reused by concurrent mappings, no complete recapture,
malformed-source rejection and retirement on the last lease. The
one-shot post-admission read-fault and retry test passed again. The
80 MiB admission regression also passed on four cores.

Build `tests/modules/stream_patch_fixture.rs` as `stream-patch.dll`
(x64 cdylib, /noentry, /nodefaultlib, /base:0x1b9000000). The `patch c:`
mode reserves the preferred base, loads the DLL elsewhere and checks a
relocated function pointer, 16 KiB initialized writable array, private
state, kernel capture, trim/refault and fresh state on reload. This
passed on Windows 11 Pro 26100 x64 medium integrity and four-core
DeadOS. The 547,840-byte file (134 raw pages) required three metadata
reads and four retained pages. Before initialized-data paging, the trace
showed separate eager
reads of its writable initializers before DLL publication.
The `patchfault c:` variant preseeds the same DLL as `fragment.dll` on
a new disposable DOSFS image; the one-shot blkdebug error targets file
offset 538624 within writable initialization in the earlier eager
mapper, armed before loading. With writable source-pending leaves,
the regression instead targets offset 4096 inside the first
relocation target page, which must still be read during binding.
It refused the first load, published no module, admitted a new writer
(no stale image lease), then loaded and checked the DLL twice after the
error. All staged source and mapping loans retired at shutdown.

Build `tests/modules/initialized_image_fixture.rs` as
`initialized-image.dll` (x64 cdylib, /noentry, /nodefaultlib,
/base:0x1ba000000). The `fragmented-source-services data c:` mode
validates cross-page kernel input capture from an untouched writable
initializer and cross-page ReadFile output into another two untouched
initializer pages. It checks neighboring bytes, modifies the first,
middle and last payload pages, trims, verifies modified contents and
reloads the source twice to check private state is reset. The same
probe passed on Windows 11 Pro build 26100 x64 (medium integrity)
and on DeadOS. In matching 256 MiB single-core guests, `datameasure`
reported 192 additional resident pages and 192 private committed
pages before the change, versus zero resident pages and the same
192 committed pages afterward, before calling the DLL payload.
The final stream discovery retained two metadata pages and read
one discovery page for 193 raw pages, with no writable payload reads
before publication. In matching 80 MiB four-core guests with paging enabled,
`dataadmission` held pressure until DLL admission with at most 336
physical pages available. The prior mapper failed at LoadLibraryExW
(status 20); the new mapper passed (status 0) and preserved the held
bytes. A separately seeded
one-shot read error on the initialized middle page after admission
(`datafault`) terminated the first process with STATUS_IN_PAGE_ERROR
and the retry completed with status zero. The eager relocation
rollback probe also passed with its revised error location. The prior
64 MiB BSS admission and byte-preservation probe passed again in an
80 MiB four-core guest with paging.

The same initialized-image fixture supports `fragmented-source-services
cow c:` (on Windows, supply a writable scratch directory rather than C:).
A parent and a child touch the same 192 data pages, check MEM_IMAGE
and the write-copy-to-read/write protection transition, and synchronize
with named events. The parent trims the child, writes one page in
user mode and issues a cross-page ReadFile output into two already
resident COW aliases. The child sees original bytes after refault,
modifies its own copies and trims; both retain their distinct values,
including adjacent bytes, and a reload sees the pristine file.
The exact same strict probe passed on Windows 11 Pro build 26100 x64
at medium integrity, on single-core DeadOS, and on four-core DeadOS
with and without the paging device. `cowmeasure` runs the same byte and
lifetime checks but does not require the new protection flags, allowing
comparison with the previous private-on-read mapper. In 256 MiB
single-core disposable guests, additional physical pages used across
child launch and its 768 KiB first-read sweep fell from 298 to 106
(192 fewer pages, 768 KiB), reproduced on two separate matched runs;
the trace shows shared frame reuse. The strict protection probe failed
on the prior mapper at its initial PAGE_WRITECOPY check (status 75).
The 80 MiB four-core initialized-data and 64 MiB BSS admission tests
passed, as did the ordinary file-mapping COW persistence and relocated
DLL regressions. The injected initialized-page read error still yields
STATUS_IN_PAGE_ERROR on the first launch and success on retry.
Owner tests cover ordinary and disk charges, failed copy rollback,
exact PFN identity, exclusive fallback, clean discard without paging
I/O, output-range protection and last-owner retirement.

The `image-section-services` probe maps a copied persistent DLL directly
using native section calls and the Win32 file-mapping providers. Build
`tests/modules/stream_patch_fixture.rs` as `raw-image.dll` (x64 cdylib,
/noentry, /nodefaultlib, /base:0x1bb000000, /dynamicbase:no); build it
again as `raw-image-gaps.dll` adding /align:65536. Build
`tests/modules/bss_image_fixture.rs` as `raw-image-bss.dll` (same
options, /base:0x1bd000000, no /align override). In the guest run
`image-section-services c:` (Windows: an independent scratch directory);
`image-section-services layouts` checks reserved gaps and 16 MiB BSS
protection and zero-fill. The primary test validates native creation
errors, access rights, preferred/displaced and clipped views, raw
relocation bytes versus a normally loaded DLL, COW and kernel output
across two pages, named section opening, closed source/section handles,
mapping and unmapping in a child process synchronized by events,
working-set trim, file non-mutation, reload and final deletion.
Both modes passed unchanged on Windows 11 Pro 26100 x64 at medium
integrity and on DeadOS; the primary probe failed at its first
SEC_IMAGE creation check (status 24) before this implementation.
The final guest runs passed on four cores with paging and one core
without it; the layout probe also passed in an 80 MiB four-core
guest. Earlier writable-image and data-section COW/persistence probes
passed. Owner tests check partial geometry, private admission rollback
and RAM/disk zero-tail transitions without reading untouched slots.

The additional `image-section-services loader-first c:` mode uses a copy
of `raw-image.dll` and the existing `loader-fail.dll` fixture
(`tests/modules/loader_pressure.rs`, built with `--cfg loader_fail` and
the `initialize` entry). It checks both final-owner orders: a native section
survives module unload and working-set trim; a reloaded module survives
section handle closure and unmap. Deletion remains blocked until the final
owner is retired. The failed DLL attach also preserves an existing raw
section and its refaultable bytes, and unmap releases the final lease.
The same final probe passed on Windows 11 Pro build 26100 x64 at medium
integrity, session 1, and on four-core DeadOS guests with 256 MiB and
80 MiB RAM, as well as a one-core guest without paging. The serial trace
showed one capture, two reuses and one retirement for the loader-first
file, and one capture, one reuse and one retirement for the rejected DLL.
The original raw-image, section-query, persistent-source, two-process
loading, loader-demand and injected patch-read failure probes also
passed. Clean shutdown asserts that no backing references or persistent
snapshots remain.

The `section-query-services` probe resolves NtQuerySection dynamically
so it exercises the same binary before and after the export exists.
Build `raw-image.dll` as in the preceding SEC_IMAGE probe, then run
`python tests/modules/section_query_fixture.py raw-image.dll query-image.dll`
with the test artifact paths. Build `section_query_data_fixture.rs` as
`query-data.dll` (x64 cdylib, /noentry, /nodefaultlib, /base:0x400000,
/dynamicbase:no). Include the existing `stream-patch.dll` as the ASLR
reference. Run `section-query-services c:` in DeadOS and supply a
writable scratch folder on Windows. The probe checks all four classes,
named objects and query-only rights, byte-sized maxima across data-file
growth, untouched padding and excess output, pointer and length errors,
non-image rejection, original/relocation bases, complete header
information for a native DLL and a data-only image, and cross-page
kernel output into two clean image COW leaves. It also checks trim,
unmap, closed file/section handles and final deletion. The same probe
passed on Windows 11 Pro build 26100 x64, medium integrity, session 1
and on DeadOS; the preceding provider failed at export lookup (61).
The PE unit test verifies distinct metadata values for both full and
compact retained sources. The same query API passed on single-core
and four-core guests, with and without paging, and in an 80 MiB four-core
guest. Windows ASLR changes the canonical transfer and relocation values
for the dynamic-base fixture; DeadOS reports its actual non-ASLR source.

Streaming discovery tests start with unrelated scratch bytes and fetch
only requested pages, including headers, separated import/export and
relocation pages; they compare named/ordinal and malformed-unused
lookup behavior and reject unretained raw spans or foreign binding
sources. The page-planned mapper test injects a read failure after the
first cross-page relocation target is staged and verifies zero surviving
leaves/patch frames and exact free-page accounting.

The `file_pagein_services.rs` probe verifies nonzero-offset mapped
views, cross-page kernel input and output, dirty-alias precedence,
replacement of the underlying file extent while views remain mapped,
repeated trims/refaults, partial EOF, small resident NTFS files and
byte-exact persistence. The guest serial trace distinguishes actual
storage reads from attachment to an already resident backing.
The probe's `fault-parent` mode is for a separate disposable QEMU
guest with a one-shot blkdebug EIO on the first data-sector read of its
new FAT file (buffered host I/O, read-only injection). It checks the
first child exits with STATUS_IN_PAGE_ERROR, a second child can read
the original page, and the persisted file remains byte-exact. Do not
run this fault-injection profile on a user data disk.

HeapSetInformation supports irreversible HeapEnableTerminationOnCorruption for
the process heap, including the null-heap process policy form. Detected invalid
heap metadata or an exact double free terminates with STATUS_HEAP_CORRUPTION
after enabling it. Ordinary allocation exhaustion still returns failure. This
profile starts with the policy disabled; it does not claim every Windows heap
implementation's defaults, LFH, heap optimization or WER integration.

GetStdHandle and SetStdHandle read and update the real process parameters.
Replacing a value neither duplicates nor closes a handle. File APIs still
validate the selected handle; custom child handle inheritance is not implied.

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
path. Asynchronous console events and raise remain unsupported; per-thread CRT initialization is not yet implemented.

__C_specific_handler uses the public C scope-table format for filters and
finally callbacks. A positive filter result performs an actual targeted unwind
and resumes the catch block with the native sign-extended exception code.
The CRT calls public NT RtlUnwindEx; the NT provider owns stack walking and
context restoration. The selected RtlRestoreContext contract restores full
AMD64 integer/control and x87/SIMD state in the current code/stack selectors.
Partial/debug/extended contexts, longjmp and C++ unwind consolidation are
explicitly unsupported. RtlUnwindEx supports a non-null target frame; exit,
collided and nested unwind dispatch are not claimed. Malformed metadata and
unsupported dispositions terminate explicitly. Direct C-scope calls and actual
catch/finally transfers do not establish general CPU-fault exception dispatch.

RtlCaptureContext captures the caller's x64 integer/control and floating-point
state, including all XMM registers. RtlLookupFunctionEntry searches the actual
mapped image's PE exception directory, including dynamically loaded DLLs; an
unloaded image no longer supplies an entry. Dynamic function-table registration
and unwind history caching are not implemented.

RtlVirtualUnwind interprets validated version-1 x64 metadata: partial prologues,
small/large allocations, frame registers, integer/XMM saves, machine frames and
chained unwind data. It recognizes epilogue suffixes and supported tail jumps,
restores actual caller registers/stack state, publishes the corresponding save
locations and returns handler/data addresses for the requested handler kind.
Authored native/guest probes also check the native FAR integer-pointer and RET
immediate behaviors. Malformed or unsupported metadata terminates this profile
with STATUS_BAD_FUNCTION_TABLE; it does not report a successful unwind.
Unwind v2/v3 and general user exception raising/dispatch remain unsupported.

SetUnhandledExceptionFilter retains and returns the actual per-process callback.
UnhandledExceptionFilter invokes it with the caller's supplied exception/context,
honors its continuation/handler result, and uses the shared error dialog for
default handling unless the process mode suppresses it. Kernel-owned error modes
are inherited by child processes; callback addresses are not inherited. The x64
profile ignores the architecture-dependent alignment-fixup mode. Direct helper
tests do not establish CPU-fault dispatch, debugger attachment or general SEH.

Core process contracts expose the actual process/thread IDs, current-process
pseudo handle and retained startup metadata. Sleep yields or waits through the
scheduler, including an infinite wait. TerminateProcess checks an owned process
handle and its termination right, retires the target and signals its waiters;
it skips DLL detach notifications. Authored native/guest probes check self and
external termination, actual exit codes, waiting and invalid handles.
CreateProcessW still rejects non-default startup options; GetStartupInfoW does
not imply those options are supported yet.

KERNEL32 CreateThread, ExitThread, GetExitCodeThread and GetCurrentThread
provide initial local worker-thread support. Threads share their process image,
heap, handle table and PEB but have separately committed stacks, TEBs, IDs,
LastError, general-register and FPU/SIMD state. Returning from a worker routine
ends only that thread; a retained thread handle signals at exit. Closing it
while running does not terminate the thread. Exiting the last thread retires
the process; ExitProcess/TerminateProcess retire all its threads. The primary
thread owns the process GUI queue. Secondary GUI threads, PE static TLS and DLL thread
notifications, custom thread security attributes, and fully synchronized
loader and CRT state are not
implemented. Initial stack commitments or reservation sizes are supported
within the bounded stack and mapping capacities (six live processes, 24
total live threads). Worker code should use the implemented native/Win32
memory, file and process/thread contracts; this is not a general thread-safe
Win32 provider profile.

## Thread synchronization

The BSP owns the dispatcher stores; AP user slices are joined before wait
state, handles or mappings are modified. Events (manual and auto reset),
recursive owner-tracked mutexes and counting semaphores have real
signal/acquisition state. Create/Open named objects use the case-sensitive
desktop namespace (Local and unprefixed aliases, separate Global names).
Name collisions between object kinds report ERROR_INVALID_HANDLE. Handles
and pending waits independently retain objects. Closing the last reference
removes the object and its name. Mutex owner death sets abandoned state and
the next acquirer receives WAIT_ABANDONED.

WaitForSingleObject and WaitForMultipleObjects support process/thread
objects and these dispatcher types. Wait-any selects the lowest ready
index, wait-all first checks every distinct object then commits acquisition
atomically, and zero/finite/infinite waits use the scheduler. A wait owns
counted references until completion, timeout or thread retirement. The
process handle table admits 128 handles and the dispatcher store 128
objects. Named security-attribute customization, handle inheritance,
alertable waits/APCs, absolute wait times, I/O-completion waits and
waitable timers remain outside this profile.

WaitOnAddress and WakeByAddressSingle/All expose process-scoped address
waits through the synchronization API-set. Comparison and registration
happen under the stopped user-root boundary, so a racing wake cannot be
lost between them. Critical sections and SRW locks use their real public
x64 layouts, atomic user-mode fast paths and these scheduler waits under
contention. They require valid lock lifetimes and do not implement Windows
private lock encodings, debug allocation or performance spin-count hints.

Dynamic TLS allocates up to 1088 process indexes with independent per-thread
values, clearing live slots on free and on new-thread creation. TlsGetValue
sets last error to zero on success. PE static TLS and DLL thread notifications
are still unsupported. GetThreadErrorMode and SetThreadErrorMode own
independent per-thread state (initial zero, valid mask 0x8003), while the
process error mode remains a separate contract. CreateThread supports
CREATE_SUSPENDED; SuspendThread/ResumeThread manipulate counted suspension
without discarding a pending wait. GetThreadPriority/SetThreadPriority
expose the documented relative priority levels for the normal process class;
the executive chooses actual priority before equal-priority placement
preferences. Other process priority classes, boosts and background mode
remain unsupported. Single-group processor affinity is enforced by the scheduler.

`user/tests/sync_services.rs` and `user/tests/thread_local_services.rs`
exercise the same APIs on native Windows and one-/four-core DeadOS guests.


The selected PC profile interprets CMOS as UTC and has a UTC local time zone,
without daylight-saving transitions. A calibrated TSC advances wall time after
the boot sample and supplies the performance counter/frequency and uptime.
Gregorian conversions validate dates, apply century leap rules and compute
weekdays; FILETIME fractions are truncated to SYSTEMTIME milliseconds. Time-zone
configuration and other local zones are not yet exposed. Selected API-set DLL
names forward to these real implementations; this is not a general API-set
schema implementation.

GetDateFormatW/GetTimeFormatW implement English Gregorian picture tokens,
quoting, date names, 12/24-hour clocks, required-length queries and bounded
output. The installed formatting locales are en-US, the current user/system
defaults (en-US), and invariant. Other locales, alternate calendars, layout
marks, pre-1601 dates and time-field suppression options report unsupported
operation. Invalid parameters, flags and short output buffers report their
corresponding errors. Locale data and preferences are versioned OS policy;
this profile does not install every Windows locale or user override.

The mounted system namespace has a shared 256-node budget. Writable data buffers,
handles, loaded-image tables and individual object pools retain separate bounds.
The writable data-volume format still has 16 records. Verification groups
remove completed temporary probe files before starting subsequent groups.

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

DeadOS Shell32 owns the displayed OS version, branding and shared dialog
presentation.

This foundation does not implement every Windows API. Unsupported imports fail
resolution; unsupported admitted options must report failure rather than fake
success. Expand the DLL implementation behind the existing ABI as support grows.

The current menus support text, separators, checks, disabled/default items and
popup tracking and single-row captioned window menu bars (SetMenu/GetMenu,
DrawMenuBar and dialog MENU resources), with mouse and keyboard navigation.
Class menu resources, bitmap items, owner-drawn menu bars, wrapping menu bars
and right-to-left layout remain unsupported. Popup owner-drawn items use
MEASUREITEMSTRUCT/DRAWITEMSTRUCT callbacks and WM_MENUCHAR, with bounds and
opaque application item data retained by the menu owner. RegisterClassExW with a class menu
fails with error 50. Menu
objects are bounded to 64 per process; template parsing permits 256 items and
32 nested levels. The current classic theme follows ReactOS settings with DeadOS branding.
It is not a claim of pixel parity with every Windows theme.

The session has one GUI thread per process. Window timers work while hidden
or disabled, have independent IDs and reset when replaced; timer callbacks and
thread timers remain unsupported. PostMessageW currently supports the current
process's window/thread queue and a foreground-authorized pointer-free WM_CLOSE
request to a foreign top-level window. General cross-process routing and
broadcast remain unsupported. English is the current resource-language fallback. Shared icon
objects and non-null caller HICON support in About/Run remain unimplemented.


## Classic desktop and initial Task Manager profile

The classic 96-DPI palette and metrics follow the pinned ReactOS sources listed
in `licenses/reactos/NOTICE.md`. Tahoma regular/bold are the unmodified files
from that ReactOS checkout, with their accompanying font license. System remains
a separate bitmap stock font; DEFAULT_GUI_FONT selects classic Tahoma. Exact
embedded one-bit strikes are used when present (regular 8-16 ppem, bold 9-13
ppem) with their actual glyph bearings/advances in the logical cell. Partial
strike coverage falls back to the original outlines, not a substituted bitmap.
Other outline sizes remain antialiased and unhinted.
The shared nonclient owner paints and hit-tests caption gradients and system
buttons, including minimize/maximize/restore for windows requesting those styles.
Restored captioned WS_THICKFRAME windows support the four classic sizing
cursors, edge/corner tracking, application minimum/maximum limits and
WM_SIZE-driven live layout. Escape cancels the sizing gesture.
The current desktop work area reserves the one-row (28-pixel) shell taskbar.
Explorer enumerates actual visible, titled, unowned top-level windows and
switches to/restores or minimizes the active one on a captured button click.
Its topmost non-activating taskbar, actual right-button input, context menus
and Show Desktop preserve the active application's focus. The clock and flat
Show Desktop button share one classic notification-area frame. Start uses the
shared menu tracker with an owner-drawn DeadOS banner, icons and cascading
submenus; the Run dialog uses the classic 227x95-DLU Shell layout.
The window-bound RegisterHotKey/UnregisterHotKey subset supports Ctrl+Esc,
Win+R and Win+D, with no-repeat and lifetime cleanup. The Windows key alone,
thread hotkeys and multiple registrations with the same HWND/id are not yet
implemented. Task buttons currently use an original generic window glyph;
per-window icon retrieval, real notification-area icons and shell namespace/
logon management remain unsupported.
Explorer owns an opaque, nonactivating desktop surface below application
windows, with My Computer, Network, Recycle Bin and Command Prompt icons.
Single-click selection and double-click activation are retained. The desktop
context menu offers Refresh and Display Properties; Settings in the Start
menu also opens Display Properties. Unsupported shell actions are disabled.
My Computer checks the local C: volume; file browsing, network namespace
and recycle storage are not implemented yet.

Display Properties uses the shared tab, list, combo and modal controls.
Its Background page previews original DeadOS wallpapers or uncompressed
24/32-bit Windows BMP files (up to 2.5 MiB, within available storage), five
placements and six desktop colors. Apply makes the selected background
visible; Cancel discards unapplied changes. Confirmed display and wallpaper
preferences are saved to the default user's local data directory when a
writable volume is available. Screen saver and theme changes are not yet
implemented.

The Bochs VBE extension of QEMU Standard VGA is detected only when the PCI
adapter, firmware framebuffer address, linear mode, pixel format and
aperture agree. The kernel maps the validated VRAM range, owns its I/O ports,
and exposes an initial USER32 EnumDisplaySettingsW/ChangeDisplaySettingsW
32-bpp subset. Supported modes are 800x600, 1024x768, 1280x720, 1280x800
and 1280x1024, subject to VRAM. Other framebuffer drivers retain their
only firmware mode. CDS_TEST checks validity without changing scanout;
registry reset/update, multiple monitors, rotation and other pixel formats
are not implemented. The chooser confirms live changes within fifteen
seconds or restores the previous mode. USER updates its screen bounds,
cursor, reachable window geometry and WM_DISPLAYCHANGE notifications; the
shell resizes its desktop and taskbar. Maximize reflow is bounded by the
surface arena, which admits up to 24 MiB of retained surfaces.

USER32 now exposes selected EnumWindows, GetWindowThreadProcessId, GetWindow
(GW_OWNER), GetForegroundWindow, SetForegroundWindow, IsIconic and foreign
caption text/visibility. Activation is limited to the foreground/last-input
owner in the current single session, plus a one-shot startup handoff from
an eligible launcher (revoked by subsequent hardware input). Interactive ShowWindow minimize, maximize
and restore use the same permission for foreign top-level windows. A minimized
window remains enumerable and
visible in the style sense, while its surface is omitted from composition.
COMCTL32 exports InitCommonControlsEx for single-row tabs, text-only
single-selection report list views, classic Unicode status bars and
single-selection Unicode tree views. Tree views retain hierarchical items,
expansion, keyboard/mouse selection, notification callbacks and vertical
scrolling; image lists load 16x16 uncompressed bitmap resource strips.
Other common controls, tooltips, tree label editing/drag-drop, additional
image-list operations, status bar icons/owner-draw/simple mode and additional
styles are not implemented.

`devmgmt.exe` uses the read-only local CFGMGR32 subset to list the actual
boot PnP manager's retained framebuffer, i8042 controller, ATA controller
and detected RTL8139 PCI Ethernet adapter nodes, excluding absent nodes
unless Show hidden devices is enabled.
It groups devices by setup class, displays status/properties and refreshes
the snapshot. This is not a PCI/USB enumerator or driver installation
manager: device disabling, removal, connection/resource views, hotplug and
driver changes are unsupported.

`cmd.exe` is a regular PE application using KERNEL32 console, file,
environment and process APIs. AllocConsole creates an initial private
single-process GUI console with an 80-column, 300-row text/attribute buffer,
8x16 VGA glyphs, scrollbar, cooked Unicode input, insertion/deletion and
command history. FreeConsole releases this console and its local standard
handles. The admitted console modes are processed/wrapped output and
processed/line/echo input. Shared consoles, console handle duplication/
inheritance, byte streams and redirection, control-event handlers, advanced
console modes and full Unicode coverage remain unsupported. The command
interpreter supports HELP, VER, ECHO, CLS, DIR, CD, TYPE, MKDIR, SET, TITLE,
COLOR, START, IPCONFIG [/ALL] and EXIT, plus separate GUI process launches and simple /C and
/K switches. Batch files, pipelines, shell operators and shared console
child processes are not implemented.

### Initial networking

The kernel matches the firmware-assigned RTL8139 C-mode I/O BAR on PCI bus 0
against its SYSTEM-hive service configuration. The Rust miniport owns its
32 KiB receive ring and four DMA transmit slots in permanent supervisor RAM;
interrupts remain masked, and the scheduler polls a bounded number of frames.
Shutdown disables bus mastering before the device is stopped. The driver is
optional; machines without the supported adapter still boot.

The separately testable protocol owner implements Ethernet, ARP, IPv4,
UDP for DHCP, DHCP address acquisition/conflict probing/expiry/broadcast
rebinding at the default T2, and local ICMP echo. Link loss withdraws an
address; link recovery acquires a fresh lease. Only one adapter and one
IPv4 lease are supported. A one-time local gateway echo diagnostic records
its actual result in the serial log, and the adapter responds to rate-limited
unicast local-subnet echo requests. No routing, packet forwarding, IP
fragment reassembly, IPv6, DNS resolution, TCP, general UDP sockets, NDIS
binary compatibility, or Winsock are implemented. DHCP unicast renewal and
server-specified renewal/rebinding timers are not supported yet.

`IPHLPAPI.GetAdaptersInfo` provides the legacy IPv4 adapter record and
two-call size negotiation over a read-only, checked native snapshot;
`cmd.exe` presents it with `ipconfig` and `ipconfig /all`. Currently the
view includes the adapter, actual MAC, DHCP server, address, mask and gateway;
network namespace browsing and management remain unimplemented.

KERNEL32 owns process-only Toolhelp snapshots (TH32CS_SNAPPROCESS), with
kernel-retained records, independent enumeration cursors, CloseHandle and
process-exit cleanup. OpenProcess opens the real live process object with the
requested rights and the existing access check; inherited handles remain
unsupported. GetSystemTimes sums the BSP and online AP user, kernel and idle
intervals in 100-ns units (kernel includes idle). AP user slices and kernel
staging work are accounted separately. Processor counters are totals, not wall time.
GlobalMemoryStatusEx reports physical RAM and free pages from the allocator;
commit availability is bounded by admitted RAM and disk commitments and the caller's
mapping capacity, and virtual availability by its real reservation table.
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
Report views currently support single-selection text columns, column widths,
and vertical/horizontal scrolling; icon modes, multiple selection,
owner-data/owner-draw and header images remain unsupported. Task Manager
shows active titled windows, but hung-window diagnostics, process
priority classes, task tiling and session/logon/tray actions remain unsupported.
The Processes report supports Set Affinity through its context menu and View menu.

`user/tests/taskmgr_services.rs` is an ordinary native/guest PE probe for
snapshot cursor/close and lifetime, child process identity and exit, monotonic
system times, and memory query success/failure. It can be packaged as
`file:/Windows/System32/taskmgr-services.exe` for isolated guest verification.

## Initial multi-processor support

The AMD64 BIOS/QEMU profile discovers enabled processors from the checksummed
ACPI MADT and starts up to 16 addressable xAPIC CPUs via separate retained
low-RAM trampolines and INIT/SIPI/SIPI. APs have individual stacks, GDTs,
TSS/IST state and atomic work mailboxes. The shared IDT is immutable after
boot; APs wake on a fixed-vector IPI, halt when idle and park on shutdown.
The startup probe checks actual execution and completion on every started AP.
The `nosmp` boot option keeps the boot processor only. Invalid or unsupported
topology leaves the machine in the BSP profile, not a guessed core count.

Large file/resource staging fills can lend disjoint kernel-RAM ranges to
multiple CPUs and synchronously join them before publication. User address
spaces, syscall dispatch, device I/O and the GUI retain a single BSP owner.
APs can independently execute admitted CPL3 contexts with per-CPU syscall
stacks, GS and trap state. The scheduler prefers primary GUI threads on CPU 0
when permitted and workers on APs. Before a BSP kernel entry accesses user
buffers, edits any address space or retires objects, a fixed-vector IPI
rendezvous joins all AP slices and reloads their boot CR3. With PCID disabled
and non-global user mappings, this retires cached user translations before
a page can be unmapped or reused. An AP entering a general syscall saves
the unexecuted service context for BSP owner-side dispatch without replaying
the user instruction. Stack faults are resolved by the owner before the exact
faulting context retries on an eligible CPU; terminal exceptions are disposed
of by the owner. A CPU-local processor
number query needs no shared kernel owner. This deliberately serializes
general kernel services and stops APs during those services; it is not a
fine-grained SMP kernel or asynchronous shootdown implementation.
The PIT tick preempts CPL3 approximately every 10 ms. AP workers may execute
concurrently with each other and the BSP between rendezvous boundaries.

PEB NumberOfProcessors and KUSER_SHARED_DATA ActiveProcessorCount describe
successfully started processors. KERNEL32 GetActiveProcessorCount and
GetActiveProcessorGroupCount expose the single admitted group.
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
`user/tests/thread_services.rs` checks a CPU-bound two-thread handshake without
syscalls, per-thread IDs/LastError, wait timeout and signaled exit, retained
handles, repeated stack reuse and last-thread process exit using an unchanged
PE on Windows and DeadOS. `user/tests/smp_threads.rs` exercises current CPU
numbers, simultaneous runnable workers, per-CPU user-time records, a shared
virtual page released and recommitted at the same VA, and worker retirement.
`user/tests/smp_services.rs` is a native/guest PE probe taking an expected
processor count and a new disposable file path. It checks group errors,
aggregate and per-processor system time, buffer admission, and a 256 KiB
write/flush/read/delete round trip.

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

WIN32K composes the complete hierarchy of visible windows into RAM
scanlines before publishing them: lower surfaces never temporarily
replace foreground pixels on scanout. The display owner retains a
bounded cache for the admitted QEMU modes, so unchanged pixels are
not written to VRAM. The cursor is included in each composed row and
its underlay remains valid when it moves. BeginPaint retains a packed
snapshot of that window's client pixels until the last paint context
is released, allowing unrelated windows to refresh without exposing
a partially erased client. Read-only common device contexts do not
request a display refresh. This removes intermediate-layer blinking;
scanout is not hardware-vsync synchronized.

Small window icons support owned 16x16 32-bpp RT_ICON images via CreateIconFromResourceEx,
DestroyIcon and WM_SETICON/WM_GETICON (small icons only; no scaling, large
icons, partial alpha or shared icon loading yet). The kernel retains a
bounded copy and composes it in the caption rather than allowing the
application to paint non-client chrome.

Minefield is an independent mine-clearing puzzle with original artwork:
three board sizes, delayed first-safe placement, flood reveal, flagging,
adjacent-square reveal, win/loss, elapsed time and keyboard control.
The application owns its board and actions; the shell only launches it.

The three application libraries have host unit tests for arithmetic,
document encoding and minefield invariants.

## My Computer and additional disks

Explorer's My Computer opens a modeless browser with live logical drives,
filesystem names, mount status, directory listing, address navigation and
double-click to open subdirectories or text files. The shared Open and Save
As dialogs use the same drive assignments and support editing the directory
path. Unsupported volumes return ERROR_UNRECOGNIZED_VOLUME (1005), rather
than pretending their files can be accessed.

The selected QEMU profile admits up to four transitional PCI VirtIO block
devices, assigned D: through G: in PCI enumeration order. The original
primary-master owned data disk and C: boot namespace retain their format.
FAT12/16/32, exFAT and NTFS are first-party Rust implementations based on
published on-disk format documentation and independently formatted test
disks. No third-party Cargo dependencies, native libraries or FFI are used.
The current writable foreign-volume profile accepts whole-device filesystems,
ordinary ASCII root filenames, at most eight regular files per disk (including
temporary replacement/backup files), and regular files up to 8 MiB
(subject to free space for the complete replacement allocation). FAT supports
512-byte sectors, mirrored tables, at most 262144 data clusters, 32 KiB root
directories, VFAT long names and non-contiguous file chains. FAT32 root
directories can grow within that limit. The exFAT profile
requires 512-byte sectors, a single-cluster root and bitmap, clusters at most
4 KiB, and contiguous regular files. The NTFS profile admits clean volumes
with 512-byte sectors, 4 KiB clusters, 1 KiB MFT records, a single root index
leaf, an erased journal and plain single-link, unnamed-stream files with
72-byte standard information, a supported $Secure security ID and no extra
owner, quota, versioning or journal state. The unnamed $DATA stream is
used for file length and allocation; cached filename sizes can lag external
updates and are refreshed on mutation. Files using older per-file security
descriptors (including some ntfs-3g-created files) are rejected. File creation
reuses a validated security descriptor; general ACL inheritance and
transaction replay are not implemented.
Uncertain device mutations poison the mount; FAT16/32, exFAT and NTFS mark
the volume dirty until the mutation and flush succeed. Stream-source
refusals before metadata changes restore the clean state and retain the
old allocation. These initial write profiles are for
disposable test disks, not general-purpose or crash-recovery-ready storage.
Arbitrary partition tables, foreign subdirectories, advanced attributes and
Unicode names outside the admitted profile are not yet implemented.

Use `scripts/filesystem_images.py` on a Linux host with dosfstools,
ntfs-3g and exfatprogs to author new, independent test volumes. The script
never overwrites an existing disk.
