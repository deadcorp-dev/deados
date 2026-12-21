# Total Commander provider audit

## Import resolution

The local AMD64 Total Commander 11.50 executable imports 761 entries
from ten DLLs and has no delay imports. The audit followed each built
provider forwarder to an exported address in the DeadOS runtime.

| Library | Static imports | Initially missing | Remaining |
| --- | ---: | ---: | ---: |
| ADVAPI32 | 56 | 18 | 0 |
| COMCTL32 | 20 | 12 | 0 |
| COMDLG32 | 9 | 4 | 0 |
| GDI32 | 122 | 42 | 0 |
| IMM32 | 4 | 1 | 0 |
| KERNEL32 | 210 | 18 | 0 |
| OLE32 | 20 | 7 | 0 |
| OLEAUT32 | 17 | 5 | 0 |
| SHELL32 | 23 | 13 | 0 |
| USER32 | 280 | 50 | 0 |
| Total | 761 | 170 | 0 |

## Provider checks

The same [legacy API probe](../../user/tests/modules/legacy_apis.rs)
executables ran on Windows 11 build 26100 x86_64 without elevation and
on DeadOS under QEMU/KVM. I386 and AMD64 both completed all 33 checks
and exited with zero on each system.

| Probe checks | Observed on both systems |
| --- | --- |
| 1–3 | Code page 1252 maps to ANSI, an unknown page fails, and an odd second rounds up in DOS time. |
| 4–8 | Clipboard format lookup preserves case. Property enumeration stops on the callback and removal returns the stored handle. |
| 9–18 | Polygon interior color, region membership, prior fill modes, character spacing, tab width, selection restoration and GDI cleanup pass. |
| 19–26 | SAFEARRAY negative lower bound, bad index, locked resize failure, growth, preserved value, zero initialization and destruction pass. |
| 27–33 | The small shell image list reports square icons and a valid folder index. Its icon can be retrieved and destroyed. |

## Desktop interaction before the painting fixes

The local trial ran under QEMU/KVM with two virtual CPUs, 4 GiB RAM,
standard VGA, a USB keyboard and mouse, and an isolated writable disk.
The numbered buttons rendered without their instructions. Some selections
closed the application. In the successful run a mouse click dismissed the
dialog, Tab switched panes, and the arrow keys and Enter opened
`C:\Windows\System32` in the right pane while the left retained `C:\TC`.
Page Down changed the visible entries. Alt+F4 returned to the desktop with
process status zero and mappings retired. File changes were not tested.

## Painting and child window order

The AMD64 11.50 trial was launched from `C:\TC\TOTALCMD64.EXE` on a fresh
1024×768 QEMU/KVM desktop with two CPUs, 4 GiB, standard VGA, xHCI input
and an isolated disk. The initial comparison showed a blank trial prompt,
missing icons and headings, and only the left directory. The right list
had received its entries and painted its bitmap. Showing an overlapping
child raised it over the list until Tab focused the list.

The [classic painting probe](../../user/tests/modules/provider_classic.rs)
uses overlapping buttons to check hit testing after an explicit raise,
ShowWindow and SetFocus. Windows 11 build 26100 x64 without elevation
kept the front child on top. Before the fix DeadOS failed both the show
and focus checks. The same Windows build also used the selected brush
when FillRect received a null brush. This cleared earlier text when the
application changed its column widths.

The same focused executable returned matching results for all 28 checks
on that Windows host and in DeadOS. They covered sibling order, button
states, nested DC saves, invalid restores, coordinate conversion, text
layout, packed 24-bit rows, reversible focus drawing, clipping, indexed
icon pixels and object cleanup. The separate full provider reference run
on Windows failed `keyboard.override` and `keyboard.down`.

The updated guest displayed the trial instructions, both directory
lists, folder icons, toolbar buttons and column labels together before
any input. Clicking the requested number opened Configuration. Toggling
Show drive buttons enabled its dependent controls. Escape discarded
the change and Enter accepted the default icon library. The maximize
button resized both panes. Tab, Home and Enter opened `C:\TC` on the
right while the left pane retained `C:\`. Page Down scrolled the list.
Alt+F4 returned to the desktop with status zero and mappings retired.
The run did not exercise file modifications.

## Scope

The import count measures loader resolution. The system still lacks a
service manager, printer backend, several common dialog templates, COM
apartment marshaling and compound storage. The corresponding calls report
failure. The shared shell list provides small file, folder and application
images. Other sizes and custom overlays remain unsupported.

The application also probes optional APIs dynamically. One launch logged
100 distinct unsuccessful procedure names including AlphaBlend, GetWindowInfo
and SHGetStockIconInfo. Six user exceptions at the same instruction still
occurred before the trial dialog. The application continued. The drive
selectors appeared empty and several dates displayed as 1601. The icon
library preview clipped some of its larger graphics.
