# Native SD storage verification

See the [hardware profile](../HARDWARE.md#native-sd-cards) for the
admitted devices and limits. The physical EliteBook reader remains
unverified. In particular, the tests cannot establish JMicron power
routing, card detection or interaction with its other PCI functions.

## Protocol and guest checks

The x64 Windows workspace library tests cover the PCI and slot allowlist,
clock divider encoding, byte and block address limits through 2 TiB,
invalid capacity responses, Eject suppression and replacement between
polls.

Run these commands in Linux or WSL with the desktop ISO and the matching
`target/user/winver.exe` built. The fixtures need QEMU, KVM, dosfstools,
mtools, sfdisk, exfatprogs and a filesystem supporting sparse files.
The scripts print the private directories holding logs and screenshots.

```sh
python3 -B scripts/verify_sd.py target/deados.iso --kvm
python3 -B scripts/verify_usb_write.py target/deados.iso --kvm --work-dir /var/tmp --tray --ehci
```

The previous audio image enumerated the PCI controller without mounting
the boot card. QEMU 11.1.3 with KVM and legacy BIOS passed the following
checks on an isolated desktop build with SHA-256
`8CCB363E782E680866AF55BC8D58D234C698A225E77FF222C260484D11C76C77`.

- With **W** selected and host-writable media, SDHCI 2.00 mounted the
  64 MiB byte-addressed FAT32 card read-only at boot. Physical removal
  retired D. A 4 GiB block-addressed replacement with a 64 MiB MBR
  FAT32 partition mounted read-only at D.
- Run launched Winver from that partition. My Computer showed the
  device-in-use dialog and returned error 32 on Eject. Closing Winver
  retired the mappings. Eject succeeded, the drive disappeared and the
  safe-removal dialog appeared. The card stayed offline until removal.
- A 64 GiB exFAT card with 128 KiB clusters mounted read-only and
  appeared in My Computer. A blank 64 MiB card stayed unmounted.
  Reinserting the initial FAT32 image restored D. All four backing file
  modification times and the initial card's SHA-256 were unchanged.
- Under normal startup with an empty SDHCI 3.00 slot and EHCI disk D,
  insertion mounted the card as E. Removing USB cleared the tray glyph
  while E remained attached. Removing SD retired E. The separate USB
  tray test also passed startup, click, Eject, replacement, multiple
  drives and unrecognized media.
- A separate surprise-removal run launched Winver from a 64 MiB
  FAT32 card and swapped in another 64 MiB card while the executable
  was mapped. The replacement waited until Winver exited and released
  its mappings, then mounted read-only at D.

These runs cover emulated memory cards. They do not exercise an actual
pre-2.0 card that times out on CMD8, physical signal errors or GPT on SD.
