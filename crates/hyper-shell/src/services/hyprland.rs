// hyper-shell, no QML counterpart: what the shell reads from Quickshell.Hyprland (`Hyprland.monitorFor(screen)
// .lastIpcObject`, `refreshMonitors()`, `focusedMonitor`, `rawEvent`, `dispatch()`) and the `hyprctl -j` requests of
// its Core files, on hypertk-svc-hyprland.
//
// Owner: p2-core (shell-core in P1; docs/SHELL.md, "Services").

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::rc::Rc;

use hypertk::core::EventLoop;
use hypertk::{Prop, Signal};
use hypertk_svc_hyprland::{Change, Client, Event, Hyprland, Monitor, Subscription, Workspace};

/// The dispatch the dock, the desktop and folders send on a finger's press: HyperDE's Hyprland turns a finger resting
/// half a second into a right click; `hl.dsp.cancel_long_press` keeps the touch, a Hyprland without it gets `no_op`.
pub const CANCEL_LONG_PRESS_DISPATCH: &str =
    "hl.dsp.cancel_long_press and hl.dsp.cancel_long_press() or hl.dsp.no_op()";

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

impl MonitorInfo {
    /// The fields of a monitor of the service's model.
    pub fn from_monitor(monitor: &Monitor) -> MonitorInfo {
        MonitorInfo {
            name: monitor.name.clone(),
            width: f64::from(monitor.width),
            height: f64::from(monitor.height),
            physical_width: f64::from(monitor.physical_width),
            physical_height: f64::from(monitor.physical_height),
            scale: monitor.scale,
        }
    }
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

impl WorkspaceInfo {
    /// The fields of a workspace of the service's model.
    pub fn from_workspace(workspace: &Workspace) -> WorkspaceInfo {
        WorkspaceInfo {
            id: workspace.id.map_or(-1, i64::from),
            name: workspace.name.clone(),
            monitor: if workspace.monitor == "?" {
                String::new()
            } else {
                workspace.monitor.clone()
            },
        }
    }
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

impl ClientInfo {
    /// The fields of a client of the service's model.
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

impl MonitorPlace {
    /// The place of a monitor of the service's model.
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
    /// Hyprland's internal fullscreen mode (`fullscreen`: 0 none, 1 maximized, 2 fullscreen, 3 both).
    pub fullscreen_mode: u8,
    /// `workspace.address` ("" for none; `"special:NAME"` for a special workspace).
    pub workspace: String,
}

impl ClientState {
    /// The fields of a client of the service's model.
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

impl MonitorState {
    /// The fields of a monitor of the service's model.
    pub fn from_monitor(monitor: &Monitor) -> MonitorState {
        MonitorState {
            disabled: monitor.disabled,
            active_workspace: monitor.active_workspace.address.clone(),
            special_workspace: monitor.special_workspace.address.clone(),
        }
    }
}

/// A request a headless adapter holds until a test answers it ([`HyprlandState::take_requests`]).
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
    /// The compositor's IPC.
    Service {
        service: Hyprland,
        _subscriptions: Vec<Subscription>,
    },
    /// No compositor: requests fail with `NotConnected`, dispatches go nowhere.
    None,
    /// Headless (tests): requests wait in a queue for an answer, dispatches are recorded.
    Headless {
        requests: RefCell<Vec<PendingRequest>>,
        dispatched: RefCell<Vec<String>>,
    },
}

/// Quickshell.Hyprland as props. Without `HYPRLAND_INSTANCE_SIGNATURE` (or headless) it has no backend: no monitors,
/// no focused monitor, no events; `dispatch` and `request` do nothing / fail with `NotConnected`.
pub struct HyprlandState {
    /// Connected to the compositor.
    pub connected: Prop<bool>,
    /// `Hyprland.monitors` (their `lastIpcObject`s), replaced when the service's monitors change.
    pub monitors: Prop<Vec<MonitorInfo>>,
    /// `Hyprland.focusedMonitor?.name`.
    pub focused_monitor: Prop<Option<String>>,
    /// `Hyprland.workspaces` (empty without a backend; tests set it).
    pub workspaces: Prop<Vec<WorkspaceInfo>>,
    /// `Hyprland.toplevels` with their `lastIpcObject`s, in the service's order (empty without a backend).
    pub clients: Prop<Vec<ClientInfo>>,
    /// The monitors' places and active workspaces (empty without a backend).
    pub monitor_places: Prop<Vec<MonitorPlace>>,
    /// Per window address (`ClientInfo::address`), Hyprland's internal fullscreen mode (`j/clients` `fullscreen`:
    /// 0 none, 1 maximized, 2 fullscreen, 3 both), Quickshell's `lastIpcObject.fullscreen`.
    pub fullscreen_modes: Prop<BTreeMap<String, u8>>,
    /// Per monitor name, the name of its active workspace (`j/monitors` `activeWorkspace.name`).
    pub active_workspace_names: Prop<BTreeMap<String, String>>,
    /// Per window address (`ClientInfo::address`), the fields of [`ClientState`].
    pub client_states: Prop<BTreeMap<String, ClientState>>,
    /// Per monitor name, the fields of [`MonitorState`].
    pub monitor_states: Prop<BTreeMap<String, MonitorState>>,
    /// `Hyprland.rawEvent`: every event, in order, after the service applied it.
    pub raw_event: Signal<Event>,
    /// While `raw_event` is emitted: the focused monitor as of that event ([`HyprlandState::event_focused_monitor`]).
    event_focus: RefCell<Option<String>>,
    service: Option<Hyprland>,
    backend: Backend,
}

#[allow(dead_code, reason = "the headless adapter serves the tests")]
impl HyprlandState {
    /// Connects to the compositor of `HYPRLAND_INSTANCE_SIGNATURE` (`Hyprland::connect`); without one, or when the
    /// connection fails (logged), an adapter without backend.
    pub fn connect(event_loop: &EventLoop) -> Rc<HyprlandState> {
        let signature = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").unwrap_or_default();
        if signature.is_empty() {
            return HyprlandState::without_backend(Backend::None);
        }
        let service = match Hyprland::connect(event_loop) {
            Ok(service) => service,
            Err(error) => {
                log::warn!("Hyprland: {error}");
                return HyprlandState::without_backend(Backend::None);
            }
        };
        Rc::new_cyclic(|weak: &std::rc::Weak<HyprlandState>| {
            let changes = {
                let (weak, service) = (weak.clone(), service.clone());
                service.clone().subscribe(move |change| {
                    if let Some(state) = weak.upgrade() {
                        state.apply_change(&service, change);
                    }
                })
            };
            // QML's rawEvent comes after Quickshell applied the event; the service runs event callbacks before it
            // applies them, so the event is passed on from an idle callback of the same iteration. By then the
            // service may have applied later events of the same read too (`focusedmon>>B` right after
            // `activewindowv2` when a layer with the keyboard closes): the focused monitor as of each event goes
            // with it, as Quickshell's `focusedMonitor` is when its `rawEvent` handlers run.
            let events = {
                let (weak, event_loop) = (weak.clone(), event_loop.clone());
                let focus = Rc::new(RefCell::new(None::<String>));
                service.subscribe_events(move |event| {
                    if let Some(monitor) = focused_monitor_of(event) {
                        *focus.borrow_mut() = Some(monitor);
                    }
                    let (weak, event, at_event) =
                        (weak.clone(), event.clone(), focus.borrow().clone());
                    event_loop
                        .add_idle(move || {
                            if let Some(state) = weak.upgrade() {
                                state.emit_raw(event, at_event);
                            }
                        })
                        .detach();
                })
            };
            HyprlandState {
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
                raw_event: Signal::new(),
                event_focus: RefCell::new(None),
                service: Some(service.clone()),
                backend: Backend::Service {
                    service,
                    _subscriptions: vec![changes, events],
                },
            }
        })
    }

    /// An adapter without backend (tests set its props).
    pub fn headless() -> Rc<HyprlandState> {
        HyprlandState::without_backend(Backend::Headless {
            requests: RefCell::new(Vec::new()),
            dispatched: RefCell::new(Vec::new()),
        })
    }

    fn without_backend(backend: Backend) -> Rc<HyprlandState> {
        Rc::new(HyprlandState {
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
            raw_event: Signal::new(),
            event_focus: RefCell::new(None),
            service: None,
            backend,
        })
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

    /// The service's models into the props.
    fn apply_change(&self, service: &Hyprland, change: &Change) {
        match change {
            Change::Connection(state) => {
                let connected = *state == hypertk_svc_hyprland::ConnectionState::Connected;
                self.connected.set(connected);
                if connected {
                    self.monitors.set(monitor_infos(service));
                    self.focused_monitor.set(service.focused_monitor());
                    self.workspaces.set(workspace_infos(service));
                    self.apply_clients(service);
                    self.apply_monitor_places(service);
                }
            }
            Change::Monitors => {
                self.monitors.set(monitor_infos(service));
                self.apply_monitor_places(service);
            }
            Change::FocusedMonitor => {
                self.focused_monitor.set(service.focused_monitor());
                self.apply_monitor_places(service);
            }
            Change::Workspaces => self.workspaces.set(workspace_infos(service)),
            Change::Clients => self.apply_clients(service),
            _ => {}
        }
    }

    /// The clients with what the fullscreen rules read of them (`clients`, `fullscreen_modes`, `client_states`).
    fn apply_clients(&self, service: &Hyprland) {
        let clients = service.clients();
        self.clients
            .set(clients.iter().map(ClientInfo::from_client).collect());
        self.fullscreen_modes.set(fullscreen_modes(&clients));
        self.client_states.set(client_states(&clients));
    }

    /// The monitors' places with what the fullscreen rules read of them (`monitor_places`,
    /// `active_workspace_names`, `monitor_states`).
    fn apply_monitor_places(&self, service: &Hyprland) {
        let monitors = service.monitors();
        self.monitor_places
            .set(monitors.iter().map(MonitorPlace::from_monitor).collect());
        self.active_workspace_names
            .set(active_workspace_names(&monitors));
        self.monitor_states.set(monitor_states(&monitors));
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

    /// `Hyprland.refreshMonitors()`.
    pub fn refresh_monitors(&self) {
        // The service re-fetches everything in one batch; monitors are among them.
        if let Some(service) = &self.service {
            service.refresh();
        }
    }

    /// `Hyprland.dispatch(args)`: sent without waiting; failures are logged.
    pub fn dispatch(&self, args: &str) {
        match &self.backend {
            Backend::Service { service, .. } => service.dispatch_detached(args),
            Backend::None => log::debug!("dispatch {args:?}: not connected to Hyprland"),
            Backend::Headless { dispatched, .. } => dispatched.borrow_mut().push(args.to_owned()),
        }
    }

    /// A request's raw reply (`"j/devices"`, `"j/getoption decoration:rounding"`), the text `hyprctl -j ...` prints,
    /// handed to `done` on the main thread.
    pub fn request(&self, command: &str, done: impl FnOnce(io::Result<String>) + 'static) {
        match &self.backend {
            Backend::Service { service, .. } => {
                let ipc = service.ipc();
                let command = command.to_owned();
                match EventLoop::current() {
                    Some(event_loop) => event_loop
                        .spawn_local(async move { done(ipc.request(&command).await) })
                        .detach(),
                    None => done(Err(not_connected())),
                }
            }
            Backend::None => match EventLoop::current() {
                // As a request to a compositor would: the answer comes later, on the loop.
                Some(event_loop) => event_loop
                    .add_idle(move || done(Err(not_connected())))
                    .detach(),
                None => done(Err(not_connected())),
            },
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

/// Runs a stand-in for `hyprctl` (`HYPER_SHELL_HYPRCTL`) with `args` as the QML runs hyprctl (QML `Process` with a
/// `StdioCollector` on stdout) and hands its stdout to `done` on the loop; without a loop, or when the program cannot
/// start, `done` gets the error.
pub fn run_stand_in(
    event_loop: Option<&EventLoop>,
    program: &str,
    args: &[&str],
    done: impl FnOnce(io::Result<String>) + 'static,
) {
    let Some(event_loop) = event_loop else {
        done(Err(io::Error::other(format!(
            "no event loop to run {program} on"
        ))));
        return;
    };
    let mut argv = vec![program.to_owned()];
    argv.extend(args.iter().map(|arg| (*arg).to_owned()));
    match hypertk_svc_desktop::process::run(
        event_loop,
        hypertk_svc_desktop::ProcessBuilder::new(argv),
    ) {
        Ok(output) => event_loop
            .spawn_local(async move {
                let output = output.await;
                done(Ok(String::from_utf8_lossy(&output.stdout).into_owned()));
            })
            .detach(),
        Err(error) => done(Err(error)),
    }
}

fn monitor_infos(service: &Hyprland) -> Vec<MonitorInfo> {
    service
        .monitors()
        .iter()
        .map(MonitorInfo::from_monitor)
        .collect()
}

fn workspace_infos(service: &Hyprland) -> Vec<WorkspaceInfo> {
    service
        .workspaces()
        .iter()
        .map(WorkspaceInfo::from_workspace)
        .collect()
}

/// `fullscreen` per window address (`HyprlandState::fullscreen_modes`).
fn fullscreen_modes(clients: &[Client]) -> BTreeMap<String, u8> {
    clients
        .iter()
        .map(|client| (format!("{:x}", client.address.0), client.fullscreen))
        .collect()
}

/// [`ClientState`] per window address (`HyprlandState::client_states`).
fn client_states(clients: &[Client]) -> BTreeMap<String, ClientState> {
    clients
        .iter()
        .map(|client| {
            (
                format!("{:x}", client.address.0),
                ClientState::from_client(client),
            )
        })
        .collect()
}

/// `activeWorkspace.name` per monitor name (`HyprlandState::active_workspace_names`).
fn active_workspace_names(monitors: &[Monitor]) -> BTreeMap<String, String> {
    monitors
        .iter()
        .map(|monitor| (monitor.name.clone(), monitor.active_workspace.name.clone()))
        .collect()
}

/// [`MonitorState`] per monitor name (`HyprlandState::monitor_states`).
fn monitor_states(monitors: &[Monitor]) -> BTreeMap<String, MonitorState> {
    monitors
        .iter()
        .map(|monitor| (monitor.name.clone(), MonitorState::from_monitor(monitor)))
        .collect()
}

fn not_connected() -> io::Error {
    io::Error::new(io::ErrorKind::NotConnected, "not connected to Hyprland")
}

/// The monitor a focus event names (`focusedmon`, `focusedmonv2`).
fn focused_monitor_of(event: &Event) -> Option<String> {
    match event {
        Event::FocusedMon { monitor, .. } | Event::FocusedMonV2 { monitor, .. } => {
            Some(monitor.clone())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[test]
    fn a_headless_adapter_holds_requests_until_answered() {
        let hyprland = HyprlandState::headless();
        let replies: Rc<RefCell<Vec<String>>> = Rc::default();
        {
            let replies = replies.clone();
            hyprland.request("j/devices", move |reply| {
                replies.borrow_mut().push(reply.unwrap());
            });
        }
        assert!(replies.borrow().is_empty());
        let mut pending = hyprland.take_requests();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].command, "j/devices");
        pending.remove(0).answer(Ok("{}".to_owned()));
        assert_eq!(*replies.borrow(), ["{}"]);
        hyprland.dispatch("hl.dsp.no_op()");
        assert_eq!(hyprland.dispatched(), ["hl.dsp.no_op()"]);
    }

    #[test]
    fn monitors_are_found_by_name() {
        let hyprland = HyprlandState::headless();
        assert_eq!(hyprland.monitor("DP-1"), None);
        let info = MonitorInfo {
            name: "DP-1".into(),
            width: 2560.0,
            height: 1440.0,
            physical_width: 600.0,
            physical_height: 340.0,
            scale: 1.25,
        };
        hyprland.monitors.set(vec![info.clone()]);
        assert_eq!(hyprland.monitor("DP-1"), Some(info));
    }

    /// A fixture of hypertk-svc-hyprland's tests (`j/...` replies as Hyprland 0.57.2 writes them).
    fn fixture(name: &str) -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../hypertk/crates/svc-hyprland/tests/fixtures")
                .join(name),
        )
        .expect("hypertk-svc-hyprland's fixture")
    }

    #[test]
    fn workspaces_clients_and_monitor_places_as_the_overview_reads_them() {
        // docs/SHELL-P3.md section 12, R3: the fields of `j/workspaces`, `j/clients` and `j/monitors`, read here from
        // the replies' JSON directly.
        let text = fixture("workspaces.json");
        let workspaces: Vec<hypertk_svc_hyprland::Workspace> = serde_json::from_str(&text).unwrap();
        let raw: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        for (workspace, raw) in workspaces.iter().zip(&raw) {
            let info = WorkspaceInfo::from_workspace(workspace);
            assert_eq!(info.id, raw["id"].as_i64().unwrap_or(-1));
            assert_eq!(info.name, raw["name"].as_str().unwrap());
            let monitor = raw["monitor"].as_str().unwrap();
            assert_eq!(info.monitor, if monitor == "?" { "" } else { monitor });
        }
        let text = fixture("clients.json");
        let clients: Vec<hypertk_svc_hyprland::Client> = serde_json::from_str(&text).unwrap();
        let raw: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        assert!(!clients.is_empty());
        for (client, raw) in clients.iter().zip(&raw) {
            let info = ClientInfo::from_client(client);
            let address = raw["address"].as_str().unwrap().trim_start_matches("0x");
            assert_eq!(info.address, address.trim_start_matches('0'));
            assert_eq!(
                info.workspace,
                raw["workspace"]["id"].as_i64().unwrap_or(-1)
            );
            assert_eq!(info.hidden, raw["hidden"].as_bool().unwrap());
            assert_eq!(info.floating, raw["floating"].as_bool().unwrap());
            assert_eq!(info.fullscreen, raw["fullscreen"].as_i64().unwrap() != 0);
            assert_eq!(
                info.focus_history_id,
                raw["focusHistoryID"].as_i64().unwrap()
            );
            assert_eq!(
                info.at,
                (
                    raw["at"][0].as_f64().unwrap(),
                    raw["at"][1].as_f64().unwrap()
                )
            );
            assert_eq!(
                info.size,
                (
                    raw["size"][0].as_f64().unwrap(),
                    raw["size"][1].as_f64().unwrap()
                )
            );
            assert_eq!(info.class, raw["class"].as_str().unwrap());
            assert_eq!(info.title, raw["title"].as_str().unwrap());
        }
        let text = fixture("monitors.json");
        let monitors: Vec<hypertk_svc_hyprland::Monitor> = serde_json::from_str(&text).unwrap();
        let raw: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        assert!(!monitors.is_empty());
        for (monitor, raw) in monitors.iter().zip(&raw) {
            let place = MonitorPlace::from_monitor(monitor);
            assert_eq!(place.name, raw["name"].as_str().unwrap());
            assert_eq!(place.x, raw["x"].as_f64().unwrap());
            assert_eq!(place.y, raw["y"].as_f64().unwrap());
            assert_eq!(
                place.active_workspace,
                raw["activeWorkspace"]["id"].as_i64().unwrap_or(-1)
            );
        }
        // Without a backend the three lists are empty (tests set them).
        let hyprland = HyprlandState::headless();
        assert!(hyprland.workspaces.get().is_empty());
        assert!(hyprland.clients.get().is_empty());
        assert!(hyprland.monitor_places.get().is_empty());
    }

    /// A `{address, id?, type, name}` workspace reference's address.
    fn workspace_address(workspace: &serde_json::Value) -> &str {
        workspace["address"].as_str().unwrap()
    }

    #[test]
    fn fullscreen_rule_fields_as_the_video_wallpaper_and_the_screensaver_read_them() {
        // docs/SHELL-P5.md R3 and docs/NEXT-PORT.md R2: the fields of `j/clients` and `j/monitors` beyond the
        // overview's, read here from the replies' JSON directly.
        let text = fixture("clients.json");
        let clients: Vec<hypertk_svc_hyprland::Client> = serde_json::from_str(&text).unwrap();
        let raw: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        let states = client_states(&clients);
        let modes = fullscreen_modes(&clients);
        assert_eq!(states.len(), raw.len());
        assert_eq!(modes.len(), raw.len());
        for raw in &raw {
            let address = raw["address"].as_str().unwrap().trim_start_matches("0x");
            let address = address.trim_start_matches('0');
            let state = &states[address];
            assert_eq!(state.mapped, raw["mapped"].as_bool().unwrap());
            assert_eq!(
                i64::from(state.fullscreen_mode),
                raw["fullscreen"].as_i64().unwrap()
            );
            assert_eq!(state.workspace, workspace_address(&raw["workspace"]));
            assert_eq!(
                i64::from(modes[address]),
                raw["fullscreen"].as_i64().unwrap()
            );
        }
        let text = fixture("monitors.json");
        let monitors: Vec<hypertk_svc_hyprland::Monitor> = serde_json::from_str(&text).unwrap();
        let raw: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        let states = monitor_states(&monitors);
        let names = active_workspace_names(&monitors);
        assert_eq!(states.len(), raw.len());
        for raw in &raw {
            let name = raw["name"].as_str().unwrap();
            let state = &states[name];
            assert_eq!(state.disabled, raw["disabled"].as_bool().unwrap());
            assert_eq!(
                state.active_workspace,
                workspace_address(&raw["activeWorkspace"])
            );
            assert_eq!(
                state.special_workspace,
                workspace_address(&raw["specialWorkspace"])
            );
            assert_eq!(
                names[name],
                raw["activeWorkspace"]["name"].as_str().unwrap()
            );
        }
        // Without a backend the four maps are empty (tests set them).
        let hyprland = HyprlandState::headless();
        assert!(hyprland.fullscreen_modes.get().is_empty());
        assert!(hyprland.active_workspace_names.get().is_empty());
        assert!(hyprland.client_states.get().is_empty());
        assert!(hyprland.monitor_states.get().is_empty());
    }

    #[test]
    fn without_a_compositor_requests_fail_not_connected() {
        let hyprland = HyprlandState::without_backend(Backend::None);
        let result: Rc<RefCell<Option<io::ErrorKind>>> = Rc::default();
        {
            let result = result.clone();
            hyprland.request("j/devices", move |reply| {
                *result.borrow_mut() = reply.err().map(|e| e.kind());
            });
        }
        // No loop on this thread: the failure comes at once.
        assert_eq!(*result.borrow(), Some(io::ErrorKind::NotConnected));
    }
}
