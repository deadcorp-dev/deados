//! Donate font file loans and the real registry substitution rows to GDI.
use deados_kernel::{registry::Registry, win32k::gdi::Font};
pub(crate) fn load(
    files: &crate::init::files::SystemVolume,
    registry: &Registry<'static, 2>,
    scratch: &'static mut [i32],
) -> Font<'static> {
    let bytes = super::files::FONTS
        .map(|path| super::files::lookup(files, path).expect("packaged font file"));
    let mut font = Font::from_files(bytes, scratch).expect("font family and weight match package");
    const KEY: &str =
        "\\Registry\\Machine\\Software\\Microsoft\\Windows NT\\CurrentVersion\\FontSubstitutes";
    let key = registry
        .open(None, &deados_abi::ascii_wide::<{ KEY.len() }>(KEY), true)
        .expect("authored font substitution key");
    for row in key.view().file_values().expect("font substitutions") {
        let row = row.expect("font substitution value");
        assert_eq!(row.kind(), 1);
        let mut from = [0u16; 32];
        let name = row.name().copy_to(&mut from).expect("font alias name");
        let data = row.data();
        assert!(data.len() >= 2 && data.len() <= 64 && data.len() % 2 == 0);
        let mut bytes = [0u8; 64];
        let length = data.copy_to(&mut bytes).expect("font alias data");
        let mut to = [0u16; 32];
        for (unit, pair) in to.iter_mut().zip(bytes[..length].chunks_exact(2)) {
            *unit = u16::from_le_bytes([pair[0], pair[1]]);
        }
        assert_eq!(to[length / 2 - 1], 0);
        font.substitute(&from[..name], &to[..length / 2 - 1])
            .expect("bounded font alias");
    }
    font
}
