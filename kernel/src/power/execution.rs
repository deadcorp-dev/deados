//! System and display idle accounting. Explicit shutdown is independent.
use super::Manager;

const SYSTEM: u32 = 1;
const DISPLAY: u32 = 2;
const AWAY: u32 = 0x40;
const CONTINUOUS: u32 = 0x80000000;

#[derive(Default, Debug)]
pub struct ExecutionState(u32);

#[derive(Default)]
pub(super) struct IdleTimer {
    holds: usize,
    last_activity: u64,
}

impl Manager {
    pub fn user_activity(&mut self, now: u64) {
        for timer in &mut self.idle {
            timer.last_activity = now;
        }
    }

    /// Elapsed idle time for the system and display respectively.
    pub fn idle_milliseconds(&self, now: u64) -> [u64; 2] {
        self.idle.each_ref().map(|timer| {
            if timer.holds == 0 {
                now.saturating_sub(timer.last_activity)
            } else {
                0
            }
        })
    }

    /// System and display requests held across all threads and handles.
    pub fn execution_requirements(&self) -> u32 {
        u32::from(self.idle[0].holds != 0) * SYSTEM
            | u32::from(self.idle[1].holds != 0) * DISPLAY
    }

    pub fn set_execution_state(
        &mut self,
        thread: &mut ExecutionState,
        flags: u32,
        now: u64,
    ) -> Result<u32, u32> {
        if flags & !(CONTINUOUS | SYSTEM | DISPLAY | AWAY) != 0
            || flags & AWAY != 0 && flags & CONTINUOUS == 0
        {
            return Err(87);
        }
        if flags & AWAY != 0 {
            return Err(50);
        }
        let previous = thread.0;
        if flags & CONTINUOUS != 0 {
            thread.0 = flags & (SYSTEM | DISPLAY);
        }
        for (timer, bit) in self.idle.iter_mut().zip([SYSTEM, DISPLAY]) {
            if (previous ^ thread.0) & bit != 0 {
                if thread.0 & bit != 0 {
                    timer.holds += 1;
                } else {
                    timer.holds -= 1;
                }
                timer.last_activity = now;
            } else if flags & bit != 0 {
                timer.last_activity = now;
            }
        }
        Ok(previous | CONTINUOUS)
    }

    pub fn release_execution_state(&mut self, mut thread: ExecutionState, now: u64) {
        self.set_execution_state(&mut thread, CONTINUOUS, now)
            .expect("clear execution state");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulses_holds_invalid_requests_and_thread_exit() {
        let mut power = Manager::default();
        let mut a = ExecutionState::default();
        let mut b = ExecutionState::default();
        power.user_activity(10);
        assert_eq!(power.execution_requirements(), 0);
        assert_eq!(
            power.set_execution_state(&mut a, CONTINUOUS | SYSTEM, 15),
            Ok(CONTINUOUS)
        );
        assert_eq!(
            power.set_execution_state(&mut a, DISPLAY, 20),
            Ok(CONTINUOUS | SYSTEM)
        );
        assert_eq!(power.idle_milliseconds(25), [0, 5]);
        assert_eq!(
            power.set_execution_state(&mut a, CONTINUOUS | 4, 25),
            Err(87)
        );
        assert_eq!(
            power.set_execution_state(&mut a, CONTINUOUS | AWAY, 25),
            Err(50)
        );
        assert_eq!(
            power.set_execution_state(&mut b, CONTINUOUS | SYSTEM, 30),
            Ok(CONTINUOUS)
        );
        power.release_execution_state(a, 35);
        assert_eq!(power.execution_requirements(), SYSTEM);
        assert_eq!(power.idle_milliseconds(40), [0, 20]);
        power.release_execution_state(b, 45);
        assert_eq!(power.execution_requirements(), 0);
        assert_eq!(power.idle_milliseconds(50), [5, 30]);
    }
}
