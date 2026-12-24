//! How long ago the keyboard or the mouse was last used, system-wide.

use std::time::Duration;

/// The time since the last input anywhere in the session. `None` where takt
/// cannot ask: only Windows is supported.
pub fn since_last_input() -> Option<Duration> {
    imp::since_last_input()
}

#[cfg(windows)]
mod imp {
    use std::time::Duration;

    #[repr(C)]
    struct LastInputInfo {
        size: u32,
        /// The tick count of the last input, as `GetTickCount` counts.
        time: u32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetLastInputInfo(info: *mut LastInputInfo) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTickCount() -> u32;
    }

    pub fn since_last_input() -> Option<Duration> {
        let mut info = LastInputInfo {
            size: size_of::<LastInputInfo>() as u32,
            time: 0,
        };
        // SAFETY: `info` is a live, correctly sized LASTINPUTINFO, and
        // `GetTickCount` takes nothing. The tick counts wrap together, so
        // the difference is right even after 49 days.
        let (ok, now) = unsafe { (GetLastInputInfo(&mut info), GetTickCount()) };
        (ok != 0).then(|| Duration::from_millis(u64::from(now.wrapping_sub(info.time))))
    }
}

#[cfg(not(windows))]
mod imp {
    use std::time::Duration;

    pub fn since_last_input() -> Option<Duration> {
        None
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn windows_answers() {
        // A test run has no one at the keyboard, but the call works.
        assert!(super::since_last_input().is_some());
    }
}
