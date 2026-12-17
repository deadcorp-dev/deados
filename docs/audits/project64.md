# Project64 provider audit

## Import resolution

The local I386 installation uses Project64 3.0.1.5664. The table counts PE
imports per binary, including repeated dependencies between binaries. The
check compared names and ordinals against the built I386 provider DLLs.

| Binary | Eager | Delayed | Initially missing eager | Initially missing delayed | Remaining |
| --- | ---: | ---: | ---: | ---: | ---: |
| Project64.exe | 383 | 22 | 28 | 1 | 0 |
| GLideN64.dll | 288 | 0 | 12 | 0 | 0 |
| Project64-Audio.dll | 104 | 0 | 5 | 0 | 0 |
| Project64-Input.dll | 131 | 0 | 3 | 0 | 0 |
| RSP 1.7.dll | 127 | 1 | 0 | 0 | 0 |

The union contained 35 missing eager imports and one delayed import,
DragQueryFileA. It included OLEAUT32 ordinal 277 and DSOUND ordinal 11.
Optional plugin entry points requested at runtime are outside this check.

## Provider checks

The reference host ran Windows 11 build 26100 on x86_64 without elevation.
The [desktop services probe](../../user/tests/modules/desktop_services.rs)
ran unchanged for each architecture on Windows and DeadOS. Both the I386
and AMD64 executables exited with zero on both systems. Checks cover SLIST
depth, task memory growth, 15 numeric conversions including overflow and
invalid input, Unicode accelerator lifetime, MM_TEXT, event signaling and
waiting, timer rescheduling and deletion, suspended thread termination,
and directory watch creation, rearming, copying and cleanup.

The [I386 stack probe](../../user/tests/modules/small_stack.rs) reads the
stack base from the TEB and uses VirtualQuery to find the allocation base.
Build with an entry point of start and a linker stack reserve and commit
of 4096 bytes each. The four exit-code bytes report reservation sizes in
64 KiB units, starting with the main thread followed by CreateThread
requests of 0, 4096 and 32768 bytes.

| System | Main | Default | 4096 | 32768 |
| --- | ---: | ---: | ---: | ---: |
| Windows WOW64 | 256 KiB | 1 MiB | 1 MiB | 1 MiB |
| DeadOS before | 64 KiB | 64 KiB | 64 KiB | 64 KiB |
| DeadOS after | 256 KiB | 1 MiB | 1 MiB | 1 MiB |

The [I386 DirectSound probe](../../user/tests/modules/dsound_playback.rs)
ran on DeadOS with QEMU Intel HDA. It locked both halves of a wrapping
buffer, filled it with a stereo square wave, played, stopped and released
it, and exited with zero. The captured 48 kHz PCM contained 3339 nonzero
frames with opposite channel polarities and long silent intervals. This
shows output reached the device. Continuous playback remains unverified.

## Application run

A fresh test image used a copy of the installation with guest-local paths
and configuration, the original executable and a byte-identical local ROM.
The launcher opened the ROM from the guest Run dialog. The window identified
Super Mario 64 (U) and displayed "Byte-swapping image". The application
area remained unchanged between the 12 and 245 second captures. No gameplay
or in-game audio was observed. The cause of the stall remains unresolved.
