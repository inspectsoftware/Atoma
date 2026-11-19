//! Keeps the computer from sleeping while an agent works (ADR 0026; the owner approved
//! this `unsafe` on 2026-11-19). The display may still turn off.

/// Asks Windows to stay awake (`true`) or lets it sleep again. Elsewhere it does nothing.
pub fn set(on: bool) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Power::{
            ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
        };
        let flags = if on {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        // SAFETY: SetThreadExecutionState takes flags by value and touches no memory of
        // ours; ES_CONTINUOUS keeps the request until the next call from this thread.
        unsafe { SetThreadExecutionState(flags) };
    }
    #[cfg(not(windows))]
    let _ = on;
}
