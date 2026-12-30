// Ported from hyper-shell (Apache-2.0):
//   Modules/AppDrawer/AppDrawer.qml
// See LICENSES/Apache-2.0.txt.
//
// All apps follows Android's launcher (Launcher3, AOSP android17-qpr2-release) as the QML file describes it.
//
// All apps, after Android's launcher (Launcher3), led by the dock: a drag away from the dock's edge, on the desktop or
// on the dock, brings it in behind the dock as the dock crosses the screen, following the finger; the all apps button,
// `hyper-shell ipc shell drawer`, the Super key and the navigation gesture bring it in by themselves. Fully open it
// fills everything from the dock, then on the opposite side, to the dock's edge (the frame's second cutout). Its
// progress and the drags live in ShellState; each screen's window draws it (DrawerWindow.qml): a search field has the
// keyboard, a click or a tap on an app starts it, a right click opens its menu; a long press lifts it with its menu, and
// dragged on it goes to the dock, the desktop or another app (a folder), as Launcher3's all apps hands an icon to its
// home screen (DrawerContent.qml, Core/DragController.qml). Folders made in all apps stand among the apps by their
// names.
//
// `hyper-shell ipc appdrawer toggle <output>` opens or closes all apps on the named screen.
// `hyper-shell ipc appdrawer search <text>` opens all apps (where it is open, else on the focused screen) with the text
// typed in.
// `hyper-shell ipc appdrawer state` tells where all apps is open and how far, on every screen.
// With HYPER_SHELL_DEV=1, for trying all apps without a finger or a keyboard (positions in the output's logical
// pixels, velocities in dp per ms towards opening):
//   drag OUTPUT X Y DX DY MS   a finger pressed at (X, Y), moved by (DX, DY) over MS ms and lifted, given to what is
//                              there (the QML's navigation pull along the bottom edge is not ported; the bottom
//                              gesture is HyperWM's): the dock, all apps where
//                              it shows, the desktop as if no window were there, or the band beyond a dock on a side
//                              edge (the dock's pull). One that does not move is a tap.
//   hold OUTPUT PROGRESS       all apps held still at PROGRESS (0 closed to 1 open), as by a finger
//   letgo OUTPUT VELOCITY      the finger that holds it lets go
//   key escape|enter|up|down|left|right|tab|menu    a key in the open all apps
//
// PORT: the `Variants` of windows is an `Instantiator` over `hypertk::per_screen` (none headless); the IPC target
// registers in `new`, after the windows, and its functions are public methods. `ShellState.drawerPointerPlayed(...)` is
// an emission of `ShellState::drawer_pointer_played`. `handleKey({ key, modifiers: Qt.NoModifier, accepted: false })`
// is `DrawerContent::handle_key` of `home::played_key`'s press on the window's surface. `toFixed(3)` is JavaScript's
// (`to_fixed`: the nearer of the two neighbours, the larger one on a tie). The frame's surfaces at the edges that
// `drag` tells apart are `drag_surface`'s, with the profile's bands in a `DragFrame`.
//
// PORT: `key` reads `window.open`, which DrawerWindow.qml no longer has (it gave way to `holdsKeyboard`): in the QML
// it is undefined, so every `appdrawer key` answers "all apps is not open". The Rust hook keeps working on the
// drawer's state instead (opening, open or dragging, what the window's `open` was), as the dev hook was meant to.
//
// Owner: p3-drawer-navigation.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use hyper_shell_logic::core::profile::DrawerGeometry;
use hyper_shell_logic::geometry::Rect;
use hyper_shell_logic::js;
use hyper_shell_logic::navigation::gesture;
use hypertk::wayland_client::Proxy;
use hypertk::{
    Instantiator, IpcHandler, IpcServer, IpcType, IpcValue, Prop, Screen, Signal, Subscription,
    Timer,
};
use serde_json::{Map, Value, json};

use crate::app_drawer::drawer_content::DrawerContent;
use crate::app_drawer::drawer_window::DrawerWindow;
use crate::context::Shell;
use crate::core::now_ms;
use crate::core::screen_profile::ScreenProfile;
use crate::core::shell_state::{DrawerState, PlayedPointer, PointerPhase};
use crate::home::played_key::{keysym_of, played_key};
use crate::ipc::js_json;
use crate::shell::Module;

/// The IPC target (`qs ipc call appdrawer ...`).
pub const IPC_TARGET: &str = "appdrawer";

/// The key names `appdrawer key` takes (AppDrawer.qml `keyNames`), in the QML's order.
pub const KEY_NAMES: [&str; 8] = [
    "escape", "enter", "up", "down", "left", "right", "tab", "menu",
];

/// An IPC function's answer from the module and the call's arguments.
type Answer = Box<dyn Fn(&AppDrawer, &[IpcValue]) -> String>;

/// The player's step (ms).
const PLAYER_MS: u64 = 16;
/// The answer of the dev functions without `HYPER_SHELL_DEV=1`.
const NOT_DEV: &str = "HYPER_SHELL_DEV is not set";

/// A screen's window, or none when it could not be made (the instantiator's object).
#[derive(Clone)]
struct DrawerSlot(Option<Rc<DrawerWindow>>);

impl PartialEq for DrawerSlot {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl hypertk::Dispose for DrawerSlot {
    fn dispose(&self) {
        if let Some(window) = &self.0 {
            window.close();
        }
    }
}

/// The finger the dev hook `appdrawer drag` plays: from (x, y) by (dx, dy) over steps of 16 ms, then lifted
/// (AppDrawer.qml's `player`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayedDrag {
    pub output: String,
    /// "navigation", "dock", "drawer", "desktop" or "edge".
    pub surface: String,
    pub x: f64,
    pub y: f64,
    pub dx: f64,
    pub dy: f64,
    pub steps: i64,
    pub step: i64,
}

/// What the IPC functions read of a screen's window: its name, profile, state and content (a window's, or one given
/// without a window in the tests).
#[derive(Clone)]
struct WindowView {
    screen_name: String,
    profile: Rc<ScreenProfile>,
    drawer_state: DrawerState,
    progress: f64,
    open: bool,
    content: Option<Rc<DrawerContent>>,
    /// The window's `wl_surface` (none inside the compositor).
    surface: Option<Proxy>,
    /// The surface played keys name when there is no `wl_surface`: the window's last keyboard enter
    /// (`DrawerWindow::key_surface`).
    key_surface: Option<Proxy>,
}

/// A content given without a window (the tests): its profile, and the surface its played keys name.
#[derive(Clone)]
struct ExtraWindow {
    profile: Rc<ScreenProfile>,
    content: Option<Rc<DrawerContent>>,
    surface: Option<Proxy>,
}

/// All apps (`AppDrawer.qml`): a `DrawerWindow` on every screen, the IPC target `appdrawer`, and the dev hooks' finger.
/// On a headless context (no `App`) it makes no windows.
pub struct AppDrawer {
    /// `requestedQuery`: a search asked for by IPC, for all apps to show as typed.
    pub requested_query: Prop<String>,
    /// `queryRequested`.
    pub query_requested: Signal<()>,
    /// `dev`: `HYPER_SHELL_DEV=1`.
    pub dev: bool,
    shell: Shell,
    /// `Variants { model: Quickshell.screens; DrawerWindow {} }`.
    windows: RefCell<Option<Instantiator<DrawerSlot, Screen>>>,
    /// `holdStarts`: the progress each output's drawer was at when `hold` took it.
    hold_starts: RefCell<BTreeMap<String, f64>>,
    /// `player`'s state and its 16 ms timer.
    played: RefCell<Option<PlayedDrag>>,
    player: RefCell<Option<Timer>>,
    /// The IPC target, registered while the module lives.
    ipc: RefCell<Option<IpcHandler>>,
    /// Contents without windows (the tests).
    extra: RefCell<Vec<ExtraWindow>>,
    _player_tick: RefCell<Option<Subscription>>,
}

impl AppDrawer {
    /// The module (the shell's module list calls it for "AppDrawer"): its windows over `hypertk::per_screen` (none
    /// headless) and its IPC target on `shell.ipc` when there is one.
    pub fn new(shell: &Shell) -> Result<Rc<AppDrawer>, hypertk::Error> {
        let drawer = Rc::new(AppDrawer {
            requested_query: Prop::new(String::new()),
            query_requested: Signal::new(),
            dev: shell.hooks.dev,
            shell: shell.clone(),
            windows: RefCell::new(None),
            hold_starts: RefCell::new(BTreeMap::new()),
            played: RefCell::new(None),
            player: RefCell::new(None),
            ipc: RefCell::new(None),
            extra: RefCell::new(Vec::new()),
            _player_tick: RefCell::new(None),
        });
        let player = Timer::with_interval(Duration::from_millis(PLAYER_MS));
        player.repeat.set(true);
        {
            let weak = Rc::downgrade(&drawer);
            *drawer._player_tick.borrow_mut() = Some(player.triggered.connect(move |()| {
                if let Some(drawer) = weak.upgrade() {
                    drawer.player_step();
                }
            }));
        }
        *drawer.player.borrow_mut() = Some(player);
        if let Some(app) = &shell.app {
            let (creator, weak) = (shell.clone(), Rc::downgrade(&drawer));
            let windows = hypertk::per_screen(app, move |screen| {
                let Some(drawer) = weak.upgrade() else {
                    return DrawerSlot(None);
                };
                match DrawerWindow::new(&creator, &drawer, screen) {
                    Ok(window) => DrawerSlot(Some(window)),
                    Err(error) => {
                        log::warn!("{}: {error}", screen.name());
                        DrawerSlot(None)
                    }
                }
            });
            *drawer.windows.borrow_mut() = Some(windows);
        }
        if let Some(server) = &shell.ipc {
            let handler = drawer.register_ipc(server);
            *drawer.ipc.borrow_mut() = Some(handler);
        }
        Ok(drawer)
    }

    /// The windows, in the screens' order.
    pub fn windows(&self) -> Vec<Rc<DrawerWindow>> {
        self.windows
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |windows| {
                windows
                    .objects()
                    .into_iter()
                    .filter_map(|slot| slot.0)
                    .collect()
            })
    }

    /// `windowFor(output)`.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): the IPC functions read `view_for`, which also answers for the tests' contents"
    )]
    pub fn window_for(&self, output: &str) -> Option<Rc<DrawerWindow>> {
        self.windows()
            .into_iter()
            .find(|window| window.screen_name == output)
    }

    /// `windows.instances` as the IPC functions read them: the windows, then the contents given without one.
    fn views(&self) -> Vec<WindowView> {
        let state = &self.shell.shell_state;
        let mut views: Vec<WindowView> = self
            .windows()
            .into_iter()
            .map(|window| {
                let drawer_state = window.drawer_state.get_untracked();
                WindowView {
                    screen_name: window.screen_name.clone(),
                    profile: window.profile.clone(),
                    drawer_state,
                    progress: window.progress.get_untracked(),
                    open: drawer_open(drawer_state),
                    content: window.content.borrow().clone(),
                    surface: window.window.surface().and_then(|surface| surface.proxy()),
                    key_surface: window.key_surface(),
                }
            })
            .collect();
        for extra in self.extra.borrow().iter() {
            let name = extra.profile.screen.name.clone();
            let drawer_state = state
                .drawer_states
                .with(|all| all.get(&name).copied().unwrap_or(DrawerState::Closed));
            views.push(WindowView {
                progress: state
                    .drawer_progress
                    .with(|all| all.get(&name).copied().unwrap_or(0.0)),
                open: drawer_open(drawer_state),
                drawer_state,
                screen_name: name,
                profile: extra.profile.clone(),
                content: extra.content.clone(),
                surface: extra.surface.clone(),
                key_surface: extra.surface.clone(),
            });
        }
        views
    }

    /// `windowFor(output)` as the IPC functions read it.
    fn view_for(&self, output: &str) -> Option<WindowView> {
        self.views()
            .into_iter()
            .find(|view| view.screen_name == output)
    }

    /// A content (and its profile) without a window, answered for as a window's (the tests).
    #[cfg(test)]
    fn add_content(
        &self,
        profile: Rc<ScreenProfile>,
        content: Option<Rc<DrawerContent>>,
        surface: Option<Proxy>,
    ) {
        self.extra.borrow_mut().push(ExtraWindow {
            profile,
            content,
            surface,
        });
    }

    /// Registers the target `appdrawer` with its seven functions (docs/SHELL-P3.md, "IPC"), answering through the
    /// methods below.
    pub fn register_ipc(self: &Rc<Self>, server: &IpcServer) -> IpcHandler {
        let handler = IpcHandler::new(server, IPC_TARGET);
        let string = |args: &[IpcValue], index: usize| match args.get(index) {
            Some(IpcValue::String(text)) => text.clone(),
            _ => String::new(),
        };
        let real = |args: &[IpcValue], index: usize| match args.get(index) {
            Some(IpcValue::Real(value)) => *value,
            Some(IpcValue::Int(value)) => *value as f64,
            _ => 0.0,
        };
        let int = |args: &[IpcValue], index: usize| match args.get(index) {
            Some(IpcValue::Int(value)) => *value,
            Some(IpcValue::Real(value)) => *value as i64,
            _ => 0,
        };
        let weak = Rc::downgrade(self);
        handler.function(
            "toggle",
            &[("output", IpcType::String)],
            IpcType::Void,
            move |args| {
                if let Some(drawer) = weak.upgrade() {
                    drawer.toggle(&string(args, 0));
                }
                IpcValue::Void
            },
        );
        let weak = Rc::downgrade(self);
        handler.function(
            "search",
            &[("text", IpcType::String)],
            IpcType::Void,
            move |args| {
                if let Some(drawer) = weak.upgrade() {
                    drawer.search(&string(args, 0));
                }
                IpcValue::Void
            },
        );
        let answer = |handler: &IpcHandler,
                      name: &str,
                      params: &[(&str, IpcType)],
                      drawer: &Rc<AppDrawer>,
                      f: Answer| {
            let weak = Rc::downgrade(drawer);
            handler.function(name, params, IpcType::String, move |args| {
                IpcValue::String(
                    weak.upgrade()
                        .map(|drawer| f(&drawer, args))
                        .unwrap_or_default(),
                )
            });
        };
        answer(
            &handler,
            "state",
            &[],
            self,
            Box::new(|drawer, _| drawer.state_json()),
        );
        answer(
            &handler,
            "drag",
            &[
                ("output", IpcType::String),
                ("x", IpcType::Real),
                ("y", IpcType::Real),
                ("dx", IpcType::Real),
                ("dy", IpcType::Real),
                ("ms", IpcType::Int),
            ],
            self,
            Box::new(move |drawer, args| {
                drawer.drag(
                    &string(args, 0),
                    real(args, 1),
                    real(args, 2),
                    real(args, 3),
                    real(args, 4),
                    int(args, 5),
                )
            }),
        );
        answer(
            &handler,
            "hold",
            &[("output", IpcType::String), ("progress", IpcType::Real)],
            self,
            Box::new(move |drawer, args| drawer.hold(&string(args, 0), real(args, 1))),
        );
        answer(
            &handler,
            "letgo",
            &[("output", IpcType::String), ("velocity", IpcType::Real)],
            self,
            Box::new(move |drawer, args| drawer.letgo(&string(args, 0), real(args, 1))),
        );
        answer(
            &handler,
            "key",
            &[("name", IpcType::String)],
            self,
            Box::new(move |drawer, args| drawer.key(&string(args, 0))),
        );
        handler
    }

    /// `toggle(output)`: `ShellState.toggleAppDrawer(output)`.
    pub fn toggle(&self, output: &str) {
        self.shell.shell_state.toggle_app_drawer(output);
    }

    /// `search(text)`: opens all apps where it is open (and not closing), else on the focused screen, with the text.
    pub fn search(&self, text: &str) {
        let state = &self.shell.shell_state;
        let open = state.app_drawer_screen.get_untracked();
        self.requested_query.set(text.to_owned());
        let screen = if !open.is_empty() && state.drawer_state(&open) != DrawerState::Closing {
            open
        } else {
            state.focused_screen()
        };
        state.open_app_drawer(&screen);
        self.query_requested.emit(());
    }

    /// `state()`: `JSON.stringify({open, screens: {NAME: {state, progress}}})`, progress rounded to 1/1000; a screen
    /// whose content exists (all apps was asked for there) also has `grid`: the grid's x, width and columns, its box
    /// (`areaX`, `areaWidth`), the available width it stands in (`availableX`, `availableWidth`), the slot's width and
    /// the screen's height, in logical pixels of the content (not in the QML).
    pub fn state_json(&self) -> String {
        let mut screens = Map::new();
        for view in self.views() {
            let mut entry = json!({
                "state": view.drawer_state.name(),
                "progress": js::round(view.progress * 1000.0) / 1000.0,
            });
            if let Some(content) = &view.content {
                let m = content.metrics.get_untracked();
                entry["grid"] = json!({
                    "x": m.grid_x,
                    "width": m.grid_width,
                    "columns": m.columns,
                    "areaX": m.grid_area_x,
                    "areaWidth": m.grid_area_width,
                    "availableX": m.content.x,
                    "availableWidth": m.content.width,
                    "slotWidth": m.slot_width,
                    "screenHeight": view.profile.screen.height.get_untracked(),
                });
            }
            screens.insert(view.screen_name.clone(), entry);
        }
        js_json(&json!({
            "open": self.shell.shell_state.app_drawer_screen.get_untracked(),
            "screens": Value::Object(screens),
        }))
    }

    /// `ShellState.drawerPointerPlayed(output, surface, phase, x, y)`.
    fn play(&self, output: &str, surface: &str, phase: PointerPhase, x: f64, y: f64) {
        self.shell
            .shell_state
            .drawer_pointer_played
            .emit(PlayedPointer {
                screen: output.to_owned(),
                surface: surface.to_owned(),
                phase,
                x,
                y,
            });
    }

    fn player_running(&self) -> bool {
        self.player
            .borrow()
            .as_ref()
            .is_some_and(|player| player.running.get_untracked())
    }

    /// `player.onTriggered`: a step of 16 ms; the last one lifts the finger.
    fn player_step(&self) {
        let Some(mut played) = self.played.borrow().clone() else {
            return;
        };
        played.step += 1;
        let f = 1.0_f64.min(played.step as f64 / played.steps as f64);
        *self.played.borrow_mut() = Some(played.clone());
        self.play(
            &played.output,
            &played.surface,
            PointerPhase::Move,
            played.x + played.dx * f,
            played.y + played.dy * f,
        );
        if f >= 1.0 {
            if let Some(player) = self.player.borrow().as_ref() {
                player.stop();
            }
            self.play(
                &played.output,
                &played.surface,
                PointerPhase::Release,
                played.x + played.dx,
                played.y + played.dy,
            );
        }
    }

    /// `drag(output, x, y, dx, dy, ms)` (dev): the surface the finger went down on, or the QML's refusals.
    pub fn drag(&self, output: &str, x: f64, y: f64, dx: f64, dy: f64, ms: i64) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let Some(view) = self.view_for(output) else {
            return format!("no screen {output}");
        };
        let profile = &view.profile;
        let geometry = profile.drawer_geometry(view.progress);
        let surface = drag_surface(&geometry, &DragFrame::of(profile), x, y);
        if surface.is_empty() {
            return "that is the frame's band".to_owned();
        }
        if self.player_running() {
            if let Some(player) = self.player.borrow().as_ref() {
                player.stop();
            }
            let previous = self.played.borrow().clone();
            if let Some(previous) = previous {
                self.play(
                    &previous.output,
                    &previous.surface,
                    PointerPhase::Release,
                    previous.x + previous.dx,
                    previous.y + previous.dy,
                );
            }
        }
        *self.played.borrow_mut() = Some(PlayedDrag {
            output: output.to_owned(),
            surface: surface.to_owned(),
            x,
            y,
            dx,
            dy,
            steps: player_steps(ms),
            step: 0,
        });
        self.play(output, surface, PointerPhase::Press, x, y);
        if dx == 0.0 && dy == 0.0 {
            self.play(output, surface, PointerPhase::Release, x, y);
        } else if let Some(player) = self.player.borrow().as_ref() {
            player.restart();
        }
        surface.to_owned()
    }

    /// `hold(output, progress)` (dev): `"STATE PROGRESS"` (`toFixed(3)`), or the QML's refusals.
    pub fn hold(&self, output: &str, progress: f64) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let Some(view) = self.view_for(output) else {
            return format!("no screen {output}");
        };
        let state = &self.shell.shell_state;
        if state.drawer_state(output) != DrawerState::Dragging {
            let from = view.progress;
            if !state.begin_drawer_drag(output) {
                return "locked".to_owned();
            }
            self.hold_starts
                .borrow_mut()
                .insert(output.to_owned(), from);
        }
        let start = self
            .hold_starts
            .borrow()
            .get(output)
            .copied()
            .unwrap_or(0.0);
        state.drag_drawer(
            output,
            (progress - start) * view.profile.drawer_travel.get_untracked(),
        );
        let now = state
            .drawer_progress
            .with(|all| all.get(output).copied().unwrap_or(0.0));
        format!("{} {}", state.drawer_state(output).name(), to_fixed(now, 3))
    }

    /// `letgo(output, velocity)` (dev): the drawer's state after `endDrawerDrag`, or the QML's refusals.
    pub fn letgo(&self, output: &str, velocity: f64) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let Some(view) = self.view_for(output) else {
            return format!("no screen {output}");
        };
        let state = &self.shell.shell_state;
        if state.drawer_state(output) != DrawerState::Dragging {
            return "not held".to_owned();
        }
        state.end_drawer_drag(output, velocity * view.profile.px_per_dp.get_untracked());
        state.drawer_state(output).name().to_owned()
    }

    /// `key(name)` (dev): "ok", or the QML's refusals; the key goes to the open window's `DrawerContent::handle_key`, or
    /// on a window without a `wl_surface` (the embedded shell) to `DrawerContent::handle_played_keysym`, and while a
    /// folder or a menu is open to `handle_key` with the surface of the window's last keyboard enter.
    pub fn key(&self, name: &str) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let screen = self.shell.shell_state.app_drawer_screen.get_untracked();
        let view = self.view_for(&screen);
        let Some((content, surface, key_surface)) =
            view.filter(|view| view.open).and_then(|view| {
                view.content
                    .map(|content| (content, view.surface, view.key_surface))
            })
        else {
            return "all apps is not open".to_owned();
        };
        let keysym = KEY_NAMES.contains(&name).then(|| keysym_of(name)).flatten();
        let Some(keysym) = keysym else {
            return format!("unknown key {name}");
        };
        if let Some(surface) = surface {
            let event = played_key(surface, keysym, Duration::from_millis(now_ms() as u64));
            hypertk::batch(|| {
                content.handle_key(&event);
            });
        } else {
            // The embedded shell's windows have no `wl_surface` (they are HyperWM's elements), so no `KeyEvent` can
            // name one: the key goes to the content's own handling, as the QML's hook gave it to the content whatever
            // had the focus. An open folder or menu takes the event itself, which this path cannot give.
            log::info!(
                "app drawer: the played key {name} goes to all apps without a window surface"
            );
            if hypertk::batch(|| content.handle_played_keysym(keysym)).is_none() {
                // An open folder or menu takes the key event itself: it names the surface of the window's last
                // keyboard enter, as the home overlay's played keys do.
                let Some(surface) = key_surface else {
                    return format!(
                        "{name} needs the window's surface or its keyboard focus while a folder or a menu is open"
                    );
                };
                let event = played_key(surface, keysym, Duration::from_millis(now_ms() as u64));
                hypertk::batch(|| {
                    content.handle_key(&event);
                });
            }
        }
        "ok".to_owned()
    }
}

impl Module for AppDrawer {
    fn close(&self) {
        let windows = self.windows.borrow_mut().take();
        drop(windows);
        self.ipc.borrow_mut().take();
    }
}

/// What DrawerWindow.qml's `open` was: all apps opening, open or dragging (the dev hook `key` reads it).
fn drawer_open(state: DrawerState) -> bool {
    matches!(
        state,
        DrawerState::Opening | DrawerState::Open | DrawerState::Dragging
    )
}

/// The player's steps: `max(1, round(ms / 16))`.
fn player_steps(ms: i64) -> i64 {
    1_i64.max(js::round(ms as f64 / PLAYER_MS as f64) as i64)
}

/// JavaScript's `Number.prototype.toFixed(digits)`: the decimal with `digits` fraction digits nearest to the value's
/// exact binary value, the larger one when both are as near.
fn to_fixed(value: f64, digits: usize) -> String {
    if !value.is_finite() {
        return js::number_to_string(value);
    }
    if value < 0.0 {
        return format!("-{}", to_fixed(-value, digits));
    }
    // The exact decimal expansion (f64 values have at most 1074 fraction digits), rounded half up by hand.
    let exact = format!("{value:.1074}");
    let (whole, fraction) = exact.split_once('.').unwrap_or((&exact, ""));
    let mut digits_kept: Vec<u8> = whole
        .bytes()
        .chain(fraction.bytes().take(digits))
        .map(|b| b - b'0')
        .collect();
    let rest = &fraction[digits.min(fraction.len())..];
    let round_up = rest.as_bytes().first().is_some_and(|&b| b >= b'5');
    if round_up {
        let mut index = digits_kept.len();
        loop {
            if index == 0 {
                digits_kept.insert(0, 1);
                break;
            }
            index -= 1;
            if digits_kept[index] == 9 {
                digits_kept[index] = 0;
            } else {
                digits_kept[index] += 1;
                break;
            }
        }
    }
    let text: String = digits_kept.iter().map(|d| char::from(b'0' + d)).collect();
    let split = text.len() - digits;
    if digits == 0 {
        text
    } else {
        format!("{}.{}", &text[..split], &text[split..])
    }
}

/// The frame's surfaces at the edges, as FrameWindow lays them over the dock (what `drag_surface` reads of the screen's
/// profile): the screen's size, the frame's bands, whether the dock stands on a side edge, and the bottom gesture
/// area's height (`dp(gesture::GESTURE_HEIGHT_DP)`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DragFrame {
    pub width: f64,
    pub height: f64,
    pub top_band: f64,
    pub bottom_band: f64,
    pub left_band: f64,
    pub right_band: f64,
    pub dock_vertical: bool,
    pub gesture_height: f64,
}

impl DragFrame {
    /// The frame of a screen's profile (untracked).
    pub fn of(profile: &ScreenProfile) -> DragFrame {
        DragFrame {
            width: profile.screen.width.get_untracked(),
            height: profile.screen.height.get_untracked(),
            top_band: profile.top_band.get_untracked(),
            bottom_band: profile.bottom_band.get_untracked(),
            left_band: profile.left_band.get_untracked(),
            right_band: profile.right_band.get_untracked(),
            dock_vertical: profile.dock_vertical.get_untracked(),
            gesture_height: profile.dp(gesture::GESTURE_HEIGHT_DP),
        }
    }
}

/// Which surface `appdrawer drag` presses at (x, y), by the drawer geometry at the window's progress and the frame's
/// surfaces at the edges (the QML's `inside` tests, half-open rectangles): "navigation" on the frame's pull to the
/// navigation (the lowest `max(bottom band, gesture height)`, where it lies over the bottom band or the dock), "dock",
/// "drawer", "desktop", "edge" on the band beyond a dock on a side edge (the right one while the dock's centre is right
/// of the middle, else the left one, between the top and the bottom bands), and "" on the rest of the frame's band.
pub fn drag_surface(geometry: &DrawerGeometry, frame: &DragFrame, x: f64, y: f64) -> &'static str {
    let inside = |rect: &Rect| {
        x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height
    };
    let height = frame.height;
    let width = frame.width;
    // The frame's surfaces at the edges, as FrameWindow lays them over the dock.
    let pull_zone = frame.bottom_band.max(frame.gesture_height);
    let on_frame_bottom =
        y >= height - pull_zone && (y >= height - frame.bottom_band || inside(&geometry.dock));
    let dock_on_right = geometry.dock.x + geometry.dock.width / 2.0 > width / 2.0;
    let on_side_band = frame.dock_vertical
        && y >= frame.top_band
        && y < height - frame.bottom_band
        && (if dock_on_right {
            x >= width - frame.right_band
        } else {
            x < frame.left_band
        });
    if on_frame_bottom {
        "navigation"
    } else if inside(&geometry.dock) {
        "dock"
    } else if inside(&geometry.drawer) {
        "drawer"
    } else if inside(&geometry.windows) {
        "desktop"
    } else if on_side_band {
        "edge"
    } else {
        ""
    }
}

#[cfg(test)]
mod tests;
