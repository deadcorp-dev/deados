// Freestanding entry for the standalone x86 and AMD64 SDK checks.
#include <windows.h>
extern "C" int _fltused = 0;
extern "C" int d3d9_probe(HINSTANCE);

extern "C" bool d3d9_report(const char *label, bool passed) {
    char text[48];
    DWORD n = 0, written = 0;
    while (*label && n < sizeof(text)-4) text[n++] = *label++;
    text[n++] = '=';
    text[n++] = passed ? '1' : '0';
    text[n++] = '\n';
    text[n] = 0;
    WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), text, n, &written, nullptr);
    OutputDebugStringA(text);
    return passed;
}

extern "C" void start() {
    ExitProcess(d3d9_probe(GetModuleHandleW(nullptr)));
}
