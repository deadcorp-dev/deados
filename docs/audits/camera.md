# HP HD Webcam verification

## Device and scope

On 2026-12-21 Gentoo on the EliteBook 8460p identified a Chicony
`04f2:b230` high-speed device at 1-1.4 behind the Intel 8087:0024 hub.
The [fixture](../../kernel/src/drivers/uvc/chicony.hex) contains the
845-byte configuration read from sysfs, one descriptor per line. No
video device was opened on the laptop.

The [USB-IF video class documents](https://www.usb.org/documents?search=Video+Class)
describe streaming control and uncompressed payload framing. This device
reports UVC 1.0, interface 1, YUY2 format 1, frame 4 and interval 666666
in 100 ns units. The driver requires a matching 26-byte probe response
before committing and selecting an isochronous alternate setting.
It accepts only the captured endpoint layout. The controller schedules
eight transactions per millisecond on endpoint 0x81 using
[Intel EHCI 1.0 sections 3.3 and 4.7](https://www.intel.com/content/dam/www/public/us/en/documents/technical-specifications/ehci-specification-for-usb.pdf#page=43).
Each iTD links to the preexisting interrupt queue for its frame.

A pinned allocation on first use holds 1024 descriptors, 64 ms of
packet buffers and two CPU images. It is reused until shutdown. On
normal stop the driver clears it after periodic ownership returns.
Only complete 153600-byte images are published. Header errors, dropped
transactions, overflow and premature EOF discard the affected frame.
A stalled reader or missing frames cause the controller to stop capture.
The shell converts [YUY2 to RGB](https://learn.microsoft.com/en-us/windows/win32/medfound/recommended-8-bit-yuv-formats-for-video-rendering)
and saves a [bottom-up bitmap](https://learn.microsoft.com/windows/win32/api/wingdi/ns-wingdi-bitmapinfoheader)
using the common save dialog and the existing file replacement helper.

## Evidence

The Windows x64 workspace library suite passed 863 tests with 15 ignored.
Checks included descriptor truncation, changed endpoints and format,
negotiated sizes and iTD pages, malformed headers, discontinuities,
overflow and recovery on the next frame ID.

The isolated release build included the Intel Wi-Fi profile and excluded
concurrent graphics work. PE checks passed. The SHA-256 of
`DeadOS-Camera.iso` was
`4E823B818F887CAD85C60D79F2682119E89A836E80DAFB8536AB793E62050804`.

Run from the repository root in WSL with QEMU/KVM, usb-redir support,
dosfstools and mtools. The test uses a local socket, synthetic color bars
and a private FAT32 disk. It selects the USB write boot option.

```sh
python3 scripts/verify_camera.py target/usb2/DeadOS-Camera.iso
```

The guest used EHCI for the keyboard, mouse, storage and camera together.
The [usb-redir peer](https://github.com/SPICEorg/usbredir/blob/master/usb-redirection-protocol.txt)
verified the probe and commit, then sent moving bars on alternate 3.
Keyboard navigation opened Camera without starting it. Enter started
preview. Tab and Enter opened Save photo. Escape cancelled, and a mouse
click reopened the picker. The test extracted a 230454-byte BMP from the
disk and checked four colors per row and the position of the moving band
against the frozen preview.

Four stream starts covered saving, sleep while live, closing while live
and device removal. Wake left the camera off. A 3073-byte proposal
failed before commit and the following valid negotiation succeeded.
The guest showed the unavailable state after unplugging.

## Physical checks still needed

Use the default EHCI boot on the EliteBook. Check the physical camera
indicator before and after Start, Stop, minimize, sleep and close. Check
orientation, color, actual frame cadence, a saved image and input while
the camera runs behind the integrated hub. The virtual peer exercised
single-transaction streaming. Physical timing, multi-transaction
streaming, camera power and the actual firmware negotiation are unverified.
