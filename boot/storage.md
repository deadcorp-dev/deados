# Owned data volume

The selected QEMU PC guest uses a primary-master legacy IDE disk with 512-byte
logical sectors. `drivers/storage` owns the ATA commands, with
[bus-master DMA](../docs/HARDWARE.md#native-ahci-storage) on QEMU's PIIX3 and
programmed I/O elsewhere;
`io/storage` defines the sector contract; `io/fs` owns the disk format and
transaction protocol. `io/volume` owns live names, handles' node identities,
metadata and donated byte buffers. `init/storage` mounts and donates storage
once before the first process. Firmware RAM modules remain immutable files in
the same namespace.

`scripts/storage_image.py` exclusively creates a new raw disk. It never rewrites
an existing path. The default format has 65,792 sectors (33,685,504 bytes).
The device length selects one of four supported layouts before either
root is trusted. The desktop installer uses the largest one with at least
30 records that fits the disk.

| Records | Bytes per file | Sectors | Bytes per root | First data sector |
| ---: | ---: | ---: | ---: | ---: |
| 16 | 1,048,576 | 65,792 | 65,536 | 256 |
| 30 | 1,048,576 | 123,136 | 65,536 | 256 |
| 320 | 1,048,576 | 1,313,536 | 720,896 | 2,816 |
| 640 | 8,388,608 | 20,976,896 | 1,376,256 | 5,376 |

The 640-record image is 10 GiB long. The script leaves unwritten space
unallocated on filesystems that support sparse files.

Two consecutive root banks start at sector zero. Each root contains
the eight-byte `DOSFS01\0` signature, format version, entry count, monotonically
increasing commit sequence and next file identifier, declared geometry and
record size. Integers are little endian. The root's final four bytes contain
the IEEE CRC-32 of all preceding bytes. Reserved bytes must be zero.

The 2,112-byte records begin at root byte 64. Each contains the retained
64-bit file identifier, logical byte length, four NT timestamps, attributes,
extent-bank selector, file/directory kind, UTF-16 name length, data CRC-32 and
up to 1,024 UTF-16 units of absolute namespace path. Unused records are zero.
The selected name policy admits ASCII and compares case insensitively; it does
not claim the full NT Unicode collation policy.

Data follows the second root. Each record has two fixed extents of the layout's
file size. A write fills the inactive extent, then writes the changed sectors of
the inactive root with its new length, checksum and sequence. One device flush
precedes publication of that root and the corresponding RAM state. EOF changes
use the same protocol.

If power fails before the flush completes, any part of the data and the root may
be on the disk. Recovery then refuses the new root by its own checksum or by that
of the data. The older root remains valid, because a transaction writes to
nothing that it uses. Only a partial write whose CRC-32 matches by chance would
pass.

Native write input and output buffers are admitted before disk mutation; the
stopped single-CPU dispatch lane cannot race a mapping change.

A failed data write, root write or transaction flush poisons that mount for
further mutations. Shutdown logs a C: volume that failed or cannot be flushed,
then flushes the other volumes and stops the remaining devices. Recovery reads
both roots, validates record names, geometry, identities and all retained data
checksums, and chooses the newest complete valid root. An older valid root can
recover a torn transaction or corrupt new extent. No valid root is an error,
never a request to format the disk. If C: cannot be mounted for this or any
other reason, the desktop starts without it and creating a file there fails with
access denied. An extent that both roots retain is read once. Mount time
therefore grows with the amount of stored data. Capacity is exact: directories
also consume entries, files cannot exceed the layout's file size, and full media
returns an error.

Every write produces the complete file in its other extent. The driver keeps track
of the 4 KiB pages that are the same in both extents of a file. If a change keeps
such a page, the driver neither reads nor writes it. After mounting no page is
known to be the same, so the first change to a file writes all of it. Later
changes write the pages that they or the previous change touched.

Host tests inject incomplete root writes, data corruption and power losses that
keep any selection of the unflushed sectors. The guest check creates one fresh
disk, boots a real PE writer, shuts down that QEMU process, and boots another
guest against the same disk. The second guest checks the
first PE's bytes and metadata before the native probe runs again. The host
authors only the initial empty root; it does not inject guest file contents.

Native rename uses the real File description's DELETE grant. Replacing an open
target through legacy FileRenameInformation refuses; replacing a closed target
updates both records in the same root transaction. FileDispositionInformation
marks a linked file delete-pending and can cancel that disposition before final
close. Pending children still prevent deletion of their parent directory.
A successful last description close commits removal before recycling the node's buffers.
If the removal commit fails, close consumes the handle and returns the I/O error;
the poisoned mount refuses further mutations until recovery selects a valid root.
Pending deletion is an open-handle state; a crash before final close does not
promise durable removal.

The selected Win32 ReplaceFileW provider uses its own versioned file transport,
separate from GUI dispatch, to publish destination and backup names together.
The replacement keeps its file ID and inherits the destination's creation time;
existing destination handles retain the original bytes. Files in this profile
have the same default owner/DACL and have no short names, object IDs, encryption,
compression or named streams. The provider does not fabricate those capabilities.
Stream and wildcard syntax is refused as an ordinary file name.

NtCreateFile supports all six selected dispositions. Overwrite requires write
access, preserves the file ID and creation time, and publishes EOF zero to
existing descriptions after the durable metadata commit. Supersede requires
DELETE access and compatible delete sharing, installs a new ID and metadata,
and leaves existing readers attached to the original unlinked bytes. Both
operations validate handles, buffers, grants and node capacity before commit.

Run uses the source save sequence: write and flush a sibling temporary file,
close it, replace with a backup or move to a new name, then clean up. Recovery
branches preserve a backup if restoring an interrupted save fails. Native
replacement is a single metadata transaction here. The history verifier checks
the saved UTF-8 commands using a second independent desktop guest and exercises
its real USER picker, selection and subsequent process launch.
