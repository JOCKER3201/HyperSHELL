// hyper-shell, no QML counterpart: the logarithmic track of `ControlKind::LogSlider` (docs/SETTINGS.md section 6.4)
// for numbers that span decades, such as a display's luminances from 0.0001 to 10000 nits or brightness factors from
// 0.1 to 10: where a value sits on the track and which value a point of the track is, the key steps, and the text of
// the number field at the slider's end (what it shows and what may be typed into it). A special value below the
// range (HyperWM's -1 "From EDID", the shell's 0 "Automatic") takes the first part of the track and shows its label
// in the field.
//
// Owner: settings-core.

use super::{NumberParams, SpecialValue, format_number, parse_number, snap};

/// The part of the track, from its start, that chooses the special value.
pub(crate) const SPECIAL_SPAN: f64 = 0.05;
/// A key press moves the handle by this part of the logarithmic range (Page Up and Page Down by ten times as much).
const KEY_STEP: f64 = 0.01;
/// The significant digits a point of the track rounds its value to: 1000 nits, not 1003.
const SIGNIFICANT_DIGITS: i32 = 3;

/// A logarithmic track over a number's range, with an optional special value below it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LogScale {
    params: NumberParams,
    special: Option<SpecialValue>,
}

impl LogScale {
    /// The track of a range (`params`), and a value below it that its start offers.
    pub fn new(params: NumberParams, special: Option<SpecialValue>) -> LogScale {
        LogScale { params, special }
    }

    /// The low end of the logarithmic part: the minimum when it is positive, else the smallest positive value the
    /// step can express (0.0001 for a step of 0.0001). A range from zero has zero at the very start of its part.
    fn floor(&self) -> f64 {
        if self.params.min > 0.0 {
            self.params.min
        } else {
            self.params.step.max(f64::MIN_POSITIVE)
        }
    }

    /// Where the range starts on the track: after the special value's part, when there is one.
    fn start(&self) -> f64 {
        if self.special.is_some() {
            SPECIAL_SPAN
        } else {
            0.0
        }
    }

    /// Whether `value` is the special value (or below it).
    pub fn is_special(&self, value: f64) -> bool {
        self.special.is_some_and(|special| value <= special.value)
    }

    /// The value the start of the track gives (Home): the special value, else the minimum.
    pub fn first(&self) -> f64 {
        self.special
            .map_or(self.params.min, |special| special.value)
    }

    /// An ordinary value's place in the logarithmic range, 0 to 1.
    fn position(&self, value: f64) -> f64 {
        let (floor, max) = (self.floor(), self.params.max);
        if value <= floor || max <= floor {
            0.0
        } else {
            ((value / floor).ln() / (max / floor).ln()).clamp(0.0, 1.0)
        }
    }

    /// The ordinary value at a place of the logarithmic range: the minimum at its start, else the logarithmic value
    /// rounded to three significant digits, then to the step.
    fn value_at_position(&self, position: f64) -> f64 {
        let position = position.clamp(0.0, 1.0);
        if position <= 0.0 {
            return self.params.min;
        }
        let (floor, max) = (self.floor(), self.params.max);
        snap(
            significant(floor * (max / floor).powf(position), SIGNIFICANT_DIGITS),
            &self.params,
        )
    }

    /// A value's place on the track, 0 to 1 (values outside the range at its ends).
    pub fn fraction(&self, value: f64) -> f64 {
        if self.is_special(value) {
            return 0.0;
        }
        let start = self.start();
        start + (1.0 - start) * self.position(value)
    }

    /// The value at a place of the track, 0 to 1.
    pub fn value_at(&self, fraction: f64) -> f64 {
        let fraction = fraction.clamp(0.0, 1.0);
        if let Some(special) = self.special
            && fraction < SPECIAL_SPAN
        {
            return special.value;
        }
        let start = self.start();
        self.value_at_position((fraction - start) / (1.0 - start))
    }

    /// The value `steps` key presses from `value` (negative: down). A press moves by [`KEY_STEP`] of the logarithmic
    /// range and at least by one step of the number; down from the minimum is the special value, up from it the
    /// minimum.
    pub fn stepped(&self, value: f64, steps: f64) -> f64 {
        if self.is_special(value) {
            return if steps > 0.0 { self.params.min } else { value };
        }
        if steps < 0.0 && value <= self.params.min {
            return self.first();
        }
        let next = self.value_at_position(self.position(value) + steps * KEY_STEP);
        if (next - value).abs() < self.params.step / 2.0 {
            snap(value + steps.signum() * self.params.step, &self.params)
        } else {
            next
        }
    }

    /// The value as the field shows it: the special value's label, else the number with its unit, without trailing
    /// zeros (`0.2 nits`, `0.0005 nits`, `1.5×`).
    pub fn text(&self, value: f64) -> String {
        if let Some(special) = self.special
            && self.is_special(value)
        {
            return special.label.to_owned();
        }
        let decimals = shown_decimals(value, self.params.decimals);
        format_number(
            value,
            &NumberParams {
                decimals,
                ..self.params.clone()
            },
        )
    }

    /// What a person typed into the field: the special value's label (in any case) or a number at or below the
    /// special value chooses it; any other number, with or without its unit, is snapped to the step and clamped to
    /// the range. `None` when the text is no number.
    pub fn parse(&self, text: &str) -> Option<f64> {
        let trimmed = text.trim();
        if let Some(special) = self.special
            && trimmed.eq_ignore_ascii_case(special.label)
        {
            return Some(special.value);
        }
        let number = parse_number(trimmed, &self.params)?;
        match self.special {
            Some(special) if number <= special.value => Some(special.value),
            _ => Some(snap(number, &self.params)),
        }
    }
}

/// `value` rounded to `digits` significant digits (1003.7 → 1000 with three, 0.012345 → 0.0123).
fn significant(value: f64, digits: i32) -> f64 {
    if value == 0.0 || !value.is_finite() {
        return value;
    }
    let shift = digits - 1 - value.abs().log10().floor() as i32;
    // Whole powers of ten keep the result the nearest double of the rounded decimal.
    if shift >= 0 {
        let factor = 10f64.powi(shift);
        (value * factor).round() / factor
    } else {
        let factor = 10f64.powi(-shift);
        (value / factor).round() * factor
    }
}

/// The decimals `value` needs, at most `decimals`: its text with `decimals` decimals less the trailing zeros.
fn shown_decimals(value: f64, decimals: u8) -> u8 {
    let text = format!("{value:.*}", usize::from(decimals));
    text.split_once('.').map_or(0, |(_, fraction)| {
        u8::try_from(fraction.trim_end_matches('0').len()).unwrap_or(decimals)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::Unit;

    fn nits(min: f64, max: f64, step: f64, decimals: u8) -> NumberParams {
        NumberParams {
            min,
            max,
            step,
            decimals,
            integer: decimals == 0,
            unit: Unit::Suffix("nits"),
        }
    }

    const EDID: SpecialValue = SpecialValue {
        value: -1.0,
        label: "From EDID",
    };

    #[test]
    fn the_ends_of_the_track_are_the_ends_of_the_range_and_its_middle_is_the_geometric_mean() {
        let scale = LogScale::new(nits(40.0, 10_000.0, 1.0, 0), None);
        assert_eq!(scale.value_at(0.0), 40.0);
        assert_eq!(scale.value_at(1.0), 10_000.0);
        // The geometric mean of 40 and 10000 is 632.46, three significant digits 632.
        assert_eq!(scale.value_at(0.5), 632.0);
        assert!((scale.fraction(632.4555) - 0.5).abs() < 1e-6);
        assert_eq!(scale.fraction(40.0), 0.0);
        assert_eq!(scale.fraction(10_000.0), 1.0);
        // Values outside the range sit at its ends.
        assert_eq!(scale.fraction(20.0), 0.0);
        assert_eq!(scale.fraction(20_000.0), 1.0);
        // A factor from 0.1 to 10 has 1 in the middle.
        let factor = LogScale::new(
            NumberParams {
                min: 0.1,
                max: 10.0,
                step: 0.01,
                decimals: 2,
                integer: false,
                unit: Unit::Factor,
            },
            None,
        );
        assert_eq!(factor.value_at(0.5), 1.0);
        assert!((factor.fraction(1.0) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn a_point_of_the_track_rounds_to_three_significant_digits_and_the_step() {
        let scale = LogScale::new(nits(40.0, 10_000.0, 1.0, 0), None);
        for fraction in [0.1, 0.33, 0.77, 0.9] {
            let value = scale.value_at(fraction);
            assert_eq!(value, significant(value, 3), "{fraction}");
            assert_eq!(value.fract(), 0.0, "{fraction}");
        }
        assert_eq!(significant(1003.7, 3), 1000.0);
        assert_eq!(significant(0.012345, 3), 0.0123);
        assert_eq!(significant(0.0, 3), 0.0);
    }

    #[test]
    fn a_range_from_zero_has_zero_at_its_start_and_the_step_right_after_it() {
        let scale = LogScale::new(nits(0.0, 5.0, 0.0001, 4), None);
        assert_eq!(scale.value_at(0.0), 0.0);
        assert_eq!(scale.value_at(0.001), 0.0001);
        assert_eq!(scale.value_at(1.0), 5.0);
        assert_eq!(scale.fraction(0.0), 0.0);
        assert_eq!(scale.fraction(0.0001), 0.0);
        // Four and a half decades between 0.0001 and 5: 0.0224 nits is half way.
        assert_eq!(scale.value_at(0.5), 0.0224);
    }

    #[test]
    fn the_special_value_takes_the_start_of_the_track_and_the_range_follows_it() {
        let scale = LogScale::new(nits(80.0, 10_000.0, 1.0, 0), Some(EDID));
        assert_eq!(scale.value_at(0.0), -1.0);
        assert_eq!(scale.value_at(SPECIAL_SPAN / 2.0), -1.0);
        assert_eq!(scale.value_at(SPECIAL_SPAN), 80.0);
        assert_eq!(scale.value_at(1.0), 10_000.0);
        assert_eq!(scale.fraction(-1.0), 0.0);
        assert_eq!(scale.fraction(80.0), SPECIAL_SPAN);
        assert_eq!(scale.fraction(10_000.0), 1.0);
        assert!(scale.is_special(-1.0));
        assert!(!scale.is_special(0.0));
        assert_eq!(scale.first(), -1.0);
        // With zero inside the range (a minimum luminance), zero follows the special value.
        let minimum = LogScale::new(nits(0.0, 5.0, 0.0001, 4), Some(EDID));
        assert_eq!(minimum.value_at(0.0), -1.0);
        assert_eq!(minimum.value_at(SPECIAL_SPAN), 0.0);
        assert_eq!(minimum.value_at(1.0), 5.0);
    }

    #[test]
    fn keys_move_along_the_logarithmic_range_by_at_least_one_step() {
        let scale = LogScale::new(nits(80.0, 10_000.0, 1.0, 0), Some(EDID));
        // Up from the special value is the minimum, down from the minimum the special value.
        assert_eq!(scale.stepped(-1.0, 1.0), 80.0);
        assert_eq!(scale.stepped(-1.0, -1.0), -1.0);
        assert_eq!(scale.stepped(80.0, -1.0), -1.0);
        // A press is 1 % of the logarithmic range: about 5 % of the value here.
        let up = scale.stepped(1000.0, 1.0);
        assert!(up > 1000.0 && up < 1100.0, "{up}");
        let down = scale.stepped(1000.0, -1.0);
        assert!(down < 1000.0 && down > 900.0, "{down}");
        assert!(scale.stepped(1000.0, 10.0) > up);
        // The maximum stays.
        assert_eq!(scale.stepped(10_000.0, 1.0), 10_000.0);
        // Fine steps: one press always changes the value.
        let fine = LogScale::new(nits(0.0, 5.0, 0.0001, 4), None);
        assert_eq!(fine.stepped(0.0, 1.0), 0.0001);
        assert_eq!(fine.stepped(0.0001, -1.0), 0.0);
        assert_eq!(fine.stepped(0.0, -1.0), 0.0);
    }

    #[test]
    fn the_field_shows_the_label_or_the_number_without_trailing_zeros() {
        let scale = LogScale::new(nits(0.0, 5.0, 0.0001, 4), Some(EDID));
        assert_eq!(scale.text(-1.0), "From EDID");
        assert_eq!(scale.text(0.2), "0.2 nits");
        assert_eq!(scale.text(0.0005), "0.0005 nits");
        assert_eq!(scale.text(0.0), "0 nits");
        let whole = LogScale::new(nits(40.0, 10_000.0, 1.0, 0), None);
        assert_eq!(whole.text(203.0), "203 nits");
        let factor = LogScale::new(
            NumberParams {
                min: 0.1,
                max: 10.0,
                step: 0.01,
                decimals: 2,
                integer: false,
                unit: Unit::Factor,
            },
            None,
        );
        assert_eq!(factor.text(1.0), "1×");
        assert_eq!(factor.text(1.25), "1.25×");
    }

    #[test]
    fn typed_text_is_the_label_or_a_number_snapped_and_clamped() {
        let scale = LogScale::new(nits(80.0, 10_000.0, 1.0, 0), Some(EDID));
        assert_eq!(scale.parse("from edid"), Some(-1.0));
        assert_eq!(scale.parse(" From EDID "), Some(-1.0));
        assert_eq!(scale.parse("-1"), Some(-1.0));
        assert_eq!(scale.parse("-7"), Some(-1.0));
        assert_eq!(scale.parse("1000 nits"), Some(1000.0));
        assert_eq!(scale.parse("1499.6"), Some(1500.0));
        // Below the range but above the special value: the range's minimum; above it: the maximum.
        assert_eq!(scale.parse("0"), Some(80.0));
        assert_eq!(scale.parse("20000"), Some(10_000.0));
        assert_eq!(scale.parse("bright"), None);
        // Four decimals are kept as typed.
        let fine = LogScale::new(nits(0.0, 5.0, 0.0001, 4), None);
        assert_eq!(fine.parse("0.0005"), Some(0.0005));
        assert_eq!(fine.parse("0.00049"), Some(0.0005));
        assert_eq!(fine.parse("-3"), Some(0.0));
    }
}
