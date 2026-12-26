// Ported from hyper-shell (Apache-2.0):
//   Core/js/workspaceRules.js
//   tests/qml/tst_workspace_rules.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: the numbers are `i64` (Hyprland's workspace ids are integers); the result is `Ranges`, a list of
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

// The workspace numbers Hyprland's workspace rules put on each monitor (`hyprctl -j workspacerules`: [{ workspaceString,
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
    use crate::recents::recents_layout::{self as layout, PendingDesk, Side, Workspace};
    use serde_json::{Value, json};

    // [workspace, monitor, extra] as the rules of `hyprctl -j workspacerules`.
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

    fn row(ids: &[i64]) -> Vec<i64> {
        ids.to_vec()
    }

    fn workspace(id: i64, name: Option<&str>, monitor: Option<&str>) -> Workspace {
        Workspace {
            id,
            name: name.map(String::from),
            monitor: monitor.map(String::from),
        }
    }

    fn pending(id: i64) -> PendingDesk {
        PendingDesk {
            id,
            ..PendingDesk::default()
        }
    }

    #[test]
    fn add_desk_within_the_monitors_range() {
        let second = range(11, 20);
        let side = |desks: &[i64], workspaces: &[Workspace], side, range: Option<&Range>| {
            layout::side_desk_id(desks, workspaces, &[], side, range)
        };
        assert_eq!(side(&row(&[12, 11]), &[], Side::Right, Some(&second)), 13);
        assert_eq!(
            side(&row(&[12, 11]), &[], Side::Left, Some(&second)),
            0,
            "the second monitor's row starts at 11"
        );
        assert_eq!(
            side(&row(&[20, 19]), &[], Side::Right, Some(&second)),
            0,
            "and ends at 20"
        );
        assert_eq!(side(&[], &[], Side::Right, Some(&second)), 11);
        // The other monitor's workspaces take nothing from this one's numbers.
        assert_eq!(
            side(
                &row(&[11]),
                &[workspace(1, Some("1"), None), workspace(2, Some("2"), None)],
                Side::Right,
                Some(&second)
            ),
            12
        );
        // A desk of another monitor's ten waiting here (its monitor unplugged) is not the row's end.
        assert_eq!(
            side(&row(&[22, 21, 12, 11]), &[], Side::Right, Some(&second)),
            13
        );
        // Without a range, 1 to 10 as before.
        assert_eq!(side(&row(&[12]), &[], Side::Right, None), 0);
    }

    #[test]
    fn new_desk_numbers_within_the_range() {
        let second = range(11, 20);
        let workspaces = [
            workspace(1, None, Some("HDMI-A-2")),
            workspace(11, None, Some("DP-2")),
        ];
        assert_eq!(
            layout::new_workspace_id(&workspaces, &[], Some(&second)),
            12
        );
        assert_eq!(
            layout::new_workspace_id(&workspaces, &[pending(12)], Some(&second)),
            13
        );
        assert_eq!(layout::new_workspace_id(&workspaces, &[], None), 2);
        // A full range gives the lowest free number from 1.
        let full: Vec<Workspace> = (11..=20)
            .map(|id| workspace(id, None, Some("DP-2")))
            .collect();
        assert_eq!(layout::new_workspace_id(&full, &[], Some(&second)), 1);
        // A displaced desk takes its own monitor's lowest free number.
        let entries = [PendingDesk {
            key: "new:1".to_string(),
            token: 1,
            id: 12,
            screen: Some("DP-2".to_string()),
        }];
        let taken = [
            workspace(12, None, Some("HDMI-A-2")),
            workspace(11, None, Some("DP-2")),
        ];
        let range_of = |screen: Option<&str>| (screen == Some("DP-2")).then_some(second);
        assert_eq!(
            layout::resolve_pending(&taken, &entries, Some(&range_of))[0].id,
            13
        );
    }
}
