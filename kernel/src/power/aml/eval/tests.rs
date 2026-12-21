extern crate std;
use super::super::tests::table;
use super::*;
use std::vec::Vec;

fn method(name: Name, flags: u8, code: &[u8]) -> Vec<u8> {
    assert!(code.len() + 6 < 64);
    let mut v = std::vec![0x14, (code.len() + 6) as u8];
    v.extend_from_slice(&name);
    v.push(flags);
    v.extend_from_slice(code);
    v
}

#[test]
fn state_is_private_until_resume() {
    let dsdt = table(b"DSDT", b"\x08FLAG\x00");
    let mut body = method(*b"HELP", 1, b"\xa4\x72\x68\x01\x00");
    body.extend(method(*b"_PTS", 1, b"\x70HELP\x68\x60\x70\x60FLAG"));
    body.extend(method(
        *b"_WAK",
        1,
        b"\xa0\x0e\x93FLAG\x0a\x04\xa4\x12\x04\x02\x00\x00\xa4\x12\x04\x02\x01\x00",
    ));
    let ssdt = table(b"SSDT", &body);
    let mut ns = Namespace::dsdt(&dsdt).unwrap().extend(&ssdt).unwrap();
    assert_eq!(ns.suspend(|| false), Ok(false));
    assert_eq!(ns.state.0[0], 0);
    assert_eq!(ns.suspend(|| true), Ok(true));
    assert_eq!(ns.state.0[0], 4);
    assert_eq!(ns.suspend(|| true), Ok(true));
    assert!(matches!(ns.extend(&ssdt), Err(Error::Duplicate)));
}

#[test]
fn unsafe_or_invalid_hooks_never_enter() {
    for (name, flags, code, err) in [
        (*b"_PTS", 0, &b""[..], Error::Arity),
        (*b"_PTS", 1, b"\x70\x68SLPT", Error::Unbound(*b"SLPT")),
        (*b"_PTS", 1, b"_PTS\x68", Error::Limit),
        (*b"_PTS", 1, b"\x70\x60\x61", Error::Type),
        (*b"_WAK", 1, b"\xa4\x12\x04\x02\x01\x00", Error::SleepStatus),
        (*b"_WAK", 1, b"\xa4\x00", Error::Type),
        (*b"_WAK", 1, b"\x5b\x80", Error::Unsupported(0x80)),
        (*b"_TTS", 1, b"", Error::Unbound(*b"_TTS")),
    ] {
        let dsdt = table(b"DSDT", &method(name, flags, code));
        let mut ns = Namespace::dsdt(&dsdt).unwrap();
        assert_eq!(ns.suspend(|| panic!()), Err(err));
    }
}

#[test]
#[ignore = "set DEADOS_HP_DSDT to a local binary HP 161C F.22 table"]
fn elitebook_methods() {
    let bytes = std::fs::read(std::env::var("DEADOS_HP_DSDT").unwrap()).unwrap();
    let ns = Namespace::dsdt(&bytes).unwrap();
    assert_eq!(ns.sleep_types(3), Some([5, 5]));
    assert_eq!(ns.sleep_types(5), Some([7, 7]));
    assert_eq!(ns.methods(), (true, true));
    let program = EcPower::parse(&bytes, &ns).unwrap();
    assert_eq!(program.source(1, 0), Ok((true, 0)));
    assert_eq!(program.source(0x21, 0x1800), Ok((false, 2)));
    assert_eq!(program.source(0x10, 0x800), Ok((true, 1)));
    let field = ns.field(*b"SLPT").unwrap().unwrap();
    assert_eq!(
        field,
        Field {
            region: *b"HPDF",
            space: 0,
            flags: 0x10,
            bit: 0,
            width: 4
        }
    );
    let lid = ns.lid().unwrap().unwrap();
    assert!(!lid.open(false));
    assert!(lid.open(true));
    let mut vars = ns.state;
    for name in [*b"_PTS", *b"_WAK"] {
        assert_eq!(
            ns.hook(&mut vars, name, &mut ()),
            Err(Error::Unbound(*b"SLPT"))
        );
    }
    // A cached OS selection, two CPUs, no dock or lid change, plugged
    // into AC. Scoped services are test doubles, never host I/O.
    vars.0[ns.find(b"WOSI").unwrap()] = 6;
    let ec = program.namespace();
    let mut hp = Model {
        ec: Some((ec, ec.state)),
        sleep: 0xa0,
        ec_sleep: 0x35,
        ec_flags: 0x80,
        ..Model::default()
    };
    ns.hook(&mut vars, *b"_PTS", &mut hp).unwrap();
    assert_eq!(hp.sleep, 0xa3);
    assert_eq!(hp.ec.unwrap().1.0[ec.find(b"NNBO").unwrap()], 0);
    assert_eq!(hp.post, [0x5403]);
    assert_eq!(hp.smi, [(0xea83, 0), (0x5d, 3)]);
    assert_eq!(hp.trap, [0x1e]);
    assert_eq!(vars.0[ns.find(b"LSTA").unwrap()], 1);
    ns.hook(&mut vars, *b"_WAK", &mut hp).unwrap();
    assert_eq!(hp.sleep, 0xa0);
    assert_eq!((hp.ec_sleep, hp.ec_flags), (0x05, 0x84));
    assert_eq!(hp.thresholds, [20, 15]);
    let state = hp.ec.unwrap().1;
    assert_eq!(state.0[ec.find(b"ACST").unwrap()], 1);
    assert_eq!(state.0[ec.find(b"NBAP").unwrap()], 0);
    assert_eq!(state.0[ec.find(b"GACP").unwrap()], 4);
    assert_eq!(hp.post, [0x5403, 0x5603]);
    assert_eq!(hp.smi, [(0xea83, 0), (0x5d, 3), (0xea80, 0), (0x5d, 1)]);
    assert_eq!(hp.trap, [0x1e, 0x14]);
    assert_eq!(hp.locked, None);
    assert!(hp.notifies.contains(&(b"_SB_AC__".to_vec(), 0x80)));
    assert!(hp.notifies.contains(&(b"_SB_PCI0EHC1".to_vec(), 0)));
}

#[derive(Default)]
struct Model<'a> {
    ec: Option<(&'a Namespace<'a>, State)>,
    sleep: u8,
    ec_sleep: u8,
    ec_flags: u8,
    thresholds: [u8; 2],
    locked: Option<Name>,
    post: Vec<u64>,
    smi: Vec<(u64, u64)>,
    trap: Vec<u64>,
    notifies: Vec<(Vec<u8>, u64)>,
}
impl Bindings for Model<'_> {
    fn read(&mut self, path: &[u8]) -> Result<u64> {
        Ok(match path {
            b"TCNT" => 2,
            b"DTCD" => 0,
            b"ADP_" | b"ADID" | b"BATP" => {
                assert_eq!(self.locked, Some(*b"ECMX"));
                u64::from(path == b"ADP_")
            }
            b"DTSE" | b"_SB_PCI0LPCBEC0_ECRG" => 1,
            b"PNHM" => 0x206a7,
            b"OSYS" => 0x07d9,
            b"DTSF" => *self.trap.last().unwrap(),
            b"APMC" | b"CFGD" | b"OSCC" | b"PDC0" | b"PDC1" | b"PDC2" | b"PDC3" | b"PDC4"
            | b"PDC5" | b"PDC6" | b"PDC7" => 0,
            _ => panic!("unexpected read {:?}", std::str::from_utf8(path)),
        })
    }
    fn write(&mut self, path: &[u8], v: u64) -> Result<()> {
        match path {
            b"SLPT" => self.sleep = (self.sleep & 0xf0) | (v as u8 & 0xf),
            b"LB1_" => self.thresholds[0] = v.try_into().unwrap(),
            b"LB2_" => self.thresholds[1] = v.try_into().unwrap(),
            b"DTSF" => self.trap.push(v),
            b"_SB_PCI0LPCBEC0_ACPI" | b"_SB_PCI0LPCBEC0_SLPT" => {
                assert_eq!(self.locked, Some(*b"ECMX"));
                let field = self
                    .ec
                    .unwrap()
                    .0
                    .field(path.last_chunk::<4>().copied().unwrap())?
                    .unwrap();
                assert_eq!((field.region, field.flags), (*b"ECRM", 1));
                let byte = match field.bit / 8 {
                    0x81 => &mut self.ec_sleep,
                    0x82 => &mut self.ec_flags,
                    other => panic!("unexpected EC offset {other}"),
                };
                let shift = field.bit % 8;
                let mask = (((1u16 << field.width) - 1) << shift) as u8;
                *byte = (*byte & !mask) | (((v as u8) << shift) & mask);
            }
            b"SMIF" | b"TRPD" | b"_SB_NFBS" | b"APMC" | b"PWRS" => (),
            _ => panic!("unexpected write {:?}", std::str::from_utf8(path)),
        }
        Ok(())
    }
    fn arity(&self, path: &[u8]) -> Option<usize> {
        Some(match path {
            b"_SB_ODGW"
            | b"_SB_PCI0LPCBEC0_BTDR"
            | b"_SB_PCI0LPCBEC0_RPPC"
            | b"_TZ_INTM"
            | b"_SB_VWAK" => 1,
            b"_SB_SSMI" => 5,
            b"_SB_PCI0LPCBEC0_PWUP" | b"_SB_PCI0POSC" => 2,
            b"_SB_LID__LID"
            | b"_SB_PCI0LPCBEC0_ITLB"
            | b"_TZ_RETD"
            | b"_SB_PCI0LPCBEC0_GACS"
            | b"_SB_PCI0LPCBEC0_GBAP"
            | b"_SB_PCI0RP06NIC_LPON"
            | b"_SB_HST1GHID"
            | b"_SB_PCI0ACELITAL" => 0,
            _ => return None,
        })
    }
    fn call(&mut self, path: &[u8], args: &[u64]) -> Result<Option<u64>> {
        if let Some(method) = path.strip_prefix(b"_SB_PCI0LPCBEC0_")
            && method != b"RPPC"
        {
            let (ns, mut vars) = self.ec.unwrap();
            let index = ns.find(method).unwrap();
            let result = Engine {
                ns,
                vars: &mut vars,
                io: self,
                fuel: 1024,
            }
            .method(index, args, 0)?;
            self.ec = Some((ns, vars));
            return match result {
                Value::Void => Ok(None),
                v => v.number().map(Some),
            };
        }
        match path {
            b"_SB_ODGW" => self.post.push(args[0]),
            b"_SB_SSMI" => self.smi.push((args[0], args[1])),
            b"_SB_LID__LID" => return Ok(Some(1)),
            _ => (),
        }
        Ok(Some(0))
    }
    fn notify(&mut self, path: &[u8], code: u64) -> Result<()> {
        self.notifies.push((path.to_vec(), code));
        Ok(())
    }
    fn mutex(&mut self, path: &[u8], timeout: Option<u16>) -> Result<()> {
        let name = path.last_chunk::<4>().copied().unwrap();
        assert!(matches!(&name, b"BTMX" | b"ECMX"));
        if timeout.is_some() {
            assert_eq!(self.locked.replace(name), None)
        } else {
            assert_eq!(self.locked.take(), Some(name))
        }
        Ok(())
    }
}

#[test]
fn divide_returns_the_quotient_and_preserves_both_targets() {
    for divisor in [3, 0] {
        let mut body = b"\x08REST\x00\x08QUOT\x00\x08VALU\x00".to_vec();
        // Store (Divide (17, divisor, REST, QUOT), VALU)
        let mut code = b"\x70\x78\x0a\x11\x0a".to_vec();
        code.push(divisor);
        code.extend_from_slice(b"RESTQUOTVALU");
        body.extend(method(*b"_PTS", 1, &code));
        let dsdt = table(b"DSDT", &body);
        let mut ns = Namespace::dsdt(&dsdt).unwrap();
        if divisor == 0 {
            assert_eq!(ns.suspend(|| panic!()), Err(Error::Encoding));
            assert_eq!(&ns.state.0[..3], &[0, 0, 0]);
        } else {
            assert_eq!(ns.suspend(|| true), Ok(true));
            assert_eq!(&ns.state.0[..3], &[2, 5, 5]);
        }
    }
}

#[test]
fn integer_width_comes_from_the_dsdt() {
    for revision in [1, 2] {
        let mut body = b"\x08DATA\x00".to_vec();
        body.extend(method(*b"_PTS", 1, b"\x72\x0c\xff\xff\xff\xff\x01DATA"));
        let mut dsdt = table(b"DSDT", &body);
        dsdt[8] = revision;
        dsdt[9] = dsdt[9].wrapping_add(2 - revision);
        let mut ns = Namespace::dsdt(&dsdt).unwrap();
        ns.suspend(|| true).unwrap();
        assert_eq!(ns.state.0[0], if revision == 1 { 0 } else { 1 << 32 });
    }
}

#[test]
fn changed_control_flow_is_checked_again_before_the_next_suspend() {
    let mut body = b"\x08FLAG\x00".to_vec();
    // If (FLAG) { Store (Arg0, SLPT) } Else { Store (One, FLAG) }
    body.extend(method(
        *b"_PTS",
        1,
        b"\xa0\x0bFLAG\x70\x68SLPT\xa1\x07\x70\x01FLAG",
    ));
    let dsdt = table(b"DSDT", &body);
    let mut ns = Namespace::dsdt(&dsdt).unwrap();
    assert_eq!(ns.suspend(|| true), Ok(true));
    assert_eq!(ns.suspend(|| panic!()), Err(Error::Unbound(*b"SLPT")));
    assert_eq!(ns.state.0[0], 1);
}

#[test]
#[ignore = "set DEADOS_HP_DSDT to the F.22 capture with its FACP sibling"]
fn captured_nvs_ranges() {
    let bytes = std::fs::read(std::env::var("DEADOS_HP_DSDT").unwrap()).unwrap();
    let ns = Namespace::dsdt(&bytes).unwrap();
    let program = EcPower::parse(&bytes, &ns).unwrap();
    let facp = std::env::var("DEADOS_HP_DSDT").unwrap();
    let fadt = std::fs::read(std::path::Path::new(&facp).with_file_name("FACP")).unwrap();
    let layout = crate::power::firmware::Layout::discover(&fadt, program.hp_region(), |a, b| {
        0xbc947000 <= a && b <= 0xbcf78000
    })
    .unwrap();
    assert_eq!(layout.facs, 0xbcf41000);
    assert_eq!(layout.hp_base, 0xbcf66e18);
}
