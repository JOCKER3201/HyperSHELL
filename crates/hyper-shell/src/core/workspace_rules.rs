// Ported from hyper-shell (Apache-2.0):
//   Core/WorkspaceRules.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the rules are read with Hyprland's IPC (`j/workspacerules`, the same JSON as `hyprctl -j workspacerules`)
// unless HYPER_SHELL_HYPRCTL names a stand-in program, which is run as the QML runs hyprctl (as HyprlandDecoration
// does); the reload and the monitors' coming and going are the adapter's raw events. The QML singleton is made by the
// Recents module, its only reader, when the module is made (the QML creates it on first use, which is the overview's
// start), so a shell without the overview never reads the rules. A read that fails (no compositor, a stand-in that
// cannot start) keeps the ranges it had, as the QML's `Process` that never finishes a stream does.
//
// Owner: p3-recents.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::workspace_rules::{self as rules, Range, Ranges};
use hypertk::core::EventLoop;
use hypertk::{Prop, Subscription};
use hypertk_svc_hyprland::Event;

use crate::services::hyprland::{HyprlandState, run_stand_in};

/// The arguments of the read, after the program (`[hyprctl, "-j", "workspacerules"]`).
pub const STAND_IN_ARGS: [&str; 2] = ["-j", "workspacerules"];

/// The IPC request of the read.
pub const REQUEST: &str = "j/workspacerules";

/// The workspace numbers each monitor holds by Hyprland's workspace rules (HyperDE gives every monitor its own ten by
/// the monitors' order), read at the start, after every `configreloaded` and when a monitor comes or goes
/// (`monitoradded`, `monitorremoved`, and their v2 forms). Outside Hyprland nothing is read and every range is `None`.
pub struct WorkspaceRules {
    /// `inHyprland`: `HYPRLAND_INSTANCE_SIGNATURE` is set and not empty.
    pub in_hyprland: bool,
    /// `ranges`: `Rules.ranges(text)` of the last reply.
    pub ranges: Prop<Ranges>,
    hyprland: Rc<HyprlandState>,
    hyprctl: Option<String>,
    event_loop: Option<EventLoop>,
    /// `reader.running`.
    running: Cell<bool>,
    /// `reader.again`: asked again while it ran.
    again: Cell<bool>,
    this: Weak<WorkspaceRules>,
    _events: Subscription,
}

/// Whether a raw event asks for a new read (`configreloaded`, `/^monitor(added|removed)(v2)?$/`).
fn rereads(event: &Event) -> bool {
    matches!(
        event,
        Event::ConfigReloaded
            | Event::MonitorAdded { .. }
            | Event::MonitorAddedV2 { .. }
            | Event::MonitorRemoved { .. }
            | Event::MonitorRemovedV2 { .. }
    ) || matches!(
        event.name(),
        "configreloaded"
            | "monitoradded"
            | "monitoraddedv2"
            | "monitorremoved"
            | "monitorremovedv2"
    )
}

impl WorkspaceRules {
    /// Reads at once (`Component.onCompleted: read()`) and again on the events above; a read asked for while one runs
    /// reads once more when it is done (the `Process`'s `again`).
    pub fn new(
        in_hyprland: bool,
        hyprland: &Rc<HyprlandState>,
        hyprctl: Option<String>,
        event_loop: Option<&EventLoop>,
    ) -> Rc<WorkspaceRules> {
        let this = Rc::new_cyclic(|weak: &Weak<WorkspaceRules>| {
            // Connections { target: Hyprland; onRawEvent }
            let events = {
                let weak = weak.clone();
                hyprland.raw_event.connect(move |event| {
                    if rereads(event)
                        && let Some(rules) = weak.upgrade()
                    {
                        rules.read();
                    }
                })
            };
            WorkspaceRules {
                in_hyprland,
                ranges: Prop::new(Ranges::default()),
                hyprland: hyprland.clone(),
                hyprctl,
                event_loop: event_loop.cloned(),
                running: Cell::new(false),
                again: Cell::new(false),
                this: weak.clone(),
                _events: events,
            }
        });
        // Component.onCompleted: read()
        this.read();
        this
    }

    /// `range(monitor)`: the numbers a monitor holds, `None` when no rule puts numbers on it (tracked).
    pub fn range(&self, monitor: &str) -> Option<Range> {
        self.ranges.with(|ranges| ranges.get(monitor).copied())
    }

    /// `read()`: nothing outside Hyprland.
    pub fn read(&self) {
        if !self.in_hyprland {
            return;
        }
        if self.running.get() {
            self.again.set(true);
        } else {
            self.run();
        }
    }

    /// `reader.running = true`; on exit the ranges, and the read once more when asked again meanwhile.
    fn run(&self) {
        self.running.set(true);
        let weak = self.this.clone();
        let done = move |reply: std::io::Result<String>| {
            let Some(this) = weak.upgrade() else {
                return;
            };
            // stdout.onStreamFinished: ranges = Rules.ranges(text)
            if let Ok(text) = reply {
                this.ranges.set(rules::ranges(&text));
            }
            // onExited
            this.running.set(false);
            if this.again.replace(false) {
                this.run();
            }
        };
        match &self.hyprctl {
            Some(program) => run_stand_in(self.event_loop.as_ref(), program, &STAND_IN_ARGS, done),
            None => self.hyprland.request(REQUEST, done),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use super::*;

    /// Hyprland's `j/workspacerules` reply for HyperDE's rules (src/debug/HyprCtl.cpp getWorkspaceRuleData: one object
    /// per rule with `workspaceString`, `monitor` when set, and the other fields only when set).
    const REPLY: &str = r#"[
        {"workspaceString": "1", "monitor": "DP-1", "default": true},
        {"workspaceString": "10", "monitor": "DP-1"},
        {"workspaceString": "11", "monitor": "HDMI-A-1", "persistent": true},
        {"workspaceString": "20", "monitor": "HDMI-A-1"},
        {"workspaceString": "special:scratch", "monitor": "DP-1"}
    ]"#;

    fn answer(hyprland: &HyprlandState, reply: io::Result<String>) -> Vec<String> {
        let requests = hyprland.take_requests();
        let commands = requests.iter().map(|r| r.command.clone()).collect();
        let mut reply = Some(reply);
        for request in requests {
            let next = match &reply {
                Some(Ok(text)) => Ok(text.clone()),
                _ => Err(io::Error::other("failed")),
            };
            request.answer(reply.take().unwrap_or(next));
        }
        commands
    }

    #[test]
    fn the_rules_are_read_at_the_start_and_give_the_logic_s_ranges() {
        let hyprland = HyprlandState::headless();
        let rules = WorkspaceRules::new(true, &hyprland, None, None);
        assert_eq!(rules.range("DP-1"), None);
        assert_eq!(answer(&hyprland, Ok(REPLY.to_owned())), [REQUEST]);
        assert_eq!(rules.ranges.get(), rules::ranges(REPLY));
        assert_eq!(rules.range("DP-1"), Some(Range { first: 1, last: 10 }));
        assert_eq!(
            rules.range("HDMI-A-1"),
            Some(Range {
                first: 11,
                last: 20
            })
        );
        assert_eq!(rules.range("eDP-1"), None);
    }

    #[test]
    fn reloads_and_monitors_read_again_and_a_read_asked_during_one_runs_once_more() {
        let hyprland = HyprlandState::headless();
        let rules = WorkspaceRules::new(true, &hyprland, None, None);
        answer(&hyprland, Ok("[]".to_owned()));
        let events = [
            Event::ConfigReloaded,
            Event::MonitorAdded {
                name: "DP-2".into(),
            },
            Event::MonitorAddedV2 {
                id: 2,
                name: "DP-2".into(),
                description: String::new(),
            },
            Event::MonitorRemoved {
                name: "DP-2".into(),
            },
            Event::MonitorRemovedV2 {
                id: 2,
                name: "DP-2".into(),
                description: String::new(),
            },
        ];
        for event in events {
            hyprland.raw_event.emit(event.clone());
            assert_eq!(
                answer(&hyprland, Ok(REPLY.to_owned())),
                [REQUEST],
                "{event:?} reads again"
            );
        }
        // Other events read nothing.
        hyprland.raw_event.emit(Event::Unknown {
            name: "bottomswipe".into(),
            data: String::new(),
        });
        hyprland.raw_event.emit(Event::Unknown {
            name: "monitoraddedv3".into(),
            data: String::new(),
        });
        assert!(hyprland.take_requests().is_empty());
        // Asked twice while one runs: one more read when it is done, not at once.
        rules.read();
        let first = hyprland.take_requests();
        assert_eq!(first.len(), 1);
        rules.read();
        rules.read();
        assert!(hyprland.take_requests().is_empty());
        for request in first {
            request.answer(Ok("[]".to_owned()));
        }
        assert!(rules.ranges.get().is_empty());
        assert_eq!(answer(&hyprland, Ok(REPLY.to_owned())), [REQUEST]);
        assert!(hyprland.take_requests().is_empty());
        assert_eq!(rules.range("DP-1"), Some(Range { first: 1, last: 10 }));
        // A failed read keeps the ranges.
        rules.read();
        answer(&hyprland, Err(io::Error::other("not connected")));
        assert_eq!(rules.range("DP-1"), Some(Range { first: 1, last: 10 }));
    }

    #[test]
    fn nothing_is_read_outside_hyprland() {
        let hyprland = HyprlandState::headless();
        let rules = WorkspaceRules::new(false, &hyprland, None, None);
        hyprland.raw_event.emit(Event::ConfigReloaded);
        rules.read();
        assert!(hyprland.take_requests().is_empty());
        assert_eq!(rules.range("DP-1"), None);
    }

    /// A program of the test's `PATH`.
    fn in_path(name: &str) -> Option<PathBuf> {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|candidate| candidate.is_file())
    }

    #[test]
    fn a_stand_in_program_is_run_instead_of_the_ipc_request() {
        // The stand-in is `true` from the test's PATH: it prints nothing, so its stream is "" and Rules.ranges("")
        // gives no ranges; a stand-in that cannot start keeps the ranges.
        let Some(program) = in_path("true") else {
            println!("skipped: no `true` in PATH");
            return;
        };
        let event_loop = EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("a loop"));
        let hyprland = HyprlandState::headless();
        let rules = WorkspaceRules::new(
            true,
            &hyprland,
            Some(program.to_string_lossy().into_owned()),
            Some(&event_loop),
        );
        assert!(hyprland.take_requests().is_empty(), "no IPC request");
        let wait = |rules: &WorkspaceRules| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while rules.running.get() && Instant::now() < deadline {
                event_loop
                    .dispatch(Some(Duration::from_millis(20)))
                    .expect("the loop");
            }
            assert!(!rules.running.get(), "the stand-in ran and exited");
        };
        wait(&rules);
        rules.ranges.set(rules::ranges(REPLY));
        rules.read();
        wait(&rules);
        assert!(rules.ranges.get().is_empty(), "Rules.ranges(\"\")");
        // A stand-in that cannot start: the ranges stay.
        let missing = WorkspaceRules::new(
            true,
            &hyprland,
            Some(
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/p3-recents/no-such-hyprctl")
                    .to_string_lossy()
                    .into_owned(),
            ),
            Some(&event_loop),
        );
        missing.ranges.set(rules::ranges(REPLY));
        missing.read();
        wait(&missing);
        assert_eq!(missing.range("DP-1"), Some(Range { first: 1, last: 10 }));
    }
}
