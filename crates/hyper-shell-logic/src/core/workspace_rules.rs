// Ported from hyper-shell (Apache-2.0):
//   Core/js/workspaceRules.js
//   tests/qml/tst_workspace_rules.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: the numbers are `i64` (HyperWM's workspace ids are integers); the result is `Ranges`, a list of
// `(monitor, Range)` in the order the rules first name the monitors (a JS object's insertion order) with a lookup.

use serde_json::Value;

use crate::js::{string_of, string_to_number};

/// The lowest and the highest number a rule puts on a monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub first: i64,
    pub last: i64,
}

/// The ranges by monitor, in the order the monitors first appear.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ranges(pub Vec<(String, Range)>);

impl Ranges {
    /// The range of a monitor.
    pub fn get(&self, monitor: &str) -> Option<&Range> {
        self.0
            .iter()
            .find(|(name, _)| name == monitor)
            .map(|(_, range)| range)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

// The workspace numbers HyperWM's workspace rules put on each monitor (`hyperctl -j workspacerules`: [{ workspaceString,
// monitor, enabled, ... }]). HyperDE gives every monitor its own ten by the monitors' order, the first 1-10, the second
// 11-20, and so on. { monitor: { first, last } }, the lowest and the highest number a rule puts on the monitor; rules of
// selectors (m[...], r[...]) or without a monitor count for nothing.
pub fn ranges(text: &str) -> Ranges {
    let Ok(rules) = serde_json::from_str::<Value>(text) else {
        return Ranges::default();
    };
    let mut result = Ranges::default();
    for rule in rules.as_array().into_iter().flatten() {
        let workspace = rule.get("workspaceString").filter(|value| !value.is_null());
        // `/^\d+$/.test(String(rule?.workspaceString ?? ""))`
        let id = workspace
            .filter(|value| {
                let text = string_of(value);
                !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
            })
            .map_or(0, |value| string_to_number(&string_of(value)) as i64);
        let monitor = rule.get("monitor").and_then(Value::as_str);
        let enabled_false = rule.get("enabled") == Some(&Value::Bool(false));
        let Some(monitor) = monitor.filter(|monitor| !monitor.is_empty()) else {
            continue;
        };
        if id <= 0 || enabled_false {
            continue;
        }
        match result.0.iter_mut().find(|(name, _)| name == monitor) {
            Some((_, range)) => {
                range.first = range.first.min(id);
                range.last = range.last.max(id);
            }
            None => result.0.push((
                monitor.to_string(),
                Range {
                    first: id,
                    last: id,
                },
            )),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super as rules;
    use super::{Range, Ranges};
    use serde_json::{Value, json};

    // [workspace, monitor, extra] as the rules of `hyperctl -j workspacerules`.
    fn rule_list(list: &[(&str, &str, Value)]) -> String {
        Value::Array(
            list.iter()
                .map(|(workspace, monitor, extra)| {
                    let mut rule = json!({
                        "workspaceString": workspace, "monitor": monitor, "enabled": true
                    });
                    for (key, value) in extra.as_object().into_iter().flatten() {
                        rule[key] = value.clone();
                    }
                    rule
                })
                .collect(),
        )
        .to_string()
    }

    fn range(first: i64, last: i64) -> Range {
        Range { first, last }
    }

    #[test]
    fn ranges() {
        let text = rule_list(&[
            ("1", "HDMI-A-2", json!({ "default": true })),
            ("2", "HDMI-A-2", Value::Null),
            ("10", "HDMI-A-2", Value::Null),
            ("11", "DP-2", Value::Null),
            ("20", "DP-2", Value::Null),
        ]);
        assert_eq!(
            rules::ranges(&text),
            Ranges(vec![
                ("HDMI-A-2".to_string(), range(1, 10)),
                ("DP-2".to_string(), range(11, 20))
            ])
        );
        assert_eq!(rules::ranges(&text).get("DP-2"), Some(&range(11, 20)));
    }

    #[test]
    fn rules_that_count_for_nothing() {
        // A selector, a rule without a monitor (a layout of the user's), a disabled one, a name.
        let text = rule_list(&[
            ("m[HDMI-A-2]", "HDMI-A-2", Value::Null),
            ("3", "", Value::Null),
            ("4", "DP-2", json!({ "enabled": false })),
            ("name:web", "DP-2", Value::Null),
        ]);
        assert_eq!(rules::ranges(&text), Ranges::default());
        assert_eq!(rules::ranges("not json"), Ranges::default());
        assert_eq!(rules::ranges("{}"), Ranges::default());
    }
}
