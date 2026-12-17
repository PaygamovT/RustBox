//! COM / WinRT apartment setup for the blocking worker threads.

/// Join the multithreaded apartment of this thread (idempotent; errors are ignored because the
/// thread may already be initialised differently).
#[cfg(windows)]
pub fn init() {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    // SAFETY: plain COM initialisation of the current thread.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

#[cfg(not(windows))]
pub fn init() {}
