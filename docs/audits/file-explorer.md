# File Explorer verification

## Tree view

The `tree` argument to `desktop-services.exe` runs the focused tree view
probe in [desktop_services.rs](../../user/tests/desktop_services.rs).
The same AMD64 executable ran as a non-elevated user on Windows build
26300.10251 and from Run on the DeadOS live desktop in QEMU. The Windows
result is specific to this build. The probe needs no administrative access.

| Check | Windows | DeadOS before | DeadOS after |
| --- | --- | --- | --- |
| Insert, expand, select, read and remove an ordinary branch | Pass | Pass | Pass |
| Insert a parent with a child hint | Pass | Failed at 32 | Pass |
| Read back the hint before inserting children | Pass | Unreached | Pass |
| Veto the first expansion without a completion notification | Pass | Unreached | Pass |
| Retry and insert a child during the notification | Pass | Unreached | Pass |
| Collapse and expand by message without duplicate population | Pass | Unreached | Pass |
| Set and clear the child hint on a leaf, then reject expansion | Pass | Unreached | Pass |

The successful runs returned zero. The guest reported that it retired
the probe's mappings on both failure and success. The interface references
were the Windows SDK 10.0.22000.0 CommCtrl.h declarations and Microsoft's
[TVITEMW](https://learn.microsoft.com/en-us/windows/win32/api/commctrl/ns-commctrl-tvitemw),
[TVM_EXPAND](https://learn.microsoft.com/en-us/windows/win32/controls/tvm-expand)
and [TVN_ITEMEXPANDING](https://learn.microsoft.com/en-us/windows/win32/controls/tvn-itemexpanding)
documentation.

## Browser interaction

The AMD64 guest used BIOS boot, QEMU TCG, standard VGA at 1024 by 768,
an xHCI keyboard and mouse and a disposable DeadOSFS disk. The original
desktop ignored Win+E and My Computer showed the information pane.

- Opened File Explorer by Win+E and by the Programs menu. Expanded the
  system drive without leaving My Computer, selected it with the mouse
  and navigated to Users by keyboard. Double-clicked Default in the file
  view and checked the corresponding tree selection.
- Entered the System32 path, found Notepad in Large Icons, switched to
  Details and found kernel32.dll. An invalid address showed an error.
- Opened My Documents from Start, created a folder, entered it from the
  tree, resized and hid the pane and restored it. Checked Back and Forward
  against the address and selection.
- Opened another window with Ctrl+N and launched `explorer.exe C:\Windows`
  from Run. Closing the independent browsers returned zero with mappings
  retired and left the desktop usable.
- Reopened My Documents from the desktop after a reboot and found the
  previously created directory. Checked the offset of the Ctrl+N window,
  the F4 locations and recent paths menu, and dismissal of the toolbar
  hint on moving into the tree.
- Connected a read-only FAT16 USB disk. The drive appeared in both panes.
  Opened README.TXT in Notepad, copied it to My Documents, renamed it
  with F2, moved it to the Recycle Bin and restored it from the toolbar.
  Unplugging the disk while viewing its root returned the browser to My
  Computer and removed the drive from both panes. The restored text
  opened in Notepad, and the USB disk's SHA-256 digest was unchanged.

## Repeatable checks

The locked offline workspace library tests for x86_64-pc-windows-msvc
passed with 823 tests run and 15 ignored. The ISO built with
`scripts/build.py --iso`.

The desktop tests used the standard ISO and private QEMU disks. For
writable FAT32 tests the guest booted with experimental writes enabled.
On this host the WSL test harness used a path adapter for the Windows
QEMU executable and a streaming SHA-256 helper for Python 3.9.

- `exercise_storage_hotplug` in [verify_xhci.py](../../scripts/verify_xhci.py)
  passed with two different FAT16 disks reusing D:. Notepad displayed
  different content and both disks kept their original hashes.
- The [USB write tests](../../scripts/verify_usb_write.py) passed
  `--explorer`, `--drag`, `--sort`, `--properties` and `--recycle`.
  These covered file operations, drag cancellation and collisions,
  sorting, hidden items, Properties, safe eject and recovery after a
  drive letter change. The tests checked the FAT32 disks offline.
- `--explorer-scroll` passed on a read-only FAT32 disk. It opens Win+E,
  checks history and compares the same folder reached from the file
  view and from the tree after a refresh. It also compares the selection
  after finding F000.TXT from the end of a 48-file listing with the
  selection made by Home, then checks that write commands have no effect.
- `--explorer-batch` passed selection, nested folder copy, collision
  handling and moves. At the 2,048-entry catalog limit the first of two
  copies was retained and the second was absent. The source files kept
  their original contents.
- `--attributes` passed Apply, Cancel and OK across a remount. The test
  checked visibility after hiding a file, FAT attribute bits, free space
  and the contents of the original and copied file.
