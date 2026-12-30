# User-mode architecture

DeadOS applications are ordinary AMD64 or I386 PE executables using NT/Win32 DLLs.
Programs own application content, resources and state; shared providers own
controls, dialogs, file and process APIs, and reusable Shell services.

## Provider boundaries

| Package | Responsibility |
| --- | --- |
| `deados-bindings` | Public ABI types and DLL imports; no runtime or allocator |
| `deados-helpers` | Optional Rust helpers for strings and arguments |
| `deados-startup` | Optional freestanding Rust startup, heap and stack support |
| `deados-runtime` | Shared implementations exported via conventional DLLs |
| `deados-win32` | Shared provider implementation and static verification clients |
| `deados-dwm` | AMD64 session compositor for [retained desktop windows](CONTRACTS.md#desktop-compositor) |

Applications can use another language or runtime through the public ABI.
Load resources from their owning PE and extend shared providers rather than
special-casing application names.

## Current profile

The implemented subset covers PE and DLL lifecycle, resource views, private
memory and optional paging, data/image sections, synchronization, file I/O,
selected runtime contracts, and the desktop. Choose Classic, Windows 11
Light or Windows 11 Dark for windows and the taskbar in **Display
Properties > Appearance**. Both Windows 11 styles support centered
or left-aligned taskbar buttons.
Unsupported operations must report failure rather than imitate success.

- [NT/Win32 contracts and limits](CONTRACTS.md)
- [GDI32 graphics thunks and software rendering](CONTRACTS.md#graphics-kernel-and-gdi32-thunks)
- [Hardware, storage and networking](../docs/HARDWARE.md)
- [MSVCRT provider](msvcrt/README.md)
- [Contribution requirements](../CONTRIBUTING.md)

This is not a complete implementation of Windows.
