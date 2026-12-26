// Ported from hyper-shell (Apache-2.0):
//   Core/Overrides.qml
// See LICENSES/Apache-2.0.txt.
//
// Owner: shell-core.

use serde_json::Value;

/// Settings given through the environment, mainly to try many kinds of screens on one machine:
/// `HYPER_SHELL_DISPLAYS` (`{"<output>": {"diagonal": 6.1}}`, the diagonal in inches of an output in place of what
/// the monitor reports) and `HYPER_SHELL_INPUT` (`{"touch": true, "pointer": false, "keyboard": false,
/// "tabletMode": false}`, the input devices in place of the detected ones). A value that is not JSON is logged
/// (`` `${name} is not JSON: ${error}` ``, warn) and taken as unset.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overrides {
    /// `displays`: the parsed `HYPER_SHELL_DISPLAYS`, `None` when unset, empty or not JSON.
    pub displays: Option<Value>,
    /// `input`: the parsed `HYPER_SHELL_INPUT`, `None` when unset, empty or not JSON.
    pub input: Option<Value>,
}

impl Overrides {
    /// From the process environment.
    pub fn from_env() -> Overrides {
        Overrides::from_values(
            std::env::var("HYPER_SHELL_DISPLAYS").ok().as_deref(),
            std::env::var("HYPER_SHELL_INPUT").ok().as_deref(),
        )
    }

    /// From the two variables' values (`parse` of each).
    pub fn from_values(displays: Option<&str>, input: Option<&str>) -> Overrides {
        Overrides {
            displays: Overrides::parse("HYPER_SHELL_DISPLAYS", displays),
            input: Overrides::parse("HYPER_SHELL_INPUT", input),
        }
    }

    /// `parse(name)`: `None` for an unset or empty value; JSON, or `None` with the warning.
    pub fn parse(name: &str, text: Option<&str>) -> Option<Value> {
        let text = text.filter(|text| !text.is_empty())?;
        match serde_json::from_str::<Value>(text) {
            // `JSON.parse("null")` is null: as unset.
            Ok(Value::Null) => None,
            Ok(value) => Some(value),
            Err(error) => {
                log::warn!("{name} is not JSON: {error}");
                None
            }
        }
    }

    /// `display(name)`: `displays?.[name] ?? null`.
    pub fn display(&self, name: &str) -> Option<Value> {
        member(self.displays.as_ref()?, name)
    }

    /// `input?.[name]` as a bool property reads it: `None` when `input` or the member is missing or null, else the
    /// member's JS truthiness (a boolean as it is).
    pub fn input_flag(&self, name: &str) -> Option<bool> {
        member(self.input.as_ref()?, name).map(|value| truthy(&value))
    }

    /// `Overrides.input === null`: `HYPER_SHELL_INPUT` is unset, empty or not JSON (Inputs probes the devices then).
    pub fn input_is_null(&self) -> bool {
        self.input.is_none()
    }
}

/// `value?.[name]` of a parsed value, `None` for a missing or null member (an array's element by its decimal index
/// and a string's code unit by its index, as JS reads them; other values have no members).
fn member(value: &Value, name: &str) -> Option<Value> {
    let index = || {
        name.parse::<usize>()
            .ok()
            .filter(|index| index.to_string() == name)
    };
    let found = match value {
        Value::Object(members) => members.get(name).cloned(),
        Value::Array(items) => index().and_then(|index| items.get(index).cloned()),
        Value::String(text) => index()
            .and_then(|index| text.encode_utf16().nth(index))
            .map(|unit| Value::String(String::from_utf16_lossy(&[unit]))),
        _ => None,
    };
    found.filter(|value| !value.is_null())
}

/// JavaScript's truthiness of a JSON value (what a `bool` property makes of it).
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::Overrides;

    #[test]
    fn values_are_json_or_unset() {
        // Overrides.qml parse(): an unset or empty variable is null, JSON.parse otherwise, null on an error.
        let overrides = Overrides::from_values(Some(r#"{"DP-1": {"diagonal": 6.1}}"#), Some(""));
        assert_eq!(overrides.displays, Some(json!({"DP-1": {"diagonal": 6.1}})));
        assert_eq!(overrides.input, None);
        assert!(overrides.input_is_null());
        assert_eq!(Overrides::parse("HYPER_SHELL_INPUT", None), None);
        assert_eq!(
            Overrides::parse("HYPER_SHELL_INPUT", Some("{touch: true}")),
            None
        );
        assert_eq!(Overrides::parse("HYPER_SHELL_INPUT", Some("[1")), None);
        assert_eq!(
            Overrides::parse("HYPER_SHELL_INPUT", Some("true")),
            Some(json!(true))
        );
    }

    #[test]
    fn display_reads_the_output_member() {
        // display(name): displays?.[name] ?? null
        let overrides = Overrides::from_values(
            Some(r#"{"DP-1": {"diagonal": 6.1}, "HDMI-A-1": null}"#),
            None,
        );
        assert_eq!(overrides.display("DP-1"), Some(json!({"diagonal": 6.1})));
        assert_eq!(overrides.display("HDMI-A-1"), None);
        assert_eq!(overrides.display("eDP-1"), None);
        assert_eq!(Overrides::default().display("DP-1"), None);
    }

    #[test]
    fn input_flags_follow_javascript_truthiness() {
        // Inputs.qml: `Overrides.input?.touch ?? detected.touch` into a bool property.
        let overrides = Overrides::from_values(
            None,
            Some(
                r#"{"touch": true, "pointer": false, "keyboard": 0, "tabletMode": "yes", "x": null}"#,
            ),
        );
        assert_eq!(overrides.input_flag("touch"), Some(true));
        assert_eq!(overrides.input_flag("pointer"), Some(false));
        assert_eq!(overrides.input_flag("keyboard"), Some(false));
        assert_eq!(overrides.input_flag("tabletMode"), Some(true));
        assert_eq!(overrides.input_flag("x"), None);
        assert_eq!(overrides.input_flag("missing"), None);
        assert!(!overrides.input_is_null());
        let numbers =
            Overrides::from_values(None, Some(r#"{"touch": 2, "pointer": "", "keyboard": []}"#));
        assert_eq!(numbers.input_flag("touch"), Some(true));
        assert_eq!(numbers.input_flag("pointer"), Some(false));
        assert_eq!(numbers.input_flag("keyboard"), Some(true));
    }
}
