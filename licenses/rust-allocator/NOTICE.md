# Rust allocator adaptation

`user/startup/src/lib.rs` adapts the Windows `System` allocator's aligned
allocation and allocation-header handling from Rust 1.93.0, commit
`254b59607d4417e9dffbc307138ae5c86280fe4c`,
[library/std/src/sys/alloc/windows.rs](https://github.com/rust-lang/rust/blob/254b59607d4417e9dffbc307138ae5c86280fe4c/library/std/src/sys/alloc/windows.rs).

The aligned allocate/free subset in `user/win32/src/allocation.rs` uses the
same extra-padding and preceding-base-pointer scheme and is included in this
attribution under the MIT option.

Copyright (c) The Rust Project Contributors. The MIT option is selected and its
text is retained in `LICENSE-MIT`. The GPL-licensed DeadOS combination retains
this permission notice. Changes: direct Heap API imports, checked total size,
and only the allocate/free subset needed by freestanding programs. The Win32
provider uses a raw pointer header and modulo alignment; startup uses a typed
header and a power-of-two mask. Stack probing, the abort handler and the PE
startup integration are project code, outside this allocator attribution.
