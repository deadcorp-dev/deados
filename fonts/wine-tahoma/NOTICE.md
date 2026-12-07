# Wine Tahoma

`tahoma.ttf` (Regular) and `tahomabd.ttf` (Bold) are the Tahoma fonts of the
Wine project, unmodified. They come from `fonts/` in Wine's repository at
commit `4e9b98f157d13c5a8c86a0eeaf239e1f25553018` (Wine 11.23),
<https://gitlab.winehq.org/wine/wine/-/tree/master/fonts>. Wine generates
them from `tahoma.sfd` and `tahomabd.sfd` in the same directory.

Copyright (c) 2004 Larry Snyder, based on Bitstream Vera Sans, Copyright (c)
2003 by Bitstream, Inc. The font was renamed in accordance with the Bitstream
Vera license. Please do not contact Bitstream Inc. for any reason regarding
this font.

The fonts are free software: they may be redistributed and modified under the
terms of the GNU Lesser General Public License, version 2.1 or (at your
option) any later version, which is in [`COPYING.LIB`](COPYING.LIB). They come
with no warranty.

Wine's project copyright/license notice is included in
[`WINE-LICENSE.txt`](WINE-LICENSE.txt). The original Bitstream Vera permission
and trademark notice is retained in
[`BITSTREAM-VERA-LICENSE.txt`](BITSTREAM-VERA-LICENSE.txt).

The corresponding unmodified FontForge sources and upstream generation script
are included in [`source/`](source/README.md), at the same pinned Wine commit.
Their build instructions are included there. Source accompanies the fonts in
the repository and the assembled ISO.

These are not Microsoft's Tahoma. Their name table calls the family "Tahoma",
so DeadOS draws requests for Tahoma, MS Shell Dlg, MS Shell Dlg 2 and
Microsoft Sans Serif with them.
