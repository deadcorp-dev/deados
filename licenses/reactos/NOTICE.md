# ReactOS-derived registry access

The read-only registry adapter is based on the public access model in
[FreeLoader registry.c](https://github.com/reactos/reactos/blob/9425bc517909906e8299c99653e2558c618a48bd/boot/freeldr/freeldr/ntldr/registry.c),
commit `9425bc517909906e8299c99653e2558c618a48bd`.

Copyright (C) 2014 Timo Kreuzer; Copyright (C) 2022 George Bisoc.
Upstream grants GPL-2.0-or-later. These Rust adaptations elect GPL-3.0-or-later;
see the root `LICENSE`. Rust adaptation Copyright (c) 2026 Patrik Nilsson.

Files: `kernel/src/registry/hive.rs`, `hive/reader.rs` and `hive/data.rs`.

Adaptation scope: retain a hive/key identity, follow subkey/value-list cells,
decode compressed names, enumerate value metadata and copy caller-requested
data. The Rust implementation provides checked borrowed slices, a read-only
container validator, bounded traversal and segmented-data iteration instead
of ReactOS's CMLIB/heap/native pointer owners. No CMLIB implementation is copied.
Log recovery, writing, volatile storage and cross-hive mounts are not imported.

Field geometry and the big-data format are separately implemented from the
public [REGF specification](https://github.com/msuhanov/regf/blob/88e878de51bae393143b0ac8daae6c2dfc256bf7/Windows%20registry%20file%20format%20specification.md).

# Classic desktop defaults

Source revision: `9425bc517909906e8299c99653e2558c618a48bd`. The default color table
(`crates/abi/src/lib.rs`) follows `win32ss/gdi/ntgdi/stockobj.c`, credited to
Colin Finck and Katayama Hirofumi MZ, GPL (see upstream COPYING). The classic
caption/menu font and dimensions follow `boot/bootdata/hivedef.inf`; the
Task Manager layout and menu labels reference
`base/applications/taskmgr/lang/en-US.rc`; the default report-column widths
reference `base/applications/taskmgr/column.c`. DeadOS uses its own menu,
report-list, accounting and graph implementations and branding; the reused
default settings, labels and layout are under GPL-3.0-or-later.
