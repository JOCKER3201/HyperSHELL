// Ported from hyper-shell (Apache-2.0):
//   Core/WorkspaceRules.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the QML read the rules with `hyperctl -j workspacerules` at the start, after every `configreloaded` and when a
// monitor came or went. The shell runs inside HyperWM and reads them in process with the embed contract's
// `Host::workspace_rules` (contract 1.6, `HyperwmState::workspace_rules`) at the same moments: every rule becomes the
// `workspacerules` fields hyper-shell-logic's `core::workspace_rules` parses (`workspaceString`, `monitor`, `enabled`),
// so the ranges come out as the QML's. The QML singleton was made by the Recents module, its only reader; HyperWM's own
// overview replaced that module, and the embedded shell's `debug workspaceRules` IPC call (embedded/dispatchers.rs)
// reads it now.
//
// Owner: p3-recents.

use std::rc::{Rc, Weak};

use hyper_shell_logic::core::workspace_rules::{Range, Ranges};
use hypertk::embedded::contract::workspace::WorkspaceRuleInfo;
use hypertk::{Prop, Subscription};
use hypertk_svc_hyperwm::Event;

use crate::services::hyperwm::HyperwmState;

/// The workspace numbers each monitor holds by HyperWM's workspace rules (HyperDE gives every monitor its own ten by
/// the monitors' order). Read with `Host::workspace_rules` at the start, after every configuration reload and when a
/// monitor comes or goes; headless (no compositor) every range is `None`.
pub struct WorkspaceRules {
    /// `ranges`: `Rules.ranges(text)` of the last read; empty while nothing is read.
    pub ranges: Prop<Ranges>,
    hyperwm: Weak<HyperwmState>,
    _events: Subscription,
}

impl WorkspaceRules {
    /// The ranges of HyperWM's rules, kept current.
    pub fn new(hyperwm: &Rc<HyperwmState>) -> Rc<WorkspaceRules> {
        let rules = Rc::new_cyclic(|this: &Weak<WorkspaceRules>| {
            let events = {
                let this = this.clone();
                hyperwm.raw_event.connect(move |event| {
                    if matches!(
                        event,
                        Event::ConfigReloaded
                            | Event::MonitorAdded { .. }
                            | Event::MonitorAddedV2 { .. }
                            | Event::MonitorRemoved { .. }
                            | Event::MonitorRemovedV2 { .. }
                    ) && let Some(rules) = this.upgrade()
                    {
                        rules.read();
                    }
                })
            };
            WorkspaceRules {
                ranges: Prop::new(Ranges::default()),
                hyperwm: Rc::downgrade(hyperwm),
                _events: events,
            }
        });
        rules.read();
        rules
    }

    /// Reads the rules (`Host::workspace_rules`) into `ranges`.
    pub fn read(&self) {
        if let Some(hyperwm) = self.hyperwm.upgrade() {
            self.ranges.set(ranges_of(&hyperwm.workspace_rules()));
        }
    }

    /// `range(monitor)`: the numbers a monitor holds, `None` when no rule puts numbers on it (tracked).
    pub fn range(&self, monitor: &str) -> Option<Range> {
        self.ranges.with(|ranges| ranges.get(monitor).copied())
    }
}

/// The ranges of `rules`: each rule as the `workspacerules` object the logic parses (`workspaceString` = the selector,
/// `monitor`, `enabled`), so selectors, rules without a monitor and disabled rules count for nothing, as in the QML.
pub fn ranges_of(rules: &[WorkspaceRuleInfo]) -> Ranges {
    let json: Vec<serde_json::Value> = rules
        .iter()
        .map(|rule| {
            serde_json::json!({
                "workspaceString": rule.selector,
                "monitor": rule.monitor,
                "enabled": rule.enabled,
            })
        })
        .collect();
    hyper_shell_logic::core::workspace_rules::ranges(&serde_json::Value::Array(json).to_string())
}

#[cfg(test)]
mod tests {
    use hypertk::embedded::contract::Event as EmbedEvent;
    use hypertk::embedded::contract::OutputId;

    use super::*;
    use crate::embedded::host_calls::testing;

    /// A rule for `selector` on `monitor`.
    fn rule(selector: &str, monitor: Option<&str>, enabled: bool) -> WorkspaceRuleInfo {
        let mut rule = WorkspaceRuleInfo::default();
        rule.selector = selector.to_owned();
        rule.monitor = monitor.map(str::to_owned);
        rule.enabled = enabled;
        rule
    }

    #[test]
    fn a_range_is_the_logic_s_range_of_the_monitor() {
        let hyperwm = HyperwmState::headless();
        let rules = WorkspaceRules::new(&hyperwm);
        assert_eq!(rules.range("DP-1"), None);
        rules.ranges.set(hyper_shell_logic::core::workspace_rules::ranges(
            r#"[{"workspaceString": "1", "monitor": "DP-1"}, {"workspaceString": "10", "monitor": "DP-1"}]"#,
        ));
        assert_eq!(rules.range("DP-1"), Some(Range { first: 1, last: 10 }));
        assert_eq!(rules.range("HDMI-A-1"), None);
        assert!(hyperwm.take_requests().is_empty());
    }

    #[test]
    fn the_host_s_rules_become_the_ranges_as_the_qml_read_them() {
        let rules = [
            rule("1", Some("DP-1"), true),
            rule("10", Some("DP-1"), true),
            rule("11", Some("HDMI-A-1"), true),
            rule("20", Some("HDMI-A-1"), true),
            // Selectors, rules without a monitor and disabled rules count for nothing.
            rule("m[DP-1]", Some("DP-1"), true),
            rule("r[1-4]", Some("DP-1"), true),
            rule("name:web", Some("DP-1"), true),
            rule("5", None, true),
            rule("30", Some("DP-1"), false),
        ];
        let ranges = ranges_of(&rules);
        assert_eq!(ranges.get("DP-1"), Some(&Range { first: 1, last: 10 }));
        assert_eq!(
            ranges.get("HDMI-A-1"),
            Some(&Range {
                first: 11,
                last: 20
            })
        );
        assert_eq!(ranges.0.len(), 2);
    }

    #[test]
    fn the_rules_are_read_at_the_start_on_a_reload_and_when_a_monitor_comes_or_goes() {
        let (host, compositor) = testing::compositor(vec![
            testing::output(1, "DP-1", false),
            testing::output(2, "HDMI-A-1", false),
        ]);
        *host.workspace_rules.borrow_mut() = vec![
            rule("1", Some("DP-1"), true),
            rule("10", Some("DP-1"), true),
        ];
        let hyperwm = HyperwmState::embedded(compositor.clone());
        let rules = WorkspaceRules::new(&hyperwm);
        assert_eq!(rules.range("DP-1"), Some(Range { first: 1, last: 10 }));
        assert_eq!(host.take_calls(), ["workspace_rules"]);

        // A reload.
        *host.workspace_rules.borrow_mut() = vec![
            rule("1", Some("DP-1"), true),
            rule("10", Some("DP-1"), true),
            rule("11", Some("HDMI-A-1"), true),
            rule("20", Some("HDMI-A-1"), true),
        ];
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        assert_eq!(
            rules.range("HDMI-A-1"),
            Some(Range {
                first: 11,
                last: 20
            })
        );
        assert_eq!(host.take_calls(), ["workspace_rules"]);

        // A monitor goes: HyperWM switches the rules of the workspaces per monitor.
        host.outputs.borrow_mut().retain(|output| output.id.0 == 1);
        *host.workspace_rules.borrow_mut() = vec![
            rule("1", Some("DP-1"), true),
            rule("10", Some("DP-1"), true),
            rule("11", Some("HDMI-A-1"), false),
        ];
        compositor.handle_event(&EmbedEvent::OutputRemoved(OutputId(2)));
        assert_eq!(rules.range("HDMI-A-1"), None);
        assert!(host.take_calls().contains(&"workspace_rules".to_owned()));

        // A monitor comes.
        let second = testing::output(2, "HDMI-A-1", false);
        host.outputs.borrow_mut().push(second.clone());
        *host.workspace_rules.borrow_mut() = vec![rule("11", Some("HDMI-A-1"), true)];
        compositor.handle_event(&EmbedEvent::OutputAdded(second));
        assert_eq!(
            rules.range("HDMI-A-1"),
            Some(Range {
                first: 11,
                last: 11
            })
        );
        assert_eq!(rules.range("DP-1"), None);
        assert!(host.take_calls().contains(&"workspace_rules".to_owned()));
    }
}
