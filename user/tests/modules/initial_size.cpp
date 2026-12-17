// Standalone i386 SDK probe. Compile with /O2 /GS- and link user32 and
// kernel32 with /entry:start /nodefaultlib /subsystem:windows.
#include <windows.h>
static unsigned sizes, moves, invalid;
static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_SIZE) {
        RECT client;
        ++sizes;
        if (!GetClientRect(h, &client) || LOWORD(l) != client.right || HIWORD(l) != client.bottom)
            ++invalid;
    }
    if (m == WM_MOVE) ++moves;
    return DefWindowProcW(h, m, w, l);
}
extern "C" void start() {
    WNDCLASSW cls = {};
    cls.hInstance = GetModuleHandleW(nullptr);
    cls.lpfnWndProc = proc;
    cls.lpszClassName = L"InitialSize";
    if (!RegisterClassW(&cls)) ExitProcess(1);
    DWORD style = WS_POPUP | WS_CAPTION | WS_THICKFRAME;
    HWND h = CreateWindowExW(0, cls.lpszClassName, L"Size", style, 24, 24, 300, 240,
                             nullptr, nullptr, cls.hInstance, nullptr);
    if (!h) ExitProcess(2);
    unsigned created = sizes + 10 * moves;
    ShowWindow(h, SW_SHOW);
    unsigned shown = sizes + 10 * moves;
    ShowWindow(h, SW_HIDE);
    ShowWindow(h, SW_SHOW);
    unsigned again = sizes + 10 * moves;
    if (!DestroyWindow(h) || invalid) ExitProcess(3);
    if (created != 11 || shown != 11 || again != 11) ExitProcess(4);
    sizes = moves = 0;
    h = CreateWindowExW(0, cls.lpszClassName, L"Overlapped", WS_OVERLAPPEDWINDOW,
                        24, 24, 300, 240, nullptr, nullptr, cls.hInstance, nullptr);
    if (!h || sizes || moves) ExitProcess(5);
    ShowWindow(h, SW_SHOW);
    if (sizes != 1 || moves != 1 || invalid) ExitProcess(6);
    ShowWindow(h, SW_HIDE);
    ShowWindow(h, SW_SHOW);
    if (sizes != 1 || moves != 1 || !DestroyWindow(h)) ExitProcess(7);
    ExitProcess(0);
}
