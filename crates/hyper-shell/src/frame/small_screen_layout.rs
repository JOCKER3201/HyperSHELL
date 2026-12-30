// Ported from hyper-shell (Apache-2.0):
//   Modules/Frame/SmallScreenLayout.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the QML hands its control program a runtime workspace rule for the screen (a Lua `workspace_rule`, sent again
// after every `configreloaded`). Inside HyperWM the shell hands the layout over with the embed contract's
// `Host::set_output_overrides` (contract 1.6, `HyperwmState::set_output_overrides`): the monocle layout and no gaps on
// the output's workspaces while the screen is phone-sized, cleared (`None`) when it stops being phone-sized and when
// the screen's layout goes. The overrides are not rules and HyperWM keeps them across configuration reloads, so
// nothing is sent again on `configreloaded`; HyperWM drops them itself when the output or the shell object goes (a
// restarted shell sets them again). A refusal of the compositor is logged once per screen with its error.
//
// Owner: next-frame-dock (docs/NEXT-PORT.md).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use hypertk::embedded::contract::HostError;
use hypertk::embedded::contract::options::Gaps;
use hypertk::embedded::contract::output::OutputOverrides;
use hypertk::{Memo, Subscription};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::services::hyperwm::HyperwmState;

/// The layout of a phone-sized screen: one window at a time.
pub const PHONE_LAYOUT: &str = "monocle";

/// What a phone-sized screen overrides on its output's workspaces: the [`PHONE_LAYOUT`], no gaps between the windows
/// and none at the output's edges.
pub fn phone_overrides() -> OutputOverrides {
    let mut overrides = OutputOverrides::new();
    overrides.layout = Some(PHONE_LAYOUT.to_owned());
    overrides.gaps_in = Some(Gaps::uniform(0));
    overrides.gaps_out = Some(Gaps::uniform(0));
    overrides
}

/// One window at a time and no gaps on a phone-sized screen (`ScreenProfile::phone_sized`: 7 inches and less), as on a
/// phone: the QML gives every workspace on that monitor the monocle layout and no gaps through a runtime workspace rule
/// for the monitor (`m[NAME]`); the port sets [`phone_overrides`] on the output with `Host::set_output_overrides` and
/// clears them when the screen stops being phone-sized or this layout drops. Every other screen keeps the layouts and
/// gaps HyperWM's configuration gives it.
pub struct SmallScreenLayout {
    /// SmallScreenLayout.qml's required property: `phone_sized` follows it, the log names its diagonal.
    pub profile: Rc<ScreenProfile>,
    /// `screenName`.
    pub screen_name: String,
    /// `phoneSized`: `profile.phoneSized`.
    pub phone_sized: Memo<bool>,
    hyperwm: Rc<HyperwmState>,
    /// The overrides are set on the output (the last call that the compositor took).
    applied: Cell<bool>,
    /// The compositor's refusal was logged for this screen.
    warned: Cell<bool>,
    /// The last refusal, for the tests and the logs.
    last_error: RefCell<Option<HostError>>,
    _subscriptions: Vec<Subscription>,
}

impl SmallScreenLayout {
    /// The layout of the profile's screen: applied once (`Component.onCompleted`) and whenever the screen turns
    /// phone-sized or stops being phone-sized, on the shell's compositor.
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<SmallScreenLayout> {
        SmallScreenLayout::with_hyperwm(profile, shell.services.hyperwm.clone())
    }

    /// [`SmallScreenLayout::new`] on the compositor adapter `hyperwm`.
    pub fn with_hyperwm(
        profile: Rc<ScreenProfile>,
        hyperwm: Rc<HyperwmState>,
    ) -> Rc<SmallScreenLayout> {
        let screen_name = profile.screen.name.clone();
        let phone_sized = {
            let profile = profile.clone();
            Memo::new(move || profile.phone_sized.get())
        };
        let layout = Rc::new_cyclic(|this: &Weak<SmallScreenLayout>| {
            // onPhoneSizedChanged: apply()
            let subscription = {
                let this = this.clone();
                phone_sized.on_change(move |_| {
                    if let Some(layout) = this.upgrade() {
                        layout.apply();
                    }
                })
            };
            SmallScreenLayout {
                profile,
                screen_name,
                phone_sized,
                hyperwm,
                applied: Cell::new(false),
                warned: Cell::new(false),
                last_error: RefCell::new(None),
                _subscriptions: vec![subscription],
            }
        });
        // Component.onCompleted
        layout.apply();
        layout
    }

    /// `apply()`: on a phone-sized screen sets [`phone_overrides`] on the output; on another screen clears what this
    /// layout set before. Nothing is sent when nothing changes.
    pub fn apply(&self) {
        if self.screen_name.is_empty() {
            return;
        }
        let phone_sized = self.phone_sized.get_untracked();
        if phone_sized == self.applied.get() {
            return;
        }
        let overrides = phone_sized.then(phone_overrides);
        match self
            .hyperwm
            .set_output_overrides(&self.screen_name, overrides)
        {
            Ok(()) => {
                self.applied.set(phone_sized);
                let size = if self.profile.physical_size_unknown() {
                    "the monitor reports no physical size"
                } else {
                    "physical size from the monitor"
                };
                log::info!(
                    "{}: phone layout {} (diagonal {:.1} in, {size})",
                    self.screen_name,
                    if phone_sized {
                        "applied: monocle, no gaps"
                    } else {
                        "cleared"
                    },
                    self.profile.diagonal_inches()
                );
            }
            Err(error) => {
                if !self.warned.replace(true) {
                    log::warn!(
                        "{}: HyperWM refused the phone layout's output overrides: {error}",
                        self.screen_name
                    );
                }
                *self.last_error.borrow_mut() = Some(error);
            }
        }
    }

    /// The compositor's last refusal of an override call, `None` when it took every one.
    #[cfg(test)]
    pub fn last_error(&self) -> Option<HostError> {
        self.last_error.borrow().clone()
    }
}

impl Drop for SmallScreenLayout {
    /// The screen's layout goes: what it set on the output is cleared. When the output itself is gone HyperWM dropped
    /// the overrides already, and the refusal is only logged at debug.
    fn drop(&mut self) {
        if !self.applied.get() {
            return;
        }
        if let Err(error) = self.hyperwm.set_output_overrides(&self.screen_name, None) {
            log::debug!(
                "{}: the phone layout's output overrides were not cleared: {error}",
                self.screen_name
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use hypertk::embedded::contract::OutputId;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::dialogs::dialogs::test_support::{capture_logs, captured_logs};
    use crate::embedded::host_calls::testing;
    use crate::services::hyperwm::MonitorInfo;

    const TOUCH: &str =
        r#"{"touch": true, "pointer": false, "keyboard": false, "tabletMode": false}"#;
    const PHONE_CALL: &str = "set_output_overrides 1 monocle 0,0,0,0 0,0,0,0";
    const CLEAR_CALL: &str = "set_output_overrides 1 none";

    fn shell(displays: Option<&str>) -> Shell {
        ShellContext::headless(HeadlessOptions {
            input: Some(TOUCH.to_owned()),
            displays: displays.map(str::to_owned),
            ..HeadlessOptions::default()
        })
    }

    /// A recording host listing `PHONE-1` (id 1), and the embedded adapter over it.
    fn recording() -> (Rc<testing::RecordingHost>, Rc<HyperwmState>) {
        let (host, compositor) = testing::compositor(vec![testing::output(1, "PHONE-1", false)]);
        (host, HyperwmState::embedded(compositor))
    }

    /// The override calls the host recorded since the last look.
    fn override_calls(host: &testing::RecordingHost) -> Vec<String> {
        host.take_calls()
            .into_iter()
            .filter(|call| call.starts_with("set_output_overrides"))
            .collect()
    }

    /// A 6.5-inch profile (phone-sized by the display override).
    fn phone_profile(shell: &Shell) -> Rc<ScreenProfile> {
        ScreenProfile::new(shell, ScreenInfo::fixed("PHONE-1", 412.0, 915.0, 2.625))
    }

    /// A monitor of `width` × `height` mm for the headless adapter's monitors.
    fn monitor(width: f64, height: f64) -> MonitorInfo {
        MonitorInfo {
            name: "PHONE-1".into(),
            width: 1080.0,
            height: 2400.0,
            physical_width: width,
            physical_height: height,
            scale: 2.625,
        }
    }

    #[test]
    fn a_phone_sized_screen_gets_the_monocle_layout_without_gaps_once() {
        let shell = shell(Some(r#"{"PHONE-1": {"diagonal": 6.5}}"#));
        let profile = phone_profile(&shell);
        assert!(profile.phone_sized.get());
        let (host, hyperwm) = recording();
        let layout = SmallScreenLayout::with_hyperwm(profile, hyperwm.clone());
        assert!(layout.phone_sized.get());
        assert_eq!(override_calls(&host), [PHONE_CALL]);
        // A reload and asking again: the overrides stay, nothing is sent again.
        hyperwm.emit_raw(hypertk_svc_hyperwm::Event::ConfigReloaded, None);
        layout.apply();
        assert!(override_calls(&host).is_empty());
        assert_eq!(layout.last_error(), None);
    }

    #[test]
    fn the_overrides_are_cleared_when_the_screen_stops_being_phone_sized() {
        let shell = shell(None);
        // A 6.5-inch panel (70 × 150 mm), then a 13-inch one (300 × 170 mm), then phone-sized again.
        shell
            .services
            .hyperwm
            .monitors
            .set(vec![monitor(70.0, 150.0)]);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("PHONE-1", 411.0, 914.0, 2.625));
        assert!(profile.phone_sized.get());
        let (host, hyperwm) = recording();
        let layout = SmallScreenLayout::with_hyperwm(profile, hyperwm);
        assert_eq!(override_calls(&host), [PHONE_CALL]);
        shell
            .services
            .hyperwm
            .monitors
            .set(vec![monitor(300.0, 170.0)]);
        assert!(!layout.phone_sized.get());
        assert_eq!(override_calls(&host), [CLEAR_CALL]);
        shell
            .services
            .hyperwm
            .monitors
            .set(vec![monitor(70.0, 150.0)]);
        assert_eq!(override_calls(&host), [PHONE_CALL]);
    }

    #[test]
    fn a_larger_screen_sends_nothing() {
        let shell = shell(None);
        shell
            .services
            .hyperwm
            .monitors
            .set(vec![monitor(300.0, 170.0)]);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("PHONE-1", 411.0, 914.0, 2.625));
        let (host, hyperwm) = recording();
        let layout = SmallScreenLayout::with_hyperwm(profile, hyperwm);
        assert!(!layout.phone_sized.get());
        assert!(override_calls(&host).is_empty());
        drop(layout);
        assert!(override_calls(&host).is_empty(), "nothing to clear");
    }

    #[test]
    fn the_overrides_are_cleared_when_the_layout_drops() {
        let shell = shell(Some(r#"{"PHONE-1": {"diagonal": 6.5}}"#));
        let (host, hyperwm) = recording();
        let layout = SmallScreenLayout::with_hyperwm(phone_profile(&shell), hyperwm);
        assert_eq!(override_calls(&host), [PHONE_CALL]);
        drop(layout);
        assert_eq!(override_calls(&host), [CLEAR_CALL]);
    }

    #[test]
    fn a_refusal_is_logged_once_per_screen_with_the_error() {
        let captured = capture_logs();
        let shell = shell(Some(r#"{"PHONE-1": {"diagonal": 6.5}}"#));
        let (host, hyperwm) = recording();
        *host.overrides_error.borrow_mut() =
            Some(HostError::InvalidArgument("unknown layout".to_owned()));
        let layout = SmallScreenLayout::with_hyperwm(phone_profile(&shell), hyperwm.clone());
        assert_eq!(
            layout.last_error(),
            Some(HostError::InvalidArgument("unknown layout".to_owned()))
        );
        // Asked again (nothing was applied, so it is sent again), refused again: no second line.
        layout.apply();
        assert_eq!(override_calls(&host), [PHONE_CALL, PHONE_CALL]);
        // NotSupported is counted by the adapter.
        host.unsupported.borrow_mut().insert("set_output_overrides");
        layout.apply();
        assert_eq!(
            layout.last_error(),
            Some(HostError::NotSupported("set_output_overrides"))
        );
        assert_eq!(hyperwm.not_supported_count("set_output_overrides"), 1);
        // Nothing was applied: nothing is cleared on drop.
        host.take_calls();
        drop(layout);
        assert!(override_calls(&host).is_empty());
        if captured {
            let lines: Vec<String> = captured_logs()
                .into_iter()
                .filter(|line| line.contains("refused the phone layout"))
                .collect();
            assert_eq!(lines.len(), 1, "{lines:?}");
            assert!(lines[0].starts_with("WARN "), "{lines:?}");
            assert!(lines[0].contains("PHONE-1"), "{lines:?}");
            assert!(lines[0].contains("unknown layout"), "{lines:?}");
        } else {
            println!("skipped: another logger is installed, the log lines are not seen");
        }
    }

    #[test]
    fn an_output_the_compositor_does_not_know_is_refused() {
        let shell = shell(Some(r#"{"PHONE-1": {"diagonal": 6.5}}"#));
        let (host, hyperwm) = recording();
        *host.overrides_error.borrow_mut() = Some(HostError::NoSuchOutput(OutputId(1)));
        let layout = SmallScreenLayout::with_hyperwm(phone_profile(&shell), hyperwm);
        assert_eq!(
            layout.last_error(),
            Some(HostError::NoSuchOutput(OutputId(1)))
        );
    }

    #[test]
    fn headless_the_call_is_recorded() {
        let shell = shell(Some(r#"{"PHONE-1": {"diagonal": 6.5}}"#));
        let layout = SmallScreenLayout::new(&shell, phone_profile(&shell));
        assert_eq!(
            shell.services.hyperwm.output_overrides_set(),
            [("PHONE-1".to_owned(), Some(phone_overrides()))]
        );
        assert!(shell.services.hyperwm.dispatched().is_empty());
        drop(layout);
        assert_eq!(shell.services.hyperwm.output_overrides_set().len(), 2);
    }
}
