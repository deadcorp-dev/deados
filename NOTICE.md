# DeadOS 0.1.0

Copyright (c) 2026 Patrik Nilsson.

DeadOS attempts to implement an NT 10-compatible kernel and supporting services.
First-party project code is licensed under GPL-3.0-or-later; see LICENSE.

Selected code adaptations and their upstream permissions are documented in
[licenses/wine/NOTICE.md](licenses/wine/NOTICE.md),
[licenses/reactos/NOTICE.md](licenses/reactos/NOTICE.md),
[licenses/rust-allocator/NOTICE.md](licenses/rust-allocator/NOTICE.md) and
[licenses/llvm/NOTICE.md](licenses/llvm/NOTICE.md).
Preserve these notices and the included license texts with the source.
The linked notices identify the selected adaptation scopes and source revisions.

Packaged fonts retain their separate licenses and attributions:

- Selawik: fonts/selawik/OFL.txt.
- Wine System bitmap font: fonts/wine-system/NOTICE.md and COPYING.LIB.
  Corresponding font source and the generation recipe are in
  fonts/wine-system/source/.
- Wine Tahoma: fonts/wine-tahoma/NOTICE.md, COPYING.LIB,
  WINE-LICENSE.txt and BITSTREAM-VERA-LICENSE.txt. Corresponding font sources
  and the upstream generation recipe are in fonts/wine-tahoma/source/.

The integer font rasterizer acknowledges the area-accumulation method used by
FreeType and Google's font-rs, as described in crates/truetype/src/raster.rs.

Generated boot images include GNU GRUB and Rust runtime notices under
licenses/grub/ and licenses/rust/ respectively.
