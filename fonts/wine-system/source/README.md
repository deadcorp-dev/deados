# Wine System corresponding source

These are unmodified files from Wine commit
`4e9b98f157d13c5a8c86a0eeaf239e1f25553018`:

- `fonts/system.sfd` — complete bitmap strikes, metadata and font tables.
- `fonts/genttf.ff` — upstream FontForge generation script.

The SFD's English name record states LGPL 2.1 or later. See
[`../COPYING.LIB`](../COPYING.LIB) and [`../NOTICE.md`](../NOTICE.md) for notices.

With FontForge installed, run from this directory:

```sh
fontforge -script genttf.ff system.sfd ../system.ttf
```

FontForge versions and generated timestamps may change binary bytes. This
regenerates a usable font from its corresponding source; the normal DeadOS
build uses the pinned, unmodified upstream TTF. No FON/FNT conversion is needed.
