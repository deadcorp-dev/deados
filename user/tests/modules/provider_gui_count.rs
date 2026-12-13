use super::{H, record};
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetGuiResources(process: H, flags: u32) -> u32;
    fn CreateMenu() -> H;
    fn DestroyMenu(menu: H) -> i32;
}
#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateCompatibleDC(dc: H) -> H;
    fn DeleteDC(dc: H) -> i32;
}
pub unsafe fn test() -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let start = GetGuiResources(H::MAX, 0);
        let dc = CreateCompatibleDC(0);
        check!(
            "gui.gdi",
            dc != 0 && GetGuiResources(H::MAX, 0) == start + 1
        );
        check!(
            "gui.release",
            DeleteDC(dc) != 0 && GetGuiResources(H::MAX, 0) == start
        );
        let before = GetGuiResources(H::MAX, 1);
        let menu = CreateMenu();
        check!(
            "gui.user",
            menu != 0 && GetGuiResources(H::MAX, 1) == before + 1
        );
        check!(
            "gui.destroy",
            DestroyMenu(menu) != 0 && GetGuiResources(H::MAX, 1) == before
        );
    }
    failures
}
