//! Process classes and the variable-priority portion of the NT scheduling table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum PriorityClass {
    Idle = 0x40,
    BelowNormal = 0x4000,
    Normal = 0x20,
    AboveNormal = 0x8000,
    High = 0x80,
}

impl PriorityClass {
    pub fn from_flags(flags: u32) -> Option<Self> {
        // Windows 26100 picks the lowest requested class. Our tokens lack
        // SeIncreaseBasePriorityPrivilege, so REALTIME resolves to HIGH.
        for class in [
            Self::Idle,
            Self::BelowNormal,
            Self::Normal,
            Self::AboveNormal,
            Self::High,
        ] {
            if flags & class as u32 != 0 {
                return Some(class);
            }
        }
        (flags & 0x100 != 0).then_some(Self::High)
    }

    pub fn inherited(self) -> Self {
        match self {
            Self::Idle | Self::BelowNormal => self,
            _ => Self::Normal,
        }
    }

    pub fn base(self) -> u8 {
        match self {
            Self::Idle => 4,
            Self::BelowNormal => 6,
            Self::Normal => 8,
            Self::AboveNormal => 10,
            Self::High => 13,
        }
    }

    pub fn thread_level(self, relative: i32) -> Option<u8> {
        match relative {
            -15 => Some(1),
            -2..=2 => Some((i32::from(self.base()) + relative) as u8),
            15 => Some(15),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PriorityClass::*;

    #[test]
    fn variable_priorities_preserve_idle_and_time_critical_endpoints() {
        for (class, levels) in [
            (Idle, [1, 2, 3, 4, 5, 6, 15]),
            (BelowNormal, [1, 4, 5, 6, 7, 8, 15]),
            (Normal, [1, 6, 7, 8, 9, 10, 15]),
            (AboveNormal, [1, 8, 9, 10, 11, 12, 15]),
            (High, [1, 11, 12, 13, 14, 15, 15]),
        ] {
            assert_eq!(
                [-15, -2, -1, 0, 1, 2, 15].map(|r| class.thread_level(r)),
                levels.map(Some)
            );
            assert_eq!(class.thread_level(3), None);
            assert_eq!(class.thread_level(-3), None);
        }
    }
}
