//! Initial process configuration comes from the authored mounted registry.
use deados_kernel::registry::Registry;
use deados_parameters::environment::Block;
pub(crate) fn version(registry: &Registry<'static, 2>) -> [u32; 3] {
    const KEY: &str = "\\Registry\\Machine\\Software\\Microsoft\\Windows NT\\CurrentVersion";
    let key = registry
        .open(None, &deados_abi::ascii_wide::<{ KEY.len() }>(KEY), true)
        .expect("OS version key");
    let mut result = [0; 3];
    for (index, name) in [
        "CurrentMajorVersionNumber",
        "CurrentMinorVersionNumber",
        "CurrentBuildNumber",
    ]
    .into_iter()
    .enumerate()
    {
        let mut units = [0; 32];
        for (unit, byte) in units.iter_mut().zip(name.bytes()) {
            *unit = byte as u16;
        }
        let value = key
            .value(&units[..name.len()], true)
            .expect("OS version value");
        let mut data = [0u8; 64];
        let count = value.data().copy_to(&mut data).expect("OS version bytes");
        if index < 2 {
            assert_eq!(value.kind(), 4);
            assert_eq!(count, 4);
            result[index] = u32::from_le_bytes(data[..4].try_into().unwrap());
        } else {
            assert_eq!(value.kind(), 1);
            assert!(count >= 4 && count % 2 == 0);
            assert_eq!(&data[count - 2..count], &[0, 0]);
            for pair in data[..count - 2].chunks_exact(2) {
                let unit = u16::from_le_bytes([pair[0], pair[1]]);
                assert!((48..=57).contains(&unit));
                result[index] = result[index]
                    .checked_mul(10)
                    .and_then(|n| n.checked_add(u32::from(unit - 48)))
                    .expect("OS build decimal");
            }
        }
    }
    result
}
pub(crate) fn load(registry: &Registry<'static, 2>) -> Block<4096> {
    const KEY: &str =
        "\\Registry\\Machine\\System\\CurrentControlSet\\Control\\Session Manager\\Environment";
    let key = registry
        .open(None, &deados_abi::ascii_wide::<{ KEY.len() }>(KEY), true)
        .expect("session environment key");
    let mut block = Block::default();
    for row in key.view().file_values().expect("environment values") {
        let row = row.expect("environment value");
        assert!(matches!(row.kind(), 1 | 2));
        let mut name = [0u16; 128];
        let length = row.name().copy_to(&mut name).expect("environment name");
        let mut bytes = [0u8; 8192];
        let size = row.data().copy_to(&mut bytes).expect("environment data");
        assert!(size >= 2 && size % 2 == 0);
        let mut value = [0u16; 4096];
        for (unit, pair) in value.iter_mut().zip(bytes[..size].chunks_exact(2)) {
            *unit = u16::from_le_bytes([pair[0], pair[1]]);
        }
        assert_eq!(value[size / 2 - 1], 0);
        block
            .set(&name[..length], Some(&value[..size / 2 - 1]))
            .expect("environment capacity");
    }
    // Expand REG_EXPAND_SZ once against the complete unexpanded installation.
    let raw = block.clone();
    for row in key.view().file_values().unwrap() {
        let row = row.unwrap();
        if row.kind() != 2 {
            continue;
        }
        let mut name = [0; 128];
        let length = row.name().copy_to(&mut name).unwrap();
        let value = raw.view().get(&name[..length]).unwrap();
        let mut expanded = [0; 4096];
        let count = raw
            .view()
            .expand(value, &mut expanded)
            .expect("expanded environment capacity");
        block
            .set(&name[..length], Some(&expanded[..count]))
            .expect("expanded boot variable");
    }
    block
}
