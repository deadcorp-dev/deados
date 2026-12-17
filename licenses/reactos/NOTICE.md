# ReactOS-derived registry access

The read-only registry adapter is based on the public access model in
[FreeLoader registry.c](https://github.com/reactos/reactos/blob/9425bc517909906e8299c99653e2558c618a48bd/boot/freeldr/freeldr/ntldr/registry.c),
commit `9425bc517909906e8299c99653e2558c618a48bd`.

Copyright (C) 2014 Timo Kreuzer; Copyright (C) 2022 George Bisoc.
Upstream grants GPL-2.0-or-later. These Rust adaptations elect GPL-3.0-or-later;
see the root `LICENSE`. Rust adaptation Copyright (c) 2026 Patrik Nilsson.

Files: `kernel/src/registry/hive.rs`, `hive/reader.rs` and `hive/data.rs`.

Adaptation scope: retain a hive/key identity, follow subkey/value-list cells,
decode compressed names, enumerate value metadata and copy caller-requested
data. The Rust implementation provides checked borrowed slices, a read-only
container validator, bounded traversal and segmented-data iteration instead
of ReactOS's CMLIB/heap/native pointer owners. No CMLIB implementation is copied.
Log recovery, writing, volatile storage and cross-hive mounts are not imported.

Field geometry and the big-data format are separately implemented from the
public [REGF specification](https://github.com/msuhanov/regf/blob/88e878de51bae393143b0ac8daae6c2dfc256bf7/Windows%20registry%20file%20format%20specification.md).

# Classic desktop defaults

The Programs folder layout and volume popup reference the ReactOS
`media/inf/shortcuts.inf` and `base/applications/sndvol32/lang/en-US.rc`
resources at revision `9425bc517909906e8299c99653e2558c618a48bd`.
Additional behavior references at that revision include
`dll/win32/shell32/shellmenu/CMenuToolbars.cpp` (Copyright 2014 David
Quintana), `base/shell/explorer/taskswnd.cpp` (Copyright 2006-2007 Thomas
Weidenmueller and 2026 Vitaly Orekhov, both files LGPL-2.1-or-later),
and `win32ss/user/ntuser/nonclient.c`. DeadOS uses independent Rust
implementations and its own program and folder artwork.

Source revision: `9425bc517909906e8299c99653e2558c618a48bd`. The default color table
(`crates/abi/src/lib.rs`) follows `win32ss/gdi/ntgdi/stockobj.c`, credited to
Colin Finck and Katayama Hirofumi MZ, GPL (see upstream COPYING). The classic
caption/menu font and dimensions follow `boot/bootdata/hivedef.inf`; the
Task Manager layout and menu labels reference
`base/applications/taskmgr/lang/en-US.rc`; the default report-column widths
reference `base/applications/taskmgr/column.c`. DeadOS uses its own menu,
report-list, accounting and graph implementations and branding; the reused
default settings, labels and layout are under GPL-3.0-or-later.
The processor-affinity dialog design also references
`base/applications/taskmgr/affinity.c` (LGPL-2.1-or-later; Copyright
1999-2001 Brian Palmer and Copyright 2005 Klemens Friedl). The selection
and processor-mask handling are implemented in Rust; see the included
LGPL-2.1 text in `../wine/COPYING.LIB`.

The two-line DeadOS version in `user/explorer/src/desktop.rs` uses the
font roles, contrast rule and work-area inset of ReactOS
[`IntPaintDesktop`](https://github.com/reactos/reactos/blob/9425bc517909906e8299c99653e2558c618a48bd/win32ss/user/ntuser/desktop.c#L2072-L2174)
as visual references. Explorer implements its own layout and build text.

The classic status bar part widths follow `base/applications/taskmgr/taskmgr.h`,
and pane borders and spacing follow `dll/win32/comctl32/status.c` (Wine/ReactOS,
LGPL-2.1-or-later). DeadOS uses its own Rust status bar control.
The size grip's Marlett bitmaps are covered by `Marlett.txt`.

The monochrome edge/corner sizing cursors are trimmed from
`win32ss/user/user32/resources/ocr_sizewe.cur`, `ocr_sizens.cur`,
`ocr_sizenwse.cur` and `ocr_sizenesw.cur` at the same revision (ReactOS
GPL-2.0-or-later; see upstream COPYING). Their hotspots are preserved; the
Rust cursor surface owner is DeadOS's implementation.

For the My Computer view, the visual references were ReactOS
`9425bc517909906e8299c99653e2558c618a48bd` (the toolbar in
`dll/win32/browseui/lang/en-US.rc` and `dll/win32/shell32/res/icons`).
The other visual reference is recorded in DESIGN-REFERENCES.txt.
DeadOS draws its own toolbar, drive and file artwork and reuses its
desktop computer icon.

The classic Start menu labels/layout reference
`base/shell/explorer/lang/en-US.rc` (LGPL-2.1-or-later; English resource
translator Thomas Weidenmueller, 2006-2007), and Run's dialog geometry
references `dll/win32/shell32/lang/en-US.rc` (IDD_RUN). The Start banner and
small shell icons are original DeadOS artwork. Both Rust implementations use
the public USER menu/dialog callbacks and preserve the reuse notices above.

The notification-area frame, measured clock padding and classic 18-pixel
Show Desktop button geometry reference `base/shell/explorer/trayntfy.cpp`,
`trayclock.cpp` and `traydeskbtn.cpp` (LGPL-2.1-or-later; Thomas Weidenmueller,
Ged Murphy, Katayama Hirofumi MZ and Ethan Rodensky). DeadOS retains its own
clock, icon artwork, paint and hit-testing implementation.

The Device Manager window (550x500), tree styles, menu grouping and two-part
status bar reference `dll/win32/devmgr/devmgmt/MainWindow.cpp`,
`DeviceView.cpp` and `dll/win32/devmgr/lang/en-US.rc` at the same revision
(Ged Murphy and ReactOS contributors; see upstream COPYING). The Rust
application, tree control, property dialog, artwork and read-only PnP
provider are implemented separately. Console glyphs derive from the
separately licensed UniVGA font distributed in ReactOS; see
`fonts/reactos-vga/README.txt` and `LICENSE.txt`.

The classic Desktop context menu and Display Properties tab arrangement,
labels and monitor preview reference ReactOS `base/shell/explorer` and
`dll/cpl/desk/{desk.rc,lang/en-US.rc,background.c,settings.c}` at the same
revision. The Rust shell preference, wallpaper sampling and drawing code
are DeadOS implementations; its backgrounds and preview artwork are original.
No ReactOS display driver or Control Panel code is copied.

# RTL8139 networking

Reference revision: `9425bc517909906e8299c99653e2558c618a48bd`,
`drivers/network/dd/rtl8139/{hardware.c,interrupt.c,rtlhw.h,nic.h,ndis.c}`.
ReactOS Realtek 8139 driver Copyright (C) 2013 Cameron Gutman,
GPL-2.0-or-later (GPL-3.0-or-later elected for the compatible Rust work).
The legacy register layout, 32 KiB receive ring and padding, descriptor
ownership and initialization sequencing were referenced against the
[Realtek hardware datasheet](https://people.freebsd.org/~wpaul/RealTek/spec-8139cp%28160%29.pdf).
DeadOS's `kernel/src/drivers/rtl8139.rs` uses its own boot-CPU polling,
static DMA ownership, bounds checks and teardown rather than the NDIS APIs.

ReactOS's layered `drivers/network/dd`, `ndis` and `tcpip` structure
informed separation of the device owner from the protocol state.
The small Rust wire-format and DHCP state implementation is written from
RFC 826, 768, 791, 792, 2131, 2132 and 5227; no ReactOS TCP/IP or NDIS
implementation was copied or linked.

The initial Rust Notepad and Calculator accessories reference
`base/applications/notepad/{main.c,dialog.c,text.c,lang/en-US.rc}` and
`base/applications/calc/{winmain.c,rpn_ieee.c,lang/en-US.rc}` in the
ReactOS revision above. The Notepad C files identify LGPL-2.1-or-later
and credit Marcel Baur (1997-1999), Mike McCormack (2000), Sylvain
Petreolle and Andriy Palamarchuk (2002), and Katayama Hirofumi MZ
(2019-2026). Calculator's `winmain.c` and `rpn_ieee.c` credit Carlo Bramini
(2007-2017) and specify the GNU Lesser General Public License, version 2
or later. The English menu resources are referenced at the same revision;
these resource files do not contain separate license headers. See the
included LGPL-2.1 text in `../wine/COPYING.LIB`.
Their public application conventions and command grouping inform DeadOS's
own Rust document, arithmetic, UI and storage logic; no ReactOS application
artwork or C implementation is copied or linked.
