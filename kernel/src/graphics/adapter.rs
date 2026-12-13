//! Boot-local adapter identities and the active source-to-target path.
//! Only the display owner holds an aperture. Enumeration never returns its base.
use super::surface::{Format, Layout};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub enum Kind {
    BasicDisplay = 1,
    StandardVga = 2,
    BasicRender = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Adapter {
    pub kind: Kind,
    pub framebuffer_bytes: u64,
}

impl Adapter {
    pub fn luid(self) -> u64 {
        // Reserved graphics namespace. Stable over mode changes and restart.
        0x4746_5800_0000_0000 | self.kind as u64
    }

    pub fn software_render(self) -> bool {
        self.kind == Kind::BasicRender
    }
}

#[derive(Default)]
pub struct Registry {
    entries: [Option<Adapter>; 3],
    path: Option<Path>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Path {
    pub adapter: u64,
    pub source: u32,
    pub target: u32,
    pub primary: Layout,
}

impl Registry {
    pub fn capacity(&self) -> usize {
        self.entries.len()
    }

    pub fn enumerate(&self) -> impl Iterator<Item = Adapter> + '_ {
        self.entries.iter().flatten().copied()
    }

    pub fn register(&mut self, adapter: Adapter) -> bool {
        if adapter.software_render() != (adapter.framebuffer_bytes == 0)
            || self.enumerate().any(|a| a.luid() == adapter.luid())
        {
            return false;
        }
        let Some(slot) = self.entries.iter_mut().find(|e| e.is_none()) else {
            return false;
        };
        *slot = Some(adapter);
        true
    }

    pub fn path(&self) -> Option<Path> {
        self.path
    }

    pub fn shutdown(&mut self) {
        *self = Self::default();
    }
}

pub trait Miniport {
    fn adapter(&self) -> Adapter;
    fn mode(&self, index: usize) -> Option<Layout>;
    /// Success requires readback of geometry, stride and format.
    fn program(&mut self, mode: Layout) -> bool;
}

pub struct BasicDisplay(pub Layout);

impl Miniport for BasicDisplay {
    fn adapter(&self) -> Adapter {
        Adapter {
            kind: Kind::BasicDisplay,
            framebuffer_bytes: self.0.bytes() as u64,
        }
    }
    fn mode(&self, index: usize) -> Option<Layout> {
        (index == 0).then_some(self.0)
    }
    fn program(&mut self, mode: Layout) -> bool {
        mode == self.0
    }
}

/// A miniport has exclusive ownership of the boot source. The registry
/// publishes a path only after successful programming or rollback.
pub struct Head<M> {
    port: M,
    boot: Layout,
    current: Layout,
    registry: Registry,
}

impl<M: Miniport> Head<M> {
    pub fn start(port: M, boot: Layout) -> Option<Self> {
        let adapter = port.adapter();
        let mut head = Self {
            port,
            boot,
            current: boot,
            registry: Registry::default(),
        };
        if !head.registry.register(adapter) || head.layout(boot.dimensions()) != Some(boot) {
            return None;
        }
        head.registry.register(Adapter {
            kind: Kind::BasicRender,
            framebuffer_bytes: 0,
        });
        head.publish(boot);
        Some(head)
    }

    fn publish(&mut self, mode: Layout) {
        self.current = mode;
        self.registry.path = Some(Path {
            adapter: self.port.adapter().luid(),
            source: 0,
            target: 0,
            primary: mode,
        });
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn current(&self) -> Layout {
        self.current
    }

    pub fn mode(&self, index: usize) -> Option<Layout> {
        // A stopped miniport must be started again before programming.
        self.registry.enumerate().next()?;
        let layout = self.port.mode(index)?;
        (layout.format() == Format::Bgrx
            && layout.bytes() as u64 <= self.port.adapter().framebuffer_bytes)
            .then_some(layout)
    }

    pub fn layout(&self, size: (u32, u32)) -> Option<Layout> {
        (0..)
            .map_while(|i| self.mode(i))
            .find(|m| m.dimensions() == size)
    }

    pub fn switch(&mut self, size: (u32, u32)) -> bool {
        let Some(mode) = self.layout(size) else {
            return false;
        };
        if self.registry.path.is_some() && self.current == mode {
            return true;
        }
        self.registry.path = None;
        if self.port.program(mode) {
            self.publish(mode);
            return true;
        }
        if self.port.program(self.current) {
            self.publish(self.current);
        }
        // On double failure block MMIO. A later switch may reestablish it.
        false
    }

    pub fn stop(&mut self) -> bool {
        let restored = self.switch(self.boot.dimensions());
        self.registry.shutdown();
        restored
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mode(width: u32) -> Layout {
        Layout::new(width, 600, width as usize * 4, Format::Bgrx).unwrap()
    }
    struct Port(u32);
    impl Miniport for Port {
        fn adapter(&self) -> Adapter {
            Adapter {
                kind: Kind::StandardVga,
                framebuffer_bytes: mode(1024).bytes() as u64,
            }
        }
        fn mode(&self, i: usize) -> Option<Layout> {
            [mode(800), mode(1024), mode(1280)].get(i).copied()
        }
        fn program(&mut self, _: Layout) -> bool {
            let ready = self.0 == 0;
            self.0 = self.0.saturating_sub(1);
            ready
        }
    }

    #[test]
    fn firmware_padded_pitch_and_renderer_registration() {
        let padded = Layout::new(800, 600, 4096, Format::Bgrx).unwrap();
        let mut h = Head::start(BasicDisplay(padded), padded).unwrap();
        let display = h.port.adapter();
        assert_eq!(h.registry.enumerate().count(), 2);
        assert!(h.registry.enumerate().nth(1).unwrap().software_render());
        assert!(!h.registry.register(display));
        assert!(!h.switch((1024, 600)));
        assert_eq!(h.registry.path().unwrap().primary, padded);
        assert!(h.stop());
        assert_eq!(h.registry.enumerate().count(), 0);
        assert!(!h.switch((800, 600)));
        assert!(h.registry.path().is_none());
        let h = Head::start(BasicDisplay(padded), padded).unwrap();
        assert_eq!(h.registry.path().unwrap().adapter, display.luid());
        assert!(Head::start(BasicDisplay(padded), mode(800)).is_none());
    }

    #[test]
    fn rollback_and_recovery_only_publish_confirmed_paths() {
        let mut h = Head::start(Port(1), mode(800)).unwrap();
        assert!(h.mode(2).is_none());
        assert!(!h.switch((1280, 600)));
        assert!(!h.switch((1024, 600)));
        assert_eq!(h.registry.path().unwrap().primary, mode(800));
        h.port.0 = 2;
        assert!(!h.switch((1024, 600)));
        assert_eq!(h.registry.path(), None);
        assert!(h.switch((1024, 600)));
        assert_eq!(h.current(), mode(1024));
        assert!(h.stop());
        assert_eq!(h.current(), mode(800));
    }
}
