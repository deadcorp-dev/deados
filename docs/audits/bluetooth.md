# Classic Bluetooth implementation and verification limits

## Scope

The EliteBook 8460p running the Gentoo LiveCD showed no Bluetooth controller
in the USB inventory or rfkill list. The firmware setting alone does not
establish whether a module is fitted. The implementation therefore targets
the generic [USB HCI transport](https://www.bluetooth.com/wp-content/uploads/Files/Specification/HTML/Core_v6.3/out/en/host-controller-interface/usb-transport-layer.html)
on the [supported EHCI controllers](../HARDWARE.md#ehci-usb). A different
laptop also needs a supported USB controller and routing.

The registered shell selects the address and starts discovery or pairing.
The kernel handles [HCI commands and events](https://www.bluetooth.com/wp-content/uploads/Files/Specification/HTML/Core-60/out/en/host-controller-interface/host-controller-interface-functional-specification.html)
including the Secure Simple Pairing prompts and controller ACL credits.
Devices without a display can use Just Works, which provides no numeric
identity check. The keyboard path requests authenticated pairing.
Profile traffic requires successful authentication and enabled encryption.
There is no general Win32 Bluetooth API or persistent key store.

The [L2CAP](https://www.bluetooth.com/wp-content/uploads/Files/Specification/HTML/Core_v7.0/out/en/host/logicallinkcontrol-andadaptationprotocol-l2cap--specification.html)
implementation uses Basic Mode with the default 672-byte inbound MTU.
It opens the [assigned profile channels](https://www.bluetooth.com/wp-content/uploads/Files/Specification/HTML/Assigned_Numbers/out/en/Assigned_Numbers.pdf)
directly. Input uses [Bluetooth HID boot reports](https://www.bluetooth.com/wp-content/uploads/2023/08/HID-Lite-WP-V10.pdf#page=19).
Audio uses single-packet AVDTP signaling and four SBC frames per RTP packet.
The encoder uses the [A2DP 1.4.1 Appendix B](https://www.bluetooth.com/wp-content/uploads/Files/Specification/HTML/a2dp_v1-4-1_1752513648/A2DP_v1.4.1/out/en/index-en.html)
filter coefficients and loudness allocation. The fixed format requires
48 kHz stereo, eight subbands, 16 blocks and bitpool 32. The controller
must accept at least 321 ACL data bytes per packet.

## Evidence and outstanding work

During development, FFmpeg decoded a standalone synthetic stereo SBC
sample with 600 Hz and 1 kHz channels. This covered only the encoder.
No guest, adapter, pairing, HID, application playback or audible headset
run has been performed. Runtime checks are deferred to another laptop.

For that run, record the USB controller, adapter identifiers, device models
and firmware requirements. Check discovery and cancellation, rejected
pairing, keyboard passkey entry, simultaneous typing and pointer input,
held-key release on removal, left and right test tones, app playback,
mute and volume, loss of headphones during playback and reconnect after
sleep. Exercise EHCI Ethernet and storage alongside the radio because
they share the asynchronous schedule.
