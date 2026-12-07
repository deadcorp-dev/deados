//! Mount the authored boot hives before device matching or session startup.
use deados_kernel::registry::Registry;
pub(crate) fn mount(files: &crate::init::files::SystemVolume) -> Registry<'static, 2> {
    static SOFTWARE: [u16; 26] = deados_abi::ascii_wide("\\Registry\\Machine\\Software");
    static SYSTEM: [u16; 24] = deados_abi::ascii_wide("\\Registry\\Machine\\System");
    let mut registry = Registry::new().expect("registry identity");
    for (file, path) in [
        (super::files::HIVES[0], &SOFTWARE[..]),
        (super::files::HIVES[1], &SYSTEM[..]),
    ] {
        registry
            .mount(
                path,
                super::files::lookup(files, file).expect("owned registry file"),
            )
            .expect("validated authored hive");
    }
    registry
}
