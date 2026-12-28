/// Lets the threads of this process sleep for about a millisecond on Windows, for as long as it
/// exists. Without it Windows wakes them only every 15.6 ms, and a host that waits between two
/// ticks takes about 64 ticks in a second. Other systems do not need it.
pub struct FineTimer(());

impl FineTimer {
    pub fn start() -> Self {
        #[cfg(windows)]
        // SAFETY: the call has no conditions. `drop` calls the function that ends it.
        unsafe {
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
