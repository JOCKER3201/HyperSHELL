//! hyper-shell, no QML counterpart: the Host calls the embedded shell makes itself and what it does when the
//! compositor answers `NotSupported` (docs/SHELL-P7.md section 6).
//!
//! Every call goes through `hypertk_svc_embed::Compositor`'s typed wrappers, which count each `NotSupported` answer
//! and log the first one per method at info (HyperTK's docs/EMBEDDED.md section 6.4); the functions here add the
//! shell's own fallback: nothing happens, or the caller's fallback runs. Outputs are named by their connector (the
//! shell's screens), so each function looks the output's id up in the compositor's model first.

use hypertk::embedded::contract::output::OutputOverrides;
use hypertk::embedded::contract::overview::OutputStyle;
use hypertk::embedded::contract::{ElementId, HostError, OutputId};
use hypertk::embedded::services::Compositor;

/// HyperWM's overview dispatcher and its toggle (the dock's overview button and the IPC's `recents`).
pub const OVERVIEW_DISPATCHER: &str = "overview";
/// HyperWM's home dispatcher (the home button, show desktop and the IPC's home functions).
pub const HOME_DISPATCHER: &str = "home";
/// The argument both take to toggle.
pub const TOGGLE: &str = "toggle";
/// The home dispatcher's action that sends an output's windows under the desktop (HOME.md: `home show [output]`).
pub const SHOW: &str = "show";
/// The home dispatcher's action that brings an output's windows back (HOME.md: `home hide [output]`).
pub const HIDE: &str = "hide";

/// The home dispatcher's argument for `action` (`SHOW` or `HIDE`) on the output named `output`.
pub fn home_argument(action: &str, output: &str) -> String {
    format!("{action} {output}")
}

/// HyperWM's request-socket command that changes the cursor theme and size (`hyperctl setcursor THEME SIZE`).
pub const SET_CURSOR_COMMAND: &str = "setcursor";

/// The `setcursor` request for `theme` and `size`.
pub fn set_cursor_request(theme: &str, size: i32) -> String {
    format!("{SET_CURSOR_COMMAND} {theme} {size}")
}

/// HyperWM's `setcursor THEME SIZE` (the settings specification's way to apply hyper-shell.lua's cursor theme and size
/// to the compositor, section 7.3): the embed contract has no cursor theme call, so the shell, which runs on the
/// compositor's thread, hands the request to the compositor's own request socket in process (`Socket1::invoke`, the
/// path `hyperctl setcursor` takes, which also starts the compositor's cursor sync to GTK's dconf keys). Returns
/// whether the compositor answered `ok`; false (and nothing happens) when the request socket does not exist (headless,
/// unit tests) or the compositor refuses the values.
pub fn set_cursor(theme: &str, size: i32) -> bool {
    let Some(socket) = hyperwm_compositor::ipc::s1::s1::sock().try_pin() else {
        return false;
    };
    let reply = socket.invoke(&set_cursor_request(theme, size));
    if reply != "ok" {
        log::info!("HyperWM: setcursor {theme} {size}: {reply}");
    }
    reply == "ok"
}

/// HyperWM's request-socket command that sets an option for as long as the compositor runs (`hyperctl keyword`).
pub const KEYWORD_COMMAND: &str = "keyword";

/// The `keyword` request that sets the option `name` to `value` in HyperWM's classic text form.
pub fn keyword_request(name: &str, value: &str) -> String {
    format!("{KEYWORD_COMMAND} {name} {value}")
}

/// The `getoption` request of `name` in its JSON form (`hyperctl -j getoption NAME`).
pub fn get_option_request(name: &str) -> String {
    format!("j/getoption {name}")
}

/// `hyperctl keyword NAME VALUE`: the embed contract has no call that sets an option, so the shell, which runs on the
/// compositor's thread, hands the request to the compositor's own request socket in process (`Socket1::invoke`), as
/// [`set_cursor`] does. The value lives in HyperWM's run-time layer above the configuration files: it takes effect at
/// once, is never written to a file and is dropped by a configuration reload. `Err` carries the compositor's refusal,
/// or says that no request socket exists (headless, unit tests).
pub fn keyword(name: &str, value: &str) -> Result<(), String> {
    let Some(socket) = hyperwm_compositor::ipc::s1::s1::sock().try_pin() else {
        return Err("the compositor has no request socket".to_owned());
    };
    match socket.invoke(&keyword_request(name, value)).as_str() {
        "ok" => Ok(()),
        reply => Err(reply.to_owned()),
    }
}

/// HyperWM's `j/configsources` report as text (`hyperctl -j configsources`): where the options come from, the runtime
/// layer apart. `None` when the compositor has no request socket (headless, unit tests).
pub fn config_sources() -> Option<String> {
    let socket = hyperwm_compositor::ipc::s1::s1::sock().try_pin()?;
    Some(socket.invoke("j/configsources"))
}

/// What a JSON `getoption` reply says about whether the configuration files set the option: `Some(set)` for an
/// option's reply (`{"option": "...", "int": 1, "set": true }`), `None` for anything else (`no such option`).
pub fn parse_option_set(reply: &str) -> Option<bool> {
    serde_json::from_str::<serde_json::Value>(reply)
        .ok()?
        .get("set")?
        .as_bool()
}

/// Whether HyperWM reports the option `name` as set (`getoption`'s `set`: a value from the user's files, or one set at
/// run time since the last reload). `None` when the compositor knows no such option or has no request socket.
pub fn option_is_set(name: &str) -> Option<bool> {
    let socket = hyperwm_compositor::ipc::s1::s1::sock().try_pin()?;
    parse_option_set(&socket.invoke(&get_option_request(name)))
}

/// The id of the output named `name` (its connector), `None` when the compositor does not list it.
pub fn output_id(compositor: &Compositor, name: &str) -> Option<OutputId> {
    compositor
        .outputs()
        .into_iter()
        .find(|output| output.name == name)
        .map(|output| output.id)
}

/// The connector name of an output, `None` when the compositor does not list it.
pub fn output_name(compositor: &Compositor, output: OutputId) -> Option<String> {
    compositor.output(output).map(|info| info.name)
}

/// The toggle argument of the overview and home dispatchers for the output named `output` (`toggle OUTPUT`; "": the
/// bare `toggle`, the compositor's focused output).
pub fn toggle_argument(output: &str) -> String {
    if output.is_empty() {
        TOGGLE.to_owned()
    } else {
        format!("{TOGGLE} {output}")
    }
}

/// `dispatch("overview", "toggle OUTPUT")`: HyperWM's overview opens on the output named `output` ("": the focused
/// one), or closes. The dock and the IPC name their screen: the compositor's focused output may not have followed the
/// pointer to the shell's element that was clicked. On an error nothing happens (the wrapper logs it at debug).
/// Returns whether the compositor took it.
pub fn toggle_overview(compositor: &Compositor, output: &str) -> bool {
    compositor
        .dispatch(OVERVIEW_DISPATCHER, &toggle_argument(output))
        .is_ok()
}

/// `dispatch("home", "toggle OUTPUT")`: HyperWM sends the windows of the output named `output` ("": the focused one)
/// under the desktop, or brings them back (HOME.md). On an error nothing happens (logged at debug by the wrapper).
/// Returns whether the compositor took it.
pub fn toggle_home(compositor: &Compositor, output: &str) -> bool {
    compositor
        .dispatch(HOME_DISPATCHER, &toggle_argument(output))
        .is_ok()
}

/// `dispatch("home", "show OUTPUT")` or `dispatch("home", "hide OUTPUT")`: home starts or ends on that output, and
/// asking again for the state it is in changes nothing (HOME.md). On an error nothing happens (logged at debug by the
/// wrapper). Returns whether the compositor took it. `ShellState::ask_compositor_home` (core/shell_state.rs) sends
/// every home request of show desktop and the IPC through it, so that the home has one path inside the compositor.
pub fn set_home(compositor: &Compositor, action: &str, output: &str) -> bool {
    compositor
        .dispatch(HOME_DISPATCHER, &home_argument(action, output))
        .is_ok()
}

/// What the screen profile hands HyperWM for one output (`OutputStyle`'s fields).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// Physical pixels per density-independent pixel.
    pub px_per_dp: f64,
    /// The frame's corner radius in dp.
    pub frame_radius: f64,
    /// Whether the output is used by touch first.
    pub touch_first: bool,
}

/// `set_output_style(output, style)` for the output named `screen` (`None`: the shell lets go, on shutdown). Ignored
/// when the output is not listed or the compositor does not take it (HyperWM keeps its own values). Returns whether
/// the compositor took it.
pub fn set_output_style(compositor: &Compositor, screen: &str, style: Option<Style>) -> bool {
    let Some(output) = output_id(compositor, screen) else {
        return false;
    };
    let style =
        style.map(|style| OutputStyle::new(style.px_per_dp, style.frame_radius, style.touch_first));
    compositor.set_output_style(output, style).is_ok()
}

/// `set_shell_overlay(output, open)` for the output named `screen`: whether the drawer, the shade or the power menu is
/// open there. Ignored when the output is not listed or the compositor does not take it. Returns whether the
/// compositor took it.
pub fn set_shell_overlay(compositor: &Compositor, screen: &str, open: bool) -> bool {
    let Some(output) = output_id(compositor, screen) else {
        return false;
    };
    compositor.set_shell_overlay(output, open).is_ok()
}

/// `set_keyboard_focus(element)`: a desktop element takes the keyboard, or with `None` gives it back. When the
/// compositor does not take it the desktop gets no keys (logged once by the wrapper). Returns whether it took it.
pub fn set_keyboard_focus(compositor: &Compositor, element: Option<ElementId>) -> bool {
    compositor.set_keyboard_focus(element).is_ok()
}

/// `set_output_overrides(output, overrides)` (embed contract 1.6) for the output named `screen`: the layout and gaps
/// the shell overrides on that output's workspaces, `None` to clear them. HyperTK's compositor service has no wrapper
/// for it, so the call goes to the host directly; the caller counts a `NotSupported` answer
/// (`HyperwmState::set_output_overrides`). A screen the compositor does not list, or a detached service, is a
/// `Failed` that says so.
pub fn set_output_overrides(
    compositor: &Compositor,
    screen: &str,
    overrides: Option<OutputOverrides>,
) -> Result<(), HostError> {
    let Some(output) = output_id(compositor, screen) else {
        return Err(HostError::Failed(format!(
            "the compositor lists no output {screen}"
        )));
    };
    let Some(host) = compositor.host() else {
        return Err(HostError::Failed(
            "the shell is detached from the compositor".to_owned(),
        ));
    };
    host.set_output_overrides(output, overrides)
}

// Launches stay in this process: the shell starts apps with `hypertk_svc_desktop::launch` (the
// table's fallback for `exec`), so it makes no `exec` call of its own.

#[cfg(test)]
pub(crate) mod testing {
    //! A recording host for the embedded unit tests: it lists outputs, records every call it receives and answers
    //! `NotSupported` for the calls a test names (HyperWM today answers that for the calls of its "Picture and tools"
    //! fleet).

    use std::cell::RefCell;
    use std::collections::BTreeSet;
    use std::rc::Rc;

    use hypertk::embedded::contract::dispatch::{DispatchOutcome, DispatchResult, DispatcherFn};
    use std::collections::BTreeMap;

    use hypertk::embedded::contract::options::OptionValue;
    use hypertk::embedded::contract::output::{OutputInfo, OutputOverrides};
    use hypertk::embedded::contract::overview::{OutputStyle, ShellTheme};
    use hypertk::embedded::contract::workspace::WorkspaceRuleInfo;
    use hypertk::embedded::contract::{ElementId, Host, HostError, OutputId, Snapshot};
    use hypertk::embedded::services::Compositor;

    /// The recording host.
    #[derive(Default)]
    pub(crate) struct RecordingHost {
        /// The calls, as `method args`.
        pub(crate) calls: RefCell<Vec<String>>,
        /// The methods that answer `NotSupported`.
        pub(crate) unsupported: RefCell<BTreeSet<&'static str>>,
        /// The registered dispatchers.
        pub(crate) dispatchers: RefCell<Vec<(String, DispatcherFn)>>,
        /// The outputs it lists.
        pub(crate) outputs: RefCell<Vec<OutputInfo>>,
        /// The options it answers `option` with, by name (a name not listed is no option: `None`).
        pub(crate) options: RefCell<BTreeMap<String, OptionValue>>,
        /// The workspace rules it answers `workspace_rules` with.
        pub(crate) workspace_rules: RefCell<Vec<WorkspaceRuleInfo>>,
        /// The error `set_output_overrides` answers with instead of `Ok` (besides `unsupported`).
        pub(crate) overrides_error: RefCell<Option<HostError>>,
        /// The themes `set_shell_theme` was given, in order (also while it answers `NotSupported`).
        pub(crate) shell_themes: RefCell<Vec<ShellTheme>>,
    }

    /// Overrides as the recording host writes them into its calls: `layout gaps_in gaps_out` (`-` for a field not
    /// set, a gap as its four sides), `none` for clearing.
    pub(crate) fn describe_overrides(overrides: Option<&OutputOverrides>) -> String {
        let Some(overrides) = overrides else {
            return "none".to_owned();
        };
        let gaps = |gaps: Option<hypertk::embedded::contract::options::Gaps>| {
            gaps.map_or_else(
                || "-".to_owned(),
                |gaps| format!("{},{},{},{}", gaps.top, gaps.right, gaps.bottom, gaps.left),
            )
        };
        format!(
            "{} {} {}",
            overrides.layout.as_deref().unwrap_or("-"),
            gaps(overrides.gaps_in),
            gaps(overrides.gaps_out)
        )
    }

    impl RecordingHost {
        fn record(&self, call: String) {
            self.calls.borrow_mut().push(call);
        }

        fn answer(&self, method: &'static str) -> Result<(), HostError> {
            if self.unsupported.borrow().contains(method) {
                Err(HostError::NotSupported(method))
            } else {
                Ok(())
            }
        }

        /// The calls so far, and forgets them.
        pub(crate) fn take_calls(&self) -> Vec<String> {
            std::mem::take(&mut *self.calls.borrow_mut())
        }

        /// Runs the registered dispatcher `name` as the compositor would.
        pub(crate) fn run_dispatcher(&self, name: &str, argument: &str) -> Option<DispatchResult> {
            let handler = self
                .dispatchers
                .borrow()
                .iter()
                .find(|(registered, _)| registered == name)
                .map(|(_, handler)| handler.clone())?;
            Some(handler(argument))
        }
    }

    /// An output for the snapshot.
    pub(crate) fn output(id: u32, name: &str, home: bool) -> OutputInfo {
        let mut info = OutputInfo::default();
        info.id = OutputId(i64::from(id));
        info.name = name.to_owned();
        info.home = home;
        info
    }

    /// A host listing `outputs`, and the compositor's services over it.
    pub(crate) fn compositor(outputs: Vec<OutputInfo>) -> (Rc<RecordingHost>, Compositor) {
        let host = Rc::new(RecordingHost::default());
        *host.outputs.borrow_mut() = outputs.clone();
        let mut snapshot = Snapshot::default();
        snapshot.outputs = outputs;
        let compositor = Compositor::new(host.clone(), snapshot);
        (host, compositor)
    }

    impl Host for RecordingHost {
        fn outputs(&self) -> Vec<OutputInfo> {
            self.outputs.borrow().clone()
        }

        fn output(&self, output: OutputId) -> Option<OutputInfo> {
            self.outputs
                .borrow()
                .iter()
                .find(|info| info.id == output)
                .cloned()
        }

        fn dispatch(&self, dispatcher: &str, argument: &str) -> DispatchResult {
            self.record(format!("dispatch {dispatcher} {argument}"));
            if self.unsupported.borrow().contains("dispatch") {
                return Err(format!("no dispatcher {dispatcher}"));
            }
            Ok(DispatchOutcome::new())
        }

        fn register_dispatcher(&self, name: &str, handler: DispatcherFn) -> Result<(), HostError> {
            self.record(format!("register_dispatcher {name}"));
            self.answer("register_dispatcher")?;
            self.dispatchers
                .borrow_mut()
                .push((name.to_owned(), handler));
            Ok(())
        }

        fn exec(&self, command: &str) -> Result<i32, HostError> {
            self.record(format!("exec {command}"));
            self.answer("exec").map(|()| 1)
        }

        fn set_output_style(
            &self,
            output: OutputId,
            style: Option<OutputStyle>,
        ) -> Result<(), HostError> {
            let style = style.map(|style| {
                format!(
                    "{} {} {}",
                    style.px_per_dp, style.frame_radius, style.touch_first
                )
            });
            self.record(format!(
                "set_output_style {} {}",
                output.0,
                style.as_deref().unwrap_or("none")
            ));
            self.answer("set_output_style")
        }

        fn set_shell_overlay(&self, output: OutputId, open: bool) -> Result<(), HostError> {
            self.record(format!("set_shell_overlay {} {open}", output.0));
            self.answer("set_shell_overlay")
        }

        fn set_shell_theme(&self, theme: ShellTheme) -> Result<(), HostError> {
            self.record("set_shell_theme".to_owned());
            self.shell_themes.borrow_mut().push(theme);
            self.answer("set_shell_theme")
        }

        fn set_keyboard_focus(&self, element: Option<ElementId>) -> Result<(), HostError> {
            let element =
                element.map_or_else(|| "none".to_owned(), |element| element.0.to_string());
            self.record(format!("set_keyboard_focus {element}"));
            self.answer("set_keyboard_focus")
        }

        fn set_output_overrides(
            &self,
            output: OutputId,
            overrides: Option<OutputOverrides>,
        ) -> Result<(), HostError> {
            self.record(format!(
                "set_output_overrides {} {}",
                output.0,
                describe_overrides(overrides.as_ref())
            ));
            self.answer("set_output_overrides")?;
            match self.overrides_error.borrow().clone() {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }

        fn option(&self, name: &str) -> Option<OptionValue> {
            self.record(format!("option {name}"));
            self.options.borrow().get(name).cloned()
        }

        fn workspace_rules(&self) -> Vec<WorkspaceRuleInfo> {
            self.record("workspace_rules".to_owned());
            self.workspace_rules.borrow().clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{compositor, output};
    use super::*;

    #[test]
    fn the_buttons_toggle_the_compositors_overview_and_home_on_their_screen() {
        let (host, services) = compositor(vec![output(1, "DP-1", false)]);
        assert!(toggle_overview(&services, "DP-1"));
        assert!(toggle_home(&services, "DP-1"));
        // "" leaves the output to the compositor (its focused one).
        assert!(toggle_overview(&services, ""));
        assert!(toggle_home(&services, ""));
        assert_eq!(
            host.take_calls(),
            [
                "dispatch overview toggle DP-1",
                "dispatch home toggle DP-1",
                "dispatch overview toggle",
                "dispatch home toggle"
            ]
        );
        // Without the dispatchers nothing happens (the wrapper logs the error at debug).
        host.unsupported.borrow_mut().insert("dispatch");
        assert!(!toggle_overview(&services, "DP-1"));
        assert!(!toggle_home(&services, "DP-1"));
    }

    #[test]
    fn style_and_overlay_name_the_output_by_its_connector() {
        let (host, services) =
            compositor(vec![output(1, "DP-1", false), output(2, "HDMI-A-1", false)]);
        let style = Style {
            px_per_dp: 1.5,
            frame_radius: 12.0,
            touch_first: true,
        };
        assert!(set_output_style(&services, "HDMI-A-1", Some(style)));
        assert!(set_output_style(&services, "HDMI-A-1", None));
        assert!(set_shell_overlay(&services, "DP-1", true));
        assert!(set_shell_overlay(&services, "DP-1", false));
        // A screen the compositor does not list is not asked about.
        assert!(!set_shell_overlay(&services, "DP-9", true));
        assert_eq!(
            host.take_calls(),
            [
                "set_output_style 2 1.5 12 true",
                "set_output_style 2 none",
                "set_shell_overlay 1 true",
                "set_shell_overlay 1 false",
            ]
        );
    }

    #[test]
    fn not_supported_is_ignored_and_counted_once_per_call() {
        let (host, services) = compositor(vec![output(1, "DP-1", false)]);
        for method in [
            "set_output_style",
            "set_shell_overlay",
            "set_keyboard_focus",
        ] {
            host.unsupported.borrow_mut().insert(method);
        }
        assert!(!set_output_style(
            &services,
            "DP-1",
            Some(Style {
                px_per_dp: 1.0,
                frame_radius: 0.0,
                touch_first: false
            })
        ));
        assert!(!set_shell_overlay(&services, "DP-1", true));
        assert!(!set_shell_overlay(&services, "DP-1", false));
        assert!(!set_keyboard_focus(&services, Some(ElementId(3))));
        assert_eq!(services.not_supported_count("set_output_style"), 1);
        assert_eq!(services.not_supported_count("set_shell_overlay"), 2);
        assert_eq!(services.not_supported_count("set_keyboard_focus"), 1);
    }

    #[test]
    fn output_overrides_name_the_output_by_its_connector_and_pass_the_hosts_answer_on() {
        use hypertk::embedded::contract::options::Gaps;
        let (host, services) =
            compositor(vec![output(1, "DP-1", false), output(2, "HDMI-A-1", false)]);
        let mut overrides = OutputOverrides::new();
        overrides.layout = Some("monocle".to_owned());
        overrides.gaps_out = Some(Gaps::uniform(0));
        assert!(set_output_overrides(&services, "HDMI-A-1", Some(overrides)).is_ok());
        assert!(set_output_overrides(&services, "HDMI-A-1", None).is_ok());
        // A screen the compositor does not list is not asked about.
        assert!(matches!(
            set_output_overrides(&services, "DP-9", None),
            Err(HostError::Failed(text)) if text.contains("DP-9")
        ));
        assert_eq!(
            host.take_calls(),
            [
                "set_output_overrides 2 monocle - 0,0,0,0",
                "set_output_overrides 2 none"
            ]
        );
        *host.overrides_error.borrow_mut() = Some(HostError::NoSuchOutput(OutputId(2)));
        assert_eq!(
            set_output_overrides(&services, "HDMI-A-1", None),
            Err(HostError::NoSuchOutput(OutputId(2)))
        );
        host.unsupported.borrow_mut().insert("set_output_overrides");
        assert_eq!(
            set_output_overrides(&services, "HDMI-A-1", None),
            Err(HostError::NotSupported("set_output_overrides"))
        );
    }

    #[test]
    fn keyword_and_getoption_requests_are_hyperctls() {
        assert_eq!(
            keyword_request("general:col.active_border", "rgba(112233ff)"),
            "keyword general:col.active_border rgba(112233ff)"
        );
        assert_eq!(
            get_option_request("decoration:shadow:color"),
            "j/getoption decoration:shadow:color"
        );
        assert_eq!(
            parse_option_set(r#"{"option": "a", "int": 4278190335, "set": true }"#),
            Some(true)
        );
        assert_eq!(
            parse_option_set(r#"{"option": "a", "gradient": "ff0000ff 0deg", "set": false }"#),
            Some(false)
        );
        assert_eq!(parse_option_set("no such option"), None);
        // No compositor runs in this process: nothing is read or set.
        assert_eq!(option_is_set("general:gaps_out"), None);
        assert!(keyword("general:gaps_out", "5").is_err());
    }

    #[test]
    fn the_cursor_request_is_hyperctls_and_needs_the_compositors_socket() {
        // `hyperctl setcursor THEME SIZE`: the compositor takes the words between the command and the size as the
        // theme, so a theme name with spaces passes as it is.
        assert_eq!(set_cursor_request("Adwaita", 24), "setcursor Adwaita 24");
        assert_eq!(
            set_cursor_request("Example Cursors Dark", 48),
            "setcursor Example Cursors Dark 48"
        );
        // No compositor runs in this process: nothing happens.
        assert!(!set_cursor("Adwaita", 24));
    }
}
