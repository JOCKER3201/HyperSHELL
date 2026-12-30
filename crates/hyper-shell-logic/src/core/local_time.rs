// hyper-shell, no QML counterpart.
//
//! The local time of the C library's time zone (`localtime_r`), behind a safe interface: the clock of the settings
//! application (whose crate forbids `unsafe`) and the screen recorder's file names.

/// A moment in the local time zone, as `struct tm` breaks it down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalDateTime {
    /// The full year (2026).
    pub year: i32,
    /// 1 to 12.
    pub month: u32,
    /// 1 to 31.
    pub day: u32,
    /// 0 (Sunday) to 6 (Saturday), as `tm_wday` and a JS `Date`'s `getDay()`.
    pub weekday: u32,
    /// 0 to 23.
    pub hour: u32,
    /// 0 to 59.
    pub minute: u32,
    /// 0 to 60 (a leap second).
    pub second: u32,
}

/// The local fields of a time in seconds since the Unix epoch; `None` when `localtime_r` cannot represent it (a year
/// out of `struct tm`'s range).
pub fn at(unix_seconds: i64) -> Option<LocalDateTime> {
    #[allow(
        clippy::useless_conversion,
        reason = "time_t is i64 on 64-bit targets but narrower on some 32-bit ones"
    )]
    let seconds = unix_seconds.try_into().ok()?;
    // SAFETY: `tm` is plain data that `localtime_r` fills in; both pointers are valid for the call.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&seconds, &mut tm).is_null() {
            return None;
        }
        tm
    };
    let field = |value: libc::c_int| u32::try_from(value).unwrap_or(0);
    Some(LocalDateTime {
        year: tm.tm_year.saturating_add(1900),
        month: field(tm.tm_mon) + 1,
        day: field(tm.tm_mday),
        weekday: field(tm.tm_wday),
        hour: field(tm.tm_hour),
        minute: field(tm.tm_min),
        second: field(tm.tm_sec),
    })
}

/// The current local time. `localtime_r` fails only for years out of `struct tm`'s range, never for the system
/// clock's time; a clock before the epoch reads as the epoch.
pub fn now() -> LocalDateTime {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        });
    at(seconds).unwrap_or(LocalDateTime {
        year: 1970,
        month: 1,
        day: 1,
        weekday: 4,
        hour: 0,
        minute: 0,
        second: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::{at, now};

    #[test]
    fn the_fields_are_in_their_ranges() {
        let time = now();
        assert!(time.year >= 2024, "{time:?}");
        assert!((1..=12).contains(&time.month), "{time:?}");
        assert!((1..=31).contains(&time.day), "{time:?}");
        assert!(time.weekday <= 6, "{time:?}");
        assert!(
            time.hour <= 23 && time.minute <= 59 && time.second <= 60,
            "{time:?}"
        );
    }

    #[test]
    fn a_day_later_is_the_next_weekday() {
        let today = at(1_700_000_000).unwrap();
        let tomorrow = at(1_700_000_000 + 86_400).unwrap();
        assert_eq!(tomorrow.weekday, (today.weekday + 1) % 7);
    }
}
