// hyper-shell, no QML counterpart: Quickshell's `SystemClock { precision: SystemClock.Minutes }`, the local time of
// day and (P2: the shade's toolbar) the local date, updated when the minute changes (docs/SHELL.md, "Services").
//
// Owner: p2-core (shell-core in P1). The only `unsafe` of the crate is here: `localtime_r` (the C library's time
// zone, as a JS `Date`'s getters and Qt's local time use it), with a `// SAFETY:` comment.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use hypertk::Prop;

/// A local time of day to the minute.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalTime {
    /// 0 to 23.
    pub hour: u32,
    /// 0 to 59.
    pub minute: u32,
}

/// A local date (the shade toolbar's `clock.date.toLocaleDateString(...)`; phase P2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalDate {
    /// The year (`tm_year + 1900`).
    pub year: i32,
    /// 1 to 12.
    pub month: u32,
    /// 1 to 31.
    pub day: u32,
    /// 0 Sunday to 6 Saturday (`tm_wday`).
    pub weekday: u32,
}

/// The clock.
pub struct SystemClock {
    /// The local time, set at each change of the minute (a timer to the next minute boundary).
    pub time: Prop<LocalTime>,
    /// The local date, set with `time`.
    pub date: Prop<LocalDate>,
    /// The timer of a running clock.
    timer: RefCell<Option<hypertk::core::Timer>>,
}

/// How long until the next minute boundary after `ms_since_epoch` (at least 1 ms).
fn until_next_minute(ms_since_epoch: f64) -> Duration {
    let into_minute = ms_since_epoch.rem_euclid(60_000.0);
    Duration::from_millis(((60_000.0 - into_minute).ceil() as u64).max(1))
}

#[allow(dead_code, reason = "the fixed clock serves headless contexts (tests)")]
impl SystemClock {
    /// A running clock on the app's loop.
    pub fn start(event_loop: &hypertk::core::EventLoop) -> Rc<SystemClock> {
        let clock = Rc::new(SystemClock {
            time: Prop::new(SystemClock::local_time(crate::core::now_ms())),
            date: Prop::new(SystemClock::local_date(crate::core::now_ms())),
            timer: RefCell::new(None),
        });
        let weak = Rc::downgrade(&clock);
        match hypertk::core::Timer::new(event_loop, move || {
            let Some(clock) = weak.upgrade() else {
                return;
            };
            let now = crate::core::now_ms();
            clock.time.set(SystemClock::local_time(now));
            clock.date.set(SystemClock::local_date(now));
            if let Some(timer) = clock.timer.borrow().as_ref() {
                timer.start(until_next_minute(now));
            }
        }) {
            Ok(timer) => {
                timer.start(until_next_minute(crate::core::now_ms()));
                *clock.timer.borrow_mut() = Some(timer);
            }
            Err(error) => log::warn!("clock: {error}"),
        }
        clock
    }

    /// A clock that stands still at `time` (tests set `time`).
    pub fn fixed(time: LocalTime) -> Rc<SystemClock> {
        Rc::new(SystemClock {
            time: Prop::new(time),
            date: Prop::new(LocalDate::default()),
            timer: RefCell::new(None),
        })
    }

    /// The local time of a moment in milliseconds since the epoch (`localtime_r`).
    pub fn local_time(ms_since_epoch: f64) -> LocalTime {
        let Some(tm) = local_tm(ms_since_epoch) else {
            return LocalTime::default();
        };
        LocalTime {
            hour: u32::try_from(tm.tm_hour).unwrap_or(0),
            minute: u32::try_from(tm.tm_min).unwrap_or(0),
        }
    }

    /// The local date of a moment in milliseconds since the epoch (`localtime_r`).
    pub fn local_date(ms_since_epoch: f64) -> LocalDate {
        let Some(tm) = local_tm(ms_since_epoch) else {
            return LocalDate::default();
        };
        LocalDate {
            year: tm.tm_year.saturating_add(1900),
            month: u32::try_from(tm.tm_mon + 1).unwrap_or(1),
            day: u32::try_from(tm.tm_mday).unwrap_or(1),
            weekday: u32::try_from(tm.tm_wday).unwrap_or(0),
        }
    }
}

/// `localtime_r` of a moment in milliseconds since the epoch; `None` when the C library refuses it.
fn local_tm(ms_since_epoch: f64) -> Option<libc::tm> {
    // The C library's `time_t` (64 bits on both libcs), inferred from `localtime_r`'s signature.
    let seconds = (ms_since_epoch / 1000.0).floor() as _;
    // SAFETY: an all-zero `tm` is a valid value of the plain C struct (integers and, on glibc, a null
    // `tm_zone` pointer), which `localtime_r` overwrites.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are valid for the call: `seconds` is read, `tm` is written; `localtime_r` is the
    // reentrant form and keeps no pointer to either.
    let result = unsafe { libc::localtime_r(&seconds, &mut tm) };
    (!result.is_null()).then_some(tm)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{SystemClock, until_next_minute};

    #[test]
    fn local_times_are_hours_and_minutes_of_a_day() {
        // Whatever the time zone, localtime_r gives tm_hour 0..=23 and tm_min 0..=59; a time zone moves the hour by
        // whole hours or by 30 or 45 minutes, so 0, 30 or 45 minutes past a UTC hour stay at 0, 15, 30 or 45 locally.
        for ms in [
            0.0,
            1_700_000_000_000.0,
            1_735_000_000_000.0,
            1_766_620_800_000.0,
        ] {
            let time = SystemClock::local_time(ms);
            assert!(time.hour <= 23, "{time:?}");
            assert!(time.minute <= 59, "{time:?}");
        }
        // 2025-12-25 00:00:00 UTC: the minute is 0, 15, 30 or 45 locally.
        assert!([0, 15, 30, 45].contains(&SystemClock::local_time(1_766_620_800_000.0).minute));
    }

    #[test]
    fn local_dates_are_days_of_a_calendar() {
        // 2025-12-25 00:00:00 UTC is the 24th, 25th or 26th of December 2025 in any time zone (UTC-12 to UTC+14),
        // a Wednesday, Thursday or Friday.
        let date = SystemClock::local_date(1_766_620_800_000.0);
        assert_eq!((date.year, date.month), (2025, 12), "{date:?}");
        assert!((24..=26).contains(&date.day), "{date:?}");
        // The 25th is a Thursday (4).
        assert_eq!(date.weekday, (date.day + 4 + 7 - 25) % 7, "{date:?}");
    }

    #[test]
    fn the_timer_waits_for_the_next_minute() {
        assert_eq!(until_next_minute(0.0), Duration::from_secs(60));
        assert_eq!(until_next_minute(59_999.0), Duration::from_millis(1));
        assert_eq!(until_next_minute(90_000.0), Duration::from_secs(30));
    }
}
