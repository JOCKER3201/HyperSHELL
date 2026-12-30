//! hyper-shell, no QML counterpart: the shell's dispatcher `hyper-shell` (docs/SHELL-P7.md section 9) and the list of
//! its actions that Settings offers.
//!
//! The dispatcher's argument is an IPC call, `TARGET FUNCTION [ARGS]`, the same words as `hyper-shell ipc`: key
//! bindings, gestures and `hyperctl dispatch hyper-shell ...` reach every IPC function of the shell. The call goes to
//! the shell's own IPC socket without blocking (the server runs on this thread, [`super::ipc_async`]): the request is
//! written at once, the answer is read when the loop serves it and an error is logged. The dispatcher itself answers at
//! once (success when the request was sent).
//!
//! The IPC target `debug` lists the shell's elements (`debug layers`, in the shape of `hyperctl layers -j`), which
//! `hyperctl` cannot see, and what the shell read from HyperWM through the embed contract 1.6: the windows' decoration
//! (`debug decoration`) and the workspace ranges per monitor (`debug workspaceRules`).
//!
//! With `HYPER_SHELL_TEST_PANIC=1` read at start (or in unit tests) it also has the test-only call `debug panic` (P7
//! section 10): through the dispatcher it panics right inside the dispatcher call, which HyperWM isolates and answers
//! with a restart; through the IPC socket it panics in the IPC handler.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use hypertk::embedded::contract::dispatch::{DispatchOutcome, DispatchResult};
use hypertk::embedded::contract::scene::SceneLayer;
use hypertk::embedded::services::Compositor;
use hypertk::embedded::{ElementSnapshot, EmbeddedContext};
use hypertk::{IpcHandler, IpcServer, IpcType, IpcValue};

use super::DISPATCHERS;
use crate::core::window_decoration::WindowDecoration;
use crate::core::workspace_rules::WorkspaceRules;

/// The dispatcher's name.
pub const DISPATCHER: &str = hyper_settings::shell_dispatchers::SHELL_DISPATCHER;

/// The IPC target of the shell's debug calls: the elements' listing and the test-only panic.
pub const DEBUG_TARGET: &str = "debug";
/// The listing of the shell's elements ([`layers_json`]).
pub const LAYERS_FUNCTION: &str = "layers";
/// The windows' decoration as the shell read it from HyperWM's options ([`decoration_json`]).
pub const DECORATION_FUNCTION: &str = "decoration";
/// The workspace ranges per monitor as the shell read them from HyperWM's workspace rules ([`workspace_rules_json`]).
pub const WORKSPACE_RULES_FUNCTION: &str = "workspaceRules";
/// The test-only panic.
pub const PANIC_FUNCTION: &str = "panic";
/// The environment variable that enables it.
pub const TEST_PANIC_VARIABLE: &str = "HYPER_SHELL_TEST_PANIC";

/// Whether the test-only panic is enabled: always in unit tests, else `HYPER_SHELL_TEST_PANIC=1`.
pub fn test_panic_enabled() -> bool {
    cfg!(test) || std::env::var(TEST_PANIC_VARIABLE).as_deref() == Ok("1")
}

/// The actions the shell offers (docs/SHELL-P7.md section 9): every listed action whose argument is an IPC call.
/// Settings is its own application and offers those whose `TARGET FUNCTION` the running shell's `ipc show` lists.
pub fn offered() -> Vec<&'static super::DispatcherAction> {
    DISPATCHERS
        .iter()
        .filter(|action| parse(action.argument).is_ok())
        .collect()
}

/// One IPC call parsed from the dispatcher's argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IpcCall {
    pub target: String,
    pub function: String,
    pub args: Vec<String>,
}

/// `TARGET FUNCTION [ARGS]` split at whitespace, as the shell splits `hyper-shell ipc`'s words.
pub fn parse(argument: &str) -> Result<IpcCall, String> {
    let mut words = argument.split_whitespace().map(str::to_owned);
    match (words.next(), words.next()) {
        (Some(target), Some(function)) => Ok(IpcCall {
            target,
            function,
            args: words.collect(),
        }),
        _ => Err(format!(
            "{DISPATCHER}: {argument:?} is not an IPC call (TARGET FUNCTION [ARGS])"
        )),
    }
}

/// Registers the dispatcher with the compositor, its calls going to the IPC socket at `socket` (`None`: no IPC
/// server, every call fails). When the compositor does not take it the dispatchers are unavailable and the IPC is
/// unchanged (logged once by the wrapper). Returns whether it was registered.
pub fn register(compositor: &Compositor, socket: Option<PathBuf>, test_panic: bool) -> bool {
    let handler = Rc::new(move |argument: &str| dispatch(socket.as_deref(), test_panic, argument));
    match compositor.register_dispatcher(DISPATCHER, handler) {
        Ok(()) => true,
        Err(error) => {
            log::debug!("the dispatcher {DISPATCHER} is not registered: {error}");
            false
        }
    }
}

/// The dispatcher's body.
fn dispatch(socket: Option<&Path>, test_panic: bool, argument: &str) -> DispatchResult {
    let call = parse(argument)?;
    if test_panic && call.target == DEBUG_TARGET && call.function == PANIC_FUNCTION {
        panic!("{DISPATCHER} {DEBUG_TARGET} {PANIC_FUNCTION}: the test-only panic");
    }
    let socket = socket.ok_or_else(|| format!("{DISPATCHER}: the shell has no IPC server"))?;
    let label = format!("{} {}", call.target, call.function);
    super::ipc_async::send(
        socket,
        &call.target,
        &call.function,
        &call.args,
        move |answer| match answer {
            Ok(_) => {}
            Err(message) => log::warn!("{DISPATCHER} {label}: {message}"),
        },
    )
    .map_err(|error| format!("{DISPATCHER} {argument}: {error}"))?;
    Ok(DispatchOutcome::new())
}

/// What the shell read from HyperWM that the debug target reports.
#[derive(Clone)]
pub struct DebugReadings {
    /// The windows' decoration (HyperWM's options).
    pub decoration: Rc<WindowDecoration>,
    /// The workspace ranges per monitor (HyperWM's workspace rules).
    pub workspace_rules: Rc<WorkspaceRules>,
}

/// The IPC target `debug`: [`LAYERS_FUNCTION`], the shell's elements as `hyperctl layers -j` lists layer surfaces
/// (`hyperctl` cannot see the embedded shell's windows: they are scene elements, not layer surfaces),
/// [`DECORATION_FUNCTION`] and [`WORKSPACE_RULES_FUNCTION`] from `readings`, and the test-only `panic` when
/// [`test_panic_enabled`]. `context` is the embedded app's; without one (headless) `layers` lists nothing; without
/// `readings` the two readings answer `{}`.
pub fn register_debug_target(
    server: &IpcServer,
    context: Option<EmbeddedContext>,
    readings: Option<DebugReadings>,
) -> IpcHandler {
    let handler = IpcHandler::new(server, DEBUG_TARGET);
    handler.function(LAYERS_FUNCTION, &[], IpcType::String, move |_| {
        let Some(context) = &context else {
            return IpcValue::String("{}".to_owned());
        };
        let outputs = context.compositor().outputs();
        let origin = |name: &str| {
            outputs
                .iter()
                .find(|output| output.name == name)
                .map(|output| (output.position.x, output.position.y))
        };
        IpcValue::String(layers_json(&context.elements(), origin))
    });
    {
        let decoration = readings
            .as_ref()
            .map(|readings| readings.decoration.clone());
        handler.function(DECORATION_FUNCTION, &[], IpcType::String, move |_| {
            IpcValue::String(
                decoration
                    .as_deref()
                    .map_or_else(|| "{}".to_owned(), decoration_json),
            )
        });
    }
    {
        let rules = readings.map(|readings| readings.workspace_rules);
        handler.function(WORKSPACE_RULES_FUNCTION, &[], IpcType::String, move |_| {
            IpcValue::String(
                rules
                    .as_deref()
                    .map_or_else(|| "{}".to_owned(), workspace_rules_json),
            )
        });
    }
    if test_panic_enabled() {
        handler.function(PANIC_FUNCTION, &[], IpcType::Void, |_| -> IpcValue {
            panic!("{DEBUG_TARGET} {PANIC_FUNCTION}: the test-only panic");
        });
    }
    handler
}

/// The decoration as `{"rounding": R, "borderSize": B, "gapsOut": G}` (-1 for an option HyperWM did not answer).
pub fn decoration_json(decoration: &WindowDecoration) -> String {
    serde_json::json!({
        "rounding": decoration.rounding.get_untracked(),
        "borderSize": decoration.border_size.get_untracked(),
        "gapsOut": decoration.gaps_out.get_untracked(),
    })
    .to_string()
}

/// The workspace ranges as `{"MONITOR": {"first": F, "last": L}, ...}` in the order the rules first name the
/// monitors.
pub fn workspace_rules_json(rules: &WorkspaceRules) -> String {
    let ranges = rules.ranges.get_untracked();
    let monitors: serde_json::Map<String, serde_json::Value> = ranges
        .0
        .iter()
        .filter_map(|(monitor, _)| {
            rules.range(monitor).map(|range| {
                (
                    monitor.clone(),
                    serde_json::json!({ "first": range.first, "last": range.last }),
                )
            })
        })
        .collect();
    serde_json::Value::Object(monitors).to_string()
}

/// The layer-shell level an element's scene layer stands for in [`layers_json`]: Desktop 0 (background), Panel 2
/// (top: under fullscreen windows), Raised and Overlay 3 (overlay: over fullscreen windows). A layer of a newer
/// contract is listed at 3.
pub fn level_of(layer: SceneLayer) -> u32 {
    match layer {
        SceneLayer::Desktop => 0,
        SceneLayer::Panel => 2,
        SceneLayer::Raised | SceneLayer::Overlay => 3,
        _ => 3,
    }
}

/// The elements as `hyperctl layers -j` prints its layer surfaces: an object per output name with `levels` "0" to "3",
/// each a list of `{namespace, x, y, w, h, visible, z, lockScreen}` (the namespace is the window's name; x and y in the
/// global layout, from the output's origin given by `origin`, output-local when it is unknown). Hidden windows are
/// listed with `visible` false.
pub fn layers_json(
    elements: &[ElementSnapshot],
    origin: impl Fn(&str) -> Option<(f64, f64)>,
) -> String {
    let mut outputs = serde_json::Map::new();
    for element in elements {
        let monitor = outputs.entry(element.output.clone()).or_insert_with(|| {
            let levels: serde_json::Map<String, serde_json::Value> = (0..4)
                .map(|level| (level.to_string(), serde_json::Value::Array(Vec::new())))
                .collect();
            serde_json::json!({ "levels": levels })
        });
        let (x0, y0) = origin(&element.output).unwrap_or((0.0, 0.0));
        let rect = element.rect;
        let entry = serde_json::json!({
            "namespace": element.name,
            "x": (x0 + f64::from(rect.x)).round() as i64,
            "y": (y0 + f64::from(rect.y)).round() as i64,
            "w": f64::from(rect.width).round() as i64,
            "h": f64::from(rect.height).round() as i64,
            "visible": element.visible,
            "z": element.z,
            "lockScreen": element.lock_screen,
        });
        if let Some(list) = monitor["levels"][level_of(element.layer).to_string()].as_array_mut() {
            list.push(entry);
        }
    }
    serde_json::Value::Object(outputs).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedded::host_calls::testing::compositor;
    use hypertk::core::EventLoop;
    use std::cell::RefCell;

    #[test]
    fn the_argument_is_an_ipc_call() {
        assert_eq!(
            parse(" shell  shade quickSettings "),
            Ok(IpcCall {
                target: "shell".into(),
                function: "shade".into(),
                args: vec!["quickSettings".into()],
            })
        );
        assert_eq!(
            parse("shell drawer"),
            Ok(IpcCall {
                target: "shell".into(),
                function: "drawer".into(),
                args: Vec::new(),
            })
        );
        assert!(parse("shell").is_err());
        assert!(parse("").is_err());
    }

    #[test]
    fn every_listed_action_is_the_shell_dispatcher_with_an_ipc_call() {
        assert!(!DISPATCHERS.is_empty());
        for action in DISPATCHERS {
            assert_eq!(action.dispatcher, DISPATCHER);
            assert!(parse(action.argument).is_ok(), "{}", action.argument);
            assert!(!action.label.is_empty());
        }
        assert_eq!(offered().len(), DISPATCHERS.len());
    }

    #[test]
    fn the_dispatcher_sends_its_call_to_the_ipc_socket() {
        let event_loop = EventLoop::new().expect("an event loop");
        let dir = hypertk::core::testing::ShortTempDir::new("hsdsp").expect("a short directory");
        let server = IpcServer::bind_at(&dir.path().join("ipc.sock")).expect("a private server");
        let calls = Rc::new(RefCell::new(Vec::new()));
        let handler = IpcHandler::new(&server, "shell");
        {
            let calls = calls.clone();
            handler.function(
                "shade",
                &[("panel", IpcType::String)],
                IpcType::Void,
                move |args| {
                    calls.borrow_mut().push(format!("{args:?}"));
                    IpcValue::Void
                },
            );
        }
        let (host, services) = compositor(Vec::new());
        assert!(register(&services, Some(server.path()), true));
        assert_eq!(host.take_calls(), ["register_dispatcher hyper-shell"]);

        let result = host
            .run_dispatcher(DISPATCHER, "shell shade quickSettings")
            .expect("registered");
        assert!(result.is_ok(), "{result:?}");
        // An unknown function is sent too; the server's error is logged when the answer comes.
        assert!(
            host.run_dispatcher(DISPATCHER, "shell nothing")
                .expect("registered")
                .is_ok()
        );
        assert!(
            host.run_dispatcher(DISPATCHER, "shell")
                .expect("registered")
                .is_err()
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while super::super::ipc_async::pending() {
            assert!(
                std::time::Instant::now() < deadline,
                "the answers did not come"
            );
            event_loop
                .dispatch(Some(std::time::Duration::from_millis(10)))
                .expect("the loop dispatches");
        }
        assert_eq!(calls.borrow().len(), 1);
        assert!(calls.borrow()[0].contains("quickSettings"));
    }

    #[test]
    fn the_test_panic_panics_inside_the_dispatcher() {
        let (host, services) = compositor(Vec::new());
        assert!(register(&services, None, true));
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            host.run_dispatcher(DISPATCHER, "debug panic")
        }));
        assert!(outcome.is_err());
        // Without the variable it is an ordinary call (here without an IPC server: an error).
        let (host, services) = compositor(Vec::new());
        assert!(register(&services, None, false));
        assert!(
            host.run_dispatcher(DISPATCHER, "debug panic")
                .expect("registered")
                .is_err()
        );
    }

    fn element(output: &str, layer: SceneLayer, name: &str, visible: bool) -> ElementSnapshot {
        ElementSnapshot {
            output: output.to_owned(),
            layer,
            name: name.to_owned(),
            rect: hypertk::core::geom::Rect {
                x: 10.0,
                y: 20.4,
                width: 300.0,
                height: 40.6,
            },
            visible,
            z: 1,
            lock_screen: false,
            keyboard: hypertk::KeyboardInteractivity::None,
        }
    }

    #[test]
    fn the_layers_listing_has_hyperctls_shape_with_the_scene_layers_as_levels() {
        let elements = [
            element("DP-1", SceneLayer::Desktop, "hyper-shell:wallpaper", true),
            element("DP-1", SceneLayer::Panel, "hyper-shell:frame", true),
            element(
                "DP-1",
                SceneLayer::Raised,
                "hyper-shell:frame-raised",
                false,
            ),
            element("HDMI-A-1", SceneLayer::Overlay, "hyper-shell:lock", true),
        ];
        let origin = |name: &str| (name == "HDMI-A-1").then_some((1920.0, 0.0));
        let json: serde_json::Value =
            serde_json::from_str(&layers_json(&elements, origin)).expect("JSON");
        let levels = |output: &str| json[output]["levels"].as_object().expect("levels").clone();
        assert_eq!(
            levels("DP-1").len(),
            4,
            "levels 0 to 3, as hyperctl lists them"
        );
        assert_eq!(levels("DP-1")["0"][0]["namespace"], "hyper-shell:wallpaper");
        assert_eq!(levels("DP-1")["1"], serde_json::json!([]));
        let frame = &levels("DP-1")["2"][0];
        assert_eq!(
            (
                &frame["namespace"],
                &frame["x"],
                &frame["y"],
                &frame["w"],
                &frame["h"]
            ),
            (
                &serde_json::json!("hyper-shell:frame"),
                &serde_json::json!(10),
                &serde_json::json!(20),
                &serde_json::json!(300),
                &serde_json::json!(41)
            )
        );
        assert_eq!(frame["visible"], true);
        assert_eq!(
            levels("DP-1")["3"][0]["visible"],
            false,
            "a hidden window is listed"
        );
        // The second output's elements in the global layout.
        assert_eq!(levels("HDMI-A-1")["3"][0]["x"], 1930);
        assert_eq!(layers_json(&[], |_| None), "{}");
    }

    #[test]
    fn the_debug_target_lists_nothing_headless_and_panics_only_on_request() {
        let event_loop = EventLoop::new().expect("an event loop");
        let dir = hypertk::core::testing::ShortTempDir::new("hsdbg").expect("a short directory");
        let server = IpcServer::bind_at(&dir.path().join("ipc.sock")).expect("a private server");
        let _handler = register_debug_target(&server, None, None);
        let names: Vec<String> = server.targets()[0]
            .functions
            .iter()
            .map(|function| function.name.clone())
            .collect();
        // Unit tests enable the test-only panic.
        assert_eq!(
            names,
            [
                LAYERS_FUNCTION,
                DECORATION_FUNCTION,
                WORKSPACE_RULES_FUNCTION,
                PANIC_FUNCTION
            ]
        );
        for function in [DECORATION_FUNCTION, WORKSPACE_RULES_FUNCTION] {
            assert_eq!(
                crate::ipc::testing::call(&event_loop, &server.path(), DEBUG_TARGET, function, &[]),
                Ok(IpcValue::String("{}".to_owned())),
                "{function} without readings"
            );
        }
        assert_eq!(
            crate::ipc::testing::call(
                &event_loop,
                &server.path(),
                DEBUG_TARGET,
                LAYERS_FUNCTION,
                &[]
            ),
            Ok(IpcValue::String("{}".to_owned()))
        );
    }

    #[test]
    fn the_debug_target_reports_what_the_shell_read_from_hyperwm() {
        use hypertk::embedded::contract::options::{Gaps, OptionValue};
        use hypertk::embedded::contract::workspace::WorkspaceRuleInfo;

        use crate::core::window_decoration::{
            BORDER_SIZE_OPTION, GAPS_OUT_OPTION, ROUNDING_OPTION,
        };
        use crate::embedded::host_calls::testing::output;
        use crate::services::hyperwm::HyperwmState;

        let (host, services) = compositor(vec![output(1, "DP-1", false)]);
        {
            let mut options = host.options.borrow_mut();
            options.insert(ROUNDING_OPTION.to_owned(), OptionValue::Int(12));
            options.insert(BORDER_SIZE_OPTION.to_owned(), OptionValue::Int(2));
            options.insert(
                GAPS_OUT_OPTION.to_owned(),
                OptionValue::Gaps(Gaps::uniform(7)),
            );
        }
        *host.workspace_rules.borrow_mut() = ["1", "10"]
            .into_iter()
            .map(|selector| {
                let mut rule = WorkspaceRuleInfo::default();
                rule.selector = selector.to_owned();
                rule.monitor = Some("DP-1".to_owned());
                rule.enabled = true;
                rule
            })
            .collect();
        let hyperwm = HyperwmState::embedded(services);
        let readings = DebugReadings {
            decoration: WindowDecoration::new(&hyperwm),
            workspace_rules: WorkspaceRules::new(&hyperwm),
        };
        let decoration: serde_json::Value =
            serde_json::from_str(&decoration_json(&readings.decoration)).expect("JSON");
        assert_eq!(
            decoration,
            serde_json::json!({"rounding": 12.0, "borderSize": 2.0, "gapsOut": 7.0})
        );
        let rules: serde_json::Value =
            serde_json::from_str(&workspace_rules_json(&readings.workspace_rules)).expect("JSON");
        assert_eq!(rules, serde_json::json!({"DP-1": {"first": 1, "last": 10}}));
    }

    #[test]
    fn a_host_without_dispatchers_leaves_the_ipc_alone() {
        let (host, services) = compositor(Vec::new());
        host.unsupported.borrow_mut().insert("register_dispatcher");
        assert!(!register(&services, None, false));
        assert_eq!(services.not_supported_count("register_dispatcher"), 1);
    }
}
