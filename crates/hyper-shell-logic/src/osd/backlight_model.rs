// Ported from hyper-shell (Apache-2.0):
//   Modules/Osd/backlightModel.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: `readNumber`'s NaN is `f64::NAN`; `parseInt` is `crate::js::parse_int`; `Number(text)` is
// `crate::js::string_to_number`.

use crate::js::{parse_int, round, string_to_number, trim};

// Reading and setting a screen's backlight through brightnessctl: its machine-readable output, a level as a
// command argument, and the level of a raw sysfs reading.

/// A backlight device: `{ name, class, current, max }`.
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    pub name: String,
    pub class: String,
    pub current: f64,
    pub max: f64,
}

// One line of `brightnessctl --machine-readable info`: "name,class,current,percent%,max", for example
// "intel_backlight,backlight,4800,50%,9600". Returns null for anything else.
pub fn parse_info(text: &str) -> Option<Info> {
    let line = text.split('\n').find(|entry| !trim(entry).is_empty())?;
    let fields: Vec<&str> = trim(line).split(',').collect();
    if fields.len() < 5 {
        return None;
    }
    let current = string_to_number(fields[2]);
    let max = string_to_number(fields[fields.len() - 1]);
    if fields[0].is_empty() || !current.is_finite() || !max.is_finite() || max <= 0.0 {
        return None;
    }
    Some(Info {
        name: fields[0].to_string(),
        class: fields[1].to_string(),
        current,
        max,
    })
}

// The level, 0 to 1, of a raw reading of actual_brightness against max_brightness.
pub fn level(current: f64, max: f64) -> f64 {
    if max.is_nan() || max <= 0.0 || !current.is_finite() {
        return 0.0;
    }
    0.0_f64.max(1.0_f64.min(current / max))
}

// The text of a sysfs attribute as a number, or NaN.
pub fn read_number(text: &str) -> f64 {
    let value = parse_int(trim(text));
    if value.is_finite() { value } else { f64::NAN }
}

// The argument of `brightnessctl set` for a level: a whole percent, never below minimum (a black screen cannot be
// brought back with a pointer).
pub fn set_argument(value: f64, minimum: Option<f64>) -> String {
    let low = minimum.unwrap_or(0.01);
    let clamped = low.max(1.0_f64.min(if value.is_finite() { value } else { low }));
    format!("{}%", round(clamped * 100.0))
}

#[cfg(test)]
mod tests {
    use super as backlight;
    use crate::test_util::assert_close;

    #[test]
    fn parses_the_machine_readable_line() {
        let info = backlight::parse_info("intel_backlight,backlight,4800,50%,9600\n").unwrap();
        assert_eq!(info.name, "intel_backlight");
        assert_eq!(info.class, "backlight");
        assert_close(info.current, 4800.0);
        assert_close(info.max, 9600.0);
    }

    #[test]
    fn first_non_empty_line_counts() {
        assert_eq!(
            backlight::parse_info("\nacpi_video0,backlight,3,60%,5\n")
                .unwrap()
                .name,
            "acpi_video0"
        );
    }

    #[test]
    fn rejects_other_output() {
        assert_eq!(backlight::parse_info(""), None);
        assert_eq!(backlight::parse_info("No devices found"), None);
        assert_eq!(backlight::parse_info("a,backlight,x,50%,100"), None);
        assert_eq!(backlight::parse_info("a,backlight,5,50%,0"), None);
    }

    #[test]
    fn level_of_a_raw_reading() {
        assert_close(backlight::level(4800.0, 9600.0), 0.5);
        assert_close(backlight::level(0.0, 100.0), 0.0);
        assert_close(backlight::level(200.0, 100.0), 1.0);
        assert_close(backlight::level(5.0, 0.0), 0.0);
        assert_close(backlight::level(f64::NAN, 100.0), 0.0);
    }

    #[test]
    fn reads_a_sysfs_number() {
        assert_close(backlight::read_number("4800\n"), 4800.0);
        assert!(backlight::read_number("").is_nan());
        assert!(backlight::read_number("abc").is_nan());
    }

    #[test]
    fn set_argument() {
        assert_eq!(backlight::set_argument(0.5, None), "50%");
        assert_eq!(backlight::set_argument(0.456, None), "46%");
        assert_eq!(backlight::set_argument(0.0, None), "1%");
        assert_eq!(backlight::set_argument(2.0, None), "100%");
        assert_eq!(backlight::set_argument(0.005, Some(0.02)), "2%");
        assert_eq!(backlight::set_argument(f64::NAN, None), "1%");
    }
}
