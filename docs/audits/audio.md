# Analog audio checks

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

For S3, the [QEMU sleep checks](sleep.md#hd-audio-across-s3) exercise
the speaker menu after wake and keep a WASAPI playback and recording
pair open across firmware resume. The microphone source is synthetic.

## Microphone capture

On 2026-12-21 the Gentoo codec inventory for the EliteBook 8460p
showed IDT 111D:7605, subsystem 103C:3587 at address zero. ADC 0x15
connected to selector 0x17, with input four selected for fixed microphone
0x11. The observed capture gain was 15 and the pin boost was 3.
Only codec metadata was read. This does not verify physical recording,
acoustic levels or the laptop's pin gating under DeadOS.

Windows x64 workspace library tests passed 858 with 15 ignored. The
simulated codec checked read-only discovery, routing, gain, start, stop,
a stuck pin and refusal of a mismatched selector or jack. Input cursor
checks covered the FIFO margin, an exact ring boundary and an invalid
position. Both x86 and AMD64 providers built. The AMD64 guest ran the
capture probe. No Windows host microphone was used as a reference.

To build the independent PE from the repository root on Windows, run

```powershell
python -B -c "import sys; sys.path.insert(0,'scripts'); from verify_gl import compile_fixture; from pathlib import Path; p=Path('target/capture/probe').resolve(); p.mkdir(parents=True,exist_ok=True); compile_fixture(p,'user/tests/modules/audio_capture.rs','mic.exe')"
```

With a built ISO, run the following in WSL with the QEMU ALSA backend,
dosfstools and mtools installed.

```sh
python3 scripts/verify_capture.py target/deados.iso target/capture/probe/mic.exe --kvm
```

The test creates a private ALSA file source, a null output and a
disposable FAT32 USB disk. The first client exits during capture.
A second client must acquire the microphone and record 2.5 seconds to
`D:\MIC.WAV`. The output-only guest must enumerate zero input endpoints.
The first virtual microphone run exposed a fixed input pin that refused
to clear. The virtual path now verifies ADC tag removal after stopping
DMA. The HP path also requires the pin to turn off.

The BIOS QEMU/KVM verification used `DeadOS-Microphone.iso` with SHA-256
`F919508E1FD9E77CADFAB2DADB605A3F752095F9F5E060F7F9CD385A81C9DCC7`.
The isolated build included the Intel Wi-Fi firmware profile and excluded
concurrent graphics work. The capture checks passed with polling and
event callbacks, concurrent render events, clock freeze and reset,
empty reads, competing initialization, release ordering, zero-frame
retry and discontinuity after queue overflow. The extracted WAV had
120,000 stereo frames at 48 kHz. Measurements found 600 Hz on the left
and 1000 Hz on the right across the DMA wrap. Guest screenshots showed
the recording light and the right-click status while active, and the light
cleared on exit. The desktop playback regression passed at 100% and 25%.
A separate normal boot with the virtual microphone shut down cleanly.
