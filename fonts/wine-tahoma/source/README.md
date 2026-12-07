# Wine Tahoma corresponding source

These are unmodified files from Wine commit
`4e9b98f157d13c5a8c86a0eeaf239e1f25553018`:

- [tahoma.sfd](https://gitlab.winehq.org/wine/wine/-/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/fonts/tahoma.sfd)
- [tahomabd.sfd](https://gitlab.winehq.org/wine/wine/-/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/fonts/tahomabd.sfd)
- [genttf.ff](https://gitlab.winehq.org/wine/wine/-/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/fonts/genttf.ff)

The SFD files include the complete glyph outlines, metadata, hints and font
tables. Their English name records state LGPL 2.1 or later. See
[`../COPYING.LIB`](../COPYING.LIB) and [`../NOTICE.md`](../NOTICE.md) for the
license and copyright notices. The bundled TTFs match this upstream commit
byte for byte; they have not been renamed or modified by DeadOS.

With FontForge installed, run from this directory:

```sh
fontforge -script genttf.ff tahoma.sfd ../tahoma.ttf
fontforge -script genttf.ff tahomabd.sfd ../tahomabd.ttf
```

FontForge versions and generated timestamps may change the resulting binary
bytes. These commands regenerate usable fonts from the corresponding source;
the normal DeadOS build uses the pinned, checked-in upstream TTFs.
