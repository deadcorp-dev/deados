# Analog audio playback checks

The [HD Audio profile](../HARDWARE.md#intel-hd-audio-playback) lists the
supported controllers and the EliteBook board and codec identifiers.

## EliteBook codec simulation

The Windows x64 workspace library tests exercise both jack states at
startup, insertion and removal, unchanged polls, a failed sense read,
a pin that refuses to turn off and a missing headphone connection.
The simulated codec checks the power, selector, format, stream, gain and
amplifier writes for each path. The inactive pin must be off before the
other output is enabled. Repeated polls in the same state issue no writes.

These are simulated verb responses. The tests cannot establish the laptop's
physical amplifier behavior, acoustic output or jack timing.

## QEMU playback

Run `python3 scripts/verify_hda.py` from the build directory's repository
root in WSL. Both Intel HDA output and ICH9 HDA duplex played 440 and
880 Hz and stopped DMA. The missing-codec guest rejected initialization.
The duplex backend reported no host ADC. Only playback was tested.

Run `python3 scripts/verify_hda.py --desktop target/deados.iso --kvm`
with a normal boot image. The test right-clicks the speaker, uses the
keyboard to select the stereo test, changes the volume and repeats.
It saves screenshots and a stereo WAV under a new `target/hda-*` directory.
The desktop ISO tested had SHA-256
`FE1BBD8F7448242EA65C7D0F4788B897462223278455FB853C615CDF95F32BB4`.

The WAV contained 440 Hz on the left followed by 880 Hz on the right
with silence on the opposite channel. The virtual codec attenuated the
generated signal. The check compares the measured peaks at 100% and
25% volume and confirmed the fourfold difference within S16 rounding.
The menu showed the selected level and disabled the test after mute.
