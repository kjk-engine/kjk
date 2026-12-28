/// Lets the threads of this process sleep for about a millisecond on Windows, for as long as it
/// exists. Without it Windows wakes them only every 15.6 ms, and a host that waits between two
/// ticks takes about 64 ticks in a second. Other systems do not need it.
pub struct FineTimer(());

impl FineTimer {
    pub fn start() -> Self {
        #[cfg(windows)]
        // SAFETY: `timeBeginPeriod` has no conditions, and `drop` calls the function that ends it.
        // `state` is a valid `PROCESS_POWER_THROTTLING_STATE` for the length of the other call.
        unsafe {
            use windows_sys::Win32::System::Threading::{
                GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE,
                ProcessPowerThrottling, SetProcessInformation,
            };
            // Windows 11 forgets the timer of a program without a visible window, such as a server
            // or a host whose window is minimised. A zero in `StateMask` says that it must not.
            // Windows 10 does not know the setting and refuses it, and it does not need it.
            let state = PROCESS_POWER_THROTTLING_STATE {
                Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                ControlMask: PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
                StateMask: 0,
            };
            SetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                (&raw const state).cast(),
                size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            );
            windows_sys::Win32::Media::timeBeginPeriod(1);
        }
        Self(())
    }
}

impl Drop for FineTimer {
    fn drop(&mut self) {
        #[cfg(windows)]
        // SAFETY: ends the `timeBeginPeriod` of `start` with the same period.
        unsafe {
            windows_sys::Win32::Media::timeEndPeriod(1);
        }
    }
}
