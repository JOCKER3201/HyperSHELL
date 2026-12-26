// Ported from hyper-shell (Apache-2.0):
//   Core/js/nightLight.js
//   tests/qml/tst_night_light.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: a saved value is an `Option<&serde_json::Value>` (None is `undefined`); the settings made whole are
// `Settings`; the secondary label is `SecondaryKind`; `wheel_steps` takes `f64::NAN` where JS passes `undefined`.

use serde_json::Value;

use crate::js::{number_to_string, round, string_of, string_to_number, trim};

// Night Light: its settings, the secondary label of SystemUI's NightDisplayTile and wlsunset's command line. Pure
// functions, tested in tests/qml/tst_night_light.qml.

// DMS NightModeService: minColorTemperature 1000, maxNightTemperature 6000, defaultNightTemperature 4000,
// neutralColorTemperature 6500; its temperature slider steps by 100.
pub const MIN_TEMPERATURE: f64 = 1000.0;
pub const MAX_TEMPERATURE: f64 = 6000.0;
pub const DEFAULT_TEMPERATURE: f64 = 4000.0;
pub const NEUTRAL_TEMPERATURE: f64 = 6500.0;
pub const TEMPERATURE_STEP: f64 = 100.0;
// Android's custom schedule defaults (Settings.Secure.NIGHT_DISPLAY_CUSTOM_START_TIME / END_TIME: 22:00 and 06:00).
pub const DEFAULT_START: &str = "22:00";
pub const DEFAULT_END: &str = "06:00";

/// ColorDisplayManager.AUTO_MODE_DISABLED and AUTO_MODE_CUSTOM_TIME (AUTO_MODE_TWILIGHT needs a location, which
/// wlsunset does not find by itself).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schedule {
    Manual,
    Custom,
}

impl Schedule {
    /// "manual" or "custom", as the settings keep it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Custom => "custom",
        }
    }
}

// `String(value ?? "")` of a saved field.
fn text_of(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(value) => string_of(value),
    }
}

// "H:MM" or "HH:MM" as "HH:MM", or "" when it is not a time of day.
pub fn parse_time(text: Option<&str>) -> String {
    // `/^\s*(\d{1,2}):(\d{2})\s*$/`
    let text = trim(text.unwrap_or(""));
    let Some((hours, minutes)) = text.split_once(':') else {
        return String::new();
    };
    let digits = |part: &str, lengths: std::ops::RangeInclusive<usize>| {
        lengths.contains(&part.len()) && part.chars().all(|c| c.is_ascii_digit())
    };
    if !digits(hours, 1..=2) || !digits(minutes, 2..=2) {
        return String::new();
    }
    let (hours, minutes) = (string_to_number(hours), string_to_number(minutes));
    if hours > 23.0 || minutes > 59.0 {
        return String::new();
    }
    format!("{:02}:{:02}", hours as u32, minutes as u32)
}

pub fn minutes_of(time: &str) -> f64 {
    let parsed = parse_time(Some(time));
    if parsed.is_empty() {
        return -1.0;
    }
    string_to_number(&parsed[..2]) * 60.0 + string_to_number(&parsed[3..])
}

pub fn clamp_temperature(value: &Value) -> f64 {
    let number = crate::js::to_number(value);
    if !number.is_finite() {
        return DEFAULT_TEMPERATURE;
    }
    let stepped = round(number / TEMPERATURE_STEP) * TEMPERATURE_STEP;
    MIN_TEMPERATURE.max(MAX_TEMPERATURE.min(stepped))
}

/// A saved value made whole: the master switch (off unless saved on), the temperature, the schedule and its times.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub on: bool,
    pub temperature: f64,
    pub schedule: Schedule,
    pub start: String,
    pub end: String,
}

// A saved value made whole: {on, temperature, schedule, start, end}; on: the master switch (off unless saved on).
pub fn normalize_settings(saved: Option<&Value>) -> Settings {
    let field = |name: &str| saved.and_then(|value| value.get(name));
    let or_default = |time: String, default: &str| {
        if time.is_empty() {
            default.to_string()
        } else {
            time
        }
    };
    Settings {
        on: field("on") == Some(&Value::Bool(true)),
        temperature: field("temperature").map_or(DEFAULT_TEMPERATURE, clamp_temperature),
        schedule: if field("schedule").and_then(Value::as_str) == Some("custom") {
            Schedule::Custom
        } else {
            Schedule::Manual
        },
        start: or_default(parse_time(Some(&text_of(field("start")))), DEFAULT_START),
        end: or_default(parse_time(Some(&text_of(field("end")))), DEFAULT_END),
    }
}

/// Which label the tile shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecondaryKind {
    /// "" without a schedule.
    None,
    /// Until the schedule's end.
    Until,
    /// On at the schedule's start.
    OnAt,
}

// NightDisplayTile.getSecondaryLabel(isNightLightActivated): which label, by the schedule and whether the light is on
// now: "until" | "onAt" (AUTO_MODE_CUSTOM_TIME, with toggleTime()), "" without a schedule.
pub fn secondary_kind(schedule: &str, on: bool) -> SecondaryKind {
    if schedule == "custom" {
        return if on {
            SecondaryKind::Until
        } else {
            SecondaryKind::OnAt
        };
    }
    SecondaryKind::None
}

// The time a custom schedule's label names: its end while on, its start while off ("" for other schedules).
pub fn toggle_time(schedule: &str, on: bool, start: &str, end: &str) -> String {
    if schedule != "custom" {
        return String::new();
    }
    let (time, default) = if on {
        (parse_time(Some(end)), DEFAULT_END)
    } else {
        (parse_time(Some(start)), DEFAULT_START)
    };
    if time.is_empty() {
        default.to_string()
    } else {
        time
    }
}

// Whether a time of day (minutes since midnight) is inside the night from start to end, which may cross midnight
// (NightDisplayService's custom time window).
pub fn in_window(start: &str, end: &str, now_minutes: f64) -> bool {
    let from = minutes_of(start);
    let to = minutes_of(end);
    if from < 0.0 || to < 0.0 || from == to {
        return false;
    }
    if from < to {
        now_minutes >= from && now_minutes < to
    } else {
        now_minutes >= from || now_minutes < to
    }
}

/// The hours and minutes of a time of day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeParts {
    pub hours: u32,
    pub minutes: u32,
}

// The hours and minutes of "HH:MM" (for formatting with the locale's time format), or null.
pub fn time_parts(time: &str) -> Option<TimeParts> {
    let parsed = parse_time(Some(time));
    if parsed.is_empty() {
        return None;
    }
    Some(TimeParts {
        hours: parsed[..2].parse().ok()?,
        minutes: parsed[3..].parse().ok()?,
    })
}

// wlsunset's command line: -t the night temperature, -T the day's; custom times as -s (sunset) and -S (sunrise).
// wlsunset has no "always on" and wants a day temperature above the night's: without a schedule it gets a day from
// 00:00 to 00:01 one kelvin warmer than the night, so the picture keeps the night temperature all day.
pub fn sunset_command(program: &str, settings: Option<&Value>) -> Vec<String> {
    let value = normalize_settings(settings);
    let night = value.temperature;
    let words = if value.schedule == Schedule::Custom {
        vec![
            "-t".to_string(),
            number_to_string(night),
            "-T".to_string(),
            number_to_string(NEUTRAL_TEMPERATURE),
            "-s".to_string(),
            value.start,
            "-S".to_string(),
            value.end,
        ]
    } else {
        vec![
            "-t".to_string(),
            number_to_string(night),
            "-T".to_string(),
            number_to_string(night + 1.0),
            "-S".to_string(),
            "00:00".to_string(),
            "-s".to_string(),
            "00:01".to_string(),
            "-d".to_string(),
            "60".to_string(),
        ]
    };
    std::iter::once(program.to_string()).chain(words).collect()
}

/// The notches a wheel has made and what it has turned beyond them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelSteps {
    pub steps: f64,
    pub rest: f64,
}

// A wheel or a touchpad turning a stepped control: the notches it makes from what it has turned so far (`accumulated`)
// and this event's angleDelta (120 a notch, a touchpad sends many small ones), as {steps, rest}; steps is positive
// upwards or to the right (QsSlider scales by angleDelta / 120 the same way). The rest carries to the next event.
pub fn wheel_steps(accumulated: f64, delta: f64) -> WheelSteps {
    // `Number(x) || 0`
    let or_zero = |value: f64| if value.is_nan() { 0.0 } else { value };
    let total = or_zero(accumulated) + or_zero(delta);
    let steps = if total >= 0.0 {
        (total / 120.0).floor()
    } else {
        -(-total / 120.0).floor()
    };
    WheelSteps {
        steps,
        rest: total - steps * 120.0,
    }
}

#[cfg(test)]
mod tests {
    use super as night;
    use super::{Schedule, SecondaryKind, TimeParts, WheelSteps};
    use crate::test_util::assert_close;
    use serde_json::json;

    // Night Light: its settings, NightDisplayTile's secondary label and wlsunset's command.

    #[test]
    fn parse_time() {
        assert_eq!(night::parse_time(Some("22:00")), "22:00");
        assert_eq!(night::parse_time(Some("6:05")), "06:05");
        assert_eq!(night::parse_time(Some(" 07:30 ")), "07:30");
        assert_eq!(night::parse_time(Some("24:00")), "");
        assert_eq!(night::parse_time(Some("7:60")), "");
        assert_eq!(night::parse_time(Some("seven")), "");
        assert_eq!(night::parse_time(None), "");
    }

    #[test]
    fn normalize_settings() {
        let defaults = night::normalize_settings(None);
        assert_close(defaults.temperature, 4000.0);
        assert_eq!(defaults.schedule, Schedule::Manual);
        assert_eq!(defaults.start, "22:00");
        assert_eq!(defaults.end, "06:00");
        assert!(!defaults.on, "off unless saved on");
        assert!(night::normalize_settings(Some(&json!({ "on": true }))).on);
        assert!(!night::normalize_settings(Some(&json!({ "on": "yes" }))).on);
        let clamped = night::normalize_settings(Some(
            &json!({ "temperature": 200, "schedule": "custom", "start": "21:5", "end": "7:15" }),
        ));
        assert_close(clamped.temperature, 1000.0);
        assert_eq!(clamped.schedule, Schedule::Custom);
        assert_eq!(clamped.start, "22:00");
        assert_eq!(clamped.end, "07:15");
        assert_close(
            night::normalize_settings(Some(&json!({ "temperature": 9000 }))).temperature,
            6000.0,
        );
        assert_close(
            night::normalize_settings(Some(&json!({ "temperature": 3456 }))).temperature,
            3500.0,
        );
        assert_eq!(
            night::normalize_settings(Some(&json!({ "schedule": "weekly" }))).schedule,
            Schedule::Manual
        );
        assert_eq!(
            night::normalize_settings(Some(&json!({ "schedule": "sun" }))).schedule,
            Schedule::Manual,
            "a saved Sunset to sunrise is no schedule"
        );
    }

    #[test]
    fn secondary_kind_follows_night_display_tile() {
        assert_eq!(
            night::secondary_kind("sun", true),
            SecondaryKind::None,
            "the sunset to sunrise schedule is gone"
        );
        assert_eq!(night::secondary_kind("custom", true), SecondaryKind::Until);
        assert_eq!(night::secondary_kind("custom", false), SecondaryKind::OnAt);
        assert_eq!(night::secondary_kind("manual", true), SecondaryKind::None);
        assert_eq!(night::secondary_kind("manual", false), SecondaryKind::None);
    }

    #[test]
    fn toggle_time() {
        assert_eq!(
            night::toggle_time("custom", true, "22:00", "06:30"),
            "06:30"
        );
        assert_eq!(
            night::toggle_time("custom", false, "22:00", "06:30"),
            "22:00"
        );
        assert_eq!(night::toggle_time("manual", true, "22:00", "06:30"), "");
    }

    #[test]
    fn in_window_across_midnight() {
        assert!(night::in_window("22:00", "06:00", 23.0 * 60.0));
        assert!(night::in_window("22:00", "06:00", 5.0 * 60.0 + 59.0));
        assert!(!night::in_window("22:00", "06:00", 6.0 * 60.0));
        assert!(!night::in_window("22:00", "06:00", 12.0 * 60.0));
        assert!(night::in_window("01:00", "05:00", 3.0 * 60.0));
        assert!(!night::in_window("01:00", "05:00", 0.0));
        assert!(!night::in_window("05:00", "05:00", 5.0 * 60.0));
    }

    #[test]
    fn time_parts() {
        assert_eq!(night::time_parts("06:30").unwrap().hours, 6);
        assert_eq!(night::time_parts("06:30").unwrap().minutes, 30);
        assert_eq!(
            night::time_parts("06:30"),
            Some(TimeParts {
                hours: 6,
                minutes: 30
            })
        );
        assert_eq!(night::time_parts("x"), None);
    }

    #[test]
    fn sunset_command() {
        assert_eq!(
            night::sunset_command("wlsunset", Some(&json!({ "temperature": 3000 }))),
            [
                "wlsunset", "-t", "3000", "-T", "3001", "-S", "00:00", "-s", "00:01", "-d", "60"
            ]
        );
        assert_eq!(
            night::sunset_command(
                "/x/wlsunset",
                Some(&json!({ "schedule": "custom", "start": "22:00", "end": "06:00" }))
            ),
            [
                "/x/wlsunset",
                "-t",
                "4000",
                "-T",
                "6500",
                "-s",
                "22:00",
                "-S",
                "06:00"
            ]
        );
        // A saved Sunset to sunrise is one temperature all day.
        assert_eq!(
            night::sunset_command("wlsunset", Some(&json!({ "schedule": "sun" })))[5..],
            ["-S", "00:00", "-s", "00:01", "-d", "60"]
        );
    }

    // A touchpad's many small deltas make one step per 120, the rest carried; a notch is one step either way.
    #[test]
    fn wheel_steps() {
        let result = |steps, rest| WheelSteps { steps, rest };
        assert_eq!(night::wheel_steps(0.0, 120.0), result(1.0, 0.0));
        assert_eq!(night::wheel_steps(0.0, -120.0), result(-1.0, 0.0));
        assert_eq!(night::wheel_steps(0.0, 15.0), result(0.0, 15.0));
        assert_eq!(night::wheel_steps(110.0, 15.0), result(1.0, 5.0));
        assert_eq!(night::wheel_steps(-110.0, -15.0), result(-1.0, -5.0));
        assert_eq!(night::wheel_steps(0.0, 360.0), result(3.0, 0.0));
        let mut rest = 0.0;
        let mut steps = 0.0;
        for _ in 0..20 {
            let result = night::wheel_steps(rest, 12.0);
            steps += result.steps;
            rest = result.rest;
        }
        assert_close(steps, 2.0); // twenty small deltas of 12 are two notches
        assert_eq!(night::wheel_steps(f64::NAN, f64::NAN), result(0.0, 0.0));
    }
}
