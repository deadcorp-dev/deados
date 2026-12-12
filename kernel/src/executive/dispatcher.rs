//! Dispatcher object signal state. The executive owner serializes a complete
//! readiness check and acquisition, including multi-object waits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Event,
    Mutex,
    Semaphore,
    Timer,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    WrongKind,
    InvalidCount,
    Limit,
    NotOwner,
    RecursionLimit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Event {
        manual: bool,
        signaled: bool,
    },
    Mutex {
        owner: Option<u32>,
        depth: u32,
        abandoned: bool,
    },
    Semaphore {
        count: i32,
        limit: i32,
    },
    Timer {
        manual: bool,
        signaled: bool,
        deadline: Option<u64>,
        period: u64,
    },
}

impl State {
    pub fn event(manual: bool, signaled: bool) -> Self {
        Self::Event { manual, signaled }
    }
    pub fn timer(manual: bool) -> Self {
        Self::Timer {
            manual,
            signaled: false,
            deadline: None,
            period: 0,
        }
    }
    pub fn set_timer(&mut self, due: u64, interval: u64) -> Result<(), Error> {
        let Self::Timer {
            signaled,
            deadline,
            period,
            ..
        } = self
        else {
            return Err(Error::WrongKind);
        };
        *signaled = false;
        *deadline = Some(due);
        *period = interval;
        Ok(())
    }
    pub fn cancel_timer(&mut self, now: u64) -> Result<(), Error> {
        self.advance_timer(now);
        let Self::Timer { deadline, .. } = self else {
            return Err(Error::WrongKind);
        };
        *deadline = None;
        Ok(())
    }
    pub fn advance_timer(&mut self, now: u64) {
        if let Self::Timer {
            signaled,
            deadline,
            period,
            ..
        } = self
            && let Some(due) = *deadline
            && due <= now
        {
            *signaled = true;
            *deadline = if *period == 0 {
                None
            } else {
                now.checked_add(*period - (now - due) % *period)
            };
        }
    }
    pub fn mutex(owner: Option<u32>) -> Self {
        Self::Mutex {
            owner,
            depth: u32::from(owner.is_some()),
            abandoned: false,
        }
    }
    pub fn semaphore(count: i32, limit: i32) -> Result<Self, Error> {
        if count < 0 || limit <= 0 || count > limit {
            return Err(Error::InvalidCount);
        }
        Ok(Self::Semaphore { count, limit })
    }
    pub fn kind(&self) -> Kind {
        match self {
            Self::Event { .. } => Kind::Event,
            Self::Mutex { .. } => Kind::Mutex,
            Self::Semaphore { .. } => Kind::Semaphore,
            Self::Timer { .. } => Kind::Timer,
        }
    }
    /// None is not ready, Some(false) normally ready, Some(true) abandoned.
    /// Does not mutate state; WaitAll must check every object before acquisition.
    pub fn ready(&self, tid: u32) -> Result<Option<bool>, Error> {
        Ok(match *self {
            Self::Event { signaled, .. } | Self::Timer { signaled, .. } => signaled.then_some(false),
            Self::Semaphore { count, .. } => (count > 0).then_some(false),
            Self::Mutex {
                owner: None,
                abandoned,
                ..
            } => Some(abandoned),
            Self::Mutex {
                owner: Some(owner),
                depth,
                ..
            } if owner == tid => {
                if depth == i32::MAX as u32 + 2 {
                    return Err(Error::RecursionLimit);
                }
                Some(false)
            }
            Self::Mutex { .. } => None,
        })
    }
    pub fn acquire(&mut self, tid: u32) -> Result<bool, Error> {
        let abandoned = self.ready(tid)?.ok_or(Error::NotOwner)?;
        match self {
            Self::Event { manual, signaled } | Self::Timer { manual, signaled, .. } => {
                if !*manual {
                    *signaled = false;
                }
            }
            Self::Semaphore { count, .. } => *count -= 1,
            Self::Mutex {
                owner,
                depth,
                abandoned,
            } => {
                *owner = Some(tid);
                *depth += 1;
                *abandoned = false;
            }
        }
        Ok(abandoned)
    }
    pub fn set_event(&mut self, value: bool) -> Result<(), Error> {
        match self {
            Self::Event { signaled, .. } => {
                *signaled = value;
                Ok(())
            }
            _ => Err(Error::WrongKind),
        }
    }
    pub fn release_mutex(&mut self, tid: u32) -> Result<(), Error> {
        match self {
            Self::Mutex { owner, depth, .. } if *owner == Some(tid) => {
                *depth -= 1;
                if *depth == 0 {
                    *owner = None;
                }
                Ok(())
            }
            Self::Mutex { .. } => Err(Error::NotOwner),
            _ => Err(Error::WrongKind),
        }
    }
    pub fn abandon(&mut self, tid: u32) {
        if let Self::Mutex {
            owner,
            depth,
            abandoned,
        } = self
        {
            if *owner == Some(tid) {
                *owner = None;
                *depth = 0;
                *abandoned = true;
            }
        }
    }
    pub fn release_semaphore(&mut self, amount: i32) -> Result<i32, Error> {
        match self {
            Self::Semaphore { count, limit } => {
                if amount <= 0 {
                    return Err(Error::InvalidCount);
                }
                if amount > *limit - *count {
                    return Err(Error::Limit);
                }
                let previous = *count;
                *count += amount;
                Ok(previous)
            }
            _ => Err(Error::WrongKind),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WaitPlan {
    /// None means acquire all. Otherwise acquire only the selected index.
    pub index: Option<usize>,
    pub status: u32,
}
pub fn plan(ready: &[Option<bool>], all: bool) -> Option<WaitPlan> {
    if ready.is_empty() {
        return None;
    }
    if all {
        if ready.iter().any(Option::is_none) {
            return None;
        }
        // WaitAll reports abandoned status (not a particular mutex index).
        let status = if ready.contains(&Some(true)) { 0x80 } else { 0 };
        Some(WaitPlan {
            index: None,
            status,
        })
    } else {
        ready.iter().enumerate().find_map(|(index, value)| {
            value.map(|abandoned| WaitPlan {
                index: Some(index),
                status: index as u32 + if abandoned { 0x80 } else { 0 },
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn events_preserve_manual_signal_and_consume_auto_reset_once() {
        let mut auto = State::event(false, true);
        let mut manual = State::event(true, true);
        assert_eq!(auto.acquire(1), Ok(false));
        assert_eq!(auto.ready(2), Ok(None));
        assert_eq!(manual.acquire(1), Ok(false));
        assert_eq!(manual.ready(2), Ok(Some(false)));
        manual.set_event(false).unwrap();
        assert_eq!(manual.ready(2), Ok(None));
    }
    #[test]
    fn semaphore_count_and_failed_release_are_transactional() {
        let mut s = State::semaphore(1, 2).unwrap();
        assert_eq!(s.release_semaphore(2), Err(Error::Limit));
        assert_eq!(s.release_semaphore(0), Err(Error::InvalidCount));
        assert_eq!(s.release_semaphore(1), Ok(1));
        assert_eq!(s.acquire(1), Ok(false));
        assert_eq!(s.acquire(2), Ok(false));
        assert_eq!(s.ready(3), Ok(None));
        assert!(State::semaphore(2, 1).is_err());
    }
    #[test]
    fn mutex_recursive_ownership_and_abandonment() {
        let mut m = State::mutex(Some(1));
        assert_eq!(m.ready(2), Ok(None));
        assert_eq!(m.release_mutex(2), Err(Error::NotOwner));
        assert_eq!(m.acquire(1), Ok(false));
        m.release_mutex(1).unwrap();
        assert_eq!(m.ready(2), Ok(None));
        m.abandon(1);
        assert_eq!(m.acquire(2), Ok(true));
        m.release_mutex(2).unwrap();
        assert_eq!(m.acquire(3), Ok(false));
    }
    #[test]
    fn wait_all_never_consumes_an_incomplete_set_and_any_uses_lowest_index() {
        assert_eq!(plan(&[Some(false), None], true), None);
        assert_eq!(
            plan(&[Some(false), Some(true)], true),
            Some(WaitPlan {
                index: None,
                status: 0x80
            })
        );
        assert_eq!(
            plan(&[None, Some(true), Some(false)], false),
            Some(WaitPlan {
                index: Some(1),
                status: 0x81
            })
        );
        assert_eq!(
            plan(&[Some(false), Some(true)], false),
            Some(WaitPlan {
                index: Some(0),
                status: 0
            })
        );
    }
}
