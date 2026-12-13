# AMD64 browser launch investigation

The [static import inventory](chrome-providers.md) covers normal imports.
This investigation uses installed Chrome 159.0.8154.58, an offline QEMU
guest, a disposable DOSFS disk and an empty guest profile. No browser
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
legible. The desktop still draws a second title bar. The offline guest
shows a sad tab icon and the content area stays white. Normal GPU startup,
usable page rendering, persistent profiles and browsing remain unverified.

Use --page-check in place of --tab-check to stage the local
[rendering fixture](../../scripts/fixtures/chrome.html). The harness
replaces a trailing about:blank with the file path, dismisses the
startup dialog and checks the raw RGB capture for the page background
and teal accents. Only then does it send Space to the focused control.
A missing page or missing background change fails the check. Inspect
page and activated for the heading, JavaScript status, button and title
change. The color check alone cannot establish text correctness.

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

The reference is Windows AMD64 10.0.26100.8457, non-elevated. The provider
probe compares identical binaries. An explicit empty DACL allowed the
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
