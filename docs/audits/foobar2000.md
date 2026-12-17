# foobar2000 2.24.1 on I386

The unmodified installed 32-bit player opened a WAV in its standard UI and
rendered both channels through WASAPI and Intel HD Audio in QEMU. This
covers a portable subset of the installation. The central playlist did
not paint its rows. Startup and playback were slower than real time.

## Reproduction

Stage a private fixture at the guest drive root. Keep the executable,
its local libraries, the bundled runtime and four components in
`components` (foo_ui_std, foo_input_std, foo_dsp_std and foo_dsp_eq).
Leave out PP-UWP-Interop.dll. Copy runtime\ucrtbase.dll beside the
executable and create an empty portable_mode_enabled file. Do not copy
the user's profile. Keep the application and generated images out of Git.

Use a six-second, 48 kHz signed 16-bit stereo PCM tone.wav with 440 Hz
on the left and 660 Hz on the right. Build both runtime architectures,
check the PE contracts and use scripts/image.py with this fixture and a
new ISO output. Boot with a private 30-record DOSFS disk. The guest used
QEMU/KVM, two CPUs, 4 GiB RAM, standard VGA, USB keyboard and mouse,
Intel HDA with hda-output, and no network. Run
`C:\foobar2000.exe C:\tone.wav` from the desktop. For measurements use a
fresh QEMU WAV output file at 48 kHz per boot. For a profile from an
interrupted session, select the normal start option in the recovery dialog.

## Playback and shell controls

With regular providers the player reported the Speakers (DeadOS HD Audio)
endpoint, 48 kHz 16-bit stereo output and 6.0000000 seconds played.
The captured channels had median positive-going zero-crossing rates of
440 and 660 Hz in non-silent 100 ms windows. Peak samples were 5847 on
both channels at full volume and 2923 after dragging the speaker slider
to 50%. The muted run produced only zeros. Clicking the Play toolbar button
reopened the track, brought total time played to 12 seconds and produced
a second set of stereo tones. The captures include variable stalls.
Host speaker quality, gapless playback and real-time scheduling remain
unverified.

Left-clicking the taskbar speaker opened the slider, dragging changed
the readout from 100% to 50%, clicking Mute crossed out both speaker icons,
Space restored the level and Escape returned to the desktop. The right-click
menu displayed the mute state and volume presets. Clicking the track
set 24%, pressing Up changed it to 25% in the menu and selecting the 50%
preset restored the thumb to the middle.

An interactive cold boot using the WSLg PulseAudio backend opened a
192 kbps MP3 transcode of the same WAV. The status bar showed MP3,
48 kHz and stereo. The player reported six seconds played. The guest log
showed about 90 seconds from process startup to opening the file and
another 40 seconds to completion. The MP3 run did not capture host audio.

## Observations

The initial guest reported error 127 on COMCTL32 ordinal 410. The
10.0.26100.0 SDK import libraries for I386 and AMD64 specify ordinals
17 and 410 through 413 for InitCommonControls and the subclass APIs,
and SHLWAPI ordinal 12 for SHCreateMemStream. After the common control
changes the loader stopped at SHAutoComplete. After adding shell,
classic theme, language and list exports, it reached USER32 FrameRect
and again returned 127. With FrameRect exported, the same executable
advanced to USER32 ScrollWindowEx, where the loader returned 127.
The unavailable visual styles and autocomplete services return failure.
Export resolution alone does not establish that an API implements all
requested behavior.

The earlier static check followed the DeadOS API-set mapping and PE
forwarders. It found 78 unresolved imports out of 678 on the executable
and 18 out of 200 on shared.dll. LPtoDP appears in both, leaving 95
distinct unresolved library and symbol pairs. The largest groups were
GDI+ (32), USER32 (21) and GDI32 (12). The executable's 26 delay imports
had matching exports. Components loaded on demand were outside the check.

## Focused comparison

The same I386 `user/tests/modules/classic_imports.rs` executable exited
with status zero on Windows 10.0.26100.8457 x64 under WOW64 with a
non-elevated token and in the DeadOS guest. The checks cover the legacy
initialization ordinal, two-image strip append indices, source disposal,
list destruction, digit sorting with leading zeroes, DOS date conversion,
Latin composition and decomposition, number formatting and LIFO
push, pop, flush and empty results. The test does not measure concurrent
list operations, full Unicode normalization or image-list rendering.

The I386 and AMD64 builds of `user/tests/modules/frame_rect.rs` each
exited with status zero on the same non-elevated Windows host and in
separate DeadOS guests. Both checked a 9 by 8 memory bitmap pixel by
pixel, including clipping, single-pixel and inverted bounds, a hollow
brush, preserved brush selection, invalid DC rejection and cleanup.
The zero-width and zero-height expectations reflect observations on
Windows build 26100.8457. The test does not cover physical printers
or transformed coordinates.


## Startup and controls

The diagnostic I386 guest used a private copy of the installation and
four components (foo_ui_std, foo_input_std, foo_dsp_std and foo_dsp_eq).
The full set exceeded the 48-module budget when loading decoder
dependencies. Diagnostic providers logged calls to missing services and
returned failures. These runs verified progress past individual calls
only. They do not establish that a normal runtime resolves the imports.

The following probes ran unchanged on non-elevated Windows
10.0.26100.8457 x64 (WOW64 for I386) and DeadOS.

* Both builds of `user/tests/modules/startup_tls.rs` with its corresponding
  dependency DLL returned zero on Windows and DeadOS. The original guest
  returned 1 for I386. The executable received slot zero and the DLL
  received a distinct slot. The test checks template values and callback
  effects. Slot order is an observation on this Windows build. The DLL
  imports GetCurrentThreadId. An importless DLL was outside the comparison.
* The I386 `find_extended.rs` probe returned zero on Windows, 2 on DeadOS
  before the fix and zero afterward. It exercises extended drive paths,
  wildcard enumeration, closing the search and a missing file.
* The I386 `toolbar.rs` probe returned zero on both systems. It creates a
  zero-sized bordered rebar, resizes it, adds and queries a button,
  sends button-down and button-up messages while disabled and enabled,
  checks the resulting command and verifies destruction of the children.
  The kernel regression also resizes the window back through zero width
  and zero height before restoring its client area. Adding the toolbar
  class atom comparison produced status 16 on DeadOS before the class
  query fix and zero afterward. Windows returned zero throughout.
  The final probe also loaded a small icon containing partial alpha,
  copied it into an image list, released the icon and confirmed the
  list survived toolbar destruction. This checks ownership, not pixel
  equality. The guest reduces alpha to a binary mask.
* The I386 `gdiplus.rs` probe returned zero on each system. After two
  startup calls it shut down one token, cleared a memory bitmap, drew
  a solid line with high-quality smoothing and released both GDI+ objects.
  It checked a line pixel, a background pixel and the selected bitmap
  before restoring and releasing the caller's GDI resources.
* The I386 `endpoint_properties.rs` probe returned zero on each system.
  It queried the default output device, activated a client, checked both
  channels of IAudioStreamVolume, rejected invalid indices, counts and
  gains, and read the friendly name, format and an absent key from the
  property store after releasing the device. It cleared returned variants
  and released the store.

Both runtime architectures passed the PE contract
check. Static resolution against the generated I386 DLLs found no missing
imports in the EXE, the eight component DLLs or the ten additional local
dependencies visited by that check. An earlier guest exited
on the third toolbar band because GDI+ startup returned NotImplemented.
After adding GDI+ sessions and drawing, the installed player completed
library initialization, registered the FFmpeg decoder and displayed its
main menu. With a normal installation it exited following a failed
ShellExecuteExW during first-run setup. A private portable installation
at the guest drive root lets the player create its profile on writable
DOSFS storage without changing file associations on the host.
