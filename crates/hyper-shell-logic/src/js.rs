// HyperTK, no upstream counterpart.
//
// The pieces of JavaScript's behaviour that the ported modules depend on and that Rust's standard library does
// differently: `Math.round`, `String()` of a JSON value, string order (UTF-16 code units), whitespace, and the
// accent-free lower case of `normalize("NFD").replace(/[̀-ͯ]/g, "")`.

use std::cmp::Ordering;

use serde_json::Value;

use crate::nfd_table::STRIPPED_NFD;

/// An environment as the JS modules read it (`{ HOME, XDG_DATA_HOME, ... }`): a variable that is not set reads as the
/// empty string, which is as false as `undefined` is in the `env.X || fallback` the modules write.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Env(std::collections::BTreeMap<String, String>);

impl Env {
    pub fn new(pairs: &[(&str, &str)]) -> Self {
        Self(
            pairs
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
        )
    }

    /// The variable's value, "" when it is not set.
    pub fn get(&self, name: &str) -> &str {
        self.0.get(name).map_or("", String::as_str)
    }

    pub fn set(&mut self, name: &str, value: &str) {
        self.0.insert(name.to_string(), value.to_string());
    }
}

/// `Math.round`: halves go towards positive infinity (-2.5 gives -2, 2.5 gives 3).
pub fn round(value: f64) -> f64 {
    if !value.is_finite() {
        return value;
    }
    let floor = value.floor();
    if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// `String(value)` of a JSON value, as JavaScript converts it.
pub fn string_of(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number_to_string(number.as_f64().unwrap_or(f64::NAN)),
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| {
                if item.is_null() {
                    String::new()
                } else {
                    string_of(item)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

/// `String(number)`: the shortest digits that read back as the same number, in positional notation from 1e-6 up to
/// 1e21 and in exponent notation (`1e+21`, `1.5e-7`) beyond; `-0` is "0".
pub fn number_to_string(value: f64) -> String {
    if value.is_nan() {
        "NaN".to_string()
    } else if value.is_infinite() {
        if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string()
    } else if value == 0.0 {
        "0".to_string()
    } else if value.abs() >= 1e21 || value.abs() < 1e-6 {
        let text = format!("{value:e}");
        match text.split_once('e') {
            Some((mantissa, exponent)) if !exponent.starts_with('-') => {
                format!("{mantissa}e+{exponent}")
            }
            _ => text,
        }
    } else {
        format!("{value}")
    }
}

/// `Number(value)` of a JSON value.
pub fn to_number(value: &Value) -> f64 {
    match value {
        Value::Null => 0.0,
        Value::Bool(flag) => f64::from(u8::from(*flag)),
        Value::Number(number) => number.as_f64().unwrap_or(f64::NAN),
        Value::String(text) => string_to_number(text),
        Value::Array(_) => string_to_number(&string_of(value)),
        Value::Object(_) => f64::NAN,
    }
}

/// `Number(text)`: the empty string is 0, `0x`, `0o` and `0b` prefixes are read, anything else that is not a decimal
/// literal (or `Infinity`) is NaN.
pub fn string_to_number(text: &str) -> f64 {
    let text = trim(text);
    if text.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if let Some(digits) = text.strip_prefix(prefix) {
            return u64::from_str_radix(digits, radix).map_or(f64::NAN, |number| number as f64);
        }
    }
    match text {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if !text
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
    {
        return f64::NAN;
    }
    text.parse::<f64>().unwrap_or(f64::NAN)
}

/// `parseInt(text, 10)`: the integer prefix after optional white space and a sign; NaN when there is none.
pub fn parse_int(text: &str) -> f64 {
    let text = text.trim_start_matches(is_space);
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let length = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    if length == 0 {
        return f64::NAN;
    }
    let value = digits[..length].parse::<f64>().unwrap_or(f64::NAN);
    if negative { -value } else { value }
}

/// `Number.isInteger` of a JSON value.
pub fn as_integer(value: &Value) -> Option<i64> {
    let number = value.as_f64()?;
    (number.is_finite() && number == number.trunc() && number.abs() <= 9_007_199_254_740_991.0)
        .then_some(number as i64)
}

/// The order `a < b` gives on JavaScript strings: by UTF-16 code unit (Rust's `str` order is by code point, which
/// differs for characters beyond the Basic Multilingual Plane against U+E000..U+FFFF).
pub fn cmp_utf16(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// Whether JavaScript counts a character as white space or a line terminator (`\s`, `String.prototype.trim`).
pub fn is_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

/// `String.prototype.trim`.
pub fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `text.split(/\s+/).filter(term => term !== "")`.
pub fn words(text: &str) -> Vec<&str> {
    text.split(is_space)
        .filter(|word| !word.is_empty())
        .collect()
}

/// `String.prototype.normalize("NFD")` with the combining marks U+0300..U+036F removed. Hangul syllables are
/// decomposed by the algorithm of the Unicode standard (section 3.12), every other character by the table.
/// Canonical reordering of the marks that stay is not done.
pub fn strip_accents(text: &str) -> String {
    const S_BASE: u32 = 0xAC00;
    const L_BASE: u32 = 0x1100;
    const V_BASE: u32 = 0x1161;
    const T_BASE: u32 = 0x11A7;
    const T_COUNT: u32 = 28;
    const N_COUNT: u32 = 588;
    let mut result = String::with_capacity(text.len());
    for c in text.chars() {
        let code = c as u32;
        if (0x300..=0x36f).contains(&code) {
            continue;
        }
        if (S_BASE..S_BASE + 11172).contains(&code) {
            let index = code - S_BASE;
            let parts = [
                L_BASE + index / N_COUNT,
                V_BASE + (index % N_COUNT) / T_COUNT,
                T_BASE + index % T_COUNT,
            ];
            for (n, part) in parts.into_iter().enumerate() {
                if n < 2 || part != T_BASE {
                    result.extend(char::from_u32(part));
                }
            }
            continue;
        }
        match STRIPPED_NFD.binary_search_by_key(&code, |entry| entry.0) {
            Ok(at) => result.push_str(STRIPPED_NFD[at].1),
            Err(_) => result.push(c),
        }
    }
    result
}

/// Lower case without accents, trimmed: the text as the apps' names are sorted and searched
/// (`toLowerCase()`, `normalize("NFD")`, the combining marks removed, `trim()`).
pub fn normalize_text(text: &str) -> String {
    trim(&strip_accents(&text.to_lowercase())).to_string()
}

/// `a.localeCompare(b)`, approximated: Qt's engine compares with ICU's collation of the session's locale, which this
/// cannot reproduce in full. This is the shape of the CLDR root collation for Latin text: three levels, compared in
/// turn. First the letters and digits (white space and punctuation before digits before letters, punctuation in the
/// root order, letters without regard to accents or case); then the accents; then the case, lower before upper.
pub fn locale_compare(a: &str, b: &str) -> Ordering {
    // The CLDR root order of the ASCII punctuation, after white space and before the digits.
    const PUNCTUATION: &str = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";
    fn primary(c: char) -> (u8, u32) {
        if c.is_alphabetic() {
            (3, c as u32)
        } else if c.is_numeric() {
            (2, c as u32)
        } else if let Some(at) = PUNCTUATION.find(c) {
            (1, at as u32 + 1)
        } else if is_space(c) {
            (0, c as u32)
        } else {
            (1, 1000 + c as u32)
        }
    }
    // A character as its base lower-case letter, whether it had an accent, and whether it was upper case.
    fn parts(c: char) -> (char, Option<char>, bool) {
        let lower = c.to_lowercase().next().unwrap_or(c);
        let stripped = strip_accents(&lower.to_string())
            .chars()
            .next()
            .unwrap_or(lower);
        let accent = (stripped != lower).then_some(lower);
        (stripped, accent, c.is_uppercase())
    }
    let units =
        |text: &str| -> Vec<(char, Option<char>, bool)> { text.chars().map(parts).collect() };
    let (a_parts, b_parts) = (units(a), units(b));
    let base = |parts: &[(char, Option<char>, bool)]| -> Vec<(u8, u32)> {
        parts.iter().map(|part| primary(part.0)).collect()
    };
    base(&a_parts)
        .cmp(&base(&b_parts))
        .then_with(|| {
            a_parts
                .iter()
                .map(|part| part.1)
                .cmp(b_parts.iter().map(|part| part.1))
        })
        .then_with(|| {
            a_parts
                .iter()
                .map(|part| part.2)
                .cmp(b_parts.iter().map(|part| part.2))
        })
        .then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_round_of_halves() {
        assert_eq!(round(2.5), 3.0);
        assert_eq!(round(-2.5), -2.0);
        assert_eq!(round(-0.5), 0.0);
        assert_eq!(round(0.5), 1.0);
        assert_eq!(round(1.4999999999999998), 1.0);
        assert_eq!(round(0.49999999999999994), 0.0);
        assert_eq!(round(-3.5), -3.0);
    }

    #[test]
    fn string_of_json_values() {
        assert_eq!(string_of(&serde_json::json!(2)), "2");
        assert_eq!(string_of(&serde_json::json!(2.5)), "2.5");
        assert_eq!(string_of(&serde_json::json!(true)), "true");
        assert_eq!(string_of(&serde_json::json!(null)), "null");
        assert_eq!(string_of(&serde_json::json!([1, 2])), "1,2");
        assert_eq!(string_of(&serde_json::json!({})), "[object Object]");
    }

    #[test]
    fn number_to_string_as_javascript_prints() {
        assert_eq!(number_to_string(-0.0), "0");
        assert_eq!(number_to_string(5.0), "5");
        assert_eq!(number_to_string(-2.5), "-2.5");
        assert_eq!(number_to_string(0.000001), "0.000001");
        assert_eq!(number_to_string(1e-7), "1e-7");
        assert_eq!(number_to_string(-1.5e-7), "-1.5e-7");
        assert_eq!(
            number_to_string(123456789012345680000.0),
            "123456789012345680000"
        );
        assert_eq!(number_to_string(1e21), "1e+21");
        assert_eq!(number_to_string(1.5e300), "1.5e+300");
        assert_eq!(number_to_string(9007199254740993.0), "9007199254740992");
        assert_eq!(number_to_string(f64::NAN), "NaN");
        assert_eq!(number_to_string(f64::NEG_INFINITY), "-Infinity");
    }

    #[test]
    fn number_of_strings() {
        assert_eq!(string_to_number(" 7 "), 7.0);
        assert_eq!(string_to_number(""), 0.0);
        assert_eq!(string_to_number("0x10"), 16.0);
        assert_eq!(string_to_number(".5"), 0.5);
        assert!(string_to_number("inf").is_nan());
        assert!(string_to_number("1_0").is_nan());
        assert!(string_to_number("12px").is_nan());
        assert_eq!(string_to_number("1e3"), 1000.0);
        assert_eq!(to_number(&serde_json::json!([5])), 5.0);
    }

    #[test]
    fn parse_int_prefixes() {
        assert_eq!(parse_int("4800"), 4800.0);
        assert_eq!(parse_int("  -12px"), -12.0);
        assert_eq!(parse_int("+7.9"), 7.0);
        assert!(parse_int("abc").is_nan());
        assert!(parse_int("").is_nan());
        assert!(parse_int("-").is_nan());
    }

    #[test]
    fn utf16_order_differs_from_code_point_order() {
        // U+FF5E (BMP) against U+1F600 (a surrogate pair, 0xD83D...): UTF-16 puts the pair first.
        assert_eq!(cmp_utf16("\u{ff5e}", "\u{1f600}"), Ordering::Greater);
        assert_eq!("\u{ff5e}".cmp("\u{1f600}"), Ordering::Less);
        assert_eq!(cmp_utf16("a", "b"), Ordering::Less);
    }

    #[test]
    fn accents_come_off() {
        assert_eq!(normalize_text("  Café "), "cafe");
        assert_eq!(normalize_text("Émile"), "emile");
        assert_eq!(normalize_text("ǅ"), "ǆ");
        assert_eq!(normalize_text("\u{feff}x\u{feff}"), "x");
        assert_eq!(strip_accents("e\u{301}"), "e");
        // Hangul syllables decompose into their jamo, without a final one where there is none.
        assert_eq!(strip_accents("\u{ac00}"), "\u{1100}\u{1161}");
        assert_eq!(strip_accents("\u{d55c}"), "\u{1112}\u{1161}\u{11ab}");
    }

    #[test]
    fn white_space_is_javascripts() {
        assert!(is_space('\u{feff}'));
        assert!(!is_space('\u{85}'));
        assert_eq!(words(" a \t b\n"), ["a", "b"]);
    }

    // The order Qt's engine gives these words with ICU and an English or Polish locale (observed in Qt 6).
    #[test]
    fn locale_order_is_the_collation_of_a_locale() {
        let mut words = [
            "a", "B", "b", "A", "ä", "z", "10", "9", "_x", " x", "Z", "é", "e", "E", "Éa", "ea",
            "a b", "ab", "a-b", "a1", "1a", "Ω", "я",
        ];
        words.sort_by(|a, b| locale_compare(a, b));
        assert_eq!(
            words,
            [
                " x", "_x", "10", "1a", "9", "a", "A", "ä", "a b", "a-b", "a1", "ab", "b", "B",
                "e", "E", "é", "ea", "Éa", "z", "Z", "Ω", "я"
            ]
        );
        assert_eq!(locale_compare("same", "same"), Ordering::Equal);
    }
}
