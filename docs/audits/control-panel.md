# Control Panel guest checks

The x86-64 live ISO booted under QEMU TCG with BIOS, two virtual CPUs,
512 MiB of RAM, standard VGA at 1024 by 768, an xHCI keyboard and mouse
and a disposable DeadOSFS disk. The checks used guest input and screen
captures.

- Opened Start > Settings > Control Panel. Explorer showed Control Panel
  under My Computer and three large icons. Expanded the system drive
  without leaving Control Panel. Reopened the folder from the tree,
  the Go menu, the F4 locations list and the address bar.
- Selected System with a click and opened System Properties with Enter.
  Double-clicked Display and Device Manager and checked the Background
  page and hardware tree. Dismissed the windows and returned to Explorer.
- Right-clicking System offered only Open. Delete, F2, Ctrl+C, Ctrl+V,
  Ctrl+Shift+N and Alt+Enter left the three items and selection intact.
- Sorted Details by Description and checked that the selected tool stayed
  selected. Visited the system drive and returned via the tree and history.
  The two Control Panel columns and sort order returned. My Computer
  retained its five sort choices. Backspace returned to My Computer.
- Found System with Ctrl+F. Hid the folder tree and checked the description
  in the information pane. Opened an independent Control Panel window with
  Ctrl+N, opened Display there and closed it with Escape.
- Ran `control` and `control missing.cpl`. The first opened the folder and
  returned zero. The second displayed a usage error and returned one.
  The guest reported retired mappings on both exits.

The desktop handles launcher requests and Display requests from other
Explorer processes on its one-second timer. In these two paths the new
window could initially show an inactive caption. The first arrow key
selected an icon in Control Panel and Escape dismissed Display Properties.
Opening from Start showed an active caption immediately.

The `--sort` and `--explorer-scroll` scenarios in
[`verify_usb_write.py`](../../scripts/verify_usb_write.py) also passed
on this ISO with separate disposable FAT images.

## Desktop appearance

The appearance checks used the same x86-64 QEMU configuration, with an
Intel HDA output device and a separate, disposable writable disk.

- Opened Display Properties from the desktop context menu. Used the
  keyboard to preview Windows 11 and Apply to switch the taskbar and
  open window frames. Selected Classic from the list with the mouse
  and canceled. The applied Windows 11 appearance remained active.
- Opened My Computer from the pinned folder and minimized and restored
  it from the taskbar. Opened Start and used Settings to return to
  Display Properties. With My Computer maximized, switching to Classic
  moved its lower edge to row 740. Switching back with OK returned
  the edge to row 720. Both positions met the top of the taskbar.
- Dragged a window by its title, moved off Close before releasing to
  cancel the press, and toggled Show Desktop with two windows open.
  Both windows returned. Opened Notepad from Run and checked its frame.
- Selected the Horizon background and rebooted with the same disk.
  The desktop and the Appearance preview retained both selections.
  Win+R now left a 10-pixel gap above the 48-pixel taskbar. Before
  the work area fix, the taskbar covered the bottom of Run.
- On the rebuilt ISO, opened Start over the centered button and checked
  the volume and disconnected network panels against the taskbar edge.
  Maximized and restored My Computer without a lingering button highlight.
  Switched both ways with Control Panel and Display Properties open.
  The frames changed in place and the Close button turned red on hover.
- Compared Control Panel and Display Properties at the same positions
  before and after the palette change. Previously, Windows 11 kept
  #D4D0C8 inside both windows. The rebuilt guest showed #F3F3F3 panels,
  #F8F8F8 menus, toolbar and selected tab, #E8E8E8 inactive tabs and
  white list content. Switching to Classic reproduced both original
  Classic window captures pixel for pixel. Switching back restored the
  light palette without reopening the windows. Checked keyboard selection
  in the File menu and opened Run with Win+R.
- Loaded a saved Windows 11 setting as Windows 11 Light. Selected
  Windows 11 Dark and checked that only the preview changed until Apply.
  With Control Panel and Display Properties still open, sampled #202020
  on the panel and active title, #2B2B2B on the toolbar, menu and selected
  tab, and #191919 in the file list. Switched to Classic and back to Dark
  with OK. Checked the File menu selection with the keyboard, maximized
  and restored Control Panel, opened the network panel and Start, and
  checked text and icon contrast on a failed Run command.
- Rebooted with the same disk. Dark and the Horizon wallpaper returned.
  Previewed Light with the keyboard and clicked Cancel. The taskbar and
  a newly opened My Computer window both kept the dark palette.
- Booted a disk with the earlier Dark preference. Start and Explorer
  were centered. Chose Left in Appearance. The preview moved before
  Apply and the live taskbar followed on Apply. Classic showed a disabled
  Left selector. Switching to Light kept Left and the same chevron.
  Canceled a preview of Center.
- Clicked the old centered Start position with no effect. Clicking the
  bottom-left corner and pressing Ctrl+Esc each opened Start against the
  left edge. Clicked the adjacent Explorer button twice to minimize and
  restore Control Panel. After reboot, Light and Left were still selected.
  Used Tab and Up to choose Center and clicked OK. The button and the
  pinned shortcut returned to the center.
- Checked the Start chevron against the branding mask blended over the
  actual taskbar background. The old white tile caused 225 of 280 pixels
  to differ on Dark. After removal, all 280 matched at rest, on hover
  and while pressed in centered Light and left-aligned Dark. All 70
  preview pixels matched in both styles. Clicking Start opened the menu
  in both positions.

Kernel tests exercise the shell ownership check, failed resize and queue
reservations, parent and child repaint requests, system brush colors,
preservation of explicit backgrounds, live caption targets, maximized
window placement and the pixels exposed at rounded corners in direct
and composited output. Switching from Light to Dark kept the maximized
window size, repainted its caption and sent no extra WM_SIZE.
