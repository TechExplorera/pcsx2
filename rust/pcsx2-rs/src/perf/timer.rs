// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Thread timer slack.
//!
//! Linux lets timed sleeps of normal (non-realtime) threads finish up to the
//! thread's "timer slack" late, 50 µs by default, so that wakeups can be
//! batched. The GS thread sleeps until each frame's present time when the
//! frame limiter paces output, so the slack shows up directly as frame-time
//! jitter. Setting it to 1 ns makes those wakeups as precise as the timer
//! hardware allows, for a few more timer interrupts per second.

/// Sets the calling thread's timer slack in nanoseconds. 0 restores the
/// thread's default. Threads created afterwards by this thread inherit it.
pub fn set_current_thread_timer_slack(ns: u64) -> std::io::Result<()> {
    // SAFETY: PR_SET_TIMERSLACK takes an unsigned long and touches no memory.
    let rc = unsafe { libc::prctl(libc::PR_SET_TIMERSLACK, ns as libc::c_ulong, 0, 0, 0) };
    if rc < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Returns the calling thread's current timer slack in nanoseconds.
pub fn current_thread_timer_slack() -> std::io::Result<u64> {
    // SAFETY: PR_GET_TIMERSLACK takes no pointer arguments.
    let rc = unsafe { libc::prctl(libc::PR_GET_TIMERSLACK, 0, 0, 0, 0) };
    if rc < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(rc as u64)
    }
}

/// C entry point: sets the calling thread's timer slack. Returns false on failure.
#[no_mangle]
pub extern "C" fn pcsx2rs_set_thread_timer_slack(ns: u64) -> bool {
    set_current_thread_timer_slack(ns).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_and_get_on_a_fresh_thread() {
        // Use a separate thread so the test runner's threads keep their slack.
        std::thread::spawn(|| {
            let default = current_thread_timer_slack().unwrap();
            assert!(default > 0);

            set_current_thread_timer_slack(1).unwrap();
            assert_eq!(current_thread_timer_slack().unwrap(), 1);

            // Children inherit the value.
            let child = std::thread::spawn(|| current_thread_timer_slack().unwrap())
                .join()
                .unwrap();
            assert_eq!(child, 1);

            assert!(pcsx2rs_set_thread_timer_slack(2_000));
            assert_eq!(current_thread_timer_slack().unwrap(), 2_000);
        })
        .join()
        .unwrap();
    }
}
