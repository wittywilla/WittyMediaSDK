//! The time on the wall, where the person is.

/// Hour, minute and second of the local time, or `None` when the system won't say.
#[cfg(unix)]
pub fn local_time() -> Option<(u8, u8, u8)> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
    let seconds = libc::time_t::try_from(now.as_secs()).ok()?;
    let mut parts = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: both pointers are to values that live through the call, and localtime_r writes the whole of `parts`
    // when it answers.
    let parts = unsafe {
        if libc::localtime_r(&raw const seconds, parts.as_mut_ptr()).is_null() {
            return None;
        }
        parts.assume_init()
    };
    Some((parts.tm_hour as u8, parts.tm_min as u8, parts.tm_sec as u8))
}

#[cfg(windows)]
pub fn local_time() -> Option<(u8, u8, u8)> {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        millis: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(time: *mut SystemTime);
    }
    let mut time = SystemTime::default();
    // SAFETY: the structure is the one this call fills.
    unsafe { GetLocalTime(&mut time) };
    Some((time.hour as u8, time.minute as u8, time.second as u8))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_time_is_a_time() {
        let (hour, minute, second) = super::local_time().expect("this system has a clock");
        assert!(hour < 24 && minute < 60 && second < 61);
    }
}
