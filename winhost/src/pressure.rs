use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Memory::{
    CreateMemoryResourceNotification, LowMemoryResourceNotification,
    QueryMemoryResourceNotification,
};

const RESAMPLE: Duration = Duration::from_secs(5);

#[derive(Default)]
struct State {
    low: bool,
    next_resample: Option<Instant>,
}

impl State {
    fn observe(&mut self, low: bool, now: Instant) -> Option<&'static str> {
        if low {
            if !self.low || self.next_resample.is_some_and(|at| now >= at) {
                self.low = true;
                self.next_resample = Some(now + RESAMPLE);
                return Some("critical");
            }
            return None;
        }
        self.next_resample = None;
        if self.low {
            self.low = false;
            return Some("normal");
        }
        None
    }
}

pub struct Pressure {
    handle: HANDLE,
    state: State,
}

impl Pressure {
    pub fn new() -> Result<Self, String> {
        let handle = unsafe { CreateMemoryResourceNotification(LowMemoryResourceNotification) };
        if handle.is_null() {
            Err(std::io::Error::last_os_error().to_string())
        } else {
            Ok(Self {
                handle,
                state: State::default(),
            })
        }
    }

    pub fn changed(&mut self) -> Result<Option<&'static str>, String> {
        let mut low = 0;
        if unsafe { QueryMemoryResourceNotification(self.handle, &mut low) } == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(self.state.observe(low != 0, Instant::now()))
    }
}

impl Drop for Pressure {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sustained_low_memory_resamples_until_normal() {
        let start = Instant::now();
        let mut state = State::default();
        assert_eq!(state.observe(false, start), None);
        assert_eq!(state.observe(true, start), Some("critical"));
        assert_eq!(state.observe(true, start + Duration::from_secs(1)), None);
        assert_eq!(
            state.observe(true, start + Duration::from_millis(4999)),
            None
        );
        assert_eq!(
            state.observe(true, start + Duration::from_secs(5)),
            Some("critical")
        );
        assert_eq!(state.observe(true, start + Duration::from_secs(9)), None);
        assert_eq!(
            state.observe(true, start + Duration::from_secs(10)),
            Some("critical")
        );
        assert_eq!(
            state.observe(false, start + Duration::from_secs(11)),
            Some("normal")
        );
        assert_eq!(state.observe(false, start + Duration::from_secs(20)), None);
        assert_eq!(
            state.observe(true, start + Duration::from_secs(20)),
            Some("critical")
        );
    }
}
