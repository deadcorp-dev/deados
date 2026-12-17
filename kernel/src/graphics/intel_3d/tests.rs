use super::*;

#[test]
fn only_private_pages_are_referenced() {
    for case in Case::ALL {
        let probe = Probe::new(case);
        assert_eq!(probe.used % 2, 0);
        let patches = probe.relocations();
        assert_eq!(patches.len(), 11);
        for (i, patch) in patches.iter().enumerate() {
            assert!(patch.delta < 4096);
            let owner = match patch.owner {
                Object::State => &probe.state()[..],
                Object::Batch => probe.commands(),
                _ => panic!(),
            };
            assert_eq!(owner[patch.word], patch.delta);
            assert_ne!(patch.target, Object::Batch);
            assert!(
                patches[..i]
                    .iter()
                    .all(|p| p.word != patch.word || p.owner != patch.owner)
            );
            if patch.target == Object::Sync {
                assert_eq!(patch.delta & 63, 4);
            }
        }
    }
}

#[test]
fn fragmented_placement_and_failed_restaging() {
    let probe = Probe::new(Case::NearFirst);
    let mut batch = [0; WORDS];
    let mut state = [0; WORDS];
    let layout = Placement {
        batch: 32 << 20,
        state: 47 << 20,
        color: 70 << 20,
        depth: (70 << 20) + 8192,
        sync: (512 << 20) - 8192,
    };
    let n = probe.stage(layout, &mut batch, &mut state).unwrap();
    assert_eq!(n, probe.commands().len());
    assert_eq!(state[RT as usize / 4 + 1], layout.color);
    for value in [
        layout.state | 1,
        layout.depth,
        layout.sync + 192 + 4,
        layout.state + VERTICES + 95,
    ] {
        assert!(batch[..n].contains(&value));
    }
    for bad in [
        Placement { batch: 0, ..layout },
        Placement {
            state: layout.batch,
            ..layout
        },
        Placement {
            state: layout.color + 4096,
            ..layout
        },
        Placement {
            depth: layout.color,
            ..layout
        },
        Placement {
            color: layout.depth + 1,
            ..layout
        },
        Placement {
            sync: layout.sync + 4096,
            ..layout
        },
        Placement {
            color: u32::MAX & !4095,
            ..layout
        },
    ] {
        batch[0] = 0;
        assert_eq!(probe.stage(bad, &mut batch, &mut state), None);
        assert_eq!(batch[0], END);
    }
}
