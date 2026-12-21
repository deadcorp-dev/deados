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
    assert_eq!(ns.suspend(|| false, |_| panic!()), Ok(false));
    assert_eq!(ns.state.0[0], 0);
    assert_eq!(ns.suspend(|| true, |_| panic!()), Ok(true));
    assert_eq!(ns.state.0[0], 4);
    assert_eq!(ns.suspend(|| true, |_| panic!()), Ok(true));
    assert!(matches!(ns.extend(&ssdt), Err(Error::Duplicate)));
}

#[test]
fn timed_hooks_only_wait_during_the_real_transition() {
    let mut body = b"\x5b\x01LOCK\x00".to_vec();
    body.extend(method(
        *b"_PTS",
        1,
        b"\x5b\x23LOCK\xff\xff\x5b\x21\x0a\x32\x5b\x27LOCK",
    ));
    body.extend(method(*b"_WAK", 1, b"\x5b\x21\x01\xa4\x12\x04\x02\x00\x00"));
    let dsdt = table(b"DSDT", &[]);
    let ssdt = table(b"SSDT", &body);
    let mut ns = Namespace::dsdt(&dsdt).unwrap().extend(&ssdt).unwrap();
    let mut waits = Vec::new();
    assert_eq!(ns.check_s3(), Ok(()));
    assert_eq!(ns.suspend(|| false, |us| waits.push(us)), Ok(false));
    assert_eq!(waits, [50]);
    waits.clear();
    assert_eq!(ns.suspend(|| true, |us| waits.push(us)), Ok(true));
    assert_eq!(waits, [50, 1]);
}

#[test]
fn private_mutex_and_stall_limits_are_checked_before_entry() {
    let dsdt = table(b"DSDT", &[]);
    for (code, error) in [
        (&b"\x5b\x21\x0a\x65"[..], Error::Limit),
        (b"\x5b\x23LOCK\xff\xff", Error::Type),
        (b"\x5b\x27LOCK", Error::Type),
        (b"\x5b\x23LOCK\xff\xff\x5b\x27OTHR", Error::Type),
        (b"\x5b\x23LOCK\xff\xff\x5b\x23LOCK\xff\xff", Error::Type),
        (b"\x5b\x23LOCK\x00\x00", Error::Type),
        (b"\x5b\x23MISS\xff\xff", Error::Unbound(*b"MISS")),
    ] {
        let mut body = b"\x5b\x01LOCK\x00\x5b\x01OTHR\x00".to_vec();
        body.extend(method(*b"_PTS", 1, b"\x5b\x21\x01"));
        let mut wake = code.to_vec();
        wake.extend_from_slice(b"\xa4\x12\x04\x02\x00\x00");
        body.extend(method(*b"_WAK", 1, &wake));
        let ssdt = table(b"SSDT", &body);
        let mut ns = Namespace::dsdt(&dsdt).unwrap().extend(&ssdt).unwrap();
        assert_eq!(ns.suspend(|| panic!(), |_| panic!()), Err(error));
    }
    for bad in [b"\x5b\x01_GL_\x00", b"\x5b\x01LOCK\x01"] {
        let ssdt = table(b"SSDT", bad);
        assert!(Namespace::dsdt(&dsdt).unwrap().extend(&ssdt).is_err());
    }
    for count in [10, 11] {
        let body = method(*b"_PTS", 1, &b"\x5b\x21\x0a\x64".repeat(count));
        let ssdt = table(b"SSDT", &body);
        let mut ns = Namespace::dsdt(&dsdt).unwrap().extend(&ssdt).unwrap();
        let mut waited = 0;
        let result = ns.suspend(|| true, |us| waited += u32::from(us));
        if count == 10 {
            assert_eq!(result, Ok(true));
            assert_eq!(waited, 1000);
        } else {
            assert_eq!(result, Err(Error::Limit));
            assert_eq!(waited, 0);
        }
    }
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
        assert_eq!(ns.suspend(|| panic!(), |_| panic!()), Err(err));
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
    let thermal = Thermal::parse(&ns, &program).unwrap();
    for counter in 0..=u8::MAX {
        let n = u32::from(counter);
        let rpm = if n == 0 { 0 } else { (245760 + n / 2) / n };
        assert_eq!(thermal.fan_rpm(counter), Ok(rpm));
    }
    assert_eq!(thermal.probe_wake(), Ok(0x1f));
    assert_eq!(probe_smi(&ns), Ok(4));
    let service = smi::Service::parse(&ns).unwrap();
    let request = [0x5d, 3, 0, 0, 0];
    for busy in [[u16::MAX, 0], [0, u16::MAX]] {
        assert_eq!(service.simulate(&request, busy, 1), Err(Error::Limit));
        // A timeout cannot leak the private mutex into the next request.
        assert_eq!(service.simulate(&request, [0, 0], u32::MAX), Ok(u32::MAX));
    }
    for i in 0..5 {
        let mut invalid = request;
        invalid[i] ^= 1;
        assert_eq!(service.simulate(&invalid, [0, 0], 0), Err(Error::Type));
    }
    let mut hp = Model {
        service: Some(&service),
        thermal: Some(&thermal),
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
    let wake = hp.wake.as_ref().unwrap();
    assert_eq!(wake.pending, 31);
    assert_eq!(wake.notifications, 10);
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

#[test]
#[ignore = "set DEADOS_HP_DSDT to a local binary HP 161C F.22 table"]
fn changed_service_layout_and_trigger_are_refused_independently_of_lid() {
    let source = std::fs::read(std::env::var("DEADOS_HP_DSDT").unwrap()).unwrap();
    // Alter one declaration or instruction and repair the ACPI checksum.
    for pattern in [
        &b"\x5b\x01MSMI\x00"[..],
        b"\x5b\x80PMIO\x01\x0b\x00\x04\x0a\x80",
        b"APMS\x01",
        b"SSMP\x08",
        b"EDX_\x20",
        b"GSWS\x01",
        b"SSMP\x5b\x21\x0a\x32",
        b"\x70\x0a\xf3",
    ] {
        let mut bytes = source.clone();
        let mut matches = source
            .windows(pattern.len())
            .enumerate()
            .filter(|(_, w)| *w == pattern);
        let pos = matches.next().unwrap().0 + pattern.len() - 1;
        assert!(matches.next().is_none());
        bytes[pos] ^= 1;
        bytes[9] = bytes[9].wrapping_sub(bytes.iter().copied().fold(0u8, u8::wrapping_add));
        let ns = Namespace::dsdt(&bytes).unwrap();
        assert!(probe_smi(&ns).is_err(), "{pattern:?}");
        assert!(ns.lid().unwrap().unwrap().open(true));
        assert_eq!(ns.sleep_types(5), Some([7, 7]));
    }
}

#[derive(Default)]
struct Model<'a> {
    thermal: Option<&'a Thermal<'a>>,
    wake: Option<thermal::Wake>,
    ec: Option<(&'a Namespace<'a>, State)>,
    sleep: u8,
    ec_sleep: u8,
    ec_flags: u8,
    thresholds: [u8; 2],
    locked: Option<Name>,
    post: Vec<u64>,
    service: Option<&'a smi::Service<'a>>,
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
            b"_TZ_RETD" => {
                assert!(self.wake.is_none());
                self.wake = Some(self.thermal.unwrap().reset()?);
                return Ok(None);
            }
            b"_TZ_INTM" => {
                assert_eq!(args, [1]);
                self.thermal
                    .unwrap()
                    .initialize(self.wake.as_mut().unwrap(), args[0])?;
                return Ok(None);
            }
            b"_SB_ODGW" => self.post.push(args[0]),
            b"_SB_SSMI" => {
                let result = self.service.unwrap().simulate(args, [2, 3], 0xcafe)?;
                self.smi.push((args[0], args[1]));
                return Ok(Some(u64::from(result)));
            }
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
            assert_eq!(ns.suspend(|| panic!(), |_| panic!()), Err(Error::Encoding));
            assert_eq!(&ns.state.0[..3], &[0, 0, 0]);
        } else {
            assert_eq!(ns.suspend(|| true, |_| panic!()), Ok(true));
            assert_eq!(&ns.state.0[..3], &[2, 5, 5]);
        }
    }
}

#[test]
fn indexed_stores_and_loops_are_private_until_resume() {
    // Three integers with only the first initialized. Fill all slots and
    // return from the middle of a second loop on the first iteration.
    let mut body = b"\x08LIST\x12\x03\x03\x01\x08LAST\x00".to_vec();
    body.extend(method(
        *b"_PTS",
        1,
        b"\x70\x00\x60\xa2\x10\x95\x60\x0a\x03\x70\x68\x88LIST\x60\x00\x75\x60",
    ));
    body.extend(method(
        *b"_WAK",
        1,
        b"\x70\x83\x88LIST\x0a\x02\x00LAST\xa2\x08\x01\xa4\x12\x04\x02\x00\x00",
    ));
    let dsdt = table(b"DSDT", &[]);
    let ssdt = table(b"SSDT", &body);
    let mut ns = Namespace::dsdt(&dsdt).unwrap().extend(&ssdt).unwrap();
    let list = ns.first_element;
    let initial = ns.state;
    assert_eq!(ns.suspend(|| false, |_| panic!()), Ok(false));
    assert_eq!(ns.state.0, initial.0);
    assert_eq!(ns.state.1, initial.1);
    assert_eq!(ns.suspend(|| true, |_| panic!()), Ok(true));
    assert_eq!(&ns.state.0[list..], &[3, 3, 3]);
    assert_eq!(ns.state.0[1], 3);
}

#[test]
fn package_elements_share_the_namespace_limit() {
    let dsdt = table(b"DSDT", &[]);
    for (body, error) in [
        (&b"\x08LIST\x12\x02\x40"[..], Error::Limit),
        (b"\x08LIST\x12\x02\x3f\x08NEXT\x00", Error::Limit),
        (b"\x08LIST\x12\x04\x01\x01\x01", Error::Encoding),
        (b"\x08LIST\x12\x03\x02\x0a", Error::Truncated),
        (
            b"\x08LIST\x12\x05\x01\x12\x02\x01",
            Error::Unsupported(0x12),
        ),
    ] {
        let ssdt = table(b"SSDT", body);
        assert_eq!(
            Namespace::dsdt(&dsdt).unwrap().extend(&ssdt).err(),
            Some(error)
        );
    }
    let ssdt = table(b"SSDT", b"\x08LIST\x12\x02\x3f");
    let ns = Namespace::dsdt(&dsdt).unwrap().extend(&ssdt).unwrap();
    assert_eq!(ns.first_element, ns.count);
}

#[test]
fn invalid_package_access_or_runaway_loop_cancels_sleep() {
    for (code, err) in [
        (&b"\xa2\x02\x01"[..], Error::Limit),
        (b"\x75\x60", Error::Type),
        (b"\x70\x83\x88LIST\x01\x00\x60", Error::Type),
        (b"\x70\x01\x88LIST\x0a\x02\x00", Error::Encoding),
        (b"\x70\x01\x88LIST\x00\x61", Error::Encoding),
    ] {
        let mut body = b"\x08LIST\x12\x02\x02".to_vec();
        body.extend(method(*b"_PTS", 1, code));
        let dsdt = table(b"DSDT", &[]);
        let ssdt = table(b"SSDT", &body);
        let mut ns = Namespace::dsdt(&dsdt).unwrap().extend(&ssdt).unwrap();
        assert_eq!(ns.suspend(|| panic!(), |_| panic!()), Err(err));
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
        ns.suspend(|| true, |_| panic!()).unwrap();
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
    assert_eq!(ns.suspend(|| true, |_| panic!()), Ok(true));
    assert_eq!(
        ns.suspend(|| panic!(), |_| panic!()),
        Err(Error::Unbound(*b"SLPT"))
    );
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
