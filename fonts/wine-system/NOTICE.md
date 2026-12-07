# Wine System bitmap font

System is distributed under the GNU Lesser General Public License, version 2.1
or later. Copyright (C) 2004 Huw D M Davies and Dmitry Timoshkov.

The unmodified font and corresponding source are from Wine commit
`4e9b98f157d13c5a8c86a0eeaf239e1f25553018`, the same revision used for the
packaged Wine Tahoma fonts:

- [system.ttf](https://gitlab.winehq.org/wine/wine/-/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/fonts/system.ttf)
- [system.sfd](https://gitlab.winehq.org/wine/wine/-/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/fonts/system.sfd)

See [COPYING.LIB](COPYING.LIB) and [the corresponding source](source/README.md).
DeadOS reads the actual 16px monochrome EBLC/EBDT strike; it does not draw the
empty outline glyphs as a replacement for the embedded bitmaps.

The packaged font has not been renamed or modified by DeadOS.
