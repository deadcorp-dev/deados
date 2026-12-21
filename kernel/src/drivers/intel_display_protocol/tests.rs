mod mirror;

use super::*;
use crate::graphics::adapter::Head;
use core::cell::Cell;

const STOLEN: u32 = 0xbda0_0000;

#[test]
fn elitebook_host_bridge_requires_both_locked_boundaries() {
    // Read-only PCI configuration observations on the 8460p, BIOS F.22.
    let profile = [0xbda0_0001, 0xbd80_0001, 0xbfa0_0001];
    let check = |[data, table, limit]: [u32; 3]| graphics_base(0x0209, data, table, limit);
    assert_eq!(check(profile), Some(STOLEN));
    for i in 0..3 {
        let mut bad = profile;
        bad[i] ^= 1;
        assert_eq!(check(bad), None);
        bad[i] = profile[i] + (1 << 20);
        assert_eq!(check(bad), None);
    }
    assert_eq!(graphics_base(0x209, 1, 0, 0), None);
    assert_eq!(graphics_base(0x209, 0xfff00001, 0xffd00001, 0), None);
    assert_eq!(
        graphics_base(0x208, profile[0], profile[1], profile[2]),
        None
    );
}

#[test]
fn probe_details_survive_fallback_without_writing_the_device() {
    for p in [0, 0x1000] {
        let mut m = Model::new(p);
        let info = inspect(&&m, STOLEN);
        assert_eq!(info.pipe, 1 + (p >> 12));
        assert_eq!(info.panel, [1366, 768]);
        assert_eq!(info.linear_pages, 1032);
        assert!(info.scratch.candidate().is_some());
        // A 3 MiB firmware mapping alone cannot back the native stride.
        m.reject = Some((GTT + 768 * 4, 0));
        let info = inspect(&&m, STOLEN);
        assert_eq!(info.linear_pages, 768);
        assert_eq!(m.probe().err(), Some("incomplete linear graphics mapping"));
        m.reject = Some((LVDS, 0));
        let info = inspect(&&m, STOLEN);
        assert_eq!((info.pipe, info.panel), (0, [0; 2]));
        assert_eq!(m.writes.get(), 0);
    }
}

#[test]
fn firmware_dummy_pages_prevent_scratch_use_but_leave_scanout_available() {
    let mut m = Model::new(0);
    // Both models occupy the entire old 64..65 MiB window. Only the
    // second has a gap later. Neither should affect the panel probe.
    for limit in [512, 128] {
        m.mapped_until = limit << 20;
        let info = inspect(&&m, STOLEN);
        assert_eq!((info.pipe, info.panel), (1, [1366, 768]));
        assert_eq!(info.linear_pages, 1032);
        if limit == 512 {
            assert_eq!(info.scratch, Survey::Repeated);
        } else {
            assert!(info.scratch.candidate().is_some());
        }
        assert!(m.probe().is_ok());
        assert_eq!(m.writes.get(), 0);
    }
}

fn firmware() -> Layout {
    Layout::new(1024, 768, 4096, Format::Bgrx).unwrap()
}

// Writes to stride/position are pending until both triggers and the
// next vertical blank. Readback uses the latched image in this model.
struct Model {
    pipe: u32,
    pwm: Cell<u32>,
    period: Cell<u32>,
    duty: Cell<u32>,
    active: Cell<Image>,
    pending: Cell<Image>,
    armed: Cell<u8>,
    line: Cell<u32>,
    ticks: Cell<u64>,
    writes: Cell<u32>,
    stalled: Cell<bool>,
    discard: Cell<bool>,
    reject: Option<(u32, u32)>,
    mapped_until: u32,
}
impl Model {
    fn new(pipe: u32) -> Self {
        let boot = Image {
            source: source((1024, 768)),
            pitch: 4096,
            position: 171 << 16,
            window: 1024 << 16 | 768,
        };
        Self {
            pipe,
            pwm: Cell::new(ENABLE),
            period: Cell::new(648 << 16),
            duty: Cell::new(324),
            active: Cell::new(boot),
            pending: Cell::new(boot),
            armed: Cell::new(0),
            line: Cell::new(120),
            ticks: Cell::new(0),
            writes: Cell::new(0),
            stalled: Cell::new(false),
            discard: Cell::new(false),
            reject: None,
            mapped_until: 0,
        }
    }
    fn probe(&self) -> Result<Panel<&Self>, &'static str> {
        Panel::probe(self, firmware(), STOLEN, 100_000)
    }
}
impl Registers for &Model {
    fn ticks(&self) -> u64 {
        self.ticks.set(self.ticks.get() + 1);
        self.ticks.get()
    }
    fn read(&self, reg: u32) -> u32 {
        if let Some((at, value)) = self.reject
            && at == reg
        {
            return value;
        }
        let p = self.pipe;
        if reg == LINE + p {
            if !self.stalled.get() {
                let next = (self.line.get() + 1) % 788;
                self.line.set(next);
                if next == 768 && self.armed.get() != 0 {
                    assert_eq!(self.armed.replace(0), 7);
                    if !self.discard.replace(false) {
                        self.active.set(self.pending.get());
                    }
                }
            }
            return self.line.get();
        }
        if (GTT + 0x8000..GTT + 0x80000).contains(&reg) {
            let address = (reg - GTT) / 4 * 4096;
            return if address < self.mapped_until {
                STOLEN | 3
            } else {
                0
            };
        }
        if reg >= GTT {
            assert!(reg < GTT + 1032 * 4);
            return STOLEN + (reg - GTT) * 1024 | 3;
        }
        let a = self.active.get();
        for (addr, value) in [
            (CPU_PWM, ENABLE | ((p >> 12) << 29)),
            (CPU_DUTY, self.duty.get()),
            (PCH_PWM, self.pwm.get()),
            (PCH_PERIOD_DUTY, self.period.get()),
            (LVDS, ENABLE | ((p >> 12) << 29)),
            (PIPE + p, RUNNING),
            (0x41000, ENABLE),
            (HTOTAL + p, 1465 << 16 | 1365),
            (VTOTAL + p, 787 << 16 | 767),
            (FITTER + p / 2, ENABLE),
            (PLANE + p, ENABLE | 6 << 26),
            (POSITION + p / 2, a.position),
            (WINDOW + p / 2, a.window),
            (SOURCE + p, a.source),
            (PITCH + p, a.pitch),
        ] {
            if reg == addr {
                return value;
            }
        }
        0
    }
    fn write(&mut self, reg: u32, v: u32) {
        if reg == CPU_DUTY || reg == PCH_PERIOD_DUTY {
            self.writes.set(self.writes.get() + 1);
            if !self.discard.replace(false) {
                if reg == CPU_DUTY {
                    self.duty.set(v);
                } else {
                    self.period.set(v);
                }
            }
            return;
        }
        assert!((1..160).contains(&self.line.get()));
        self.writes.set(self.writes.get() + 1);
        let mut a = self.pending.get();
        let p = self.pipe;
        if reg == PITCH + p {
            a.pitch = v;
        } else if reg == SURFACE + p {
            assert_eq!(v, 0);
            self.armed.set(self.armed.get() | 1);
        } else if reg == POSITION + p / 2 {
            a.position = v;
        } else if reg == WINDOW + p / 2 {
            a.window = v;
            self.armed.set(self.armed.get() | 2);
        } else if reg == SOURCE + p {
            a.source = v;
            self.armed.set(self.armed.get() | 4);
        } else {
            panic!("unexpected register {reg:x}");
        }
        self.pending.set(a);
    }
}

#[test]
fn brightness_changes_only_the_active_duty_and_stops_with_the_head() {
    for pipe in [0, 0x1000] {
        let m = Model::new(pipe);
        let mut h = Head::start(m.probe().unwrap(), firmware()).unwrap();
        assert_eq!(h.brightness(None), Some(50));
        assert_eq!(m.writes.get(), 0);
        assert_eq!(h.brightness(Some(true)), Some(55));
        assert_eq!(m.duty.get(), 356);
        assert_eq!(m.period.get(), 648 << 16);
        m.discard.set(true);
        assert_eq!(h.brightness(Some(true)), None);
        assert_eq!(h.brightness(None), Some(55));
        assert!(h.switch(PANEL));
        for _ in 0..22 {
            h.brightness(Some(false)).unwrap();
        }
        assert_eq!(h.brightness(None), Some(5));
        assert_eq!(m.duty.get(), 32);
        for _ in 0..22 {
            h.brightness(Some(true)).unwrap();
        }
        assert_eq!(m.duty.get(), 648);
        m.pwm.set(ENABLE | 1 << 30);
        m.period.set(648 << 16 | 324);
        assert_eq!(h.brightness(Some(false)), Some(45));
        assert_eq!(m.period.get(), 648 << 16 | 292);
        assert_eq!(m.duty.get(), 648);
        assert!(h.stop());
        assert_eq!(h.brightness(Some(false)), None);
    }
}

#[test]
fn blank_restores_exact_duty_across_mode_switches_and_shutdown() {
    for override_pwm in [false, true] {
        let m = Model::new(0);
        let (duty, upper) = if override_pwm {
            m.pwm.set(ENABLE | 1 << 30);
            (&m.period, 648 << 16)
        } else {
            (&m.duty, 0)
        };
        duty.set(upper | 0x22a);
        let mut h = Head::start(m.probe().unwrap(), firmware()).unwrap();
        assert_eq!(h.set_blank(true), Some(true));
        assert_eq!(duty.get(), upper);
        assert_eq!(h.brightness(Some(true)), None);
        assert_eq!(h.set_blank(true), Some(true));
        assert_eq!(m.writes.get(), 1);
        assert!(h.switch(PANEL));
        assert_eq!(h.set_blank(false), Some(true));
        assert_eq!(duty.get(), upper | 0x22a);
        assert_eq!(h.set_blank(true), Some(true));
        assert!(h.stop());
        assert_eq!(duty.get(), upper | 0x22a);
        assert_eq!(h.set_blank(true), None);
    }
}

#[test]
fn blank_retries_failed_writes_without_overwriting_firmware_changes() {
    let m = Model::new(0);
    let mut panel = m.probe().unwrap();
    m.duty.set(0);
    assert_eq!(panel.set_blank(true), Some(false));
    assert_eq!(panel.set_blank(false), Some(true));
    assert_eq!(m.writes.get(), 0);
    m.duty.set(239);
    m.discard.set(true);
    assert_eq!(panel.set_blank(true), Some(false));
    assert_eq!(panel.set_blank(true), Some(true));
    m.period.set(600 << 16);
    assert_eq!(panel.set_blank(false), Some(false));
    assert_eq!(m.writes.get(), 2);
    m.period.set(648 << 16);
    m.discard.set(true);
    assert_eq!(panel.set_blank(false), Some(false));
    assert_eq!(panel.set_blank(false), Some(true));
    assert_eq!(m.duty.get(), 239);
    assert_eq!(panel.set_blank(true), Some(true));
    m.duty.set(520);
    assert_eq!(panel.set_blank(false), Some(true));
    assert_eq!(m.duty.get(), 520);
}

#[test]
fn brightness_refuses_invalid_or_inactive_pwm() {
    for bad in [
        (PCH_PWM, 0),
        (PCH_PWM, ENABLE | 1 << 29),
        (CPU_PWM, ENABLE | 1 << 25),
        (CPU_PWM, ENABLE | 1 << 29),
        (CPU_DUTY, 0),
        (CPU_DUTY, 649),
        (PCH_PERIOD_DUTY, 0),
    ] {
        let mut m = Model::new(0);
        m.reject = Some(bad);
        assert_eq!(m.probe().unwrap().brightness(Some(true)), None);
        assert_eq!(m.writes.get(), 0);
    }
}

#[test]
fn padded_panel_on_both_pipes_restores_firmware_on_stop() {
    for p in [0, 0x1000] {
        let m = Model::new(p);
        let before = m.active.get();
        let mut h = Head::start(m.probe().unwrap(), firmware()).unwrap();
        assert_eq!(h.layout(PANEL).unwrap().pitch(), 5504);
        assert_eq!(
            h.registry().enumerate().next().unwrap().framebuffer_bytes,
            1032 * 4096
        );
        assert!(!h.switch_source(PANEL));
        assert!(!h.switch((1367, 768)));
        assert_eq!(m.writes.get(), 0);
        assert!(h.switch(PANEL));
        assert_eq!(h.current(), h.target());
        assert_eq!(m.active.get().window, 1366 << 16 | 768);
        assert_eq!(m.active.get().position, 0);
        assert_eq!(m.active.get().pitch, 5504);
        assert_eq!(m.active.get().source, 1365 << 16 | 767);
        assert!(h.switch(PANEL));
        assert_eq!(m.writes.get(), 5);
        assert!(h.switch((800, 600)));
        assert_eq!(h.target(), firmware());
        assert!(m.active.get() == before);
        assert!(h.switch(PANEL));
        assert!(h.stop());
        assert!(m.active.get() == before);
        assert_eq!(m.writes.get(), 20);
        assert!(h.registry().path().is_none());
    }
}

#[test]
fn unsupported_paths_and_missing_last_page_never_write() {
    for reject in [
        (LVDS, 0),
        (PIPE, ENABLE),
        (PIPE + 0x1000, RUNNING),
        (PIPE, RUNNING | 1 << 21),
        (HTOTAL, 1023),
        (VTOTAL, 767 - 1),
        (PITCH, 8192),
        (SOURCE, 0),
        (FITTER, 0),
        (WINDOW, 0),
        (PLANE, ENABLE | 6 << 26 | 1 << 10),
        (PLANE, ENABLE | 14 << 26),
        (OFFSET, 64),
        (SURFACE, 4096),
        (LIVE, 4096),
        (0x43208, ENABLE),
        (0x45108, ENABLE),
        (0x44040, 1),
        (GTT, STOLEN | 0x11),
        (GTT + 1031 * 4, 0),
        (GTT + 768 * 4, STOLEN | 1),
    ] {
        let mut m = Model::new(0);
        m.reject = Some(reject);
        assert!(m.probe().is_err(), "{reject:x?}");
        assert_eq!(m.writes.get(), 0);
    }
}

#[test]
fn missed_latch_rolls_back_without_publishing_requested_mode() {
    let m = Model::new(0);
    let mut h = Head::start(m.probe().unwrap(), firmware()).unwrap();
    m.discard.set(true);
    assert!(!h.switch(PANEL));
    assert_eq!(h.registry().path().unwrap().primary, firmware());
    assert_eq!(m.writes.get(), 10);
    assert!(h.switch(PANEL));
    m.discard.set(true);
    assert!(!h.switch((1024, 768)));
    assert_eq!(h.registry().path().unwrap().primary.dimensions(), PANEL);
    assert!(h.stop());
}

#[test]
fn stopped_scanout_times_out_without_touching_registers() {
    let m = Model::new(0);
    m.stalled.set(true);
    assert!(m.probe().is_err());
    m.stalled.set(false);
    let mut h = Head::start(m.probe().unwrap(), firmware()).unwrap();
    m.line.set(300);
    m.stalled.set(true);
    assert!(!h.switch(PANEL));
    assert_eq!(m.writes.get(), 0);
    assert_eq!(h.registry().path().unwrap().primary, firmware());
}
