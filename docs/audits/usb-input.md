# USB mouse report verification

The starting point was the uncommitted [USB input driver](../HARDWARE.md#usb-enumeration-hubs-and-boot-input)
on top of `9fef138`. The receiver in `scripts/usb_receiver.py` advertises
one numbered report with an eight-byte interrupt endpoint. Its seven-byte
payload includes report ID 7, five buttons with padding, signed 16-bit X
and Y, and a signed vertical wheel.

## Regression and coverage

The previous driver attached both interfaces but selected boot protocol
and logged `USB mouse wheel=false`. The same guest test now observes
report protocol on the mouse and boot protocol on the keyboard.

* With PS/2 disabled, Win+R opened Run. Motion of (-155, 157) followed
  by (1, 0) moved the cursor from (512, 384) to Cancel at (203, 698).
  Button down and up closed Run.
* The receiver keyboard launched Notepad with numbered lines. Comparing
  the text pixels after wheel deltas -1 and +1 showed a three-row shift
  and then an exact return to the original text.
* A packet with ID 8 stopped the mouse stream. Alt+F4 on the same
  receiver closed Notepad before disconnect. The log recorded one loss
  per channel.

## Reproduction

Run `cargo test --workspace --lib --locked --offline --target x86_64-pc-windows-msvc`
on the build host. There were 460 passes, 15 ignored tests and no failures.
Host tests cover packed 12-bit fields, independent sign extension, extreme
16-bit deltas, descriptor truncation, duplicate IDs, report size and
endpoint capacity.

After building the release kernel and desktop, run
`python3 scripts/verify_xhci.py --kvm --receiver` on a Linux host with
QEMU and usb-redir. These tests use disposable images and emulated
devices. The 12-bit layout has host coverage only. Physical mice and
multi-report receivers remain unverified.

The separately booted BIOS test ISO used the rebuilt release kernel and
existing desktop binaries. Its SHA-256 was
`F077CBB1F96FC637B55F214A641D192030D3A046E82717D89265C85F4C7E2823`.
This boot exercised direct-to-hub handoff, Start submenus, About and
Notepad scrolling with QEMU's standard USB mouse.
