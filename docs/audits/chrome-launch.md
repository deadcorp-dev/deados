# AMD64 browser launch investigation

The [static import inventory](chrome-providers.md) covers normal imports.
This investigation uses installed Chrome 159.0.8154.58, a disposable QEMU
guest (offline except for the restricted web checks), a fresh DOSFS disk and an empty guest profile. No browser
binaries, profile data or debug symbols are shipped.

After a build, run these from the repository root with Debian WSL.

~~~powershell
wsl.exe -d Debian -- python3 -B scripts/verify_chrome.py --bootstrap --seconds 28 --trace
wsl.exe -d Debian -- python3 -B scripts/verify_chrome.py --seconds 100 --until-exit --trace
~~~

The first command stages only chrome.exe, the private assembly manifest and
chrome_elf.dll. It cannot reach the main browser DLL. The second includes
the main DLL, English locale and support files. Both use a separate ISO
and launch through Run. Inspect the printed directory under
`target/chrome-start` for screenshots and serial logs. Successful capture
only confirms that the harness ran. The optional QEMU execution trace is
filtered to DeadOS runtime addresses and summarized by exported name.
It combines calls from multiple processes. The serial log identifies PIDs.
The optional --until-exit stops observation on initial process exit. Omit
it when checking child lifetimes or a handoff to another process.
Use --scsi-cd for faster loading from a virtual SCSI CD and --kvm
instead of --trace on a Linux host with KVM access. Builds without
PNG support write PPM screenshots. The diagnostic boot also logs
candidate offsets into the faulting image on an AMD64 breakpoint.
They can include data pointers and stale stack entries, and are not
a validated call stack.

## Launching the browser window

The following settings produced an interactive Chrome window on an
offline Proxmox KVM guest with 2 GiB of RAM, one vCPU, a SCSI CD and a
fresh DOSFS disk. The remote test staged the same application files
and ran the keyboard sequence over QMP. On a Linux build host with KVM,
point the harness at a local copy of the Windows application directory.
The leading space in the argument string separates it from chrome.exe.

~~~sh
python3 -B scripts/verify_chrome.py \
  --application '/path/to/Google/Chrome/Application' \
  --kvm --scsi-cd --cpus 1 --tab-check --interact-delay 72 \
  --seconds 222 --until-exit \
  --arguments ' --no-first-run --use-gl=angle --use-angle=swiftshader --in-process-gpu --disable-gpu-compositing --ipc-connection-timeout=180 --user-data-dir=c:\p about:blank'
~~~

Compare the screenshots in capture order. The delay starts at the first
show request. Escape dismissed the startup dialog (prompt, before).
Ctrl+L followed by unsubmitted input changed the address bar icon
(address). Ctrl+T opened a second tab and
changed the desktop title to "New Tab - Google Chrome" (newtab).
Ctrl+W restored the first tab and "Untitled - Google Chrome" (closed).
The initial browser process was still running when capture ended after
222 seconds. A two-vCPU run also painted the tab strip, toolbar and
startup dialog.

The initial launch verified browser UI startup with software compositing.
Chrome's own text was missing at that point. With the DirectWrite changes
below, the address bar, typed string, tabs, profile dialog and buttons are
legible. The desktop still draws a second title bar. The initial offline
run showed a sad tab icon and a white content area. A [later local
check](#local-page-rendering-and-window-visibility) rendered text and graphics
and exercised JavaScript. Normal GPU startup, persistent profiles and
browsing remain unverified.

Use --page-check in place of --tab-check to stage the local
[rendering fixture](../../scripts/fixtures/chrome.html). The harness
replaces a trailing about:blank with the file path, dismisses the
startup dialog and checks the raw RGB capture for the page background,
teal accents, SVG mountain color and text pixels above and below the
illustration. It then sends Space to the focused control and checks for
the sunset palette and text. Inspect page and activated for legibility,
including the heading, italic sample, JavaScript status and button label.

## Observations

* The loader refused chrome_elf.dll with error 126. Matching the embedded
  assembly identity to the versioned loose manifest resolved the dependency.
* Startup encountered a missing FlsGetValue2 and a rejected load of
  bcryptprimitives.dll. After adding ProcessPrng and permitting callback-free
  DLLs during startup, the allocator progressed.
* A delay lookup of InitializeAcl failed with error 127. After access-list
  construction, CreateFileMappingW rejected the descriptor. The next run
  reached duplicate, map and query calls after section support was added.
* A read at address 0x10 persisted after publishing PEB module lists.
  Public Chrome ELF symbols put the fault in IsThreadInLoaderLock at RVA
  0x917e4. The PEB had no LoaderLock pointer. Publishing the real
  callback critical section got the process past this fault.
* The next delay lookups requested conversion of security descriptor
  strings and addition of a current-user grant to a populated access
  list. Named pipe creation then needed a captured self-relative descriptor.
  The probe checks denial and grant after freeing the original descriptor.
* The next run reached a missing CommandLineToArgvW and exposed a section
  ownership error during exit. DuplicateHandle had retained three extra
  references without incrementing the section handle count. After accounting
  for real copies and in-place replacements separately, teardown completed
  and Chrome reached its first OpenProcessToken delay import.
* With primary token support the bootstrap requested chrome.dll using
  LOAD_WITH_ALTERED_SEARCH_PATH. The comparison builds two DLLs in a
  separate subdirectory, loads the top DLL by absolute path, checks a
  call into the dependency, then verifies removal on release.
* The provider comparison through this point matched 481 results with
  Windows. The separate guest-only checks covered serial, local service
  and MIDI operations. The 1 kHz audio check passed. The workspace and
  compositor library suites passed 423 tests.
* A full 22-file guest run mapped the main browser DLL (321835008 bytes),
  ws2_32.dll, crypt32.dll and dwrite.dll. Nested references to already
  mapped dependencies failed with error 50 during dynamic process attach.
  The subsequent breakpoint was in the newly mapped browser DLL. The
  attach owner now uses the same restricted nested loading policy for
  both dynamic and startup attach, retaining the outer rollback graph.
* The next breakpoint resolved to InitializeICU. The installed icudtl.dat
  spans 10686384 bytes. A file mapping request was followed by handle close
  without a view. After allowing read-only mappings of immutable boot files
  up to 32 MiB, the trace reached MapViewOfFile, CreateIoCompletionPort and
  CreateThread. A 9 MiB plus 17 byte fixture exercised the bytes on both
  sides of the old 8 MiB limit and the final byte after both handles closed.
  All 490 Windows comparisons matched, and 423 library tests passed.
* The next delay import failure occurred after GetProcessWindowStation.
  The loader reported missing GetSecurityInfo and SetThreadDescription.
  The process exited before a browser window appeared.
* The requested fields were SE_WINDOW_OBJECT and DACL_SECURITY_INFORMATION.
  Returning the station descriptor reached IsValidSecurityDescriptor. The
  next run reached CreateWindowStationW. Windows and guest matched 532
  checks through descriptor access, thread description ownership, invalid
  records, SID text round trips and a single-entry ACL grant.
* Adding storage for thread names initially prevented the guest reaching
  the desktop. Moving the thread store out of the boot frame restored it.
  The Windows comparison process selected an unnamed station temporarily
  and restored its previous station. Its original thread retained its
  desktop and global atom lookup. An unknown thread ID did not set last
  error. A station handle without READ_CONTROL could not read its DACL.
* Chrome requested a noninteractive station with access 0x80000008 and
  created a desktop with access 0xe0003. Both handles were granted. This
  tests object management only. No child was bound to this desktop.
  The next breakpoint resolved to HandleDelayLoadFailureCommon after the
  loader reported RegisterTraceGuidsW missing.
* The provider comparison reached 558 matched results with ETW
  registration, unsubscribed writes, removal and stale handles. The
  separate guest run also checked serial, local services, MIDI and
  a 1 kHz signal. The workspace and DWM suites passed 423 library tests.
* A later run requested a 4194304-byte writable file mapping on DOSFS,
  exceeding its 1 MiB file limit, then successfully reserved a private
  4194304-byte range. The trace continued to RegisterClassExW and a
  refused GUI create. The subsequent breakpoint resolved to
  logging::LogMessage::HandleFatal. Enlarging anonymous sections did not
  fix this file request and was reverted.
* A zero-size HWND_MESSAGE popup failed on the old kernel. The identical
  test then created an invisible window, sent a synchronous custom message,
  retrieved a queued message and destroyed the window. EnumWindows skipped
  the HWND even after ShowWindow. The Windows reference passed the same
  checks.
* Chrome then created an HWND_MESSAGE window and destroyed it after
  failing to open the profile lockfile. UnregisterClassW was missing on
  the cleanup path. With class removal available the process exited with
  status 21. The rejected create used GENERIC_WRITE, FILE_SHARE_READ,
  CREATE_ALWAYS and FILE_FLAG_DELETE_ON_CLOSE with FILE_ATTRIBUTE_NORMAL.
  Separate verification covered live class removal, stale registration,
  file sharing, duplicating a delete-on-close handle and final removal.
  The comparison matched 578 outputs. Library tests passed 424 cases.
* The optional --fat-profile run attaches a freshly formatted 64 MiB
  FAT32 device on transitional VirtIO. A second legacy IDE disk was not
  mounted. Before drive-relative path resolution was corrected, the
  browser rejected the bare drive name and fell back to the C: profile.
* After the lockfile and path fixes, both disks reached a second
  message-only window. Both had HWND_MESSAGE as parent. Neither was a
  browser frame. USERENV.dll failed to load with error 126. With the
  provider present, the failed delay lookup was RegisterGPNotification
  (error 127). The local-profile comparison matched Windows, bringing
  the paired result count to 579.
* Both notification attempts returned failure when the policy service
  was unavailable. Five guest checks covered this limitation, including
  continued ownership and usability of the input event. Chrome progressed
  to an ordinal lookup in SHLWAPI. The 26100 x64 import library identifies
  ordinal 437 as IsOS. Its NT4-or-greater and XP-or-greater flags were
  true on the reference host despite the legacy table listing false.
  The paired probe reached 586 matching results including name and
  ordinal calls.
* The process mapped three further resource files, then created a
  zero-area popup with parent zero and no WS_VISIBLE. There was still
  no browser UI. Concurrent threads hit delay failures on the WinRT
  contract and RegisterSuspendResumeNotification. The latter now
  returns failure on the BIOS profile without a suspend service.
  Windows and DeadOS agreed on HSTRING copy and reference behavior,
  apartment balance, missing WinRT classes and QISearch ownership.
  Build 26100 returned 0x80000017 for an unterminated string reference.
  The paired probe reached 603 outputs.
* The next trace showed a missing SetProcessDpiAwarenessContext and an
  attempted load of the SHCore scaling API set. The workstation display
  probe reached 613 matching outputs on a separate offline KVM guest
  with QEMU 11.0.0, two virtual CPUs and the same fresh DOSFS setup.
  QEMU on this host returned PPM screenshots. The earlier WSL QEMU
  session stalled on shutdown after writing its serial trace.
  The KVM runs reused unchanged shell and probe resource objects.
* After DPI support, the first ordinal-specific trace showed OLEAUT32
  ordinal 162, LoadRegTypeLib. The SDK import library provided this
  mapping. Querying the zero GUID on the reference host returned
  TYPE_E_LIBNOTREGISTERED and cleared the output pointer. The paired
  comparison then reached 614 outputs. A subsequent run reached
  ordinal 17, SafeArrayGetDim. After adding the remaining imported
  Automation ordinals, all 627 paired checks matched.
* The breakpoint moved to logging::LogMessage::HandleFatal. Possible
  return addresses on the stack, resolved against public symbols,
  included content::BrowserMainLoop::InitializeToolkit. A temporary
  provider trace showed InitCommonControlsEx receiving 0xff. The
  old implementation rejected bits outside 0x0f. With the additional
  classes registered the process continued to NotifyAddrChange.
  The Windows comparison reached 635 outputs, including control state
  changes and cleanup. The 424 library tests passed.
* After the IP Helper provider reported no subscription support,
  the process reached BrowserMainLoop::PostCreateMainMessageLoop.
  DeadOS refused an overlapped window positioned at INT_MIN, INT_MIN.
  The candidate symbols included a session message window and
  gfx::SingletonHwnd. Converting CW_USEDEFAULT before the native create
  allowed the window at 0,0 with the 1024 by 740 work area. The probe
  checked both overlapped and popup defaults. The program next loaded
  WTSAPI32. The comparison matched 644 outputs and the guest passed
  38 additional checks across serial, services, policy, offline
  adapters and MIDI. The two message-only and two unparented windows
  remained invisible at the end of the short run.

* A longer run stopped on RegisterPointerDeviceNotifications, then
  EnumDisplayMonitors. The single-monitor implementation passed the
  clipped-rectangle, callback termination, device and mode comparisons.
  Pointer and monitor checks raised the comparison to 659 outputs.
* The next breakpoint resolved to base::WaitableEvent::WaitableEvent.
  During dispatch the mapped function search rejected unrelated inverted
  ranges in the exception directory. A synthetic three-entry regression
  failed before the lookup change and passed afterwards. The same
  breakpoint with software rendering then reached unhandled exception
  termination without the unwind metadata error.

* With larger process handle and dispatcher stores the process continued
  beyond the 128th handle. A separate trace then observed 22 successful
  worker starts followed by STATUS_INSUFFICIENT_RESOURCES at the
  25-thread desktop limit and termination with 0xffff7001. The scheduler
  now resides in boot-owned storage. A probe held 32 suspended workers,
  then resumed, joined and closed each. The 160-event isolation and reuse
  probe and raw input checks also passed. All 671 paired outputs matched,
  38 guest-specific checks passed and 425 library tests passed (15 ignored).

* One run remained on the desktop with three hidden handles for 100
  seconds. A repeat encountered RegisterDeviceNotificationW and then
  SHGetKnownFolderPath. Known folder and notification checks matched on
  678 outputs. The next delay failure referenced WINHTTP.dll. Public
  symbols identified WinHttpGetIEProxyConfigForCurrentUser in
  net::ProxyConfigServiceWin::GetCurrentProxyConfig. The local profile
  reports no settings. A separate run requested the power-base API set.
* After eight successful section creations, two anonymous mappings
  of 64 KiB and 512 KiB failed with STATUS_INSUFFICIENT_RESOURCES with
  5,305 shared page records available. A 12-view probe failed both
  section.batch and section.views on the guest. The same binary matched
  the Windows results with the 24-slot store. Both mappings subsequently
  succeeded during startup. The independent 4 MiB writable file mapping
  on DOSFS still fails. After LookupAccountNameW the browser reached
  tbs.dll. The paired comparison reached 688 matches, with 39 additional
  guest checks. Library tests passed 426 with 15 ignored.

* Windows and DeadOS both reported no accessible TPM on the tested
  machines. The next missing timing API was GetCaretBlinkTime.
  The probe compared the last message timestamp with the retrieved MSG.
  After timing support, a breakpoint at chrome.dll+0x25b6b23 resolved
  to base::win::OSInfo::Kernel32BaseVersion. The resource-only load of
  kernelbase.dll had failed. Both base DLLs now include a fixed version
  derived from the registry template. Probes for kernel32.dll and
  kernelbase.dll read valid NT 10 major and minor fields in both systems.
  The comparison reached 697 matches with 39 guest-only checks. The
  Windows SDK resource compiler and CVTRES produced the two new resources
  for the x86 and AMD64 test builds. The standard windres path remains
  unverified for those resources.

* The next delay lookups requested CheckTokenMembership, GetLastInputInfo
  and MapVirtualKeyW. Explicit primary tokens failed with 1309 in the
  Windows test, while the implicit user SID matched. The comparison
  reached 708 outputs including invalid SID, stale handle, last-input
  size and per-category queue observation checks. The workspace and
  compositor suites passed 427 tests with 15 ignored.
* For KLID 00000409, a standalone AMD64 harness compared the provider's
  MapVirtualKeyW function against USER32 for five map types and codes
  0 through 255, E000 through E07F and E100 through E17F. All 2,560
  values matched on that layout. The integrated comparison reached
  714 matching results. The browser then requested CreateDCW.
* The [CreateDCW documentation](https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-createdcw)
  describes an HDC tied to its creating thread. In the AMD64 test on
  build 26100, after that thread exited a second thread could still
  query HORZRES (1920) and delete the DISPLAY DC. The implementation
  follows this observation. Chrome reached GetGuiResources next.
  On the host, deleting a solid brush and a memory DC together did
  not immediately restore the starting GDI count. The comparison
  isolates memory DC and menu lifetime separately. It reached 722
  matched results with 39 guest-only checks. The workspace and
  compositor suites passed 428 tests with 15 ignored.
* After GetGuiResources, Chrome requested RegisterApplicationRestart.
  The Windows [restart settings](https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-getapplicationrestartsettings)
  comparison observed 0x80070490 before registration and an empty
  string after registration with null arguments. A command with 1024
  characters before its terminator returned 0x80070057. All 743
  paired results matched.
* With restart registration available, a refused GetDC(NULL) preceded
  a breakpoint in GetNumGdiHandles. Public symbols for the candidate
  frames included CollectGDIUsageAndDie and gfx::win::GetSystemFont.
  Screen DC font selection and measurement and the desktop metrics
  comparison reached 749 matching results. The workspace and compositor
  tests passed 429 with 15 ignored.
* A fifth hidden window, style 0x06cf0000 at (10,10)-(1014,730),
  preceded the SHGetPropertyStoreForWindow delay failure. The Windows
  probe set System.AppUserModel.ID on a hidden window. After reopening,
  GetValue returned S_FALSE with a valid independent LPWSTR copy.
  GetCount reported zero and GetAt(0) returned E_INVALIDARG. DeadOS
  enumerates stored entries and returns S_OK on retrieval. The paired
  checks cover successful reads, copied contents and VT_EMPTY removal,
  excluding the divergent enumeration and exact success HRESULT.
* The next lookup was NotifyWinEvent. On Windows the same-thread
  out-of-context callback arrived when PeekMessageW used PM_REMOVE.
  Repeated PM_NOREMOVE alone did not deliver the event during the
  observation interval. The paired tests reached 760 matching outputs.
  A subsequent 1.5 MiB anonymous mapping returned 0xc000009a before
  a missing api-ms-win-core-realtime-l1-1-1.dll delay load.
* With [precise interrupt time](https://learn.microsoft.com/windows/win32/api/realtimeapiset/nf-realtimeapiset-queryinterrupttimeprecise)
  derived from the calibrated clock, the test reached 763 paired
  outputs including a PM_NOREMOVE check. The next missing DLL was
  Secur32.dll. The account probe checks the length negotiation,
  terminator and domain separator without logging the local account.
* The 1.5 MiB anonymous section test failed only on the original guest
  with the 1 MiB bound. With the new bound the view retained its zeroed
  first and last pages after handle close and permitted a final-byte
  write and unmap. The comparison reached 766 matching outputs.
  The next delay request was NETAPI32.dll. The Windows host reported
  S_FALSE and a null result for NetGetAadJoinInformation(NULL, &info).
  The join test permits either an unjoined machine or a workgroup with
  a nonempty name, and checks standalone workstation status. The
  comparison reached 772 matched results.
* Chrome mapped three anonymous 1.5 MiB regions, then created a
  zero-area child of its fifth window. Loading OLEACC.dll failed with
  error 126. The [accessibility exchange](https://learn.microsoft.com/windows/win32/api/oleacc/nf-oleacc-lresultfromobject)
  test uses a custom WM_GETOBJECT identifier on a local window and
  requests IUnknown from its window property store. The comparison
  reached 773 paired results.
* One launch failed to load NETAPI32.dll with error 8. The shared
  loader and module list bound increased from 32 to 48. A boot fault
  during compositor startup disappeared after moving the enlarged
  image source and backing tables off the boot stack.
* Two other runs hit a fatal log with candidate symbols including
  MessagePumpForUI on a worker thread. A diagnostic boot showed a
  denied creation with parent HWND_MESSAGE on thread 144. The same
  two-thread test passed on Windows and initially failed the worker
  and retirement checks on DeadOS. With per-thread message routing
  the worker retrieved its own post, the original thread retained its
  message and only the worker window disappeared at thread exit.
  The paired probe reached 776 matches. The workspace and compositor
  tests passed 430 with 15 ignored. The next launch requested
  GetWindowDisplayAffinity. An ordinary hidden top-level window on
  the Windows host returned success and WDA_NONE.
* After 781 matching results, repeated launches stopped at the abort
  handler. One trace recorded 39 thread creations and candidate frames
  for CRT per-thread data access. A 26-worker FLS test passed on Windows
  and failed on the guest with its 24-row table. Increasing the table
  to 64 rows brought the comparison to 782 matches. The next launch
  reached seven window handles and a delay load of DWMAPI.dll.
* The [DWM window attributes](https://learn.microsoft.com/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute)
  probe on the Windows host reported an uncloaked hidden window,
  0x8007007a for a short frame rectangle, 0x80070006 for a null
  window and 0x80070057 when writing the read-only cloaked attribute.
  The timing call with a non-null window also returned 0x80070057.
* A 64 KiB section at the 24-object limit could not be created despite available
  shared records. Expanding the independent 12-view test to 28 views
  failed both the creation and readback checks in the original guest.
  After raising the session and view bounds, all 791 paired results
  matched, including the nine DWM checks. The next delay request was
  [IsWindowArranged](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-iswindowarranged).
  On the Windows host, ordinary unarranged windows left the last error
  intact. Both null and destroyed handles set error 87.
* The next two launches both stopped at the IMM32 delay load, including
  the run with [DPI-specific metrics](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getsystemmetricsfordpi).
  For the US layout, [ImmGetIMEFileNameW](https://learn.microsoft.com/windows/win32/api/imm/nf-imm-immgetimefilenamew)
  cleared the first code unit when given one unit of space. Null HKL
  and zero capacity preserved the buffer. All three kept last error.
  Windows and guest matched 806 results with 39 additional guest checks.
  The workspace and compositor library tests passed 430 with 15 ignored.
* With IMM32 loaded, the main window received a show request and paint
  messages. Chrome then requested SetRectRgn while building a window
  mask for another top-level window. On Windows, SetRectRgn and GetRgnBox
  sometimes still accepted a recently deleted handle. The paired test
  uses null for those invalid calls and [GetRegionData](https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-getregiondata)
  after deletion, which returned zero and error 6. DeadOS invalidates
  all three at deletion. Windows also accepted a right edge of 2^27
  in an isolated SetRectRgn check. The guest retains the existing
  signed 27-bit region limit.
* The region tests reached 817 paired outputs. The next screenshot
  captured a window titled Untitled - Google Chrome with a blank client.
  Chrome then requested [GetWindowPlacement](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getwindowplacement).
  Windows build 26100 accepted a full writable record with length set
  to zero and filled in 44. An invalid HWND left the record intact and
  set error 1400. The comparison reached 819 outputs. Kernel tests
  checked the restore rectangle while maximized and after minimizing.
* The next run showed a second top-level window, then failed while
  creating a hidden WS_POPUP with the desktop as its parent. Public
  symbol candidates included GetHiddenWindow and OnProcessLaunchFailed.
  A direct test reproduced the popup rejection in the guest. The
  Windows WM_NCCREATE callback saw the supplied desktop, GetParent and
  GW_OWNER returned null, and GA_PARENT returned the desktop.

* With the desktop popup accepted, a frame change using flags 0x737
  exposed the swapped SWP_NOCOPYBITS and SWP_NOOWNERZORDER masks.
  Sending Ctrl+L then reached [ToUnicodeEx](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-tounicodeex).
  A standalone US-layout comparison matched 12,192 stateless cases
  across 254 virtual keys, 16 modifier combinations and three scan/flag
  pairs. This excludes VK_MENU and VK_PACKET. Stateful Alt+numpad
  composition remains unverified.
* The next launches reached PDH and SetupAPI delay imports. The paired
  checks reached 841 results after local counters and 851 after device
  information sets. Saving, changing and restoring queue state with
  [SetKeyboardState](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setkeyboardstate)
  brought the comparison to 854 matches.
* The next fatal breakpoint had public symbol candidates for
  GpuProcessHost::OnProcessLaunchFailed and the GPU fallback path.
  An isolated trace observed four explicit inherited handles and startup
  flags 0x81. A self-launch test selecting an event and a section while
  omitting a second inheritable event reproduced four mismatches before
  [handle list](https://learn.microsoft.com/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute)
  support. After the change, child startup, exit, event isolation and
  shared data readback matched. All 859 paired outputs and 39 guest-only
  checks passed. The library suites passed 431 with 15 ignored.

* A second Chrome process reached thread creation. Both processes
  encountered STATUS_INSUFFICIENT_RESOURCES at the session thread limit.
  Increasing the concurrent FLS probe to 58 workers reproduced a single
  mismatch. Raising the scheduler and retained thread object limits
  restored all 859 matches. The child then exited with status zero and
  the browser still reached its fatal GPU fallback.
* A separate run with [Chrome logging](https://www.chromium.org/for-testers/enable-logging/)
  recorded failures creating profile and cache files on the 16-entry
  volume. It also exposed a missing
  [GetNamedSecurityInfoW](https://learn.microsoft.com/windows/win32/api/aclapi/nf-aclapi-getnamedsecurityinfow)
  delay import. Testing owner and DACL outputs against the descriptor,
  LocalFree and a missing path brought the comparison to 864 matches.
  The test checks consistency, not equality of the two systems' ACLs.

* A short command-line trace in the disposable guest identified the
  inherited-handle child as the network utility. The normal launch still
  failed on the GPU path. Running with --disable-gpu --in-process-gpu
  reached a missing DXGI import. After adding
  [factory discovery](https://learn.microsoft.com/windows/win32/api/dxgi/nf-dxgi-createdxgifactory1)
  and [adapter enumeration](https://learn.microsoft.com/windows/win32/api/dxgi/nf-dxgi-idxgifactory1-enumadapters1),
  all 872 outputs matched. The test checks the first adapter's nonempty
  name and LUID, parent identity, invalid index, unsupported IID and
  release. It does not compare the host GPU model to the guest adapters.

* With DXGI available, the software run showed a blank browser window
  and hit a missing [PathMatchSpecW](https://learn.microsoft.com/windows/win32/api/shlwapi/nf-shlwapi-pathmatchspecw).
  A standalone Windows comparison of the matcher produced no differences
  for 121 names over `ab.` up to four units and 1,365 patterns over
  `A.*?` up to five units. Ten paired cases including semicolon lists,
  leading and trailing spaces and full-path matching brought the result
  to 882 matches.

* With PathMatchSpecW the software run lasted the full 155-second
  observation interval. A title bar and taskbar entry were visible.
  Ctrl+L and typing produced no visible browser content. A subsequent
  trace saw fourteen BeginPaint calls but no CreateDIBSection,
  StretchBlt or SetDIBitsToDevice in the initial process. Repeated
  64 KiB section creations and mappings succeeded. Sampled addresses
  in that loop corresponded to gpu::GpuChannel::Create and a shared
  mojo::VersionState. These are candidate frames only.
* Traces also showed rejected top-level activation and hide requests.
  A zero-size popup test covering SWP_HIDEWINDOW and a second
  redundant hide matched, taking the comparison to 883 results.
  An isolated diagnostic using Chromium's
  [single-process mode](https://www.chromium.org/developers/how-tos/debugging-on-windows/)
  still showed a blank client. All these checks used an offline VM.

* The next comparison matched 893 results, including ten new checks
  for ANSI path sizing and file-part offsets, shared mapping lifetime,
  registry names and string byte counts. With those imports resolved,
  Chrome loaded its bundled D3DCompiler_47.dll. The next delay-load
  failure had public symbol candidates for _imp_WindowFromDC and
  egl::Display::GetDisplayFromNativeDisplay. A separate logging run
  had encountered a missing SetSecurityInfo import.

* Windows returned the desktop HWND for a borrowed screen DC and NULL
  after release. [WindowFromDC](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-windowfromdc)
  also returned the application's window for its DC. A private desktop
  test checked [active process limits](https://learn.microsoft.com/windows/win32/api/winnt/ns-winnt-jobobject_basic_limit_information),
[extended job limits](https://learn.microsoft.com/windows/win32/api/winnt/ns-winnt-jobobject_extended_limit_information),
[UI restrictions](https://learn.microsoft.com/windows/win32/api/winnt/ns-winnt-jobobject_basic_ui_restrictions),
[GetProcessMitigationPolicy](https://learn.microsoft.com/windows/win32/api/processthreadsapi/nf-processthreadsapi-getprocessmitigationpolicy),
[SetSecurityInfo](https://learn.microsoft.com/windows/win32/api/aclapi/nf-aclapi-setsecurityinfo),
  empty ACL readback and descriptor release. Pairing the new runtime
  with the previous kernel produced four failures. The rebuilt kernel
  matched all 900 Windows outputs, passed 39 guest checks and played
  the test tone. The library suites passed 431 with 15 ignored.
* The next software run with logging reached failed D3D11 and DComp
  loads and a breakpoint with candidate frames in _write_internal
  and _invalid_parameter_internal. Without logging, two processes
  exited with status zero before a usable window appeared.

* A software run with --disable-software-rasterizer and logging
  reported failure creating a shared graphics context. A separate
  trace found 118 denied worker calls to GetLocalTime and two to
  EnumWindows in the first 120 rejected GUI calls. The browser's log
  showed zero dates on worker threads. A worker clock check, local
  extended thread and instruction serialization checks, and
  [StretchDIBits](https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-stretchdibits)
  pixel and row-count tests brought the match count to 908. The
  [SwiftShader](https://chromium.googlesource.com/chromium/src/+/main/docs/gpu/swiftshader.md)
  test used --use-gl=angle --use-angle=swiftshader --in-process-gpu.
  The supplied vulkan-1.dll failed to load with error 127 twice.
  The bundled optimization_guide_internal.dll loaded.
* A worker enumeration test found the main thread's hidden window
  on Windows and reproduced one failure in the guest. Allowing workers
  to request the same read-only snapshot and implementing
  [device tree traversal](https://learn.microsoft.com/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_get_child),
  [instance IDs](https://learn.microsoft.com/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_get_device_idw),
  [device key parameter checks](https://learn.microsoft.com/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_open_devnode_key)
  and [value enumeration](https://learn.microsoft.com/windows/win32/api/winreg/nf-winreg-regenumvaluew)
  brought the comparison to 926 matches. These checks compare navigation
  and value consistency, without assuming matching hardware or registry data.

* With both Vulkan and SwiftShader loaded, the guest logging run
  recorded ANGLE display initialization error 12289. RegisterClassExW
  had rejected style 0x20, [CS_OWNDC](https://learn.microsoft.com/windows/win32/gdi/private-display-device-contexts).
  A separate launch reached [GetWindowRgnBox](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getwindowrgnbox)
  via a delay import. Testing distinct DCs, retention through paint,
  destruction, class removal and window region queries brought the
  comparison to 936 matches. ANGLE then reported a failure creating its
  intermediate window. The kernel had refused a hidden overlapped
  window on a secondary queue. A standalone hidden-window worker test
  reproduced one guest failure before the queue change.

* Allowing hidden worker windows restored all 937 comparisons, with
  431 library tests passing and 15 ignored. ANGLE created its hidden
  window. The next log reported a fatal InitializeDawn failure after
  two repeated loads of the available Vulkan libraries failed with
  error 50. The requested [LoadLibraryExW flags](https://learn.microsoft.com/windows/win32/api/libloaderapi/nf-libloaderapi-loadlibraryexw)
  were 0x1100. A test using a private DLL and its sibling dependency
  reproduced two failures on the preceding kernel. After admitting the
  absolute-path combination, all 941 reference results matched, with
  39 guest-only checks and the 1 kHz signal verified again. The next
  launch loaded Vulkan without the earlier Dawn error and exited with
  status zero before showing the window.
* Public symbols for a subsequent exit included ChildThreadImpl::EnsureConnected
  and GpuChildThread. An isolated 80-entry volume in place of the usual
  16-entry volume also ended with status zero. It did not justify changing
  the persistent disk format. With --ipc-connection-timeout=180 added
  to the in-process SwiftShader launch, both one- and two-vCPU runs
  showed an empty window, then failed with status -36863. Both traces
  recorded a failed virtual allocation (STATUS_NO_MEMORY, mapping capacity)
  followed by a write fault at 0x47cec70. The matching published
  vk_swiftshader.dll symbols identified DefaultAllocator::allocate at
  the fault, with sw::Renderer::Renderer among the stack candidates.
* Expanding the sparse metadata directory from 2048 to 3072 groups
  admitted a 75,300,864 byte private commit. The guest no longer faulted
  there, but rejected GetDC and ReleaseDC on the main HWND from a worker.
  A worker drawing test reproduced three differences on a common DC.
  After allowing in-process client DC acquisition and packed uploads,
  [GetDC](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getdc),
  StretchDIBits and [ReleaseDC](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-releasedc)
  matched the reference, bringing the comparison to 944 matches.
* The memory suite exercises capacity refusal, return of 3072 metadata
  pages, a protection change that crosses a group boundary, and cached
  counts before and after demand faults and unmapping. A first accounting
  prototype increased the descriptor size and failed during desktop startup.
  Storing the group number with the counts instead of a full address
  restored boot on both one and two vCPUs. The two-vCPU probe reproduced
  944 matches, the 39 guest checks and the audio signal.

* A scheduler sample showed a background thread near SRW release while
  other threads waited to register their names. A regression with normal
  priority yields starved the lower priority thread before the scheduling
  change. It passed with bounded aging, with 433 library tests passing
  and 15 ignored. The ranking rule is specific to DeadOS. See Windows
  [priority boosts](https://learn.microsoft.com/windows/win32/procthread/priority-boosts)
  for comparison.
* Release build stack frames on the initial desktop launch path could
  exceed the 4 MiB boot stack. Raising it to 6 MiB restored the guest
  comparison (944 matches) without changing the syscall stack. A shared
  and exclusive SRW contention probe brought that to 945 matches after
  suppressing wake calls on uncontended release.
* One- and two-vCPU launches reached a missing
  [SHCreateAssociationRegistration](https://learn.microsoft.com/windows/win32/api/shobjidl_core/nf-shobjidl_core-shcreateassociationregistration).
  On the Windows reference, [QueryCurrentDefault](https://learn.microsoft.com/windows/win32/api/shobjidl_core/nf-shobjidl_core-iapplicationassociationregistration-querycurrentdefault)
  for unregistered extensions and protocols cleared the output and returned
  0x80070483. The updated guest matched all 954 outputs and also returned
  its registered machine command for the deados protocol.
* Subsequent delay-load breakpoints identified
  [GetUserNameW](https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-getusernamew),
  [CoGetApartmentType](https://learn.microsoft.com/windows/win32/api/combaseapi/nf-combaseapi-cogetapartmenttype)
  and [CoRegisterMessageFilter](https://learn.microsoft.com/windows/win32/api/objbase/nf-objbase-coregistermessagefilter).
  Comparing the account portion of the SAM name without logging it
  brought the comparison to 956 matches. The harness once read only
  part of the final serial line. It now waits for the full boolean.
  The STA and MTA tests raised the total to 964. On this Windows build,
  filter registration before initialization or in an MTA returned
  CO_E_NOT_SUPPORTED and left the previous filter output unchanged.
* A [private DC](https://learn.microsoft.com/windows/win32/gdi/private-display-device-contexts)
  retained the last update rectangle after EndPaint. Writing a pixel
  outside that rectangle failed only on DeadOS. Separating the temporary
  clip from application selections restored the pixel write. Including
  STA filter reference ownership and cleanup, the guest matched 975
  outputs. A kernel test also covers ReleaseDC during a private paint.
  The workspace and DWM library suites passed 434 tests with 15 ignored.
* A second child encountered STATUS_INSUFFICIENT_RESOURCES while opening
  the 543003-byte locale mapping. The breakpoint resolved to
  ui::ResourceBundle::LoadLocaleResources. Later traces showed new
  requests with 48 and 50 section objects already live. Expanding the
  tables to 96 added about 9 MiB to the fixture ISO. The independent
  mapping test retained 64 views after closing the handles, checked their
  individual contents and released them.
* A private allocation returned STATUS_NO_MEMORY without a mapping
  failure, followed by a write fault at address 8 in the SwiftShader
  routine Ice::VariableDeclaration::create. The reservation directory
  shares capacity across private allocations, stacks, views and images.
  The updated 512-entry directory admitted 300 simultaneous reserve-only
  allocations with distinct aligned bases. Releasing all 300 brought
  the total to 977 matching outputs.
* Adding --disable-gpu-compositing to the in-process SwiftShader launch
  reached viz::SoftwareOutputDeviceWinDirect::BeginPaintDelegated and
  skia::CreatePlatformCanvasWithSharedSection among the stack candidates.
  The next run confirmed a [CreateDIBSection](https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-createdibsection)
  request for a top-down 462 by 158 BI_RGB image, 32 bits per pixel,
  at offset zero in a writable shared section. The old provider rejected
  all section handles.
* Mapping an independent bitmap view made the DIB test pass, including
  a DWORD offset beyond the first 64 KiB, an undersized section,
  GetObjectW, readback through a second view, and deletion after closing
  the mapping handle. All 992 outputs matched. The next delay-load
  failure in both guests was [SetGraphicsMode](https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-setgraphicsmode).
  Per-context mode and [identity transform](https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-setworldtransform)
  checks raised the comparison to 997 matches. The launch harness
  accepts --interact-delay for runs where the first show request is a
  dialog and not the browser window.
* Both guests then stopped at [SelectClipRgn](https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-selectcliprgn).
  Tests for copying, retrieving, bounding and clearing the selected clip
  brought the comparison to 1,002 matches.
* Two more mappings failed with STATUS_INSUFFICIENT_RESOURCES while
  only 69 section objects were live. A probe mapping one section 120
  times at once failed only in the guest. Separating the per-process
  view limit from the object limit and placing the 192-entry view
  tables in static storage fixed the mismatch. All 1,003 outputs then
  matched, the probe exited with status zero and its mappings retired.
  The same run passed 39 guest-only checks across serial, local services,
  policy, offline networking and MIDI, and verified a 1 kHz WinMM signal
  at 48 kHz stereo. The workspace and DWM library suites again passed
  434 tests with 15 ignored.

## Browser text and content

* DirectWrite tracing showed repeated [GetFiles](https://learn.microsoft.com/windows/win32/api/dwrite/nf-dwrite-idwritefontface-getfiles)
  requests after Tahoma face selection. The new font file and stream
  probes matched 1,013 outputs, including short capacity, reading the
  header after releasing the loader and rejecting an out-of-range read.
* The next calls requested GDI-compatible metrics and then
  [glyph analysis](https://learn.microsoft.com/windows/win32/api/dwrite/nf-dwrite-idwritefactory-createglyphrunanalysis).
  The metric and texture tests reached 1,023 matching outputs. They
  cover nonempty coverage and a short buffer, not exact pixel equality.
  The Windows build returned E_INVALIDARG for a null rendering parameter
  object in GetRecommendedRenderingMode. For a glyph index equal to the
  face glyph count, Windows returned S_OK in GetGdiCompatibleGlyphMetrics.
  DeadOS follows the [published error contract](https://learn.microsoft.com/windows/win32/api/dwrite/nf-dwrite-idwritefontface-getgdicompatibleglyphmetrics)
  and rejects that index. This discrepancy is outside the match count.
* The first legible prompt reported a profile error. Escape dismissed it.
  The main window showed C:/check.html. Ctrl+L and typing showed the
  test string in the address bar. Ctrl+T showed New Tab, and Ctrl+W
  restored the first tab. Answering the desktop font smoothing queries
  enabled smoother text and brought the comparison to 1,025 outputs.
* The normal process model repeatedly requested access to the caller's
  own token. Recording the requested handle rights raised the total to
  1,031 matching outputs and exposed a missing CreateRestrictedToken.
  Tests for derived token lifetime, filtering, restricting SIDs and
  denied creation raised the count to 1,040. Kernel tests check that
  both ordinary and restricting grants are required. The next query
  was TokenPrivileges, bringing the matching count to 1,043.
* Removing the last privilege on a filtered token left a 16-byte
  TokenPrivileges result on the Windows host. Repeated removal reported
  ERROR_NOT_ALL_ASSIGNED. These cases matched in a 1,050-output run.
  Cropped and out-of-bounds glyph texture checks increased this to 1,052.
  Chrome then requested TokenDefaultDacl in both one- and two-CPU guests.
  Setting an empty list, copying it back, checking the source token, and
  clearing the list passed in a 1,059-output run.
* TokenLogonSid on the Windows host needed 44 bytes. Disabling the
  logon group changed its attributes from 0xc0000007 to 0xc0000010
  and retained the SID. The guest matched 1,070 outputs. Chrome then
  passed two entries to SetEntriesInAclW. Probes comparing grant order,
  revocation, source preservation and output lifetime brought the count
  to 1,080. Two keyboard runs with logging encountered a general protection
  fault in the region identified by public symbols as InputMethodWinBase::OnChar.
  A separate run without logging showed the complete typed string.
* The two operations were REVOKE_ACCESS and GRANT_ACCESS. Chrome
  applied the default DACL and requested TokenIntegrityLevel. The
  Windows probe returned 28 bytes with attributes 0x60. Lowering the
  level on a derived token left the source unchanged. The guest matched
  1,088 outputs, and kernel tests covered the write restriction for
  unlabeled objects and refusal to raise the level again.
* Both guests requested DuplicateTokenEx. Holding a duplicate across
  privilege removal and closing the source, inspecting its type, level
  and label, and checking access rights brought the match count to 1,095.
  Identification and restricted membership probes matched at 1,101.
  Chrome then requested AddMandatoryAce. The Windows host reported
  ERROR_ALLOTTED_SPACE_EXCEEDED for a full ACL. Its contents remained
  unchanged. Byte layout and error checks brought the match count to 1,108.
* SetSecurityInfo then requested LABEL_SECURITY_INFORMATION on a
  window object. Applying and reading a low-integrity label with
  zero policy on a private noninteractive desktop brought the match
  count to 1,111. The probe closed the desktop and released the
  self-relative security descriptor. Kernel checks exercised different
  write thresholds independently of the DACL.
* The next job request combined an active process count of one, kill
  on last close, die on unhandled exception and a 4 GiB process limit.
  Another request used a 1 TiB limit. Both exceed the 768 MiB dynamic
  mapping ceiling. An extended limit and peak-accounting probe brought
  the match count to 1,113. Chrome then requested UI restrictions 0xff.
  A child process could only see its own job's private string atom. On
  the Windows host, GetErrorMode did not show SEM_NOGPFAULTERRORBOX
  after assignment. DeadOS initially changed that bit. The job now
  suppresses the dialog separately from the visible process mode.
* The 8- and 16-byte creation mitigation masks and invalid-size check
  matched at 1,125 outputs. A suspended child was visible in the specified
  job with its event still unset. Resume let it signal the inherited
  event. That run matched 1,127 outputs.
* The restricted child used a named noninteractive desktop. The parent
  closed both token handles before resume. The child checked its filtering
  flag and desktop name. With an empty token default DACL on Windows, the
  initial handles still worked, reopening the process for VM write failed
  and the child could not open its own token for query. DeadOS initially
  refused creation with error 5. After separating creation from subsequent
  access checks, both cases matched in a run with 1,142 outputs.
* Chrome created suspended processes and then requested SetThreadToken.
  On the Windows host, an impersonation token with a disabled logon group
  returned no membership. With the World SID as a restriction, querying
  the assigned token directly and checking implicit membership failed
  with access denied. Opening it as the process succeeded. The parent
  also queried a suspended child's assigned token before resume. The
  child opened it after handle closure and reverted. The guest matched
  1,161 outputs.
* The next query was TokenStatistics. Both machines returned 56 bytes.
  The token ID remained stable when removing the final privilege, and
  the reported privilege count reached zero. The first comparison found
  one difference. Windows build 26100.8457 left ModifiedId unchanged.
  DeadOS advances it per the documented contract. The harness reports
  both flags independently and checks that the guest advances it.
  The remaining 1,170 outputs matched.
* A Chrome launch exhausted the seven process slots while several child
  processes were suspended. The desktop now permits eight live processes.
  Public symbols from later termination stack candidates included
  PolicyBase::InitProcess and TargetProcess::~TargetProcess. A job limit
  query and update preceded the child termination. The Windows probe
  lowered the active limit from two to zero with one assigned child.
  DeadOS initially returned error 87 and retained the previous limit.
  After the change both returned zero on readback with the child still
  present. The comparison matched 1,174 outputs plus the independently
  reported ModifiedId check.
* With the zero active limit accepted, Chrome queried the child and
  [WriteProcessMemory](https://learn.microsoft.com/windows/win32/api/memoryapi/nf-memoryapi-writeprocessmemory)
  returned STATUS_NOT_SUPPORTED. The inheritance test now checks the
  initial data marker in its own suspended child, rejects a handle
  without VM_WRITE, checks the transfer length, verifies the original
  marker in the parent and checks the updated marker in the resumed
  child. Both systems returned access denied for the limited handle.
  The comparison matched 1,176 outputs plus the ModifiedId observation.
  Restricting writes to main image data still left Chrome unable to
  transfer eight bytes. The destination was writable, non-executable
  and outside all loaded images. A run admitting the child's writable
  process environment block page showed the eight-byte transfer
  succeeding. The following allocation request returned
  STATUS_NOT_SUPPORTED and the child exited with status 1.
* A subsequent trace showed a 232-byte MEM_COMMIT request with
  PAGE_READWRITE. The new
  [VirtualAllocEx](https://learn.microsoft.com/windows/win32/api/memoryapi/nf-memoryapi-virtualallocex)
  case checks that a parent can read zeroes from a new buffer in a
  suspended child and release the reservation before resume. Both
  systems passed, bringing the matching output count to 1,178.
* The next Chrome runs allocated the first page in the child, then
  requested a separate 64 KiB MEM_RESERVE range with PAGE_NOACCESS.
  The Windows comparison created both ranges, verified that a read of
  the reservation failed with zero bytes copied and released each range.
  Both systems passed, bringing the matching count to 1,180 in addition
  to the separately checked ModifiedId behavior.
* The guest then admitted both the writable page and the uncommitted
  reservation. The next request for writable, executable memory in a
  suspended child returned STATUS_NOT_SUPPORTED. The child exited with
  status 1. One full observation interval recorded 171 rejected
  executable allocations and 171 such child exits. A second guest
  reproduced the same refusal. The trace alone does not establish
  which child would have rendered the page.
* A focused comparison committed a read-only page at an unaligned
  address in the separate startup reservation. The returned address
  was page-aligned. Both systems returned zero-filled data, accepted
  an identical recommit and left the neighboring pages inaccessible.
  Releasing the entire reservation succeeded. The paired comparison
  matched 1,183 outputs plus the separate ModifiedId check.
* In a disposable experiment admitting executable commitments the
  guest committed a zero-filled page in the child's separate range.
  Chrome stopped on a breakpoint in the browser process.
  Public symbols identified ServiceResolverThunk::ResolveTarget with
  stack candidates including PolicyBase::InitProcess. Another run
  raised 0xe0000008 in OnNoMemoryInternal. These are distinct failures.
* For a separate experiment the linker built an AMD64 ntdll with its
  36 existing Nt entries imported from the shared implementation in
  place of PE forwarders. The Windows host attributed all 36 addresses
  to ntdll. The paired
  [GetModuleHandleExW](https://learn.microsoft.com/windows/win32/api/libloaderapi/nf-libloaderapi-getmodulehandleexw)
  check covered NtClose, NtQuerySection and NtOpenFile. It failed with
  the original forwarders and passed with the trial DLL (1,184 matches).
  Both trial launches still stopped at the same breakpoint as the
  build with forwarders. The trial DLL and its extra check are excluded
  from the production build and normal comparison.
* With Chrome logging enabled, one launch exited with status zero after
  reporting an observer-list check. Another reproduced the breakpoint
  without that message. The latter log also included failures creating
  profile directories and opening databases. It did not identify a
  missing native service. Because the experimental commitment regressed
  the working browser UI, the retained kernel supports non-executable
  commitments only for a suspended child.
* An earlier one-CPU page check after removing the temporary termination and
  memory traces still showed a sad tab, the file path and an empty white
  client area. After Space, a general protection fault occurred at the
  same InputMethodWinBase::OnChar location observed previously. The
  browser exited before the activated screenshot. A new FAT32 volume
  mounted on D: in two other attempts. Both exited with status zero
  after eight window handles, before showing the page. The revised
  harness rejected the captured blank tab. During logging a single
  early screenshot caught an unpainted client. The harness now retries
  until the deadline. With delayed synthetic palettes it sent Space once
  after the page colors appeared and waited for the activated state. A
  blank-tab sample never received Space. These were harness tests only.
* The retained kernel repeated the 1,183 matches and the separate
  ModifiedId difference. In a 140-second one-CPU offline page run,
  Chrome showed C:/check.html with a sad tab and white client area.
  The trace recorded 230 rejected executable allocations and 230 child
  exits with status 1. The browser stayed open. The fixture colors
  never appeared, so the harness did not send Space or capture an
  activated state. The offline rendering check failed.
* The 155-second one-CPU keyboard run used --renderer-process-limit=1.
  The address capture showed the full unsubmitted string deadostest, Ctrl+T
  showed a second labeled New Tab and Ctrl+W returned to the original
  Untitled tab with about:blank selected. No page content appeared.
  The workspace and compositor library suites passed 436 tests with
  15 ignored.
* Two disposable runs traced child types and utility subtypes during
  [Chrome's multiprocess startup](https://www.chromium.org/developers/design-documents/multi-process-architecture/).
  With --renderer-process-limit=1, three renderer children and 91
  storage service children exited with status 1 over 97 seconds.
  Counting all failed children as renderers would overstate the retries.
  The 110-second run omitted the limit and logged target PIDs.
  Each of the three renderer PIDs (32, 36 and 40) had a rejected
  executable page commitment followed by an exit with status 1.
  The same refusal affected 145 storage service children.
  In both runs the network service remained alive, the browser showed
  C:/check.html and neither page check reached the fixture colors.
  The release kernel retains the target PID in loader diagnostics.
  The temporary command-line trace was removed.
* A separate diagnostic using --single-process exited on a null read.
  The public symbols for the instruction and stack candidates included
  DiscardableMemoryAllocator::AllocateLockedDiscardableMemoryWithRetryOrDie
  and SkResourceCache::NewCachedData. This run did not verify rendering.

### Local file test with Chrome 159.0.8154.58

The x86_64 build of [event_capacity.rs](../../user/tests/modules/event_capacity.rs)
ran without elevation on Windows 10.0.26100.8457 and in the DeadOS guest.
The original event-only probe stopped at index 256 on DeadOS (exit 1256).
The expanded probe exited with zero on both systems. It created 640
manual-reset events, set alternate events, checked every wait and closed
each handle once per round for two rounds. It then mapped 140 distinct
page-backed sections twice, checking private values after the last handle
closed and before unmapping each view.

A non-executable read-only data page in the same probe retained both end
bytes across [VirtualProtect](https://learn.microsoft.com/windows/win32/api/memoryapi/nf-memoryapi-virtualprotect).
The previous access was PAGE_READONLY when asking for PAGE_READWRITE.
After writing one byte, restoring PAGE_READONLY returned PAGE_READWRITE
and the byte was preserved. A separate Windows run without the intervening
write returned PAGE_WRITECOPY on restoration. DeadOS currently detaches
the page eagerly. The kernel test checks retained shared references, failed
copy rollback, isolation between two mappings and rejection of code pages.

The renderers reached the NTDLL growable function table lookups after
the data protection change. The original runtime logged error 127 for
registration and deletion. An isolated x86_64 probe exercised the new
[provider checks](../../user/tests/modules/provider_exceptions.rs)
for [registration](https://learn.microsoft.com/windows/win32/api/winnt/nf-winnt-rtladdgrowablefunctiontable),
[growth](https://learn.microsoft.com/windows/win32/api/winnt/nf-winnt-rtlgrowfunctiontable)
and [removal](https://learn.microsoft.com/windows/win32/api/winnt/nf-winnt-rtldeletegrowablefunctiontable)
with ordinary data memory. Both systems passed empty lookup, first entry,
hidden second entry, second entry after growth, exclusive end and lookup
after deletion.

On the one-CPU guest a separate process probe started eight children
while the desktop, compositor, Run dialog and parent occupied four
slots. All eight joined a job. Adding the parent as a ninth member
returned ERROR_NOT_ENOUGH_MEMORY. The job still reported exactly eight
IDs. The parent waited for all eight children, closed their handles and
the job, and exited with status zero. This exercises the DeadOS capacity
limit independently of the size of the desktop process table.

The local page test uses a newly staged application directory, an
offline VM and disposable storage. An earlier run reported a FAT write
timeout, followed by a failed page read and a panic during process exit.
The FAT profile test now uses a separate VirtIO I/O thread and saves
screenshots locally before copying them out of the VM's temporary
directory. A regular tab on the fresh FAT profile had no modal prompt
to dismiss. Escape in that state could cancel the navigation.

With the sandbox enabled, the local navigation reached Chrome's failed
tab. The follow-up diagnostics used a VM with no network adapter, the
installed program files and an empty disposable profile. Those runs used
Chrome's unsupported `--no-sandbox` option only in this isolated VM.
Neither sandbox support nor interactive browsing is established by them.

On the updated build the ordinary browser window showed C:/check.html
but did not display the fixture palette in 700 seconds. Chrome's app
window in a separate run reached a page titled check.html, then displayed
WAIT_TIMEOUT. The serial log showed the child exiting with status zero.
F5 started a new child in that same browser. The reload also ended in
WAIT_TIMEOUT after the child exited with status zero. Neither attempt
reached the button test. Some launches also reported
Win32 error 8 while creating helpers. The logs do not establish which
operation caused the timeout. Two-CPU runs were unreliable, including a
lost QMP connection. The one-CPU job and page checks used 4 GiB guests.

### Local file startup and renderer lifetime

The follow-up used a one-vCPU KVM guest with 4 GiB of RAM, a SCSI
boot CD, an empty FAT32 profile and no network device. Chrome ran in
app mode with software compositing. These diagnostics used the same
isolated sandbox exception described above. The test image omitted
successful allocation and release lines on COM1 with `--brief-vm`.
VM refusal messages remained enabled. Normal images retain both traces.

The interval between the Run screenshot and the first show capture
fell from about 26 seconds to about 6 seconds in two launches with the
same page. This interval includes Run dialog submission and the first
show request can precede a visible browser. It does not measure page
load time. A later run reached a breakpoint during window painting.
Public symbol candidates included GetNumGdiHandles,
CollectGDIUsageAndDie and HWNDMessageHandler::OnPaint. Single-process
mode still encountered a null read.

Temporary termination diagnostics distinguished a renderer requesting
its own exit from the browser terminating a child. Both paths returned
status zero. Public symbol candidates on the former included
RenderThreadImpl::Shutdown and RendererMain. The latter included
ChildProcessLauncherHelper::ForceNormalProcessTerminationSync.
These observations do not identify which child owned the navigation.

A separate diagnostic followed the C:\check.html handle in PID 20.
The attribute query, open and size query succeeded. Read operations on
that handle returned 1,024 and 77 bytes, covering the 1,101-byte
fixture, and the handle closed. The earlier search for a single
1,101-byte read missed those split transfers. This confirms file access
only. A blank window and the WAIT_TIMEOUT page both fail the palette
test.

The 16-port build recorded over 5,000 completion queue calls with
handle zero returning STATUS_INVALID_HANDLE in a single launch. A
standalone probe failed creating port 17 (exit 116). With 128 ports
the same binary passed three rounds of 64 simultaneous ports, individual
packet checks in reverse order, empty polls and handle closure. The
instrumented Chrome launch no longer showed those invalid port calls.
A separate launch reached a fatal check with public symbol candidates
including mojo::PlatformChannel::PlatformChannel and
ipcz::Node::IntroduceRemoteNodes. This alone does not establish which
platform API caused the failure.

The combined [capacity probe](../../user/tests/modules/completion_capacity.rs)
failed at named pipe 17 on the original build (exit 716). On the
48-instance, 128-port build and on non-elevated x86_64 Windows
10.0.26100.8457, the same executable exited with zero. Each of three
rounds created 40 local client/server pairs, wrote one distinct byte
per client and read the servers in reverse order. After closing both
ends it exercised the 64-port checks. The fixed pool reserves two
64 KiB buffers per pipe, adding 4 MiB of buffer capacity for 32 more
instances. The individual write limit remains 64 KiB.

A separate wait probe on the same host and a one-CPU guest passed
eight rounds of delayed event signals from another thread, wait-any,
wait-all, finite timeouts, auto-reset consumption, thread termination
and handle closure. Polling a blocked task now borrows its wait targets
until a status is ready. The host library suites for the kernel, PE
and paging passed 619 tests with 15 ignored.

On the revised kernel, the app window read both chunks and showed
WAIT_TIMEOUT. Pressing F5 started another child, repeated both reads
and returned to the same error. A regular tab in a fresh guest profile
also showed C:\check.html and WAIT_TIMEOUT. Neither run reached the
fixture palette, so the harness did not send Space. The remaining
failure is after the browser reads the file. The results do not prove
that a renderer received the bytes or executed the script.

## Local page rendering and window visibility

A diagnostic run logged a rejected Blink widget message. A trace showed
STATUS_NOT_SUPPORTED from [NtQueryObject](https://learn.microsoft.com/windows/win32/api/winternl/nf-winternl-ntqueryobject)
on a pipe endpoint before transport closure. Chromium's
[Mojo transport](https://github.com/chromium/chromium/blob/main/mojo/core/ipcz_driver/transport.cc)
checks the handle count. The extended capacity probe exited 1200 before
the change and zero afterward. Both Windows and DeadOS reported one handle
per endpoint, two on the duplicated client and one again after close.
The test also checks type, mixed-case name and invalidation of the closed
handle. DeadOS reports its own object reference counts. Windows used
larger, variable pointer counts. After the change a regular tab displayed
the title from the local file.

A diagnostic copy of the page logged script execution, a hidden document
and focus. Chromium handles visibility in
[OnWindowPosChanged](https://github.com/chromium/chromium/blob/main/ui/views/win/hwnd_message_handler.cc).
The [placement probe](../../user/tests/modules/repeat_services.rs)
exited 13 on the old provider and zero after adding the synchronous
[WM_WINDOWPOSCHANGED](https://learn.microsoft.com/windows/win32/winmsg/wm-windowposchanged)
notification. It checks bounds, visibility during the callback, show and
hide flags, repeated calls and destruction. A later guest run with
renderer and occluded-window backgrounding disabled logged visible
document state and two consecutive animation frame callbacks.

The [bitmap probe](../../user/tests/modules/bitmap_services.rs) exercises
BeginPaint and EndPaint on the window thread while a worker copies a
separate 800 by 600 DIB. The old build exited 40 on BeginPaint.
Bounded waiting for the bitmap table brought the exit code to zero.
Both extended GUI probes also exited zero on the non-elevated x86_64
Windows 10.0.26100.8457 reference.

A browser capture with --headless showed the fixture background, border
and button shape without page text. Embedding Selawik as a web font
produced a font instantiation error. In the desktop path, a trace saw
the page color in a 998 by 617 blit, while the display showed gray.
Chromium's [legacy child window](https://github.com/chromium/chromium/blob/main/content/browser/renderer_host/legacy_render_widget_host_win.cc)
uses WS_EX_TRANSPARENT and validates paint without drawing. The new
composition regression failed on the parent pixel before the fix and
passed afterward, including the snapshot during the first child paint.
The kernel, paging and PE library suites passed 620 tests with 15 ignored.

With these fixes the browser painted the local document in both app
mode and a regular tab. The tab used a second copy with Tahoma and
Selawik listed ahead of sans-serif. Both runs showed the blue background
and teal border. Space changed the background to yellow and the title
to "Button activated". The body and button labels were missing in both.
An additional single-process experiment stopped on a read fault.

The first regular-tab run with the illustration loaded C:\check.html with the inline SVG
illustration. Space changed the CSS background and mountain colors,
moved the sun and changed the tab title to "Button activated". The
updated checker accepted each QEMU capture only for its intended state.
The heading, paragraphs and button label were still blank.

The renderer subsequently reported error 50 for both DWriteCore.dll and
dwrite.dll with [LOAD_LIBRARY_SEARCH_DEFAULT_DIRS](https://learn.microsoft.com/windows/win32/api/libloaderapi/nf-libloaderapi-loadlibraryexw).
A standalone x86_64 version of the [loader checks](../../user/tests/modules/provider_bootstrap.rs)
resolved DWriteCreateFactory, retained and released the module twice and
checked error 126 for a missing library. The identical probe exited zero
on non-elevated Windows 10.0.26100.8457, 29 on the prior guest and zero on
the updated guest. Chrome then reported error 126 for the optional
DWriteCore.dll only. The page still had no lettering.

Tracing the shared provider then showed the renderer creating the base
DirectWrite factory and reaching unsupported loader registration. The
[Skia stream path](https://github.com/google/skia/blob/main/src/ports/SkTypeface_win_dw.cpp)
uses a custom collection with the base factory. After adding file and
collection loader callbacks the original sans-serif page showed the
heading, normal and bold text, digits, JavaScript status and button label.
The italic sample still occupied space without drawing.

The [DirectWrite probe](../../user/tests/modules/provider_dwrite.rs) and
[custom loader callbacks](../../user/tests/modules/dwrite_custom.rs)
exercise the SDK dwrite.h interfaces. An isolated factory registers each
loader, rejects duplicates, copies a key, enumerates one system stream
through the custom loader, keeps the face usable after releasing the
collection and releases references on teardown. The x86_64 probe exited
zero on both non-elevated Windows 10.0.26100.8457 and DeadOS. Adding a
[transformed run](https://learn.microsoft.com/windows/win32/api/dwrite/nf-dwrite-idwritefactory-createglyphrunanalysis)
check produced exit 28941 at dw-run-shear on DeadOS. The identical updated
binary exited zero on Windows and zero in the guest after horizontal
shear was applied to the pen and the glyph outline.

The unchanged C:\check.html in a regular Chrome tab then showed the
heading, normal, bold and italic samples, digits, status and button label.
Pressing Space changed "JavaScript loaded" to "Button activated" and
updated the tab title, background, sun position and landscape colors.
The text-aware checker rejected both earlier textless captures and
accepted each new capture only in its matching state. The kernel, paging,
PE and TrueType library suites passed 623 tests with 15 ignored. Both
runtime architectures built. The Chrome run exercised x86_64 only.

The successful tests used Chrome 159.0.8154.58 in disposable, offline
QEMU guests with one KVM vCPU, 4096 MiB, a SCSI CD and a fresh FAT32
profile. The test harness used a staged ISO and captured the desktop via
QMP. The following equivalent options stage a new copy. Add --app-window
for the app variant. The diagnostic --no-sandbox flag disables Chrome
process isolation. Keep this experiment offline with trusted test files
and a throwaway profile. The [browser sandbox](#browser-sandbox) section
covers the same page without that flag.

~~~sh
python3 -B scripts/verify_chrome.py \
  --kvm --scsi-cd --cpus 1 --memory-mib 4096 --fat-profile \
  --page-check --interact-delay 20 --seconds 360 --until-exit \
  --arguments ' --no-first-run --use-gl=angle --use-angle=swiftshader --in-process-gpu --disable-gpu-compositing --ipc-connection-timeout=900 --user-data-dir=c:\p --no-sandbox --js-flags=--jitless --disable-extensions --renderer-process-limit=1 --disable-background-networking --disable-gpu-shader-disk-cache --enable-logging --log-file=d:\p\test.log'
~~~

The original runs also needed --disable-renderer-backgrounding and
--disable-backgrounding-occluded-windows. The next section explains why
they are no longer required.

## Window occlusion without workarounds

Without those two options the page stayed blank. Chromium's
[native window occlusion tracker](https://github.com/chromium/chromium/blob/main/ui/aura/native_window_occlusion_tracker_win.cc)
stops drawing for a window that it finds hidden, minimized or covered.
Chrome, CEF and Electron share this code. It uses documented Win32 calls
from a worker thread, and DeadOS answered four of them incorrectly:

- GetSystemMetrics returned zero for SM_CXVIRTUALSCREEN and
  SM_CYVIRTUALSCREEN. The tracker subtracts windows from this area, so
  every window started out covered.
- SetWinEventHook accepted only the calling GUI thread, and the window
  manager raised no events. Minimize, restore, foreground and location
  changes never reached the tracker.
- GetWindowLong and GetClassName failed for windows of other threads.
- GetWindowRect returned an empty rectangle for windows of other processes,
  so another application could never cover the browser.

The [window event probe](../../user/tests/modules/window_events.rs) checks
these calls with a small tracker of its own on a worker thread. It also
covers event order, sources and filters, queue status, hook ownership and
teardown, errors and another process. The exit code has one bit per failed
check. Its hooks observe the whole session, so run one instance at a time.
From a developer PowerShell session in the repository root:

```powershell
$tree = (New-Item -ItemType Directory "target/window-events-$([guid]::NewGuid())").FullName
python -B -c "import sys; sys.path.insert(0,'scripts'); from pathlib import Path; from verify_gl import compile_fixture; compile_fixture(Path(sys.argv[1]),'user/tests/modules/window_events.rs','events.exe',arch=sys.argv[2])" $tree x64
& "$tree/events.exe"
$LASTEXITCODE
```

Pass x86 instead of x64 for the I386 build. Both builds exited zero in
three consecutive runs on non-elevated Windows 11 10.0.26300.10251 AMD64.
The same files exited zero on the DeadOS AMD64 desktop. An earlier version
of the AMD64 probe exited 0x400CF7FF on the unmodified system. The final
version exited 0x30020 before the GetWindowRect change.

Chrome 159.0.8154.113 ran the local fixture offline in fresh AMD64 guests
with one KVM vCPU and 4 GiB. The browser options were those above without
the logging options, plus --disable-component-update and --disable-sync.
The FAT32 profile was attached through AHCI, because the virtio-blk driver
still rejected the 1,024-entry queue of this QEMU 10.0.13 build. The page
counted its own visibilitychange events in the title.

| Step | Unmodified | With the fixes |
| --- | --- | --- |
| Open the page | Blank | Drawn, Space changes the colors |
| Minimize | Not reached | One hidden event |
| Restore from the taskbar | Not reached | One visible event, page redrawn |
| Cover with another program's window | Not reached | Second hidden event |
| Close that window | Not reached | Second visible event, page redrawn |

Space changed the colors again after the restore and after the last step.
Before the GetWindowRect change the covered page received no event.

This Chrome version drew no page text, with or without these fixes. The
[next section](#page-text-in-chrome-15908154113) covers that problem. The
runs used one display, software rendering and --no-sandbox. Cloaked windows,
virtual desktops and Electron applications were not tested. The
[WinEvent contract](../../user/CONTRACTS.md) lists the events, hook types
and capacities that remain unsupported or limited.

## Page text in Chrome 159.0.8154.113

This version drew the page without any lettering. Its
[Skia font code](https://github.com/google/skia/blob/main/src/ports/SkTypeface_win_dw.cpp)
uses IDWriteFactory3 whenever QueryInterface returns it. It then opens faces
through [CreateFontFaceReference](https://learn.microsoft.com/windows/win32/api/dwrite_3/nf-dwrite_3-idwritefactory3-createfontfacereference(idwritefontfile_uint32_dwrite_font_simulations_idwritefontfacereference))
and draws grayscale glyphs through
[IDWriteFactory2::CreateGlyphRunAnalysis](https://learn.microsoft.com/windows/win32/api/dwrite_2/nf-dwrite_2-idwritefactory2-createglyphrunanalysis).
DeadOS returned the interface, but both methods returned E_NOTIMPL. There is
no fallback to the older methods.

The [font face probe](../../user/tests/modules/dwrite_faces.rs) covers the
reference, IDWriteFontFace1 through IDWriteFontFace3, metrics, coverage
ranges, kerning, names, rendering modes and the three kinds of glyph
coverage. It embeds Selawik and the ReactOS Tahoma replacement, plus copies
with one changed table field, and serves them through its own loader. One
group opens an installed font. The exit code has one bit per group. Build it
with the command from the previous section and the new source name.

| System | x64 build | x86 build |
| --- | --- | --- |
| Windows 11 10.0.26300.10251 AMD64, non-elevated | 0 | 0 |
| DeadOS AMD64 before the change | 0x200006 | 0x200006 |
| DeadOS AMD64 after the change | 0 | 0 |

The bits before the change are the reference, its errors and the installed
font. The other groups need a reference and did not run. DeadOS outlines
have no hinting. Its coverage differs slightly from Windows, so the probe
compares sums within a tolerance and allows one nearly empty row. The 66
checks of the older DirectWrite probe gave the same values on both systems.

The regular build then ran the visibility sequence above with the FAT32
profile on VirtIO. The unmodified text check of verify_chrome.py accepted
the page before and after Space. The heading, normal, bold and italic text,
digits, status and button label were also drawn after the restore and after
the covering window closed. The guest limit of 12 processes refused the Run
dialog three times while Chrome helpers were alive, and a retry succeeded.

The virtio-blk driver used to accept at most 256 queue entries. This
QEMU 10.0.13 build always presents 1,024, whatever queue-size says. A
temporary probe wrote 8 MiB in mixed sizes to a FAT32 volume, reopened the
file and compared it. It passed with 4, 128, 256 and 1,024 entries on QEMU
11.1.0 with WHPX, which follows queue-size.

Color fonts, OpenType features beyond the kern table, font sets and large
text drawn as outlines were not tested in the browser.

## Browser sandbox

Chromium's [sandbox](https://chromium.googlesource.com/chromium/src/+/main/docs/design/sandbox.md)
starts each child suspended with a restricted token, a job and a private
desktop. The browser writes settings and NTDLL patches into the child
before it runs. The child then lowers its own integrity, drops its startup
token and applies the remaining mitigations. Without `--no-sandbox` the
unmodified system refused the first of those writes, and the browser
stopped every child. The missing parts were:

- Allocation, protection and writes in a suspended child, including image
  pages, and the real system call stubs that the browser patches in the
  child's AMD64 NTDLL.
- Opening processes, threads and tokens through NTDLL, job notifications
  on a completion port, handle duplication with reduced rights, and the
  signature and strict handle policies.
- Lowering the integrity of a live token, and the access rules that follow
  for processes, pipes, sections and synchronization objects.
- Drawing by the sandboxed graphics process. It stays on the interactive
  desktop at low integrity and calls GetDC on the browser's window. DeadOS
  refused such a token, so the window stayed blank.
- Loading `api-ms-win-core-realtime-l1-1-1.dll` after the lockdown. Windows
  resolves the contract without opening a file. DeadOS checked access to
  its forwarder DLL and the renderer stopped at a breakpoint.
- Room for the processes. The guest limit was 12, and Chrome could not start
  the renderer of its status page. It is 24 now, with larger tables for
  pipes and overlapped requests. Chrome also gives each sandboxed child a
  job, so the session holds 32 jobs instead of 16. One job can hold all 24
  processes instead of 8.

The [process isolation probe](../../user/tests/modules/process_isolation.rs)
plays both the browser and its children. Its exit code has one bit per
group. The [drawing probe](../../user/tests/modules/parent_client_dc.rs)
has an ordinary child, a grandchild, a restricted token at low integrity, a
deny-only token at untrusted integrity and a job with a handle restriction
draw into three kinds of windows of another process. Both print the source
line of each failed check. Build them with the command from
[window occlusion](#window-occlusion-without-workarounds) and the new
source name. Neither needs elevation.

| System | Isolation, x64 and x86 | Drawing, x64 and x86 |
| --- | --- | --- |
| Windows 11 10.0.26300 AMD64, non-elevated | 0 | 0 |
| DeadOS AMD64 before the change | Not loaded, NtOpenProcess missing | 0x1000FFE |
| DeadOS AMD64 after the change | 0 | 0 |

The isolation probe also passed on two and four vCPUs and the drawing probe
on two. The 1,382 results of the provider suite were the same as before. The
workspace library run passed 1,128 tests with 18 ignored.

Chrome 159.0.8154.113 then ran the unmodified page check of
verify_chrome.py with its sandbox, its JIT compiler and a separate graphics
process. The guest had one KVM vCPU and no network adapter:

~~~sh
python3 -B scripts/verify_chrome.py \
  --kvm --scsi-cd --cpus 1 --memory-mib 4096 --fat-profile \
  --page-check --interact-delay 20 --seconds 360 --until-exit \
  --arguments ' --no-first-run --use-gl=angle --use-angle=swiftshader --disable-gpu-compositing --ipc-connection-timeout=900 --user-data-dir=c:\p --disable-extensions --disable-background-networking --disable-gpu-shader-disk-cache --disable-component-update --disable-sync'
~~~

The check accepted the page before and after Space and exited zero in under
two minutes. The page needs none of `--no-sandbox`, `--js-flags=--jitless`,
`--in-process-gpu` or `--renderer-process-limit=1` any longer.

`chrome://sandbox` lists the renderers and the storage service as Lockdown at
untrusted integrity and the graphics process as Limited at low integrity.
Every mitigation value is zero. The network service is not sandboxed, which
is Chrome's default. With `--no-sandbox` the page lists every process as not
sandboxed.

### Pending pipe reads

With 24 processes but the old tables, Chrome's window stopped responding in
three of four runs with the sandbox. The guests had two vCPUs and ran two at
a time. A thread dump and Chrome's public symbols placed the browser's main
thread in a synchronous call to the graphics process. Chrome keeps one read
pending on each end of each pipe, and 62 of the 64 overlapped requests were
in use. Once the rest were taken, reads and writes failed with
STATUS_INSUFFICIENT_RESOURCES, and a lost message left the call waiting
forever. Four of four runs without the
sandbox stayed responsive. What kept those below the limit was not traced.

The session now has 256 overlapped requests and 96 pipes. All eight repeated
runs took later input. Seven opened the status page. In the other the address
typed during startup became a web search, which was not traced. The
[capacity probe](../../user/tests/modules/completion_capacity.rs) now keeps
80 pipe reads pending on one port, completes them in reverse order and then
opens 80 pipes, three times over.

| System | Capacity, x64 and x86 |
| --- | --- |
| Windows 11 10.0.26300 AMD64, non-elevated | 0 |
| DeadOS AMD64 before the change | 1564, the 65th pending read |
| DeadOS AMD64 after the change | 0 |

The following limits remain:

- This Chrome sandbox is weaker than on Windows. AppContainer, creation-time
  mitigations and most process mitigations are unsupported. Chrome runs
  without them.
- Chrome keeps two vCPUs busy for about a minute after launch, with and
  without the sandbox. Input during that time is handled late.
- The Crashpad handler still exits at startup, with and without the sandbox.
- Live sites were not repeated with the sandbox. Use an offline, disposable
  guest until they have been.

## Live HTTP in an isolated guest

Chrome 159.0.8154.58 displayed the [CERN homepage](http://info.cern.ch/)
and followed its first link to
[The World Wide Web project](http://info.cern.ch/hypertext/WWW/TheProject.html).
The test used the x86_64 Windows installation, an empty FAT32 profile,
one KVM vCPU, 4 GiB, a SCSI CD and an emulated RTL8139. Chrome displayed
its HTTP confirmation dialog. Shift+Tab and Space chose Continue to site
for this test. Tab and Enter activated the first link. The gateway saw two
GETs and fresh 200 responses of 646 and 2217 bytes. Both captures showed
the expected headings, body text and links. The automated app-window
check repeated both requests on a fresh profile. A regular tab displayed
the homepage after Ctrl+R. The Incognito attempt stayed blank until the
observation ended. Startup and navigation can take several minutes.
The workspace library run passed 693 tests with 15 ignored.

The diagnostic profile above still lacks Chrome process isolation. Use
only the dedicated test network. QEMU user networking runs in restricted
mode with a single guest forward to a host helper. The helper fetches
only those two pages from CERN and checks each body against its reviewed
SHA-256 before sending it to the browser. Guest headers and URL parameters
are never sent upstream. An edited page or an outage fails the check.
The browser's HTTP connection terminates at the proxy. The guest has
no general Internet or LAN route. This exercise covers neither ordinary
sandboxed startup nor end-to-end TLS, certificate trust or arbitrary sites.

Use the local rendering command above with `--web-check` in place of
`--page-check`, `--seconds 485` and the additional Chrome arguments
`--disable-component-update --disable-sync` inside the argument string.
The check opens a Chrome app window, waits for the confirmation dialog
or the live response and verifies the two link layouts. Inspect `web.log`,
`cern.png` and `project.png` in the printed directory. The HTTPS mode below uses a separate restricted network.
All other modes keep networking disabled.

A standalone x86_64 Winsock probe resolved info.cern.ch directly, selected
FD_CONNECT, connected nonblocking, waited on the event, enumerated it
and selected FD_READ and FD_CLOSE. It required a 200 response and the
homepage heading before teardown. The same binary returned zero on
non-elevated Windows 10.0.26100.8457 and, after the fix, on DeadOS using
ordinary QEMU user networking. DeadOS initially returned 10045. A second
probe timed out with 10060 against the isolated gateway until TCP accepted
valid replies arriving via a different Ethernet peer. The parallel-stream
test originally failed with 10055 on the second connection.

Relevant interfaces include [connect](https://learn.microsoft.com/windows/win32/api/winsock2/nf-winsock2-connect)
and [WSAEventSelect](https://learn.microsoft.com/windows/win32/api/winsock2/nf-winsock2-wsaeventselect).
During tracing, the Chrome network service exited with 0xc000001d in
NetLogHostResolverSystemTaskFailedParams. Chromium's
[system resolver](https://github.com/chromium/chromium/blob/main/net/dns/host_resolver_system_task.cc)
formats Winsock errors through FormatMessageW. The installed English
profile lacked the resolver messages. With the messages measured on the
same Windows build, the service continued logging through navigation
to the HTTP prompt.

## Live HTTPS in a regular tab

The HTTPS mode opens the [English US homepage](https://www.microsoft.com/en-us/)
in a regular Chrome tab. Use the local rendering command above with
`--https-check --interact --interact-delay 150 --seconds 795` in place of
`--page-check --interact-delay 20 --seconds 360`. Append
`--disable-component-update --disable-sync` to the Chrome argument string.
Use this diagnostic configuration only in the isolated disposable guest.
The default command without the diagnostic arguments keeps the sandbox.
In the sandboxed attempt, child processes exited with status 1 after
unsupported startup allocations and the tab failed. The
[later sandbox support](#browser-sandbox) was tested with a local page only.

Restricted QEMU networking forwards port 443 on two guest addresses to
`www.microsoft.com` and `cdn-dynmedia-1.microsoft.com`. Chrome maps only
those two names to the forwards. The host resolves the upstream addresses
and relays bytes. Chrome negotiates TLS, checks the server certificate
and handles the HTTP response. The relay has no TLS key, HTTP cache or
response fixtures. No certificate exceptions were used. A separate WSL
client validated both hostnames through the relay using TLS 1.3.
This setup does not exercise guest DNS or provide a general Internet route.

The optional interaction reloads once after a cold start. Inspect
`desktop.png`, `address.png` and `connection.png` for the page, full URL
and Chrome's site information. A premature exit can prevent the final
captures. The harness records TCP counts for completed connections in
`https.log`. Those counts and the harness exit status alone establish
neither certificate acceptance nor a successful paint.

The first live attempt reached the English title and Chrome's secure
connection indicator. The browser then stopped at checks for
IDWriteFactory2 and subsequently IDWriteFactory3 in the
[Chromium font proxy](https://github.com/chromium/chromium/blob/main/content/browser/renderer_host/dwrite_font_proxy_impl_win.cc).
The updated DirectWrite probe exercised both interfaces, shared COM
identity, local family enumeration, number substitution with method NONE
and mapping a three-character range after releasing the factory. The same
x86_64 executable returned zero on non-elevated Windows 10.0.26100.8457
and in a separate offline DeadOS guest.

Chrome logged 10055 during parallel resource requests. The connection
capacity test failed with four slots and passed with eight, including
slot reuse after close and process exit. The receive test initially
observed the old 536-byte advertised MSS. It now checks 1460 bytes,
a full receive window, peek, drain and window reopening. All nine network
tests passed. The workspace library run passed 694 tests with 15 ignored.

In a 1,350-second run with 32,768 shared slots and scripts enabled, Chrome
survived both factory checks and logged no 10055 errors. It obtained the
English Microsoft title, executed reimaginesharedhead.js and displayed
"Connection is secure" in the site information and security panels.
Ctrl+L exposed the complete HTTPS URL. These checks used the actual
address bar and the toolbar site information button. The browser also
logged TLS resets on additional requests. A scrollbar appeared but the
body stayed white and the page eventually became unresponsive. Disabling
JavaScript in a separate disposable profile did not resolve the stall.

The kernel recorded 19 section creation failures in that run. One
2 MiB request found only 63 available shared slots. A separate run
restricted to www.microsoft.com reached the same title before a
256 KiB section allocation failed with 31 slots left and the initial
process exited. Both failures returned STATUS_INSUFFICIENT_RESOURCES.
The allocator test for a 96 MiB immutable mapping plus six 8 MiB data
sections and system pages failed at 32,768 slots. A 65,536-slot trial
exhausted a host test stack. At 49,152 slots, the metadata occupies
384 KiB and the capacity, exhaustion, aliasing and recycling checks pass.
This ceiling does not override the physical commitment check.

With 49,152 slots, a fresh one-vCPU guest reached 9,279 available
shared slots in the allocation log, below the headroom added by the change.
No section failure was logged. Chrome ran the Microsoft script again,
reported one 10055 connect failure and still showed Page Unresponsive
after more than 20 minutes. Choosing Wait and focusing the address bar
reproduced the dialog. A separate two-vCPU run reported an unhandled
0xe0000008 exception in a child before reaching the title, without a
corresponding section error. Its cause is unresolved.

The 795-second scripted launch recorded the title. Its first address
snapshot preceded the focus change and the site information popup had not
finished painting. The capture waits were subsequently lengthened. Inspect
the files individually. This experiment establishes a verified HTTPS
connection in a diagnostic tab. A rendered homepage and sandboxed
browsing remain unverified.

### Rendering the homepage

Later runs used `--https-check --until-exit` without `--interact`, two KVM
vCPUs, 4 GiB, a SCSI CD and the FAT32 profile. The Chrome arguments were
`--no-first-run --incognito --use-gl=angle --use-angle=swiftshader
--in-process-gpu --disable-gpu-compositing --ipc-connection-timeout=900
--user-data-dir=c:\p --no-sandbox --js-flags=--jitless --disable-extensions
--renderer-process-limit=1 --disable-background-networking
--disable-gpu-shader-disk-cache --disable-renderer-backgrounding
--disable-backgrounding-occluded-windows --disable-component-update
--disable-sync about:blank`. A packet capture of the relay link and QMP
vCPU samples accompanied each run.

Each registered wait used its own pool worker, and GetQueuedCompletionStatus
polled with one-millisecond sleeps. A certificate verification result
reached the network thread 15 s after the verifier finished. Waits whose
callbacks run in the wait thread now share wait threads, and the port wait
blocks in the kernel. Verification then took 4.9 s. The server's GOAWAY
arrived 0.3 s before Chrome's HTTP/2 preface and the request failed with
net error -337. From 60 s onward, 60 to 93% of the samples on CPU 0 were
in polled virtio-blk requests. The host saw 197 fdatasync calls in 20 s,
from NetLog and log writes to the FAT32 profile, each updating both FAT
copies and FSInfo. Without `--log-net-log` and `--enable-logging` the
storage share fell to 3 to 10% and the title committed.

Four child processes then raised 0xe0000008 after thread creation failed
with STATUS_INSUFFICIENT_RESOURCES at 160 live threads. With 512 thread slots,
live threads peaked at 190. The page partly rendered before the browser
showed Out of Memory: a 16,515,072-byte anonymous section exceeded the
8 MiB limit with STATUS_INSUFFICIENT_RESOURCES. Anonymous sections now share the
96 MiB immutable-section bound.

The next run displayed "Hi there, welcome to Microsoft" after about
220 s. At about 280 s the renderer wrote 0x1337 to address zero and
exited with STATUS_ACCESS_VIOLATION. ChromeMain registers that stub as the
SIGABRT handler, and the faulting stack held UCRT frames. FLS then held
64 rows per process, and the renderer had just created more threads.
FLS rows are now allocated per thread or fiber, published in the TEB
FlsData field and reused after their owner exits.

With that change, the page finished loading by 383 s and no process
faulted during the 420-second run. The browser mapped 176 views, and
201 of 256 section objects were live. In a 700-second run, three
PageDown presses scrolled through the product cards. A fourth PageDown
and Home produced no change through 685 s, and no process faulted. The
browser peaked at 190 of 192 views. The per-process view limit is now 384.

QMP samples of both vCPUs during the scroll test showed CPU 0 with no
idle samples while the AP was mostly idle. CPU 0 services every system
call. The volume cache sweep took 14.9% of its samples, the network pump
19.2%, scheduler dispatch 7.8% and user mode 7.8%. The sweep ran on every
kernel entry and looked up each cached file. Dispatch read every thread
slot, and the slot count had grown from 160 to 512. The sweep now runs at
most once per millisecond, and the scheduler keeps a contiguous ready
mirror so dispatch reads only runnable contexts. CPU 0 was then idle for
32.6% of its samples, the sweep took 0.9%, dispatch 0.9% and user mode
14.8%. The welcome heading appeared at 181 s instead of 282 s. Each idle
RTL8139 poll made four port accesses, which are VM exits under nested KVM.
The link status is now read every 50 ms, and an idle poll no longer writes
the empty interrupt status. In the following run CPU 0 was idle for
79.5% of its samples and the heading appeared at 161 s.

In about six of ten later scroll tests, scrolling stopped and Chrome
reported that the page was unresponsive. A temporary key handler printed
each thread's wait, the pending pipe operations and their OVERLAPPED
records. The renderer compositor thread waited for a synchronous GPU
channel flush in `GpuChannelHost::VerifyFlush`, and other renderer threads
waited for browser replies. The renderer's pending write on its browser
pipe held STATUS_INSUFFICIENT_RESOURCES (0xC000009A) in
OVERLAPPED.Internal, with three more messages queued behind it in the Mojo
channel. DeadOS rejected byte-mode writes larger than the 64 KiB pipe
buffer. Mojo treats a failed write as a lost connection and discards later
writes while it waits for the read side to close. No renderer message
reached the browser after that. On Windows, such a write stays pending
until the reader drains it. Byte-mode writes now queue what fits and
complete once every byte has been queued. Later writes from the same end
wait behind them.

The provider probe now writes 192 KiB overlapped into a pipe created with
4096-byte buffers, then writes 3 more bytes. On Windows, both writes were
pending, the reader received the bytes in order, and the writes completed
with 196,608 and 3 bytes. DeadOS failed all three checks with the old limit
and matched all 1,316 outputs after the change.

After the change, two scroll tests on the final build, and one with the
temporary key handler still built in, pressed PageDown four times and then
Home. The page moved at every step, and the countdown in the page banner
kept updating through the last frame. A stress run then pressed PageDown
and PageUp 20 times and returned to the top. Its frames after the fifth
and tenth presses matched, as they had in the stress run before the pipe
change. Neither the test logs nor the screen showed a process fault, a
failed section or pipe allocation, or an unresponsive page.

A stress run pressed PageDown and PageUp 20 times at 4-second intervals.
The renderer and then the browser raised Chrome's out-of-memory exception
0xE0000008. A 24,903,680-byte section creation had failed with
STATUS_INSUFFICIENT_RESOURCES while 239 section objects were live, and the
count later reached the 256-object limit. The global shared-commitment
table had 5,292 of 49,152 page records free. Every earlier run had come
within 2,286 to 7,182 records of that limit. The limits are now 512 section
objects and 131,072 shared records. Repeated with these limits, the stress
run peaked at 260 live sections and about 206 MiB of shared commitments,
and no allocation failed.

### Scrolling during background process startup

With Chrome 159.0.8154.110 and the two-vCPU HTTPS configuration above,
starting PageDown and PageUp at 210 s caught a stall that a later start
missed. On the existing local build the scrollbar stopped moving at 275 s.
Chrome displayed "Page Unresponsive" at 295 s and the page moved again
at 321 s. Several short-lived child processes loaded and retired during
the pause. A separate wheel test on the default QEMU PS/2 mouse produced
no movement in either Chrome or a focused Notepad document.

After enabling four-byte wheel packets, two detents down and two up
moved the Chrome scrollbar from 1 to 15 to 30 and back. Notepad moved
three rows down and back on one detent each way. The keyboard stall
still reproduced. From 270 to 310 s, 20.6% of 1,357 CPU 0 samples were
in the ATA data write, 4.5% in backing release and 4.1% in backing
ownership checks. DOSFS wrote all 128 root sectors on every metadata
commit. Page teardown repeatedly scanned the shared frame table.

DOSFS now writes root sectors that changed in the current transaction
or differ between the two on-disk generations. A shared frame carries
its stable table index and page number. With those changes, ATA writes
accounted for 0.4% of 1,903 samples during the next burst of child
processes (190 to 245 s). Neither backing routine appeared. The page
still paused for several inputs. Separately, with two ready threads,
the desktop's 512 slots allowed a lower-priority owner to wait over
2,048 queue insertions. Aging now scales with the number ready to run.

To repeat the check, use the same Chrome arguments with
`--https-check --scroll-check --interact-delay 170 --seconds 460 --until-exit`,
two KVM vCPUs, 4096 MiB, a SCSI CD and a fresh FAT32 profile. The delay
starts at the first window show. The test samples the vertical scrollbar
before and after two wheel steps in each direction, four rounds of five
PageDown and five PageUp presses, and Home. Inputs are about five seconds
apart. The thumb check assumes the Chrome 159 layout at 1024 by 768.
Inspect the numbered captures if the layout or the live page changes.

With the wheel and scheduler changes alone, position 217 persisted
from 271.4 to 307.6 s, including all five PageUp presses in round two.
The check failed even though Home worked later. With the DOSFS and
frame changes as well, both boots showed 362, 290, 217, 145, 73 and 1
at the same reversal. Both completed all four rounds and ended at the
top without an observed unresponsive page dialog. During initial page
activity some inputs took more than one sample to show movement. The check requires
progress in each direction and does not measure individual key latency.
The original log and both combined runs each recorded three failed
child process launches (error 8) during startup.

## Windows reference

The reference is Windows AMD64 10.0.26100.8457, non-elevated. The provider
probe compares identical binaries. Generate the reference from PowerShell
or cmd. A Git Bash parent passes SEM_NOGPFAULTERRORBOX to the probe, which
changes the job error-mode result. An explicit empty DACL allowed the
initial mapping handle and denied subsequent mapping access, even to the
creator. A defaulted empty DACL did not produce that denial on the host.
The initial executable TLS callback observed an unowned loader lock.
Thread attach and detach callbacks observed their own thread ID. A separate
static DLL process-attach probe observed its own thread ID as well.

References include the Windows SDK 10.0.26100 headers, the pinned
[Wine layout notices](../../licenses/wine/NOTICE.md), Microsoft documentation on
[private assembly lookup](https://learn.microsoft.com/windows/win32/sbscs/assembly-searching-sequence),
[ProcessPrng](https://learn.microsoft.com/windows/win32/seccng/processprng),
[CreateFileMappingW](https://learn.microsoft.com/windows/win32/api/memoryapi/nf-memoryapi-createfilemappingw),
[TOKEN_STATISTICS](https://learn.microsoft.com/windows/win32/api/winnt/ns-winnt-token_statistics),
[SetThreadToken](https://learn.microsoft.com/windows/win32/api/processthreadsapi/nf-processthreadsapi-setthreadtoken),
[OpenThreadToken](https://learn.microsoft.com/windows/win32/api/processthreadsapi/nf-processthreadsapi-openthreadtoken),
[CreateProcessAsUserW](https://learn.microsoft.com/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessasuserw),
[station connection](https://learn.microsoft.com/windows/win32/winstation/process-connection-to-a-window-station),
[window station rights](https://learn.microsoft.com/windows/win32/winstation/window-station-security-and-access-rights),
[desktop rights](https://learn.microsoft.com/windows/win32/winstation/desktop-security-and-access-rights),
[active process limits](https://learn.microsoft.com/windows/win32/api/winnt/ns-winnt-jobobject_basic_limit_information),
[extended job limits](https://learn.microsoft.com/windows/win32/api/winnt/ns-winnt-jobobject_extended_limit_information),
[UI restrictions](https://learn.microsoft.com/windows/win32/api/winnt/ns-winnt-jobobject_basic_ui_restrictions),
[GetProcessMitigationPolicy](https://learn.microsoft.com/windows/win32/api/processthreadsapi/nf-processthreadsapi-getprocessmitigationpolicy),
[SetSecurityInfo](https://learn.microsoft.com/windows/win32/api/aclapi/nf-aclapi-setsecurityinfo),
[GetSecurityInfo](https://learn.microsoft.com/windows/win32/api/aclapi/nf-aclapi-getsecurityinfo),
[CreateWindowExW](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-createwindowexw),
[MapVirtualKeyW](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-mapvirtualkeyw),
[GetQueueStatus](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getqueuestatus),
[mandatory integrity control](https://learn.microsoft.com/windows/win32/secauthz/mandatory-integrity-control),
[DuplicateTokenEx](https://learn.microsoft.com/windows/win32/api/securitybaseapi/nf-securitybaseapi-duplicatetokenex),
[AddMandatoryAce](https://learn.microsoft.com/windows/win32/api/securitybaseapi/nf-securitybaseapi-addmandatoryace),
[SetEntriesInAclW](https://learn.microsoft.com/windows/win32/api/aclapi/nf-aclapi-setentriesinaclw),
[GetTokenInformation](https://learn.microsoft.com/windows/win32/api/securitybaseapi/nf-securitybaseapi-gettokeninformation),
[SetTokenInformation](https://learn.microsoft.com/windows/win32/api/securitybaseapi/nf-securitybaseapi-settokeninformation),
[CheckTokenMembership](https://learn.microsoft.com/windows/win32/api/securitybaseapi/nf-securitybaseapi-checktokenmembership),
[SHGetKnownFolderPath](https://learn.microsoft.com/windows/win32/api/shlobj_core/nf-shlobj_core-shgetknownfolderpath),
[WinHttpGetIEProxyConfigForCurrentUser](https://learn.microsoft.com/windows/win32/api/winhttp/nf-winhttp-winhttpgetieproxyconfigforcurrentuser),
[CallNtPowerInformation](https://learn.microsoft.com/windows/win32/api/powerbase/nf-powerbase-callntpowerinformation),
[ACPI 6.5 FADT](https://uefi.org/specs/ACPI/6.5/05_ACPI_Software_Programming_Model.html),
[LookupAccountNameW](https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-lookupaccountnamew),
[Tbsi_GetDeviceInfo](https://learn.microsoft.com/windows/win32/api/tbs/nf-tbs-tbsi_getdeviceinfo),
[EnumDisplayMonitors](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-enumdisplaymonitors),
[GetPointerDevices](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getpointerdevices),
[GetRawInputDeviceList](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getrawinputdevicelist),
[RtlLookupFunctionEntry](https://learn.microsoft.com/windows/win32/api/winnt/nf-winnt-rtllookupfunctionentry),
[WTSRegisterSessionNotification](https://learn.microsoft.com/windows/win32/api/wtsapi32/nf-wtsapi32-wtsregistersessionnotification),
[NotifyAddrChange](https://learn.microsoft.com/windows/win32/api/iphlpapi/nf-iphlpapi-notifyaddrchange),
[InitCommonControlsEx](https://learn.microsoft.com/windows/win32/api/commctrl/nf-commctrl-initcommoncontrolsex),
[QISearch](https://learn.microsoft.com/windows/win32/api/shlwapi/nf-shlwapi-qisearch),
[WindowsCreateStringReference](https://learn.microsoft.com/windows/win32/api/winstring/nf-winstring-windowscreatestringreference),
[RoInitialize](https://learn.microsoft.com/windows/win32/api/roapi/nf-roapi-roinitialize),
[SetProcessDpiAwarenessContext](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setprocessdpiawarenesscontext),
[LoadRegTypeLib](https://learn.microsoft.com/windows/win32/api/oleauto/nf-oleauto-loadregtypelib),
[IsOS](https://learn.microsoft.com/windows/win32/api/shlwapi/nf-shlwapi-isos),
[RegisterGPNotification](https://learn.microsoft.com/windows/win32/api/userenv/nf-userenv-registergpnotification),
[GetProfileType](https://learn.microsoft.com/windows/win32/api/userenv/nf-userenv-getprofiletype),
[RegisterTraceGuidsW](https://learn.microsoft.com/windows/win32/api/evntrace/nf-evntrace-registertraceguidsw),
[PEB loader data](https://learn.microsoft.com/windows/win32/api/winternl/ns-winternl-peb_ldr_data)
and the [public symbol service](https://www.chromium.org/developers/how-tos/debugging-on-windows/).
