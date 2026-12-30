// hyper-shell, no QML counterpart: the time zone database reader of the Users page (docs/SETTINGS.md section 5.12). It
// reads a TZif file (RFC 8536, versions 1 to 4: the 64-bit block and its footer) or a POSIX `TZ` rule, and answers
// the offset from UTC that was in force at a moment, so that a login from before a change of daylight saving time is
// shown in the local time of then, not of now. std only: the library forbids unsafe code and so cannot call
// `localtime_r`.
//
// Owner: settings-system.

use std::path::{Component, Path};

use crate::services::Services;

use super::{civil_from_days, days_from_civil};

/// A time zone: the table of transitions of a TZif file, and the rule that holds after its last transition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone {
    /// The offsets from UTC of the local time types, in seconds east of UTC.
    types: Vec<i32>,
    /// `(moment, type index)` in ascending order of the moment.
    transitions: Vec<(i64, usize)>,
    /// The rule for the moments after the last transition (the footer of a version 2 or later file).
    rule: Option<Rule>,
}

/// A POSIX time zone rule (`CET-1CEST,M3.5.0,M10.5.0/3`).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Rule {
    /// The offset of standard time from UTC, in seconds east of UTC.
    standard: i32,
    /// The daylight saving time, when the rule has one.
    daylight: Option<Daylight>,
}

/// The daylight saving part of a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Daylight {
    /// The offset of daylight saving time from UTC, in seconds east of UTC.
    offset: i32,
    start: Change,
    end: Change,
}

/// The day and the local wall-clock time of a change.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Change {
    day: RuleDay,
    /// Seconds after local midnight (may be negative or over a day: version 3 rules).
    time: i32,
}

/// How a rule names a day of the year.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RuleDay {
    /// `Jn`: day 1 to 365 of the year, February 29 not counted.
    Julian(u32),
    /// `n`: day 0 to 365, February 29 counted.
    Zero(u32),
    /// `Mm.w.d`: day `d` (0 is Sunday) of week `w` (5 is the last) of month `m`.
    Month { month: u32, week: u32, weekday: u32 },
}

impl Zone {
    /// The zone of the session: a TZif file or a rule named by `$TZ` (`ServiceConfig::tz`), else `/etc/localtime`, all
    /// under the services' root. `None` when none of them can be read.
    pub fn load(services: &Services) -> Option<Zone> {
        if let Some(name) = services.config().tz.as_deref() {
            let name = name.trim().trim_start_matches(':');
            if !name.is_empty() {
                if let Some(zone) = Self::from_name(services, name) {
                    return Some(zone);
                }
                return Rule::parse(name).map(Zone::from_rule);
            }
        }
        let bytes = std::fs::read(services.path("/etc/localtime")).ok()?;
        Zone::parse(&bytes)
    }

    /// The zone file `name` below `/usr/share/zoneinfo` (a name that climbs out of the directory is refused), or an
    /// absolute path to a zone file.
    fn from_name(services: &Services, name: &str) -> Option<Zone> {
        let path = Path::new(name);
        let safe = path
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::RootDir));
        if !safe {
            return None;
        }
        let file = if path.is_absolute() {
            services.path(name)
        } else {
            services.path("/usr/share/zoneinfo").join(path)
        };
        Zone::parse(&std::fs::read(file).ok()?)
    }

    /// A zone that only has a rule.
    fn from_rule(rule: Rule) -> Zone {
        Zone {
            types: Vec::new(),
            transitions: Vec::new(),
            rule: Some(rule),
        }
    }

    /// Parses a TZif file.
    pub fn parse(bytes: &[u8]) -> Option<Zone> {
        let first = Header::parse(bytes)?;
        if first.version < b'2' {
            // Version 1: the 32-bit block is all there is.
            let body = bytes.get(HEADER_LEN..)?;
            return first.block(body, 4).map(|(zone, _)| zone);
        }
        // Skip the 32-bit block and read the 64-bit one.
        let second_at = HEADER_LEN + first.block_len(4);
        let second = Header::parse(bytes.get(second_at..)?)?;
        let body = bytes.get(second_at + HEADER_LEN..)?;
        let (mut zone, used) = second.block(body, 8)?;
        // The footer: a newline, the rule, a newline.
        if let Some(footer) = body.get(used..)
            && let Some(footer) = footer.strip_prefix(b"\n")
            && let Some(end) = footer.iter().position(|byte| *byte == b'\n')
            && let Ok(text) = std::str::from_utf8(&footer[..end])
        {
            zone.rule = Rule::parse(text);
        }
        Some(zone)
    }

    /// The offset from UTC, in seconds east of UTC, in force at the moment `epoch_secs`.
    pub fn offset_at(&self, epoch_secs: i64) -> i32 {
        let last = self.transitions.last();
        if let (Some(rule), true) = (
            &self.rule,
            last.is_none_or(|(moment, _)| epoch_secs >= *moment),
        ) {
            return rule.offset_at(epoch_secs);
        }
        // The last transition at or before the moment; before the first one, the first type (RFC 8536, 3.2).
        let after = self
            .transitions
            .partition_point(|(moment, _)| *moment <= epoch_secs);
        let index = after.checked_sub(1).map_or(0, |at| self.transitions[at].1);
        self.types.get(index).copied().unwrap_or(0)
    }
}

/// Size of a TZif header.
const HEADER_LEN: usize = 44;

/// The counts of a TZif header.
struct Header {
    version: u8,
    is_ut: usize,
    is_std: usize,
    leaps: usize,
    times: usize,
    types: usize,
    chars: usize,
}

impl Header {
    fn parse(bytes: &[u8]) -> Option<Header> {
        let head = bytes.get(..HEADER_LEN)?;
        if &head[..4] != b"TZif" {
            return None;
        }
        let count = |at: usize| -> Option<usize> {
            let value = u32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?);
            usize::try_from(value).ok()
        };
        Some(Header {
            version: head[4],
            is_ut: count(20)?,
            is_std: count(24)?,
            leaps: count(28)?,
            times: count(32)?,
            types: count(36)?,
            chars: count(40)?,
        })
    }

    /// The length of the data block with `width`-byte moments.
    fn block_len(&self, width: usize) -> usize {
        self.times * width
            + self.times
            + self.types * 6
            + self.chars
            + self.leaps * (width + 4)
            + self.is_std
            + self.is_ut
    }

    /// Reads the transitions and the local time types of a data block; returns the zone and the bytes used.
    fn block(&self, body: &[u8], width: usize) -> Option<(Zone, usize)> {
        let used = self.block_len(width);
        if body.len() < used || self.types == 0 {
            return None;
        }
        let moment = |at: usize| -> Option<i64> {
            let raw = body.get(at..at + width)?;
            Some(if width == 8 {
                i64::from_be_bytes(raw.try_into().ok()?)
            } else {
                i64::from(i32::from_be_bytes(raw.try_into().ok()?))
            })
        };
        let indexes_at = self.times * width;
        let types_at = indexes_at + self.times;
        let mut transitions = Vec::with_capacity(self.times);
        for number in 0..self.times {
            let index = usize::from(*body.get(indexes_at + number)?);
            if index >= self.types {
                return None;
            }
            transitions.push((moment(number * width)?, index));
        }
        let mut types = Vec::with_capacity(self.types);
        for number in 0..self.types {
            let at = types_at + number * 6;
            let offset = i32::from_be_bytes(body.get(at..at + 4)?.try_into().ok()?);
            types.push(offset);
        }
        Some((
            Zone {
                types,
                transitions,
                rule: None,
            },
            used,
        ))
    }
}

impl Rule {
    /// Parses a POSIX `TZ` string: `std offset [dst [offset] [,start[/time],end[/time]]]`. `None` when it is not one.
    fn parse(text: &str) -> Option<Rule> {
        let mut input = text.trim();
        skip_name(&mut input)?;
        // POSIX offsets count west of UTC.
        let standard = -offset(&mut input)?;
        if input.is_empty() {
            return Some(Rule {
                standard,
                daylight: None,
            });
        }
        skip_name(&mut input)?;
        let daylight_offset = if input.starts_with(',') || input.is_empty() {
            standard + 3600
        } else {
            -offset(&mut input)?
        };
        // Without dates the rule is the United States's (tzset(3)).
        let (start, end) = match input.strip_prefix(',') {
            Some(dates) => dates.split_once(',')?,
            None => ("M3.2.0", "M11.1.0"),
        };
        Some(Rule {
            standard,
            daylight: Some(Daylight {
                offset: daylight_offset,
                start: Change::parse(start)?,
                end: Change::parse(end)?,
            }),
        })
    }

    /// The offset in force at a moment.
    fn offset_at(&self, epoch_secs: i64) -> i32 {
        let Some(daylight) = &self.daylight else {
            return self.standard;
        };
        let (year, _, _) =
            civil_from_days((epoch_secs + i64::from(self.standard)).div_euclid(86_400));
        // The start is told in standard time, the end in daylight saving time.
        let start = daylight.start.day.days(year) * 86_400 + i64::from(daylight.start.time)
            - i64::from(self.standard);
        let end = daylight.end.day.days(year) * 86_400 + i64::from(daylight.end.time)
            - i64::from(daylight.offset);
        let in_daylight = if start < end {
            (start..end).contains(&epoch_secs)
        } else {
            // The southern hemisphere: daylight saving time spans the new year.
            !(end..start).contains(&epoch_secs)
        };
        if in_daylight {
            daylight.offset
        } else {
            self.standard
        }
    }
}

/// Skips a zone name (letters, or anything between `<` and `>`); `None` when there is none.
fn skip_name(input: &mut &str) -> Option<()> {
    if let Some(rest) = input.strip_prefix('<') {
        let end = rest.find('>')?;
        *input = &rest[end + 1..];
        return Some(());
    }
    let end = input
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(input.len());
    if end < 3 {
        return None;
    }
    *input = &input[end..];
    Some(())
}

/// Reads `[+-]hh[:mm[:ss]]` as seconds; a missing sign is plus.
fn offset(input: &mut &str) -> Option<i32> {
    let (sign, rest) = match input.as_bytes().first()? {
        b'-' => (-1, &input[1..]),
        b'+' => (1, &input[1..]),
        _ => (1, *input),
    };
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == ':'))
        .unwrap_or(rest.len());
    let mut seconds = 0;
    for (number, part) in rest[..end].split(':').enumerate() {
        let value: i32 = part.parse().ok()?;
        seconds += value * [3600, 60, 1].get(number).copied()?;
    }
    if end == 0 {
        return None;
    }
    *input = &rest[end..];
    Some(sign * seconds)
}

impl Change {
    /// `date[/time]`, the time defaulting to 02:00.
    fn parse(text: &str) -> Option<Change> {
        let (day, time) = match text.split_once('/') {
            Some((day, time)) => {
                let mut rest = time;
                let seconds = offset(&mut rest)?;
                if !rest.is_empty() {
                    return None;
                }
                (day, seconds)
            }
            None => (text, 2 * 3600),
        };
        Some(Change {
            day: RuleDay::parse(day)?,
            time,
        })
    }
}

impl RuleDay {
    fn parse(text: &str) -> Option<RuleDay> {
        if let Some(rest) = text.strip_prefix('M') {
            let mut parts = rest.split('.');
            let month: u32 = parts.next()?.parse().ok()?;
            let week: u32 = parts.next()?.parse().ok()?;
            let weekday: u32 = parts.next()?.parse().ok()?;
            if parts.next().is_some()
                || !(1..=12).contains(&month)
                || !(1..=5).contains(&week)
                || weekday > 6
            {
                return None;
            }
            return Some(RuleDay::Month {
                month,
                week,
                weekday,
            });
        }
        if let Some(rest) = text.strip_prefix('J') {
            let day: u32 = rest.parse().ok()?;
            return (1..=365).contains(&day).then_some(RuleDay::Julian(day));
        }
        let day: u32 = text.parse().ok()?;
        (day <= 365).then_some(RuleDay::Zero(day))
    }

    /// The day (days since 1970-01-01) of this rule day in `year`.
    fn days(self, year: i32) -> i64 {
        let january_first = days_from_civil(year, 1, 1);
        match self {
            RuleDay::Julian(day) => {
                // February 29 is never named: after it the day number is one more in a leap year.
                let leap = is_leap(year) && day >= 60;
                january_first + i64::from(day) - 1 + i64::from(leap)
            }
            RuleDay::Zero(day) => january_first + i64::from(day),
            RuleDay::Month {
                month,
                week,
                weekday,
            } => {
                let first = days_from_civil(year, month, 1);
                // 1970-01-01 was a Thursday; Sunday is 0.
                let first_weekday = (first + 4).rem_euclid(7);
                let shift = (i64::from(weekday) - first_weekday).rem_euclid(7);
                let mut day = first + shift + i64::from(week - 1) * 7;
                // Week 5 is the last one of the month: not past its end.
                let length = days_in_month(year, month);
                while day >= first + length {
                    day -= 7;
                }
                day
            }
        }
    }
}

fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: u32) -> i64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[cfg(test)]
pub(crate) mod tests;
