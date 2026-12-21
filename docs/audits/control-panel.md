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
