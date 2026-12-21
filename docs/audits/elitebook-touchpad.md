# EliteBook 8460p touchpad verification

## Device observations on 2026-12-21

On the HP 161C board, the Gentoo LiveCD reported an i8042 active
multiplexer revision 1.1. AUX0 exposed a generic PS/2 mouse and AUX3
a Synaptics pad with firmware 7.5, board 1623, firmware ID 790122,
maximum coordinates (5728, 4916) and capabilities
`d00073/640000/0a0400/000000`. The two devices had separate input
nodes. These observations came from device metadata and boot messages.

The transport follows [Active PS/2 Multiplexing 1.1, sections 3.2–3.8](https://www.isdaman.com/alsos/hardware/mouse/mouse2.pdf#page=8).
The pad queries, mode 0xC1 and six-byte reports follow the
[Synaptics PS/2 TouchPad Interfacing Guide, sections 3.2 and 4](https://manuals.plus/m/9cfa53800b6c92eb8a6519174853be1396238faf9a70e2222045010c05fe0795.pdf).
The selected mode reports a location and finger count. DeadOS resets
the movement baseline when the count changes. The tap duration, pressure
thresholds, movement scaling and 160 coordinate units per wheel detent
are initial tuning choices.

## Checks

The host controller model exercised activation, mode readback, stick
absence, unrelated acknowledgements, relative fallback and shutdown.
Packet tests covered interleaving, coordinate boundaries, taps and
button releases, drag cancellation, lost packets, palm suppression,
large jumps and scroll direction.

A separate QEMU/KVM test kernel injected synthetic AUX3 reports into
the production decoder. A two-finger tap opened the desktop menu and
a one-finger tap dismissed it. Two-finger motion scrolled the focused
Notepad document from line 001 to line 004 and back. The numbered
rows matched the original pixels on return.

The final workspace library run passed 846 tests with 15 ignored.
The release image was built in an isolated tree without injected input.
It passed the PE checks and booted under QEMU/KVM with an ordinary
i8042 keyboard and wheel mouse. Desktop menu interactions and the
three-line Notepad round trip also worked on this path. SHA-256 of
`DeadOS-Touchpad.iso` was
`7d36f49f636fee565a21f6de16a7a7a7a2f4dc59c11591ff3c97761dd7c124f1`.

## Remaining hardware checks

Boot DeadOS on the 8460p and check the serial log for
`Synaptics AUX3 absolute W mode, AUX0 stick=true`. Test the pointing
stick independently, then check short and slow strokes, physical button
drags, taps and scrolling in a long focused document. Confirm the
pointer stays steady as each finger lifts. The VM does not verify the
physical controller handshake, contact thresholds or scrolling speed.
