// hyper-shell, no QML counterpart: what the shell reads from Quickshell.Hyprland (`Hyprland.monitorFor(screen)
// .lastIpcObject`, `refreshMonitors()`, `focusedMonitor`, `rawEvent`, `dispatch()`) and the `hyperctl -j` requests of
// its Core files, on HyperWM's in-process compositor service.
//
// PORT: the QML's `Hyprland.dispatch()` calls carry Lua; every dispatch of the port is HyperWM's classic form
// `NAME ARGUMENT`.
//
// PORT: the shell runs inside HyperWM (docs/SHELL-P7.md section 7.1): the props come from HyperTK's in-process
// compositor service (`hypertk::embedded::services::Compositor`): the model's outputs, workspaces and windows turned
// into the shell's types (the types of hypertk-svc-hyperwm's IPC events, which the modules were written against), and
// the compositor's events turned into the IPC events the modules read from `raw_event`. A dispatch is split at its
// first space into the dispatcher and its argument for `Host::dispatch`. The options, the workspace rules and the
// per-output overrides are typed calls of embed contract 1.6 ([`HyperwmState::option`],
// [`HyperwmState::workspace_rules`], [`HyperwmState::set_output_overrides`]) instead of the QML's `getoption` and
// `workspacerules` requests. The `hyperctl -j` requests the embed contract has no call for answer "unavailable", each
// kind logged once with the reason ([`unavailable_reason`]: the contract has no device list, say), and the callers keep
// their fallbacks. Headless (unit tests) requests wait for the test's answer, dispatches and output overrides are
// recorded.
//
// Owner: p2-core (shell-core in P1; docs/SHELL.md, "Services"); the embedded backend: shell-state (P7).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::rc::Rc;

use hypertk::core::EventLoop;
use hypertk::embedded::contract::HostError;
use hypertk::embedded::contract::options::OptionValue;
use hypertk::embedded::contract::output::OutputOverrides;
use hypertk::embedded::contract::workspace::WorkspaceRuleInfo;
use hypertk::embedded::services::{Change as EmbedChange, Compositor};
use hypertk::{Prop, Signal};
use hypertk_svc_hyperwm::Event;
#[cfg(test)]
use hypertk_svc_hyperwm::{Client, Monitor};

/// The dispatch the dock, the desktop and folders send on a finger's press: HyperWM turns a finger resting half a
/// second into a right click; its `cancellongpress` dispatcher keeps the touch (config/src/dispatchers/parse.rs).
pub const CANCEL_LONG_PRESS_DISPATCH: &str = "cancellongpress";

/// The fields of a monitor's `lastIpcObject` that the shell reads (`j/monitors`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonitorInfo {
    pub name: String,
    /// The mode's size in pixels (`width`, `height`).
    pub width: f64,
    pub height: f64,
    /// The physical size in millimetres (`physicalWidth`, `physicalHeight`).
    pub physical_width: f64,
    pub physical_height: f64,
    pub scale: f64,
}

/// A workspace of `Hyprland.workspaces` (`j/workspaces`) as the overview reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkspaceInfo {
    /// The service's `Workspace::id`; -1 when it has none (a special workspace).
    pub id: i64,
    pub name: String,
    /// `Workspace::monitor`; "" for its `"?"`.
    pub monitor: String,
}

/// A window of `Hyprland.toplevels` with the `lastIpcObject` fields the overview reads (`j/clients`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClientInfo {
    /// Bare lower-case hex without `0x` (`format!("{:x}", client.address.0)`, Quickshell's `address`).
    pub address: String,
    /// `workspace.id`; -1 when it has none.
    pub workspace: i64,
    pub hidden: bool,
    pub floating: bool,
    /// `fullscreen != 0`.
    pub fullscreen: bool,
    pub focus_history_id: i64,
    /// `at` and `size`, global logical px.
    pub at: (f64, f64),
    pub size: (f64, f64),
    pub class: String,
    pub title: String,
}

#[cfg(test)]
impl ClientInfo {
    /// The fields of a client of hypertk-svc-hyperwm's model (tests build the props from IPC replies).
    pub fn from_client(client: &Client) -> ClientInfo {
        ClientInfo {
            address: format!("{:x}", client.address.0),
            workspace: client.workspace.id.map_or(-1, i64::from),
            hidden: client.hidden,
            floating: client.floating,
            fullscreen: client.fullscreen != 0,
            focus_history_id: i64::from(client.focus_history_id),
            at: (f64::from(client.at[0]), f64::from(client.at[1])),
            size: (f64::from(client.size[0]), f64::from(client.size[1])),
            class: client.class.clone(),
            title: client.title.clone(),
        }
    }
}

/// A monitor's place in the global layout and the workspace it shows (`j/monitors` `x`, `y`, `activeWorkspace.id`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonitorPlace {
    pub name: String,
    pub x: f64,
    pub y: f64,
    /// -1 when it has none.
    pub active_workspace: i64,
}

#[cfg(test)]
impl MonitorPlace {
    /// The place of a monitor of hypertk-svc-hyperwm's model (tests build the props from IPC replies).
    pub fn from_monitor(monitor: &Monitor) -> MonitorPlace {
        MonitorPlace {
            name: monitor.name.clone(),
            x: f64::from(monitor.x),
            y: f64::from(monitor.y),
            active_workspace: monitor.active_workspace.id.map_or(-1, i64::from),
        }
    }
}

/// What the fullscreen rule of the video wallpaper and the screensaver reads of a window beyond `ClientInfo`
/// (`j/clients`; docs/SHELL-P5.md).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientState {
    /// `mapped`.
    pub mapped: bool,
    /// The compositor's internal fullscreen mode (`fullscreen`: 0 none, 1 maximized, 2 fullscreen, 3 both).
    pub fullscreen_mode: u8,
    /// `workspace.address` ("" for none; `"special:NAME"` for a special workspace).
    pub workspace: String,
}

#[cfg(test)]
impl ClientState {
    /// The fields of a client of hypertk-svc-hyperwm's model (tests build the props from IPC replies).
    pub fn from_client(client: &Client) -> ClientState {
        ClientState {
            mapped: client.mapped,
            fullscreen_mode: client.fullscreen,
            workspace: client.workspace.address.clone(),
        }
    }
}

/// What the fullscreen rule reads of a monitor beyond `MonitorPlace` (`j/monitors`; docs/SHELL-P5.md).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonitorState {
    /// `disabled`.
    pub disabled: bool,
    /// `activeWorkspace.address` ("" for none).
    pub active_workspace: String,
    /// `specialWorkspace.address` ("" when no special workspace is shown).
    pub special_workspace: String,
}

#[cfg(test)]
impl MonitorState {
    /// The fields of a monitor of hypertk-svc-hyperwm's model (tests build the props from IPC replies).
    pub fn from_monitor(monitor: &Monitor) -> MonitorState {
        MonitorState {
            disabled: monitor.disabled,
            active_workspace: monitor.active_workspace.address.clone(),
            special_workspace: monitor.special_workspace.address.clone(),
        }
    }
}

/// A request a headless adapter holds until a test answers it ([`HyperwmState::take_requests`]).
#[allow(dead_code, reason = "the headless adapter serves the tests")]
pub struct PendingRequest {
    /// The command as sent (`"j/devices"`, `"j/getoption decoration:rounding"`).
    pub command: String,
    done: Box<dyn FnOnce(io::Result<String>)>,
}

#[allow(dead_code, reason = "the headless adapter serves the tests")]
impl PendingRequest {
    /// Hands the reply (or the failure) to the request's callback.
    pub fn answer(self, reply: io::Result<String>) {
        (self.done)(reply);
    }
}

impl std::fmt::Debug for PendingRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PendingRequest")
            .field(&self.command)
            .finish()
    }
}

/// What the adapter is bound to.
#[allow(dead_code, reason = "the headless adapter serves the tests")]
enum Backend {
    /// Headless (tests): requests wait in a queue for an answer, dispatches are recorded.
    Headless {
        requests: RefCell<Vec<PendingRequest>>,
        dispatched: RefCell<Vec<String>>,
        /// `set_output_overrides` calls, `(screen, overrides)` in order.
        output_overrides: RefCell<Vec<(String, Option<OutputOverrides>)>>,
    },
    /// Inside HyperWM: the compositor's in-process service (docs/SHELL-P7.md section 7.1).
    Embedded(EmbeddedBackend),
}

/// What the embedded adapter keeps beside the service.
struct EmbeddedBackend {
    compositor: Compositor,
    /// What the model knew before the change being applied (events name a removed output or workspace by its id).
    names: RefCell<embedded::Names>,
    /// The requests and dispatches that were reported as unavailable already.
    reported: RefCell<BTreeSet<String>>,
    /// How often each Host call this adapter makes itself was answered `NotSupported` (the first answer per method is
    /// logged, as HyperTK's compositor service does for its own wrappers).
    not_supported: RefCell<BTreeMap<&'static str, u32>>,
    _subscription: hypertk::core::Subscription,
}

/// Quickshell.Hyprland as props: the in-process compositor service's view (docs/SHELL-P7.md section 7.1). Headless
/// (unit tests) it has no monitors, no focused monitor and no events until a test sets them.
pub struct HyperwmState {
    /// Connected to the compositor.
    pub connected: Prop<bool>,
    /// `Hyprland.monitors` (their `lastIpcObject`s), replaced when the compositor's outputs change.
    pub monitors: Prop<Vec<MonitorInfo>>,
    /// `Hyprland.focusedMonitor?.name`.
    pub focused_monitor: Prop<Option<String>>,
    /// `Hyprland.workspaces` (empty without a backend; tests set it).
    pub workspaces: Prop<Vec<WorkspaceInfo>>,
    /// `Hyprland.toplevels` with their `lastIpcObject`s, in the service's order (empty without a backend).
    pub clients: Prop<Vec<ClientInfo>>,
    /// The monitors' places and active workspaces (empty without a backend).
    pub monitor_places: Prop<Vec<MonitorPlace>>,
    /// Per window address (`ClientInfo::address`), the compositor's internal fullscreen mode (`j/clients` `fullscreen`:
    /// 0 none, 1 maximized, 2 fullscreen, 3 both), Quickshell's `lastIpcObject.fullscreen`.
    pub fullscreen_modes: Prop<BTreeMap<String, u8>>,
    /// Per monitor name, the name of its active workspace (`j/monitors` `activeWorkspace.name`).
    pub active_workspace_names: Prop<BTreeMap<String, String>>,
    /// Per window address (`ClientInfo::address`), the fields of [`ClientState`].
    pub client_states: Prop<BTreeMap<String, ClientState>>,
    /// Per monitor name, the fields of [`MonitorState`].
    pub monitor_states: Prop<BTreeMap<String, MonitorState>>,
    /// The active window's address (`ClientInfo::address`'s form), `None` without one.
    pub active_window: Prop<Option<String>>,
    /// The key binding submap (`j/submap`); empty: the default map.
    pub submap: Prop<String>,
    /// `Hyprland.rawEvent`: every event, in order, after the service applied it.
    pub raw_event: Signal<Event>,
    /// While `raw_event` is emitted: the focused monitor as of that event ([`HyperwmState::event_focused_monitor`]).
    event_focus: RefCell<Option<String>>,
    backend: Backend,
}

#[allow(dead_code, reason = "the headless adapter serves the tests")]
impl HyperwmState {
    /// The compositor's service of the embedded app running on this thread (docs/SHELL-P7.md section 3); without one
    /// (never in the `hyper-shell` binary, which is HyperWM) a headless adapter, logged.
    pub fn connect() -> Rc<HyperwmState> {
        match hypertk::embedded::current() {
            Some(context) => HyperwmState::embedded(context.compositor().clone()),
            None => {
                log::warn!("HyperWM: the shell does not run inside HyperWM: no compositor");
                HyperwmState::headless()
            }
        }
    }

    /// The adapter over HyperWM's in-process compositor service (docs/SHELL-P7.md section 7.1): connected from the
    /// start, the props read from the service's model and kept current from its changes, the events of the model
    /// turned into `raw_event`'s IPC events once the props are up to date.
    pub fn embedded(compositor: Compositor) -> Rc<HyperwmState> {
        let state = Rc::new_cyclic(|weak: &std::rc::Weak<HyperwmState>| {
            let subscription = {
                let weak = weak.clone();
                compositor.subscribe(move |change| {
                    if let Some(state) = weak.upgrade() {
                        state.apply_embedded(change);
                    }
                })
            };
            HyperwmState::with_backend(Backend::Embedded(EmbeddedBackend {
                compositor: compositor.clone(),
                names: RefCell::default(),
                reported: RefCell::default(),
                not_supported: RefCell::default(),
                _subscription: subscription,
            }))
        });
        state.connected.set(true);
        state.apply_embedded(&EmbedChange::Reset);
        state
    }

    /// An adapter without backend (tests set its props).
    pub fn headless() -> Rc<HyperwmState> {
        Rc::new(HyperwmState::with_backend(Backend::Headless {
            requests: RefCell::new(Vec::new()),
            dispatched: RefCell::new(Vec::new()),
            output_overrides: RefCell::new(Vec::new()),
        }))
    }

    /// Every prop empty, `backend` as given.
    fn with_backend(backend: Backend) -> HyperwmState {
        HyperwmState {
            connected: Prop::new(false),
            monitors: Prop::new(Vec::new()),
            focused_monitor: Prop::new(None),
            workspaces: Prop::new(Vec::new()),
            clients: Prop::new(Vec::new()),
            monitor_places: Prop::new(Vec::new()),
            fullscreen_modes: Prop::new(BTreeMap::new()),
            active_workspace_names: Prop::new(BTreeMap::new()),
            client_states: Prop::new(BTreeMap::new()),
            monitor_states: Prop::new(BTreeMap::new()),
            active_window: Prop::new(None),
            submap: Prop::new(String::new()),
            raw_event: Signal::new(),
            event_focus: RefCell::new(None),
            backend,
        }
    }

    /// Emits `raw_event` with `focus` as the focused monitor of that event (`None`: the `focused_monitor` prop).
    pub fn emit_raw(&self, event: Event, focus: Option<String>) {
        let previous = self.event_focus.replace(focus);
        self.raw_event.emit(event);
        *self.event_focus.borrow_mut() = previous;
    }

    /// The focused monitor as of the raw event being emitted (`Hyprland.focusedMonitor` inside a QML `rawEvent`
    /// handler); outside an emission, or before any focus event, `focused_monitor`.
    pub fn event_focused_monitor(&self) -> Option<String> {
        self.event_focus
            .borrow()
            .clone()
            .or_else(|| self.focused_monitor.get_untracked())
    }

    /// The compositor's model into the props, and its event as the IPC events the modules read: the props first, as
    /// QML's `rawEvent` comes after Quickshell applied the event.
    fn apply_embedded(&self, change: &EmbedChange) {
        let Backend::Embedded(embedded) = &self.backend else {
            return;
        };
        // The event to pass on, and whether the model changed with it (frame-rate events such as `Presented` change
        // nothing and cost nothing).
        let (event, reads_model) = match change {
            EmbedChange::Reset => (None, true),
            EmbedChange::Event(event) => match embedded::interest(event) {
                embedded::Interest::Nothing => return,
                embedded::Interest::Event => (Some(event), false),
                embedded::Interest::State => (Some(event), true),
            },
            // A change of a newer service that this adapter does not know.
            _ => return,
        };
        let model = if reads_model {
            let model = embedded::Model::read(&embedded.compositor);
            self.apply_model(&model);
            model
        } else {
            embedded::Model::default()
        };
        let events = event
            .map(|event| embedded::raw_events(event, &model, &embedded.names.borrow()))
            .unwrap_or_default();
        if reads_model {
            embedded.names.borrow_mut().remember(&model);
        }
        for (event, focus) in events {
            self.emit_raw(event, focus);
        }
    }

    /// The props of an embedded model.
    fn apply_model(&self, model: &embedded::Model) {
        self.monitors.set(model.monitors());
        self.focused_monitor.set(model.focused_monitor());
        self.workspaces.set(model.workspaces());
        self.clients.set(model.clients());
        self.monitor_places.set(model.monitor_places());
        self.fullscreen_modes.set(model.fullscreen_modes());
        self.active_workspace_names
            .set(model.active_workspace_names());
        self.client_states.set(model.client_states());
        self.monitor_states.set(model.monitor_states());
        self.active_window.set(model.active_window());
        self.submap.set(model.submap.clone());
    }

    /// `Hyprland.monitorFor(screen)?.lastIpcObject` by output name (tracked).
    pub fn monitor(&self, name: &str) -> Option<MonitorInfo> {
        self.monitors.with(|monitors| {
            monitors
                .iter()
                .find(|monitor| monitor.name == name)
                .cloned()
        })
    }

    /// `Hyprland.refreshMonitors()`: nothing to fetch, the compositor's model is current with every event.
    pub fn refresh_monitors(&self) {}

    /// `Hyprland.dispatch(args)`: sent without waiting; failures are logged.
    pub fn dispatch(&self, args: &str) {
        match &self.backend {
            Backend::Headless { dispatched, .. } => dispatched.borrow_mut().push(args.to_owned()),
            Backend::Embedded(embedded) => self.dispatch_embedded(embedded, args),
        }
    }

    /// Running inside HyperWM, on its in-process service (docs/SHELL-P7.md section 3).
    pub fn is_embedded(&self) -> bool {
        matches!(self.backend, Backend::Embedded(_))
    }

    /// The compositor's in-process service; `None` headless.
    pub fn compositor(&self) -> Option<&Compositor> {
        match &self.backend {
            Backend::Embedded(embedded) => Some(&embedded.compositor),
            _ => None,
        }
    }

    /// `Host::option(name)` (embed contract 1.6): the effective value of HyperWM's option `name` as `hyperctl
    /// getoption` names it (`decoration:rounding`), what the configuration holds or what `hyperctl keyword` set on top of it.
    /// `None` for a name that is no option, and headless. The value changes with the configuration: callers read it
    /// again on `Event::ConfigReloaded` of `raw_event`.
    pub fn option(&self, name: &str) -> Option<OptionValue> {
        self.compositor()?.host()?.option(name)
    }

    /// `Host::workspace_rules()` (embed contract 1.6): HyperWM's workspace rules in the order it applies them, the data
    /// of `hyperctl -j workspacerules`. Empty headless. Callers read them again on `Event::ConfigReloaded` and when a
    /// monitor comes or goes.
    pub fn workspace_rules(&self) -> Vec<WorkspaceRuleInfo> {
        self.compositor()
            .and_then(Compositor::host)
            .map(|host| host.workspace_rules())
            .unwrap_or_default()
    }

    /// `Host::set_output_overrides(output, overrides)` (embed contract 1.6) for the output named `screen`: what the
    /// shell overrides on that output's workspaces while it runs (layout, gaps); `None` clears them. HyperWM drops
    /// them itself when the shell object or the output goes. The compositor's error comes back as it is
    /// (`NoSuchOutput`, `InvalidArgument`, `NotSupported`; a `NotSupported` answer is counted and its first one
    /// logged); a screen the compositor does not list is a `Failed` that says so. Headless the call is recorded
    /// ([`HyperwmState::output_overrides_set`]) and succeeds.
    pub fn set_output_overrides(
        &self,
        screen: &str,
        overrides: Option<OutputOverrides>,
    ) -> Result<(), HostError> {
        match &self.backend {
            Backend::Headless {
                output_overrides, ..
            } => {
                output_overrides
                    .borrow_mut()
                    .push((screen.to_owned(), overrides));
                Ok(())
            }
            Backend::Embedded(embedded) => {
                let result = crate::embedded::host_calls::set_output_overrides(
                    &embedded.compositor,
                    screen,
                    overrides,
                );
                if matches!(result, Err(HostError::NotSupported(_))) {
                    embedded.note_not_supported("set_output_overrides");
                }
                result
            }
        }
    }

    /// How often `method` (a Host call this adapter makes itself: `set_output_overrides`) was answered
    /// `NotSupported`; 0 headless.
    pub fn not_supported_count(&self, method: &str) -> u32 {
        match &self.backend {
            Backend::Embedded(embedded) => embedded
                .not_supported
                .borrow()
                .get(method)
                .copied()
                .unwrap_or(0),
            Backend::Headless { .. } => 0,
        }
    }

    /// The `set_output_overrides` calls a headless adapter received, `(screen, overrides)` in order (empty for the
    /// other adapters).
    pub fn output_overrides_set(&self) -> Vec<(String, Option<OutputOverrides>)> {
        match &self.backend {
            Backend::Headless {
                output_overrides, ..
            } => output_overrides.borrow().clone(),
            Backend::Embedded(_) => Vec::new(),
        }
    }

    /// Runs one classic dispatch of the shell (`NAME ARGUMENT`) on the host: the dispatcher is the text before the
    /// first space, the argument the rest. An empty dispatch is logged once and dropped.
    fn dispatch_embedded(&self, embedded: &EmbeddedBackend, args: &str) {
        let Some((name, argument)) = split_dispatch(args) else {
            embedded.report("dispatch (empty)", || {
                "an empty dispatch was dropped (further ones are dropped silently)".to_owned()
            });
            return;
        };
        // `Compositor::dispatch` logs a refusal at debug; the shell has no use for the reply.
        let _ = embedded.compositor.dispatch(name, argument);
    }

    /// A request's raw reply (`"j/locked"`, `"j/getoption decoration:rounding"`), the text `hyperctl -j ...` prints,
    /// handed to `done` on the main thread. Inside HyperWM every request fails as unavailable: the embed contract has
    /// no call that answers `hyperctl -j` (the reason per kind is logged once, [`unavailable_reason`]).
    pub fn request(&self, command: &str, done: impl FnOnce(io::Result<String>) + 'static) {
        match &self.backend {
            Backend::Embedded(embedded) => {
                // The caller gets the failure its fallback is made for, on the loop as a request's answer would come.
                let kind = request_kind(command);
                embedded.report(&format!("request {kind}"), || {
                    format!(
                        "request {command:?}: not available inside the compositor: {}; the caller's fallback applies",
                        unavailable_reason(kind)
                    )
                });
                match EventLoop::current() {
                    Some(event_loop) => event_loop
                        .add_idle(move || done(Err(unavailable())))
                        .detach(),
                    None => done(Err(unavailable())),
                }
            }
            Backend::Headless { requests, .. } => requests.borrow_mut().push(PendingRequest {
                command: command.to_owned(),
                done: Box::new(done),
            }),
        }
    }

    /// The requests a headless adapter holds, in order (empty for the other adapters); answer each with
    /// [`PendingRequest::answer`].
    pub fn take_requests(&self) -> Vec<PendingRequest> {
        match &self.backend {
            Backend::Headless { requests, .. } => std::mem::take(&mut *requests.borrow_mut()),
            _ => Vec::new(),
        }
    }

    /// The dispatches a headless adapter received, in order (empty for the other adapters).
    pub fn dispatched(&self) -> Vec<String> {
        match &self.backend {
            Backend::Headless { dispatched, .. } => dispatched.borrow().clone(),
            _ => Vec::new(),
        }
    }
}

/// Why the embed contract cannot answer a request of `kind` ([`request_kind`]): the call it would need.
pub fn unavailable_reason(kind: &str) -> &'static str {
    match kind {
        "getoption" => {
            "the shell reads HyperWM's options in process with Host::option (HyperwmState::option), not as a request"
        }
        "workspacerules" => {
            "the shell reads HyperWM's workspace rules in process with Host::workspace_rules \
             (HyperwmState::workspace_rules), not as a request"
        }
        "devices" => "the embed contract has no device list (Host has keyboard() only)",
        _ => "the embed contract has no call that answers it",
    }
}

/// The failure of a request the embedded backend cannot answer.
fn unavailable() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "not available inside the compositor",
    )
}

/// A classic dispatch split into its dispatcher and its argument at the first space (`focuswindow address:0x1` is
/// `("focuswindow", "address:0x1")`); `None` for an empty one.
fn split_dispatch(dispatch: &str) -> Option<(&str, &str)> {
    let dispatch = dispatch.trim();
    if dispatch.is_empty() {
        return None;
    }
    Some(match dispatch.split_once(' ') {
        Some((name, argument)) => (name, argument.trim_start()),
        None => (dispatch, ""),
    })
}

/// What a request asks for, without its arguments and its `j/` prefix (`j/getoption general:gaps_out` is `getoption`):
/// the unit the embedded backend reports as unavailable once.
fn request_kind(command: &str) -> &str {
    let command = command.strip_prefix("j/").unwrap_or(command);
    command.split_whitespace().next().unwrap_or(command)
}

impl EmbeddedBackend {
    /// Logs `message` at info the first time `key` is reported.
    fn report(&self, key: &str, message: impl FnOnce() -> String) {
        if self.reported.borrow_mut().insert(key.to_owned()) {
            log::info!("HyperWM: {}", message());
        }
    }

    /// Counts a `NotSupported` answer to `method`; the first one is logged at info.
    fn note_not_supported(&self, method: &'static str) {
        let mut counts = self.not_supported.borrow_mut();
        let count = counts.entry(method).or_insert(0);
        *count += 1;
        if *count == 1 {
            log::info!(
                "HyperWM: {method} is not supported by this compositor; the shell keeps going without it"
            );
        }
    }
}

/// A recording host and small builders of the contract's types for the tests of the embedded backend (this file's, and
/// those of the modules on it).
#[cfg(test)]
pub mod testing {
    use std::cell::RefCell;
    use std::rc::Rc;

    use hypertk::embedded::contract::dispatch::{DispatchOutcome, DispatchResult};
    use hypertk::embedded::contract::geometry::{Point, Rect, Size};
    use hypertk::embedded::contract::output::{Mode, OutputInfo};
    use hypertk::embedded::contract::window::WindowInfo;
    use hypertk::embedded::contract::workspace::WorkspaceInfo;
    use hypertk::embedded::contract::{Host, OutputId, Snapshot, WindowId, WorkspaceId};
    use hypertk::embedded::services::Compositor;

    /// A host that records the dispatchers it is asked to run and answers `Ok` to them.
    #[derive(Default)]
    pub struct RecordingHost {
        /// `(dispatcher, argument)`, in order.
        pub dispatched: RefCell<Vec<(String, String)>>,
    }

    impl Host for RecordingHost {
        fn dispatch(&self, dispatcher: &str, argument: &str) -> DispatchResult {
            self.dispatched
                .borrow_mut()
                .push((dispatcher.to_owned(), argument.to_owned()));
            Ok(DispatchOutcome::default())
        }
    }

    /// The dispatchers a host recorded, as `"name argument"` lines.
    pub fn dispatched(host: &RecordingHost) -> Vec<String> {
        host.dispatched
            .borrow()
            .iter()
            .map(|(name, argument)| format!("{name} {argument}").trim_end().to_owned())
            .collect()
    }

    /// An enabled 1920x1080 output at (`x`, 0), scale 1, 600x340 mm.
    pub fn output(id: i64, name: &str, x: f64) -> OutputInfo {
        let mut mode = Mode::default();
        mode.width = 1920;
        mode.height = 1080;
        mode.refresh_mhz = 60_000;
        let mut output = OutputInfo::default();
        output.id = OutputId(id);
        output.name = name.to_owned();
        output.description = format!("{name} description");
        output.enabled = true;
        output.mode = Some(mode);
        output.position = Point { x, y: 0.0 };
        output.logical_size = Size {
            width: 1920.0,
            height: 1080.0,
        };
        output.scale = 1.0;
        output.physical_size_mm = (600, 340);
        output
    }

    /// A workspace on `output` (the contract's synthetic negative ids stand for named and special ones).
    pub fn workspace(id: i64, name: &str, output: Option<i64>) -> WorkspaceInfo {
        let mut workspace = WorkspaceInfo::default();
        workspace.id = WorkspaceId(id);
        workspace.name = name.to_owned();
        workspace.output = output.map(OutputId);
        workspace
    }

    /// A mapped window with a 800x600 geometry at (10, 20).
    pub fn window(id: u64, app_id: &str, title: &str, workspace: i64, output: i64) -> WindowInfo {
        let mut window = WindowInfo::default();
        window.id = WindowId(id);
        window.app_id = app_id.to_owned();
        window.title = title.to_owned();
        window.workspace = WorkspaceId(workspace);
        window.output = Some(OutputId(output));
        window.mapped = true;
        window.geometry = Rect {
            x: 10.0,
            y: 20.0,
            width: 800.0,
            height: 600.0,
        };
        window
    }

    /// A compositor service over a recording host, from a snapshot.
    pub fn compositor(snapshot: Snapshot) -> (Rc<RecordingHost>, Compositor) {
        let host = Rc::new(RecordingHost::default());
        let compositor = Compositor::new(host.clone(), snapshot);
        (host, compositor)
    }

    /// Two outputs (`DP-1` focused, showing workspace 1; `HDMI-A-1`, showing 11), their workspaces and two windows.
    pub fn desk() -> Snapshot {
        let mut first = output(1, "DP-1", 0.0);
        first.focused = true;
        first.active_workspace = Some(WorkspaceId(1));
        let mut second = output(2, "HDMI-A-1", 1920.0);
        second.active_workspace = Some(WorkspaceId(11));
        let mut snapshot = Snapshot::default();
        snapshot.outputs = vec![first, second];
        snapshot.workspaces = vec![workspace(1, "1", Some(1)), workspace(11, "11", Some(2))];
        let mut front = window(0xa1, "foot", "shell", 1, 1);
        front.floating = true;
        front.focus_history_index = Some(0);
        let mut back = window(0xb2, "firefox", "Docs", 11, 2);
        back.focus_history_index = Some(1);
        snapshot.windows = vec![back, front];
        snapshot.focus.window = Some(WindowId(0xa1));
        snapshot.focus.output = Some(OutputId(1));
        snapshot
    }
}

/// The compositor's model as the shell's types and its events as HyperWM's IPC events (docs/SHELL-P7.md section 7.1).
mod embedded {
    use std::collections::BTreeMap;

    use hypertk::embedded::contract::events::CustomArg;
    use hypertk::embedded::contract::output::OutputInfo;
    use hypertk::embedded::contract::workspace::WorkspaceInfo as EmbedWorkspace;
    use hypertk::embedded::contract::{Event as EmbedEvent, OutputId, WindowId, WorkspaceId};
    use hypertk::embedded::services::{Compositor, Window};
    use hypertk_svc_hyperwm::{Address, Event};

    use super::{ClientInfo, ClientState, MonitorInfo, MonitorPlace, MonitorState, WorkspaceInfo};

    /// What an event of the compositor means to the adapter.
    pub(super) enum Interest {
        /// Nothing: the event changes none of the props and no module reads it as an IPC event (frames, lock, idle,
        /// text input, ...).
        Nothing,
        /// Passed on as an IPC event, the props unchanged.
        Event,
        /// The props change: they are read again, then the event is passed on.
        State,
    }

    /// How the adapter takes `event`.
    pub(super) fn interest(event: &EmbedEvent) -> Interest {
        match event {
            EmbedEvent::OutputAdded(_)
            | EmbedEvent::OutputRemoved(_)
            | EmbedEvent::OutputChanged(_)
            | EmbedEvent::OutputFocused(_)
            | EmbedEvent::WindowOpened(_)
            | EmbedEvent::WindowClosed(_)
            | EmbedEvent::WindowChanged(_)
            | EmbedEvent::WindowFocused(_)
            | EmbedEvent::WorkspaceCreated(_)
            | EmbedEvent::WorkspaceRemoved(_)
            | EmbedEvent::WorkspaceChanged(_)
            | EmbedEvent::WorkspaceActivated { .. }
            | EmbedEvent::SpecialWorkspaceActivated { .. }
            | EmbedEvent::Submap(_) => Interest::State,
            EmbedEvent::ConfigReloaded | EmbedEvent::Bell(_) | EmbedEvent::Custom { .. } => {
                Interest::Event
            }
            _ => Interest::Nothing,
        }
    }

    /// The IPC's name for a special workspace (`special:NAME`).
    fn special_address(name: &str) -> String {
        match name.strip_prefix("special:") {
            Some(_) => name.to_owned(),
            None => format!("special:{name}"),
        }
    }

    /// A numbered workspace's number; named and special workspaces have none (the compositor gives them negative
    /// ids of its own).
    fn numbered(workspace: &EmbedWorkspace) -> Option<i64> {
        (!workspace.special && workspace.id.0 > 0).then_some(workspace.id.0)
    }

    /// `Workspace.address`, as the IPC prints it and its events carry it: the number, `name:NAME`, `special:NAME`.
    pub(super) fn workspace_address(workspace: &EmbedWorkspace) -> String {
        if workspace.special {
            special_address(&workspace.name)
        } else if let Some(number) = numbered(workspace) {
            number.to_string()
        } else {
            let name = workspace
                .name
                .strip_prefix("name:")
                .unwrap_or(&workspace.name);
            format!("name:{name}")
        }
    }

    /// A window's address in `ClientInfo::address`'s form.
    fn window_address(window: WindowId) -> String {
        format!("{:x}", window.0)
    }

    /// The compositor's outputs, workspaces and windows at one moment.
    #[derive(Default)]
    pub(super) struct Model {
        /// The enabled outputs (the IPC's `j/monitors` leaves the others out).
        outputs: Vec<OutputInfo>,
        workspaces: Vec<EmbedWorkspace>,
        windows: Vec<Window>,
        focused_output: Option<OutputId>,
        focused_window: Option<WindowId>,
        pub(super) submap: String,
    }

    impl Model {
        /// Reads the service's queries.
        pub(super) fn read(compositor: &Compositor) -> Model {
            Model {
                outputs: compositor
                    .outputs()
                    .into_iter()
                    .filter(|output| output.enabled)
                    .collect(),
                workspaces: compositor.workspaces(),
                windows: compositor.windows(),
                focused_output: compositor.focused_output(),
                focused_window: compositor.focused_window(),
                submap: compositor.submap(),
            }
        }

        fn output_name(&self, output: OutputId) -> Option<&str> {
            self.outputs
                .iter()
                .find(|candidate| candidate.id == output)
                .map(|output| output.name.as_str())
        }

        fn workspace(&self, workspace: WorkspaceId) -> Option<&EmbedWorkspace> {
            self.workspaces
                .iter()
                .find(|candidate| candidate.id == workspace)
        }

        /// A workspace's `id` as the shell's props carry it: its number, -1 for none.
        fn workspace_id(&self, workspace: WorkspaceId) -> i64 {
            self.workspace(workspace).and_then(numbered).unwrap_or(-1)
        }

        /// A workspace's address, "" for none.
        fn address_of(&self, workspace: Option<WorkspaceId>) -> String {
            workspace
                .and_then(|id| self.workspace(id))
                .map(workspace_address)
                .unwrap_or_default()
        }

        /// `Hyprland.monitors`.
        pub(super) fn monitors(&self) -> Vec<MonitorInfo> {
            self.outputs
                .iter()
                .map(|output| {
                    // The mode's size in pixels; an output without a mode shows its logical size scaled up.
                    let (width, height) = output.mode.map_or(
                        (
                            output.logical_size.width * output.scale,
                            output.logical_size.height * output.scale,
                        ),
                        |mode| (f64::from(mode.width), f64::from(mode.height)),
                    );
                    MonitorInfo {
                        name: output.name.clone(),
                        width,
                        height,
                        physical_width: f64::from(output.physical_size_mm.0),
                        physical_height: f64::from(output.physical_size_mm.1),
                        scale: output.scale,
                    }
                })
                .collect()
        }

        /// `Hyprland.focusedMonitor?.name`.
        pub(super) fn focused_monitor(&self) -> Option<String> {
            self.focused_output
                .and_then(|output| self.output_name(output))
                .map(str::to_owned)
        }

        /// `Hyprland.workspaces`.
        pub(super) fn workspaces(&self) -> Vec<WorkspaceInfo> {
            self.workspaces
                .iter()
                .map(|workspace| WorkspaceInfo {
                    id: numbered(workspace).unwrap_or(-1),
                    name: workspace.name.clone(),
                    monitor: workspace
                        .output
                        .and_then(|output| self.output_name(output))
                        .unwrap_or_default()
                        .to_owned(),
                })
                .collect()
        }

        /// `Hyprland.toplevels` with their fields, in the service's (stacking) order.
        pub(super) fn clients(&self) -> Vec<ClientInfo> {
            self.windows
                .iter()
                .map(|window| {
                    let geometry = window.geometry();
                    ClientInfo {
                        address: window_address(window.id()),
                        workspace: self.workspace_id(window.workspace()),
                        // The IPC's "hidden" is a window kept off the screen; the compositor's minimize is that.
                        hidden: window.minimized(),
                        floating: window.info.floating,
                        fullscreen: Model::fullscreen_mode(window) != 0,
                        focus_history_id: window.focus_history_index().map_or(-1, i64::from),
                        at: (geometry.x, geometry.y),
                        size: (geometry.width, geometry.height),
                        class: window.app_id().to_owned(),
                        title: window.title().to_owned(),
                    }
                })
                .collect()
        }

        /// The IPC's internal fullscreen mode of a window: 0 none, 1 maximized, 2 fullscreen.
        fn fullscreen_mode(window: &Window) -> u8 {
            if window.fullscreen() {
                2
            } else if window.maximized() {
                1
            } else {
                0
            }
        }

        /// `HyperwmState::fullscreen_modes`.
        pub(super) fn fullscreen_modes(&self) -> BTreeMap<String, u8> {
            self.windows
                .iter()
                .map(|window| (window_address(window.id()), Model::fullscreen_mode(window)))
                .collect()
        }

        /// `HyperwmState::client_states`.
        pub(super) fn client_states(&self) -> BTreeMap<String, ClientState> {
            self.windows
                .iter()
                .map(|window| {
                    (
                        window_address(window.id()),
                        ClientState {
                            mapped: window.info.mapped,
                            fullscreen_mode: Model::fullscreen_mode(window),
                            workspace: self.address_of(Some(window.workspace())),
                        },
                    )
                })
                .collect()
        }

        /// `HyperwmState::monitor_places`.
        pub(super) fn monitor_places(&self) -> Vec<MonitorPlace> {
            self.outputs
                .iter()
                .map(|output| MonitorPlace {
                    name: output.name.clone(),
                    x: output.position.x,
                    y: output.position.y,
                    active_workspace: output
                        .active_workspace
                        .map_or(-1, |workspace| self.workspace_id(workspace)),
                })
                .collect()
        }

        /// `HyperwmState::active_workspace_names`.
        pub(super) fn active_workspace_names(&self) -> BTreeMap<String, String> {
            self.outputs
                .iter()
                .map(|output| {
                    let name = output
                        .active_workspace
                        .and_then(|workspace| self.workspace(workspace))
                        .map(|workspace| workspace.name.clone())
                        .unwrap_or_default();
                    (output.name.clone(), name)
                })
                .collect()
        }

        /// `HyperwmState::monitor_states`.
        pub(super) fn monitor_states(&self) -> BTreeMap<String, MonitorState> {
            self.outputs
                .iter()
                .map(|output| {
                    (
                        output.name.clone(),
                        MonitorState {
                            disabled: !output.enabled,
                            active_workspace: self.address_of(output.active_workspace),
                            special_workspace: self.address_of(output.active_special_workspace),
                        },
                    )
                })
                .collect()
        }

        /// `HyperwmState::active_window`.
        pub(super) fn active_window(&self) -> Option<String> {
            self.focused_window.map(window_address)
        }
    }

    /// The names and addresses of the outputs and workspaces as the last change left them: an event that removes one
    /// names it by id only, and the model has forgotten it by then.
    #[derive(Default)]
    pub(super) struct Names {
        /// Output id: name, description.
        outputs: BTreeMap<OutputId, (String, String)>,
        /// Workspace id: address, name.
        workspaces: BTreeMap<WorkspaceId, (String, String)>,
    }

    impl Names {
        pub(super) fn remember(&mut self, model: &Model) {
            self.outputs = model
                .outputs
                .iter()
                .map(|output| (output.id, (output.name.clone(), output.description.clone())))
                .collect();
            self.workspaces = model
                .workspaces
                .iter()
                .map(|workspace| {
                    (
                        workspace.id,
                        (workspace_address(workspace), workspace.name.clone()),
                    )
                })
                .collect();
        }
    }

    /// The IPC events an event of the compositor stands for, each with the focused monitor as of that event (`None`:
    /// the current one), as `HyperwmState::raw_event` passes them to the modules. `model` is the state after the
    /// event, `names` the one before it. Events that no module reads as IPC events (window changes, layers, ...) give
    /// none.
    pub(super) fn raw_events(
        event: &EmbedEvent,
        model: &Model,
        names: &Names,
    ) -> Vec<(Event, Option<String>)> {
        let output_name = |output: OutputId| {
            model
                .output_name(output)
                .map(str::to_owned)
                .or_else(|| names.outputs.get(&output).map(|(name, _)| name.clone()))
                .unwrap_or_default()
        };
        let plain = |event: Event| vec![(event, None)];
        match event {
            EmbedEvent::OutputAdded(output) => plain(Event::MonitorAddedV2 {
                id: output.id.0,
                name: output.name.clone(),
                description: output.description.clone(),
            }),
            EmbedEvent::OutputRemoved(output) => {
                let (name, description) = names.outputs.get(output).cloned().unwrap_or_default();
                plain(Event::MonitorRemovedV2 {
                    id: output.0,
                    name,
                    description,
                })
            }
            EmbedEvent::OutputFocused(output) => {
                let monitor = output_name(*output);
                let workspace = model
                    .outputs
                    .iter()
                    .find(|candidate| candidate.id == *output)
                    .map(|candidate| model.address_of(candidate.active_workspace))
                    .filter(|address| !address.is_empty())
                    .unwrap_or_else(|| "?".to_owned());
                vec![(
                    Event::FocusedMonV2 {
                        monitor: monitor.clone(),
                        workspace,
                    },
                    Some(monitor),
                )]
            }
            EmbedEvent::WindowOpened(window) => plain(Event::OpenWindow {
                address: Address(window.id.0),
                workspace: model.address_of(Some(window.workspace)),
                class: window.app_id.clone(),
                title: window.title.clone(),
            }),
            EmbedEvent::WindowClosed(window) => plain(Event::CloseWindow {
                address: Address(window.0),
            }),
            EmbedEvent::WindowFocused(window) => plain(Event::ActiveWindowV2 {
                address: window.map(|window| Address(window.0)),
            }),
            EmbedEvent::WorkspaceCreated(workspace) => plain(Event::CreateWorkspaceV2 {
                address: workspace_address(workspace),
                name: workspace.name.clone(),
            }),
            EmbedEvent::WorkspaceRemoved(workspace) => {
                let (address, name) = names.workspaces.get(workspace).cloned().unwrap_or_default();
                plain(Event::DestroyWorkspaceV2 { address, name })
            }
            EmbedEvent::WorkspaceActivated { workspace, .. } => model
                .workspace(*workspace)
                .map(|workspace| {
                    plain(Event::WorkspaceV2 {
                        address: workspace_address(workspace),
                        name: workspace.name.clone(),
                    })
                })
                .unwrap_or_default(),
            EmbedEvent::SpecialWorkspaceActivated { output, workspace } => {
                let (address, name) = workspace
                    .and_then(|id| model.workspace(id))
                    .map(|workspace| (workspace_address(workspace), workspace.name.clone()))
                    .unwrap_or_default();
                plain(Event::ActiveSpecialV2 {
                    address,
                    name,
                    monitor: output_name(*output),
                })
            }
            EmbedEvent::ConfigReloaded => plain(Event::ConfigReloaded),
            EmbedEvent::Submap(name) => plain(Event::Submap { name: name.clone() }),
            EmbedEvent::Bell(window) => plain(Event::Bell {
                address: window.map(|window| Address(window.0)),
            }),
            EmbedEvent::Custom { name, args } => {
                let data = args
                    .iter()
                    .filter_map(|arg| match arg {
                        CustomArg::String(text) => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                plain(if name == "custom" {
                    Event::Custom { data }
                } else {
                    Event::Unknown {
                        name: name.clone(),
                        data,
                    }
                })
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[test]
    fn a_headless_adapter_holds_requests_until_answered() {
        let hyperwm = HyperwmState::headless();
        let replies: Rc<RefCell<Vec<String>>> = Rc::default();
        {
            let replies = replies.clone();
            hyperwm.request("j/devices", move |reply| {
                replies.borrow_mut().push(reply.unwrap());
            });
        }
        assert!(replies.borrow().is_empty());
        let mut pending = hyperwm.take_requests();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].command, "j/devices");
        pending.remove(0).answer(Ok("{}".to_owned()));
        assert_eq!(*replies.borrow(), ["{}"]);
        hyperwm.dispatch("noop");
        assert_eq!(hyperwm.dispatched(), ["noop"]);
    }

    #[test]
    fn monitors_are_found_by_name() {
        let hyperwm = HyperwmState::headless();
        assert_eq!(hyperwm.monitor("DP-1"), None);
        let info = MonitorInfo {
            name: "DP-1".into(),
            width: 2560.0,
            height: 1440.0,
            physical_width: 600.0,
            physical_height: 340.0,
            scale: 1.25,
        };
        hyperwm.monitors.set(vec![info.clone()]);
        assert_eq!(hyperwm.monitor("DP-1"), Some(info));
    }

    // ---- The embedded backend (docs/SHELL-P7.md section 7.1) ----

    use super::testing::{self, dispatched, window, workspace};
    use hypertk::embedded::contract::window::FullscreenMode;
    use hypertk::embedded::contract::{Event as Emitted, OutputId, WindowId, WorkspaceId};
    use hypertk_svc_hyperwm::Address;

    /// The raw events a state passes on, with the value of `probe` when each arrived (the props are up to date by
    /// then).
    fn watch<T: 'static>(
        state: &Rc<HyperwmState>,
        probe: impl Fn(&HyperwmState) -> T + 'static,
    ) -> Rc<RefCell<Vec<(Event, T)>>> {
        let seen: Rc<RefCell<Vec<(Event, T)>>> = Rc::default();
        let (sink, weak) = (seen.clone(), Rc::downgrade(state));
        state
            .raw_event
            .connect(move |event| {
                let state = weak.upgrade().expect("the state lives");
                sink.borrow_mut().push((event.clone(), probe(&state)));
            })
            .detach();
        seen
    }

    #[test]
    fn the_embedded_props_come_from_the_compositors_model() {
        let mut snapshot = testing::desk();
        // A special workspace shown on the second output, a maximized window (the front one, `a1`).
        snapshot.workspaces.push({
            let mut special = workspace(-1_099_511_627_776, "special:magic", Some(2));
            special.special = true;
            special
        });
        snapshot.outputs[1].active_special_workspace = Some(WorkspaceId(-1_099_511_627_776));
        snapshot.windows[1].fullscreen = FullscreenMode::Maximized;
        let (_host, compositor) = testing::compositor(snapshot);
        let state = HyperwmState::embedded(compositor);
        assert!(state.is_embedded() && state.compositor().is_some());
        assert!(state.connected.get());
        assert_eq!(
            state.monitors.get(),
            [
                MonitorInfo {
                    name: "DP-1".into(),
                    width: 1920.0,
                    height: 1080.0,
                    physical_width: 600.0,
                    physical_height: 340.0,
                    scale: 1.0
                },
                MonitorInfo {
                    name: "HDMI-A-1".into(),
                    width: 1920.0,
                    height: 1080.0,
                    physical_width: 600.0,
                    physical_height: 340.0,
                    scale: 1.0
                }
            ]
        );
        assert_eq!(state.focused_monitor.get().as_deref(), Some("DP-1"));
        assert_eq!(
            state.workspaces.get(),
            [
                WorkspaceInfo {
                    id: 1,
                    name: "1".into(),
                    monitor: "DP-1".into()
                },
                WorkspaceInfo {
                    id: 11,
                    name: "11".into(),
                    monitor: "HDMI-A-1".into()
                },
                WorkspaceInfo {
                    id: -1,
                    name: "special:magic".into(),
                    monitor: "HDMI-A-1".into()
                }
            ]
        );
        // The service's order is the stacking order (bottom first): the second window, then the first.
        let clients = state.clients.get();
        assert_eq!(clients.len(), 2);
        assert_eq!(
            clients[1],
            ClientInfo {
                address: "a1".into(),
                workspace: 1,
                hidden: false,
                floating: true,
                fullscreen: true,
                focus_history_id: 0,
                at: (10.0, 20.0),
                size: (800.0, 600.0),
                class: "foot".into(),
                title: "shell".into()
            }
        );
        assert_eq!(
            (clients[0].address.as_str(), clients[0].workspace),
            ("b2", 11)
        );
        assert_eq!(clients[0].focus_history_id, 1);
        assert_eq!(
            state.fullscreen_modes.get(),
            BTreeMap::from([("a1".to_owned(), 1), ("b2".to_owned(), 0)])
        );
        assert_eq!(
            state.client_states.get()["a1"],
            ClientState {
                mapped: true,
                fullscreen_mode: 1,
                workspace: "1".into()
            }
        );
        assert_eq!(
            state.monitor_places.get(),
            [
                MonitorPlace {
                    name: "DP-1".into(),
                    x: 0.0,
                    y: 0.0,
                    active_workspace: 1
                },
                MonitorPlace {
                    name: "HDMI-A-1".into(),
                    x: 1920.0,
                    y: 0.0,
                    active_workspace: 11
                }
            ]
        );
        assert_eq!(
            state.active_workspace_names.get(),
            BTreeMap::from([
                ("DP-1".to_owned(), "1".to_owned()),
                ("HDMI-A-1".to_owned(), "11".to_owned())
            ])
        );
        assert_eq!(
            state.monitor_states.get()["HDMI-A-1"],
            MonitorState {
                disabled: false,
                active_workspace: "11".into(),
                special_workspace: "special:magic".into()
            }
        );
        assert_eq!(state.active_window.get().as_deref(), Some("a1"));
        assert_eq!(state.submap.get(), "");
    }

    #[test]
    fn a_disabled_output_is_not_a_monitor_and_a_named_workspace_has_no_number() {
        let mut snapshot = testing::desk();
        snapshot.outputs[1].enabled = false;
        snapshot
            .workspaces
            .push(workspace(-1_099_511_627_777, "work", Some(1)));
        let (_host, compositor) = testing::compositor(snapshot);
        let state = HyperwmState::embedded(compositor);
        assert_eq!(state.monitors.get().len(), 1);
        assert_eq!(state.monitor_places.get().len(), 1);
        assert_eq!(state.workspaces.get()[2].id, -1);
        // A window on a workspace of the disabled output still has its number.
        assert_eq!(state.clients.get()[0].workspace, 11);
    }

    #[test]
    fn changes_of_the_model_update_the_props_before_the_raw_events() {
        let (_host, compositor) = testing::compositor(testing::desk());
        let state = HyperwmState::embedded(compositor.clone());
        let seen = watch(&state, |state| {
            (
                state.clients.get().len(),
                state.monitors.get().len(),
                state.active_window.get(),
                state.submap.get(),
                state.event_focused_monitor(),
            )
        });
        let mut third = testing::output(3, "eDP-1", 3840.0);
        third.focused = false;
        compositor.handle_event(&Emitted::OutputAdded(third));
        compositor.handle_event(&Emitted::WindowOpened(window(0xc3, "kitty", "~", 11, 2)));
        compositor.handle_event(&Emitted::WindowFocused(Some(WindowId(0xc3))));
        compositor.handle_event(&Emitted::WorkspaceActivated {
            output: OutputId(2),
            workspace: WorkspaceId(11),
        });
        compositor.handle_event(&Emitted::Submap("resize".into()));
        compositor.handle_event(&Emitted::OutputFocused(OutputId(2)));
        compositor.handle_event(&Emitted::WindowClosed(WindowId(0xc3)));
        compositor.handle_event(&Emitted::OutputRemoved(OutputId(3)));
        compositor.handle_event(&Emitted::ConfigReloaded);
        let seen = seen.borrow();
        let events: Vec<&Event> = seen.iter().map(|(event, _)| event).collect();
        assert_eq!(
            events,
            [
                &Event::MonitorAddedV2 {
                    id: 3,
                    name: "eDP-1".into(),
                    description: "eDP-1 description".into()
                },
                &Event::OpenWindow {
                    address: Address(0xc3),
                    workspace: "11".into(),
                    class: "kitty".into(),
                    title: "~".into()
                },
                &Event::ActiveWindowV2 {
                    address: Some(Address(0xc3))
                },
                &Event::WorkspaceV2 {
                    address: "11".into(),
                    name: "11".into()
                },
                &Event::Submap {
                    name: "resize".into()
                },
                &Event::FocusedMonV2 {
                    monitor: "HDMI-A-1".into(),
                    workspace: "11".into()
                },
                &Event::CloseWindow {
                    address: Address(0xc3)
                },
                // The model has forgotten the output by then: its name comes from before.
                &Event::MonitorRemovedV2 {
                    id: 3,
                    name: "eDP-1".into(),
                    description: "eDP-1 description".into()
                },
                &Event::ConfigReloaded,
            ]
        );
        // The props were up to date when each event arrived: (clients, monitors, active window, submap, focus).
        let probes: Vec<_> = seen.iter().map(|(_, probe)| probe.clone()).collect();
        assert_eq!((probes[0].0, probes[0].1), (2, 3));
        assert_eq!(probes[1].0, 3);
        assert_eq!(probes[2].2.as_deref(), Some("c3"));
        assert_eq!(probes[4].3, "resize");
        assert_eq!(
            probes[5].4.as_deref(),
            Some("HDMI-A-1"),
            "the focus as of the event"
        );
        assert_eq!(probes[6].0, 2);
        assert_eq!(probes[6].2, None);
        assert_eq!(probes[7].1, 2);
        assert_eq!(state.submap.get(), "resize");
    }

    #[test]
    fn workspaces_special_workspaces_and_windows_have_events_too() {
        let (_host, compositor) = testing::compositor(testing::desk());
        let state = HyperwmState::embedded(compositor.clone());
        let seen = watch(&state, |_| ());
        let named = workspace(-1_099_511_627_777, "work", Some(1));
        compositor.handle_event(&Emitted::WorkspaceCreated(named));
        let mut special = workspace(-1_099_511_627_778, "special:magic", Some(1));
        special.special = true;
        compositor.handle_event(&Emitted::WorkspaceCreated(special));
        compositor.handle_event(&Emitted::SpecialWorkspaceActivated {
            output: OutputId(1),
            workspace: Some(WorkspaceId(-1_099_511_627_778)),
        });
        compositor.handle_event(&Emitted::SpecialWorkspaceActivated {
            output: OutputId(1),
            workspace: None,
        });
        compositor.handle_event(&Emitted::WorkspaceRemoved(WorkspaceId(-1_099_511_627_777)));
        compositor.handle_event(&Emitted::WindowFocused(None));
        compositor.handle_event(&Emitted::Bell(Some(WindowId(0xa1))));
        compositor.handle_event(&Emitted::Custom {
            name: "custom".into(),
            args: vec![hypertk::embedded::contract::events::CustomArg::String(
                "marker 7".into(),
            )],
        });
        let seen = seen.borrow();
        let events: Vec<&Event> = seen.iter().map(|(event, _)| event).collect();
        assert_eq!(
            events,
            [
                &Event::CreateWorkspaceV2 {
                    address: "name:work".into(),
                    name: "work".into()
                },
                &Event::CreateWorkspaceV2 {
                    address: "special:magic".into(),
                    name: "special:magic".into()
                },
                &Event::ActiveSpecialV2 {
                    address: "special:magic".into(),
                    name: "special:magic".into(),
                    monitor: "DP-1".into()
                },
                &Event::ActiveSpecialV2 {
                    address: String::new(),
                    name: String::new(),
                    monitor: "DP-1".into()
                },
                &Event::DestroyWorkspaceV2 {
                    address: "name:work".into(),
                    name: "work".into()
                },
                &Event::ActiveWindowV2 { address: None },
                &Event::Bell {
                    address: Some(Address(0xa1))
                },
                &Event::Custom {
                    data: "marker 7".into()
                },
            ]
        );
        assert_eq!(state.active_window.get(), None);
    }

    #[test]
    fn events_that_change_nothing_are_not_passed_on() {
        let (_host, compositor) = testing::compositor(testing::desk());
        let state = HyperwmState::embedded(compositor.clone());
        let seen = watch(&state, |_| ());
        compositor.handle_event(&Emitted::LockChanged(Default::default()));
        compositor.handle_event(&Emitted::IdleChanged(Default::default()));
        compositor.handle_event(&Emitted::TabletModeChanged(Default::default()));
        compositor.handle_event(&Emitted::WindowTextureUpdated {
            window: WindowId(0xa1),
            generation: 3,
        });
        assert!(seen.borrow().is_empty());
        assert_eq!(state.clients.get().len(), 2);
    }

    #[test]
    fn a_new_registration_replaces_the_props() {
        let (_host, compositor) = testing::compositor(testing::desk());
        let state = HyperwmState::embedded(compositor.clone());
        let mut snapshot = testing::desk();
        snapshot.windows.clear();
        snapshot.focus.window = None;
        snapshot.outputs.truncate(1);
        compositor.reset(snapshot);
        assert!(state.clients.get().is_empty());
        assert_eq!(state.monitors.get().len(), 1);
        assert_eq!(state.active_window.get(), None);
    }

    #[test]
    fn dispatches_reach_the_host_split_at_the_first_space() {
        let (host, compositor) = testing::compositor(testing::desk());
        let state = HyperwmState::embedded(compositor);
        state.dispatch("focuswindow address:0x1");
        assert_eq!(
            *host.dispatched.borrow(),
            [("focuswindow".to_owned(), "address:0x1".to_owned())]
        );
        state.dispatch(CANCEL_LONG_PRESS_DISPATCH);
        // Only the first space splits: the argument keeps its own spaces and commas.
        state.dispatch("movetoworkspacesilent name:web x,address:0xa1");
        assert_eq!(
            host.dispatched.borrow()[1..],
            [
                ("cancellongpress".to_owned(), String::new()),
                (
                    "movetoworkspacesilent".to_owned(),
                    "name:web x,address:0xa1".to_owned()
                )
            ]
        );
        // An empty dispatch goes nowhere, and is reported once.
        let count = dispatched(&host).len();
        state.dispatch("");
        state.dispatch("  ");
        assert_eq!(dispatched(&host).len(), count);
        let Backend::Embedded(embedded) = &state.backend else {
            panic!("embedded");
        };
        assert_eq!(
            *embedded.reported.borrow(),
            BTreeSet::from(["dispatch (empty)".to_owned()])
        );
    }

    #[test]
    fn a_dispatch_splits_into_dispatcher_and_argument() {
        assert_eq!(split_dispatch("dpms off"), Some(("dpms", "off")));
        assert_eq!(split_dispatch("  exit "), Some(("exit", "")));
        assert_eq!(
            split_dispatch("event hyper-shell-home 7"),
            Some(("event", "hyper-shell-home 7"))
        );
        assert_eq!(split_dispatch(""), None);
    }

    #[test]
    fn requests_are_unavailable_and_reported_once_per_kind_with_the_reason() {
        use crate::dialogs::dialogs::test_support::{capture_logs, captured_logs};
        let captured = capture_logs();
        let (_host, compositor) = testing::compositor(testing::desk());
        let state = HyperwmState::embedded(compositor);
        let kinds: Rc<RefCell<Vec<io::ErrorKind>>> = Rc::default();
        for command in [
            "j/getoption decoration:rounding",
            "j/getoption general:gaps_out",
            "j/workspacerules",
            "j/devices",
            "j/locked",
        ] {
            let kinds = kinds.clone();
            state.request(command, move |reply| {
                kinds.borrow_mut().push(reply.unwrap_err().kind());
            });
        }
        // No loop on this thread: the failure comes at once, as the caller's fallback wants it.
        assert_eq!(*kinds.borrow(), [io::ErrorKind::Unsupported; 5]);
        let Backend::Embedded(embedded) = &state.backend else {
            panic!("embedded");
        };
        assert_eq!(
            *embedded.reported.borrow(),
            BTreeSet::from([
                "request devices".to_owned(),
                "request getoption".to_owned(),
                "request locked".to_owned(),
                "request workspacerules".to_owned()
            ])
        );
        assert!(state.take_requests().is_empty());
        state.refresh_monitors();
        if captured {
            let lines: Vec<String> = captured_logs()
                .into_iter()
                .filter(|line| line.contains("not available inside the compositor"))
                .collect();
            assert_eq!(lines.len(), 4, "once per kind: {lines:?}");
            let line = |kind: &str| {
                lines
                    .iter()
                    .find(|line| line.contains(kind))
                    .cloned()
                    .unwrap_or_default()
            };
            assert!(
                line("getoption").contains("HyperwmState::option"),
                "{lines:?}"
            );
            assert!(
                line("workspacerules").contains("HyperwmState::workspace_rules"),
                "{lines:?}"
            );
            assert!(line("devices").contains("no device list"), "{lines:?}");
            assert!(line("locked").contains("no call"), "{lines:?}");
        } else {
            println!("skipped: another logger is installed, the log lines are not seen");
        }
    }
}
