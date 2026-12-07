# DeadOS artwork

The project chevron is defined in chevron.svg. The shared user-mode branding
library tints its coverage masks with the project red, #A4262C.

Regenerate the masks with `python scripts/render_branding.py`. The default
wordmark face is the packaged OFL Selawik Semilight in
fonts/selawik/selawksl.ttf. The renderer needs Pillow. Generated masks and their
Rust dimensions are kept together in user/branding/src. The build uses
those checked-in assets; it does not read fonts from the host operating system.
