// Ported from hyper-shell (Apache-2.0):
//   Modules/Frame/SmallScreenLayout.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the `Process` running `hyprctl eval RULE` is a request on Hyprland's IPC (`HyprlandState::request("eval
// RULE")`, PORT-MAP section 3, as screen_effects.rs sends its Lua); `rule.running` and `rule.again` are private cells,
// the answer's arrival (any answer, a failure too) the process's `onExited`. `Connections { target: Hyprland;
// onRawEvent }` is `HyprlandState::raw_event`'s `Event::ConfigReloaded`.
//
// Owner: next-frame-dock (docs/NEXT-PORT.md).

use std::cell::Cell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::profile;
use hypertk::{Memo, Subscription};
use hypertk_svc_hyprland::Event;

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::services::hyprland::HyprlandState;

/// One window at a time and no gaps on a phone-sized screen (`ScreenProfile::phone_sized`: 7 inches and less), as on a
/// phone: every workspace on that monitor gets Hyprland's monocle layout and no gaps, through a workspace rule for the
/// monitor (`m[NAME]`, `profile::phone_workspace_rule`) that Hyprland merges into a rule it has for the same workspaces
/// and applies to the workspaces already there as well. A reload of Hyprland's config drops rules made at runtime, so
/// it comes again after each one (the `configreloaded` event). Larger screens keep the layouts and gaps their config
/// gives them.
pub struct SmallScreenLayout {
    #[allow(
        dead_code,
        reason = "SmallScreenLayout.qml's required property, kept with the layout; `phone_sized` reads it"
    )]
    pub profile: Rc<ScreenProfile>,
    /// `screenName`.
    pub screen_name: String,
    /// `phoneSized`: `profile.phoneSized`.
    pub phone_sized: Memo<bool>,
    hyprland: Weak<HyprlandState>,
    this: Weak<SmallScreenLayout>,
    /// `rule.running`: a request is waiting for its answer.
    running: Cell<bool>,
    /// `rule.again`: asked again while it ran.
    again: Cell<bool>,
    _subscriptions: Vec<Subscription>,
}

impl SmallScreenLayout {
    /// The layout of the profile's screen: applied at once (`Component.onCompleted`), when the screen turns
    /// phone-sized, and after every reload of Hyprland's configuration.
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<SmallScreenLayout> {
        let screen_name = profile.screen.name.clone();
        let phone_sized = {
            let profile = profile.clone();
            Memo::new(move || profile.phone_sized.get())
        };
        let hyprland = shell.services.hyprland.clone();
        let layout = Rc::new_cyclic(|this: &Weak<SmallScreenLayout>| {
            let mut subscriptions = Vec::new();
            // onPhoneSizedChanged: apply()
            {
                let this = this.clone();
                subscriptions.push(phone_sized.on_change(move |_| {
                    if let Some(layout) = this.upgrade() {
                        layout.apply();
                    }
                }));
            }
            // Connections { target: Hyprland; onRawEvent: configreloaded → apply() }
            {
                let this = this.clone();
                subscriptions.push(hyprland.raw_event.connect(move |event| {
                    if matches!(event, Event::ConfigReloaded)
                        && let Some(layout) = this.upgrade()
                    {
                        layout.apply();
                    }
                }));
            }
            SmallScreenLayout {
                profile,
                screen_name,
                phone_sized,
                hyprland: Rc::downgrade(&hyprland),
                this: this.clone(),
                running: Cell::new(false),
                again: Cell::new(false),
                _subscriptions: subscriptions,
            }
        });
        // Component.onCompleted
        layout.apply();
        layout
    }

    /// `apply()`: the rule for this screen when it is phone-sized; asked again while a request runs, it is sent once
    /// more when that one has been answered.
    pub fn apply(&self) {
        if !self.phone_sized.get_untracked() || self.screen_name.is_empty() {
            return;
        }
        if self.running.get() {
            self.again.set(true);
            return;
        }
        let Some(hyprland) = self.hyprland.upgrade() else {
            return;
        };
        self.running.set(true);
        let this = self.this.clone();
        hyprland.request(
            &format!("eval {}", profile::phone_workspace_rule(&self.screen_name)),
            move |_| {
                // onExited
                let Some(layout) = this.upgrade() else {
                    return;
                };
                layout.running.set(false);
                if layout.again.replace(false) {
                    layout.apply();
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::services::hyprland::MonitorInfo;

    const TOUCH: &str =
        r#"{"touch": true, "pointer": false, "keyboard": false, "tabletMode": false}"#;

    fn shell(displays: Option<&str>) -> Shell {
        ShellContext::headless(HeadlessOptions {
            input: Some(TOUCH.to_owned()),
            displays: displays.map(str::to_owned),
            ..HeadlessOptions::default()
        })
    }

    fn commands(shell: &Shell) -> Vec<String> {
        shell
            .services
            .hyprland
            .take_requests()
            .into_iter()
            .map(|request| {
                let command = request.command.clone();
                request.answer(Ok("ok".to_owned()));
                command
            })
            .collect()
    }

    /// profile.js phoneWorkspaceRule("PHONE-1"), as SmallScreenLayout.qml hands it to `hyprctl eval`.
    const RULE: &str = r#"eval hl.workspace_rule({ workspace = "m[PHONE-1]", layout = "monocle", gaps_in = 0, gaps_out = 0, float_gaps = 0 })"#;

    #[test]
    fn a_phone_sized_screen_gets_its_rule_at_once_and_after_every_reload() {
        let shell = shell(Some(r#"{"PHONE-1": {"diagonal": 6.5}}"#));
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("PHONE-1", 412.0, 915.0, 2.625));
        assert!(profile.phone_sized.get());
        let layout = SmallScreenLayout::new(&shell, profile);
        assert!(layout.phone_sized.get());
        assert_eq!(commands(&shell), [RULE]);
        // configreloaded: again.
        shell
            .services
            .hyprland
            .raw_event
            .emit(Event::ConfigReloaded);
        assert_eq!(commands(&shell), [RULE]);
        // Other events: nothing.
        shell.services.hyprland.raw_event.emit(Event::Unknown {
            name: "workspacev2".into(),
            data: "1,1".into(),
        });
        assert!(commands(&shell).is_empty());
    }

    #[test]
    fn asked_while_a_request_runs_it_is_sent_once_more_after_the_answer() {
        let shell = shell(Some(r#"{"PHONE-1": {"diagonal": 6.5}}"#));
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("PHONE-1", 412.0, 915.0, 2.625));
        let layout = SmallScreenLayout::new(&shell, profile);
        let first = shell.services.hyprland.take_requests();
        assert_eq!(first.len(), 1);
        // Two reloads while it runs: one more request, after the answer.
        shell
            .services
            .hyprland
            .raw_event
            .emit(Event::ConfigReloaded);
        layout.apply();
        assert!(shell.services.hyprland.take_requests().is_empty());
        for request in first {
            // A failure counts as the process's exit too.
            request.answer(Err(std::io::Error::other("no Hyprland")));
        }
        assert_eq!(commands(&shell), [RULE]);
        assert!(commands(&shell).is_empty());
    }

    #[test]
    fn a_larger_screen_gets_nothing_until_it_turns_phone_sized() {
        let shell = shell(None);
        // A 13-inch laptop panel (300 × 170 mm), then a 6.5-inch one (70 × 150 mm): phoneSized changes, the rule
        // follows.
        let monitor = |width, height| MonitorInfo {
            name: "PHONE-1".into(),
            width: 1080.0,
            height: 2400.0,
            physical_width: width,
            physical_height: height,
            scale: 2.625,
        };
        shell
            .services
            .hyprland
            .monitors
            .set(vec![monitor(300.0, 170.0)]);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("PHONE-1", 411.0, 914.0, 2.625));
        assert!(!profile.phone_sized.get());
        let layout = SmallScreenLayout::new(&shell, profile);
        assert!(commands(&shell).is_empty());
        shell
            .services
            .hyprland
            .raw_event
            .emit(Event::ConfigReloaded);
        assert!(commands(&shell).is_empty(), "nothing on a larger screen");
        shell
            .services
            .hyprland
            .monitors
            .set(vec![monitor(70.0, 150.0)]);
        assert!(layout.phone_sized.get());
        assert_eq!(commands(&shell), [RULE]);
    }
}
