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
implemented by this stack mechanism. Syscall buffers must already be committed.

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
system data. Image allocation protection reports DeadOS's actual loader
policy, not Windows's execute-write-copy section policy. Guard, copy-on-write, cache modifiers, paging-file backing and
general shared sections remain unsupported; the lower virtual address range
is not available to the private allocator. The `vm_protection_services.rs`
native/guest test covers the private region ABI, protection transitions,
rollback, decommit, child-process access and terminal access violations.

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
commit availability is bounded by the no-pagefile allocator and the caller's
mapping capacity, and virtual availability by its real reservation table.
Task Manager displays the actual allocator commit charge and physical availability.

Task Manager is an ordinary `taskmgr.exe` PE with resource menus for each page,
two shared COMCTL32 report list views and a three-part status bar, selectable process columns, sorting,
Switch To, End Task, New Task, confirmed End Process, update-speed and CPU
history controls. K32GetPerformanceInfo reports the allocator's actual
physical pages/commit/peak, open handles and live processes/threads.
GetProcessTimes tracks scheduled CPU time and creation/exit times on the
retained process object; K32GetProcessMemoryInfo tracks resident, privately
backed and peak pages and page faults. The current no-pagefile
profile eagerly maps pages and has no separately managed NT pools/file cache;
those pool/cache counters are zero. Unavailable queries are labeled N/A.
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
temporary replacement/backup files), and files up to 1 MiB. FAT supports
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
Failed mutations poison the mount; FAT16/32, exFAT and NTFS mark the volume
dirty until the mutation and flush succeed. These initial write profiles are for
disposable test disks, not general-purpose or crash-recovery-ready storage.
Arbitrary partition tables, foreign subdirectories, advanced attributes and
Unicode names outside the admitted profile are not yet implemented.

Use `scripts/filesystem_images.py` on a Linux host with dosfstools,
ntfs-3g and exfatprogs to author new, independent test volumes. The script
never overwrites an existing disk.
