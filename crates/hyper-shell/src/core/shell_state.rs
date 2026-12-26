// Ported from hyper-shell (Apache-2.0):
//   Core/ShellState.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the per-output JS objects are typed maps (`homeScreens` a set); the drawer's records are private state; the
// frames of the drawer's motions come from a `hypertk::FrameAnimation` on the app clock; the JS objects of
// `itemMenuRequested` and `drawerPointerPlayed` are structs; the IPC target `shell` is registered with HyperTK's IPC
// (`register_ipc`).
//
// PORT: the raise records (`raiseRecords`, a JS object in creation order) are a private list stepped by their own
// `FrameAnimation` on ShellState's clock, as the drawer's are; the pending overlays are a `PendingOverlay`.
//
// PORT: coveredByFullscreen asks raise.js's covered with the windows of `HyprlandState::clients` and their modes from
// `HyprlandState::fullscreen_modes`; the QML's `activeWorkspace.hasFullscreen` test before it is only a shortcut (both
// models come from the same re-fetch, so `covered` alone gives the same answer). The QML's
// `Hyprland.refreshToplevels()` on fullscreen, openwindow, closewindow, movewindowv2, workspacev2, focusedmonv2 and
// changefloatingmode has no counterpart: hypertk-svc-hyprland re-fetches the clients and workspaces on the window
// events, and the workspaces and monitors on the workspace and focus events, by itself.
//
// PORT: endRevealIfIdle also counts the shade as out while it is open on the screen (`shadeScreen`). In the QML,
// ShadeScreen's `shown` follows `shadeScreen` synchronously, so raiseSettled's `openShade` has put the shade's hold in
// place (`onShownChanged: holdOverlay`) before its `endRevealIfIdle` runs. HyperTK runs on-change handlers in the
// settle step of the batch (every frame, input event, IPC call and timer is one), after raiseSettled: without this the
// reveal would end under the shade it was for and the shell would go back while the shade opens. The shade's hold
// still keeps the reveal up while the shade goes back after it closed.
//
// Owner: next-core (docs/NEXT-PORT.md).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use hyper_shell_logic::app_drawer::all_apps_layout::Mode;
use hyper_shell_logic::core::drawer::{self, ReleaseMotion};
use hyper_shell_logic::core::profile::Edge;
use hyper_shell_logic::core::raise::{self, CoverWindow, MonitorWorkspace};
use hyper_shell_logic::geometry::Rect;
use hypertk::{
    FrameAnimation, IpcHandler, IpcServer, IpcType, IpcValue, Memo, Prop, Signal, Subscription,
};
use hypertk_svc_hyprland::Event;

use crate::core::version::VERSION;

use crate::core::settings::Settings;
use crate::services::hyprland::HyprlandState;
use crate::services::toplevels::WindowSnapshot;
use crate::widgets::folder_icon::PreviewItem;
use crate::widgets::item_menu::MenuAction;

/// A dock entry (`dockModel.js` build) with its windows.
pub type DockEntry = hyper_shell_logic::dock::dock_model::Entry<WindowSnapshot>;

/// What all apps is doing on a screen (`drawerStates`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawerState {
    #[default]
    Closed,
    Opening,
    Open,
    Closing,
    /// A finger or a pointer holds it.
    Dragging,
}

impl DrawerState {
    /// "closed", "opening", "open", "closing" or "dragging" (the names `drawer::directions` takes).
    pub fn name(self) -> &'static str {
        match self {
            DrawerState::Closed => "closed",
            DrawerState::Opening => "opening",
            DrawerState::Open => "open",
            DrawerState::Closing => "closing",
            DrawerState::Dragging => "dragging",
        }
    }
}

/// `drawerMetrics[output]`: the way all apps comes in on a screen, published by the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawerMetrics {
    /// The dock's edge.
    pub edge: Edge,
    /// How far the dock goes from closed to open, logical px.
    pub travel: f64,
    pub px_per_dp: f64,
    /// Device pixels per logical one.
    pub scale: f64,
    pub large_screen: bool,
    pub touch_first: bool,
}

impl Default for DrawerMetrics {
    /// `drawerMetricsOf`'s default: right, travel 1, 1 px/dp, scale 1, not large, not touch first.
    fn default() -> Self {
        DrawerMetrics {
            edge: Edge::Right,
            travel: 1.0,
            px_per_dp: 1.0,
            scale: 1.0,
            large_screen: false,
            touch_first: false,
        }
    }
}

/// A phase of a played finger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "part of Core/ShellState.qml's interface, used by later phases' modules (docs/SHELL.md section 14)"
)]
pub enum PointerPhase {
    Press,
    Move,
    Release,
    Cancel,
}

/// `drawerPointerPlayed(screen, surface, phase, x, y)`: with HYPER_SHELL_DEV=1, a finger played on a screen by
/// `appdrawer drag` (P3), which the surface it names takes as its own input.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayedPointer {
    pub screen: String,
    /// "dock", "drawer", "desktop", "navigation" (the frame's pull to the navigation along the bottom edge) or "edge"
    /// (the band beyond a dock on a side edge).
    pub surface: String,
    pub phase: PointerPhase,
    /// The screen's logical px.
    pub x: f64,
    pub y: f64,
}

/// `pendingOverlays[output]`: what opens once the shell is up over a fullscreen window (`{ kind: "drawer" }` or
/// `{ kind: "shade", panel }`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingOverlay {
    Drawer,
    Shade { panel: String },
}

/// The `item` of an item menu request: `{ id, kind, app, name, items }`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MenuItem {
    pub id: String,
    /// "app", "folder" (or "test" for `frame menu`).
    pub kind: String,
    pub app: String,
    pub name: String,
    /// A folder's resolved apps.
    pub items: Vec<PreviewItem>,
}

/// The `source` of an item menu request: `{ container, host, output, rect, fromKeyboard, ... }` with what the host
/// needs besides.
#[derive(Clone, Default)]
#[allow(
    dead_code,
    reason = "part of Core/ShellState.qml's interface, used by later phases' modules (docs/SHELL.md section 14)"
)]
pub struct MenuSource {
    pub container: String,
    /// "dock" (the home overlay), "shade" or "headsUp".
    pub host: String,
    pub output: String,
    /// The entry's index in its container, -1 for none.
    pub index: i32,
    /// The item in the host window's coordinates.
    pub rect: Rect,
    pub from_keyboard: bool,
    /// The item was lifted with the menu (Launcher3's pre-drag popup).
    pub pre_drag: bool,
    /// The dock's entry (`entry` of a dock item's request).
    pub dock_entry: Option<DockEntry>,
    /// A menu's title (the shade's and heads-up's, `frame menu`'s "Test").
    pub title: String,
    /// The actions of a menu in the shade or a heads-up.
    pub actions: Vec<MenuAction>,
    /// The shade's `closed`: called once the menu has closed or another has taken its place.
    pub closed: Option<Rc<dyn Fn()>>,
}

/// `itemMenuRequested(screen, item, source)`.
#[derive(Clone)]
#[allow(
    dead_code,
    reason = "part of Core/ShellState.qml's interface, used by later phases' modules (docs/SHELL.md section 14)"
)]
pub struct ItemMenuRequest {
    pub screen: String,
    pub item: MenuItem,
    pub source: MenuSource,
}

/// What is open where: the overlays are each open on one screen at most ("" when closed), and all apps' progress and
/// state per screen, moved by drags and by Launcher3's motions (`core::drawer`).
pub struct ShellState {
    /// `appDrawerScreen`.
    pub app_drawer_screen: Prop<String>,
    /// `recentsScreen`.
    pub recents_screen: Prop<String>,
    /// `shadeScreen`.
    pub shade_screen: Prop<String>,
    /// `shadePanel`: "quickSettings" while the quick settings are expanded in full, else "notifications".
    pub shade_panel: Prop<String>,
    /// `powerMenuScreen`.
    pub power_menu_screen: Prop<String>,
    /// `locked`: set by the lock screen module (P4) while the session is locked; locking closes everything.
    pub locked: Prop<bool>,
    /// `homeScreens`: per output, the shell over the windows, in the overlay layer (the wallpaper and the frame:
    /// `raised`): the desktop and the frame with the panel and the dock come in together, growing from the screen's
    /// middle as they become opaque (`raise`), and go back the same way. Home is the shell raised by the dock's home
    /// button or a quick swipe up from the bottom edge, as Android's home screen comes over the apps: no window is
    /// minimized, they stay where they are, covered, until a window takes the focus, a window opens or the screen shows
    /// another workspace. All apps and the shade do not raise it: the frame draws their surfaces over the windows. Only
    /// a window in Hyprland's fullscreen mode covers the frame, and over one the shell comes up first and all apps or
    /// the shade open once it is up, and it goes back once they have closed (`reveal_screens`, `pending_overlays`).
    pub home_screens: Prop<BTreeSet<String>>,
    /// `revealScreens`: the outputs where the shell is up over a fullscreen window for all apps or the shade.
    pub reveal_screens: Prop<BTreeSet<String>>,
    /// `pendingOverlays`: output → what opens once the shell is up over a fullscreen window there.
    pub pending_overlays: Prop<BTreeMap<String, PendingOverlay>>,
    /// `overlayHolds`: output → the keys of overlays besides all apps showing there, which keep a reveal up (the shade
    /// from its first frame out to its last frame back).
    pub overlay_holds: Prop<BTreeMap<String, Vec<String>>>,
    /// `desktopRaised`: output → the shell is in the overlay layer now: from the start of its way up to the end of its
    /// way down (set by the raise motion; the shell's windows take their layer from it).
    pub desktop_raised: Prop<BTreeMap<String, bool>>,
    /// `raiseProgress`: output → how far the shell has come over the windows, 0 to 1; its windows take their scale and
    /// opacity from it (`raise::scale_at`, `raise::opacity_at`).
    pub raise_progress: Prop<BTreeMap<String, f64>>,
    /// `keyboardHolds`: output → the keys of overlays holding the keyboard besides all apps, the shade, the overview
    /// and the power menu.
    pub keyboard_holds: Prop<BTreeMap<String, Vec<String>>>,
    /// `dockRects`: output → the dock's strip, published by the frame.
    pub dock_rects: Prop<BTreeMap<String, Rect>>,
    /// `drawerProgress`: output → 0 closed to 1 open.
    pub drawer_progress: Prop<BTreeMap<String, f64>>,
    /// `drawerStates`.
    pub drawer_states: Prop<BTreeMap<String, DrawerState>>,
    /// `drawerKeyboard`: output → all apps holds the keyboard there, for its search (`drawer::holds_keyboard`): from its
    /// coming in or being open until it goes, but not while a finger pulls it in from closed, so that no window's
    /// keyboard changes under that finger.
    pub drawer_keyboard: Prop<BTreeMap<String, bool>>,
    /// `drawerMetrics`.
    pub drawer_metrics: Prop<BTreeMap<String, DrawerMetrics>>,
    /// `lockRequested`.
    pub lock_requested: Signal<()>,
    /// `drawerPointerPlayed`.
    pub drawer_pointer_played: Signal<PlayedPointer>,
    /// `itemMenuRequested`.
    pub item_menu_requested: Signal<ItemMenuRequest>,
    /// `navigationSwipe(data)`: a pull from the bottom edge started on the shell's own surfaces there
    /// (`navigation::navigation_pull`), in the form of the compositor's bottomswipe events ("begin,MONITOR,TIME,X,Y",
    /// "move,TIME,DX,DY", "end,TIME,DX,DY", "cancel"), for the navigation to take as one of the compositor's.
    pub navigation_swipe: Signal<String>,
    /// `drawerRecords`: per output, in the order they were made (a JS object's), the motion behind `drawerProgress`
    /// and `drawerStates`, which nothing watches.
    drawer_records: RefCell<Vec<(String, DrawerRecord)>>,
    /// `drawerFrames`: steps the motions on every frame while any of them moves.
    drawer_frames: FrameAnimation,
    /// `raiseRecords`: per output, in the order they were made (a JS object's), the motion behind `raiseProgress`,
    /// which nothing watches.
    raise_records: RefCell<Vec<(String, RaiseRecord)>>,
    /// `raiseFrames`: steps the shell's ways up and down on every frame while any of them goes on.
    raise_frames: FrameAnimation,
    hyprland: Rc<HyprlandState>,
    screen_names: Memo<Vec<String>>,
    /// `Date.now()` (tests set their own clock).
    now: RefCell<Rc<dyn Fn() -> f64>>,
    _subscriptions: RefCell<Vec<Subscription>>,
}

/// A record of `drawerRecords`: `{ progress, state, from, dragStart, motion }`.
#[derive(Clone, Debug)]
struct DrawerRecord {
    progress: f64,
    state: DrawerState,
    /// The state the transition in progress left: 0 or 1.
    from: u8,
    drag_start: f64,
    motion: Option<DrawerMotion>,
}

impl Default for DrawerRecord {
    fn default() -> Self {
        DrawerRecord {
            progress: 0.0,
            state: DrawerState::Closed,
            from: 0,
            drag_start: 0.0,
            motion: None,
        }
    }
}

/// A record of `raiseRecords`: `{ progress, target, motion }`.
#[derive(Clone, Copy, Debug, Default)]
struct RaiseRecord {
    progress: f64,
    /// 0 or 1.
    target: f64,
    motion: Option<DrawerMotion>,
}

/// `{ start, from, to, duration, curve }`.
#[derive(Clone, Copy, Debug)]
struct DrawerMotion {
    start: f64,
    from: f64,
    to: f64,
    duration: f64,
    curve: &'static str,
}

#[allow(
    dead_code,
    reason = "part of Core/ShellState.qml's interface, used by later phases' modules (docs/SHELL.md section 14)"
)]
impl ShellState {
    /// Nothing open. Follows Hyprland's raw events (home ends on `activewindowv2` with a window and on `workspacev2`
    /// on the focused screen, and on `openwindow` on the screens showing the window's workspace) and `locked` (locking
    /// closes everything).
    pub fn new(
        settings: &Rc<Settings>,
        hyprland: &Rc<HyprlandState>,
        screen_names: Memo<Vec<String>>,
    ) -> Rc<ShellState> {
        let _ = settings;
        let state = Rc::new(ShellState {
            app_drawer_screen: Prop::new(String::new()),
            recents_screen: Prop::new(String::new()),
            shade_screen: Prop::new(String::new()),
            shade_panel: Prop::new("notifications".to_owned()),
            power_menu_screen: Prop::new(String::new()),
            locked: Prop::new(false),
            home_screens: Prop::new(BTreeSet::new()),
            reveal_screens: Prop::new(BTreeSet::new()),
            pending_overlays: Prop::new(BTreeMap::new()),
            overlay_holds: Prop::new(BTreeMap::new()),
            desktop_raised: Prop::new(BTreeMap::new()),
            raise_progress: Prop::new(BTreeMap::new()),
            keyboard_holds: Prop::new(BTreeMap::new()),
            dock_rects: Prop::new(BTreeMap::new()),
            drawer_progress: Prop::new(BTreeMap::new()),
            drawer_states: Prop::new(BTreeMap::new()),
            drawer_keyboard: Prop::new(BTreeMap::new()),
            drawer_metrics: Prop::new(BTreeMap::new()),
            lock_requested: Signal::new(),
            drawer_pointer_played: Signal::new(),
            item_menu_requested: Signal::new(),
            navigation_swipe: Signal::new(),
            drawer_records: RefCell::new(Vec::new()),
            drawer_frames: FrameAnimation::new(),
            raise_records: RefCell::new(Vec::new()),
            raise_frames: FrameAnimation::new(),
            hyprland: hyprland.clone(),
            screen_names,
            now: RefCell::new(Rc::new(crate::core::now_ms)),
            _subscriptions: RefCell::new(Vec::new()),
        });
        let mut subscriptions = Vec::new();
        // onLockedChanged: locking closes everything.
        let weak = Rc::downgrade(&state);
        subscriptions.push(state.locked.on_change(move |&locked| {
            if locked && let Some(state) = weak.upgrade() {
                state.close_all();
            }
        }));
        // drawerFrames.onTriggered: stepDrawers().
        let weak = Rc::downgrade(&state);
        subscriptions.push(state.drawer_frames.triggered.connect(move |_| {
            if let Some(state) = weak.upgrade() {
                state.step_drawers();
            }
        }));
        // raiseFrames.onTriggered: stepRaises().
        let weak = Rc::downgrade(&state);
        subscriptions.push(state.raise_frames.triggered.connect(move |_| {
            if let Some(state) = weak.upgrade() {
                state.step_raises();
            }
        }));
        // Home ends on a screen when a window takes the focus there (Hyprland focuses the monitor with it), when a
        // window opens there, whoever opened it, or when the screen shows another workspace: the windows come back.
        let weak = Rc::downgrade(&state);
        subscriptions.push(hyprland.raw_event.connect(move |event| {
            let Some(state) = weak.upgrade() else {
                return;
            };
            // focusedScreen() inside the rawEvent handler: the focused monitor as of this event.
            let focused = || {
                state
                    .hyprland
                    .event_focused_monitor()
                    .unwrap_or_else(|| state.focused_screen())
            };
            match event {
                Event::ActiveWindowV2 { address: Some(_) } | Event::WorkspaceV2 { .. } => {
                    state.leave_home(&focused());
                }
                Event::OpenWindow { workspace, .. } => {
                    for screen in state.screens_showing(workspace, &focused()) {
                        state.leave_home(&screen);
                    }
                }
                _ => {}
            }
        }));
        *state._subscriptions.borrow_mut() = subscriptions;
        state
    }

    /// `Date.now()`.
    fn now(&self) -> f64 {
        let now = self.now.borrow().clone();
        now()
    }

    /// Replaces the clock of the drawers' motions (tests).
    #[cfg(test)]
    fn set_clock(&self, now: impl Fn() -> f64 + 'static) {
        *self.now.borrow_mut() = Rc::new(now);
    }

    /// `setDockRect(screen, rect)`.
    pub fn set_dock_rect(&self, screen: &str, rect: Rect) {
        if self
            .dock_rects
            .with(|rects| rects.get(screen) == Some(&rect))
        {
            return;
        }
        self.dock_rects.update(|rects| {
            rects.insert(screen.to_owned(), rect);
        });
    }

    /// `requestItemMenu(screen, item, source)`.
    pub fn request_item_menu(&self, screen: &str, item: MenuItem, source: MenuSource) {
        self.item_menu_requested.emit(ItemMenuRequest {
            screen: screen.to_owned(),
            item,
            source,
        });
    }

    /// `setDrawerMetrics(screen, metrics)`.
    pub fn set_drawer_metrics(&self, screen: &str, metrics: DrawerMetrics) {
        if self
            .drawer_metrics
            .with(|all| all.get(screen) == Some(&metrics))
        {
            return;
        }
        self.drawer_metrics.update(|all| {
            all.insert(screen.to_owned(), metrics);
        });
    }

    /// `focusedScreen()`: Hyprland's focused monitor, else the first screen, else "".
    pub fn focused_screen(&self) -> String {
        if let Some(name) = self.hyprland.focused_monitor.get() {
            return name;
        }
        self.screen_names
            .with(|names| names.first().cloned())
            .unwrap_or_default()
    }

    /// The screens of `drawerRecords`, in their order.
    fn record_screens(&self) -> Vec<String> {
        self.drawer_records
            .borrow()
            .iter()
            .map(|(screen, _)| screen.clone())
            .collect()
    }

    /// `drawerRecord(screen)`: a copy of the record, made (closed) when missing.
    fn drawer_record(&self, screen: &str) -> DrawerRecord {
        let mut records = self.drawer_records.borrow_mut();
        if let Some((_, record)) = records.iter().find(|(name, _)| name == screen) {
            return record.clone();
        }
        records.push((screen.to_owned(), DrawerRecord::default()));
        DrawerRecord::default()
    }

    /// `drawerRecords[screen]` when it exists.
    fn existing_record(&self, screen: &str) -> Option<DrawerRecord> {
        self.drawer_records
            .borrow()
            .iter()
            .find(|(name, _)| name == screen)
            .map(|(_, record)| record.clone())
    }

    /// Changes a record in place (made when missing).
    fn with_record<R>(&self, screen: &str, f: impl FnOnce(&mut DrawerRecord) -> R) -> R {
        let mut records = self.drawer_records.borrow_mut();
        let index = match records.iter().position(|(name, _)| name == screen) {
            Some(index) => index,
            None => {
                records.push((screen.to_owned(), DrawerRecord::default()));
                records.len() - 1
            }
        };
        f(&mut records[index].1)
    }

    /// `closeAll()`.
    pub fn close_all(&self) {
        // Locking, all apps is gone at once: the lock screen covers everything anyway.
        for screen in self.record_screens() {
            if self.locked.get_untracked() {
                self.move_drawer(
                    &screen,
                    0.0,
                    ReleaseMotion {
                        from: 0.0,
                        duration: 0.0,
                        curve: "linear",
                    },
                );
            } else {
                self.close_app_drawer(&screen);
            }
        }
        self.recents_screen.set(String::new());
        self.shade_screen.set(String::new());
        self.power_menu_screen.set(String::new());
        // What waited for the shell to come up over a fullscreen window opens no more.
        let pending: Vec<String> = self
            .pending_overlays
            .with_untracked(|overlays| overlays.keys().cloned().collect());
        for screen in pending {
            self.cancel_pending(&screen);
        }
    }

    /// `closeOthers(drawerScreen)`.
    pub fn close_others(&self, drawer_screen: &str) {
        self.recents_screen.set(String::new());
        self.shade_screen.set(String::new());
        self.power_menu_screen.set(String::new());
        for screen in self.record_screens() {
            if screen != drawer_screen {
                self.close_app_drawer(&screen);
            }
        }
    }

    /// `drawerState(screen)` (tracked).
    pub fn drawer_state(&self, screen: &str) -> DrawerState {
        self.drawer_states
            .with(|states| states.get(screen).copied().unwrap_or_default())
    }

    /// `isHome(screen)` (tracked).
    pub fn is_home(&self, screen: &str) -> bool {
        self.home_screens.with(|screens| screens.contains(screen))
    }

    /// `raised(screen)` (tracked): the shell is wanted over the windows there: home, or a reveal over a fullscreen
    /// window.
    pub fn raised(&self, screen: &str) -> bool {
        self.is_home(screen) || self.reveal_screens.with(|screens| screens.contains(screen))
    }

    /// `goHome(screen)`.
    pub fn go_home(&self, screen: &str) {
        if self.locked.get_untracked()
            || screen.is_empty()
            || hypertk::untracked(|| self.is_home(screen))
        {
            return;
        }
        self.home_screens.update(|screens| {
            screens.insert(screen.to_owned());
        });
        self.sync_raise(screen);
    }

    /// `leaveHome(screen)`.
    pub fn leave_home(&self, screen: &str) {
        if !hypertk::untracked(|| self.is_home(screen)) {
            return;
        }
        self.home_screens.update(|screens| {
            screens.remove(screen);
        });
        self.sync_raise(screen);
    }

    /// `screensShowing(workspaceName)`: the screens showing the workspace a window opened on (`focused` when none
    /// does), from Hyprland's monitors and their active workspaces' names.
    fn screens_showing(&self, workspace_name: &str, focused: &str) -> Vec<String> {
        let names = self.hyprland.active_workspace_names.get_untracked();
        let monitors: Vec<MonitorWorkspace> =
            self.hyprland.monitor_places.with_untracked(|places| {
                places
                    .iter()
                    .map(|place| MonitorWorkspace {
                        name: place.name.clone(),
                        workspace: names.get(&place.name).cloned().unwrap_or_default(),
                    })
                    .collect()
            });
        raise::screens_showing(&monitors, workspace_name, focused)
    }

    /// `raisedFully(screen)`: the shell is all the way up on screen: its way up is over.
    fn raised_fully(&self, screen: &str) -> bool {
        self.existing_raise(screen)
            .is_some_and(|record| record.target == 1.0 && record.motion.is_none())
    }

    /// `needsReveal(screen)`: all apps or the shade asked for on a screen that a fullscreen window covers, with the
    /// shell not up there yet.
    fn needs_reveal(&self, screen: &str) -> bool {
        hypertk::untracked(|| self.covered_by_fullscreen(screen)) && !self.raised_fully(screen)
    }

    /// `reveal(screen, pending)`: brings the shell up over the fullscreen window on screen; `pending` opens once it is
    /// up.
    fn reveal(&self, screen: &str, pending: PendingOverlay) {
        self.pending_overlays.update(|overlays| {
            overlays.insert(screen.to_owned(), pending);
        });
        if !self
            .reveal_screens
            .with_untracked(|screens| screens.contains(screen))
        {
            self.reveal_screens.update(|screens| {
                screens.insert(screen.to_owned());
            });
        }
        self.sync_raise(screen);
        if self.raised_fully(screen) {
            self.raise_settled(screen);
        }
    }

    /// `endRevealIfIdle(screen)`: a reveal ends once nothing it was for is out on its screen: nothing waiting, all apps
    /// closed, the shade gone. The shade open there counts as out (see the header's PORT note).
    fn end_reveal_if_idle(&self, screen: &str) {
        let idle = self
            .reveal_screens
            .with_untracked(|screens| screens.contains(screen))
            && !self
                .pending_overlays
                .with_untracked(|overlays| overlays.contains_key(screen))
            && hypertk::untracked(|| self.drawer_state(screen)) == DrawerState::Closed
            && self.shade_screen.get_untracked() != screen
            && !self
                .overlay_holds
                .with_untracked(|holds| holds.get(screen).is_some_and(|list| !list.is_empty()));
        if !idle {
            return;
        }
        self.reveal_screens.update(|screens| {
            screens.remove(screen);
        });
        self.sync_raise(screen);
    }

    /// `cancelPending(screen)`.
    fn cancel_pending(&self, screen: &str) {
        if !self
            .pending_overlays
            .with_untracked(|overlays| overlays.contains_key(screen))
        {
            return;
        }
        self.pending_overlays.update(|overlays| {
            overlays.remove(screen);
        });
        self.end_reveal_if_idle(screen);
    }

    /// `raiseRecords[screen]` when it exists.
    fn existing_raise(&self, screen: &str) -> Option<RaiseRecord> {
        self.raise_records
            .borrow()
            .iter()
            .find(|(name, _)| name == screen)
            .map(|(_, record)| *record)
    }

    /// `raiseRecord(screen)`: changes the record in place, made (at 0, going nowhere) when missing.
    fn with_raise<R>(&self, screen: &str, f: impl FnOnce(&mut RaiseRecord) -> R) -> R {
        let mut records = self.raise_records.borrow_mut();
        let index = match records.iter().position(|(name, _)| name == screen) {
            Some(index) => index,
            None => {
                records.push((screen.to_owned(), RaiseRecord::default()));
                records.len() - 1
            }
        };
        f(&mut records[index].1)
    }

    /// `publishRaise(screen, progress)`.
    fn publish_raise(&self, screen: &str, progress: f64) {
        if self
            .raise_progress
            .with_untracked(|all| all.get(screen).copied() == Some(progress))
        {
            return;
        }
        self.raise_progress.update(|all| {
            all.insert(screen.to_owned(), progress);
        });
    }

    /// `syncRaise(screen)`: moves the shell on screen where `raised` wants it: into the overlay layer at once and then
    /// growing in, or shrinking away and then out of the overlay layer. A way cut short turns back from where it is.
    fn sync_raise(&self, screen: &str) {
        let target = if hypertk::untracked(|| self.raised(screen)) {
            1.0
        } else {
            0.0
        };
        let Some(progress) = self.with_raise(screen, |record| {
            if record.target == target {
                return None;
            }
            record.target = target;
            Some(record.progress)
        }) else {
            return;
        };
        if target == 1.0 {
            self.set_desktop_raised(screen, true);
        }
        let motion = raise::motion(progress, target);
        if motion.duration <= 0.0 {
            self.with_raise(screen, |record| {
                record.motion = None;
                record.progress = target;
            });
            self.publish_raise(screen, target);
            self.raise_settled(screen);
            return;
        }
        let start = self.now();
        self.with_raise(screen, |record| {
            record.motion = Some(DrawerMotion {
                start,
                from: progress,
                to: target,
                duration: motion.duration,
                curve: motion.curve,
            });
        });
        if !self.raise_frames.running().get_untracked() {
            self.raise_frames.start();
        }
    }

    /// `stepRaises()`: one frame of every way up or down; the ones that are over settle.
    pub fn step_raises(&self) {
        let now = self.now();
        let mut settled = Vec::new();
        let mut progress: Option<BTreeMap<String, f64>> = None;
        {
            let mut records = self.raise_records.borrow_mut();
            for (screen, record) in records.iter_mut() {
                let Some(motion) = record.motion else {
                    continue;
                };
                let t = (now - motion.start) / motion.duration;
                if t >= 1.0 {
                    record.progress = motion.to;
                    record.motion = None;
                    settled.push(screen.clone());
                } else {
                    record.progress =
                        motion.from + (motion.to - motion.from) * drawer::ease(motion.curve, t);
                }
                progress
                    .get_or_insert_with(|| self.raise_progress.get_untracked())
                    .insert(screen.clone(), record.progress);
            }
        }
        if let Some(progress) = progress {
            self.raise_progress.set(progress);
        }
        for screen in settled {
            self.raise_settled(&screen);
        }
        if !self
            .raise_records
            .borrow()
            .iter()
            .any(|(_, record)| record.motion.is_some())
        {
            self.raise_frames.stop();
        }
    }

    /// `raiseSettled(screen)`: the shell has arrived on screen: up, what waited for it opens; down, it leaves the
    /// overlay layer.
    fn raise_settled(&self, screen: &str) {
        let Some(record) = self.existing_raise(screen) else {
            return;
        };
        if record.target == 0.0 {
            self.set_desktop_raised(screen, false);
            return;
        }
        let Some(pending) = self
            .pending_overlays
            .with_untracked(|overlays| overlays.get(screen).cloned())
        else {
            return;
        };
        self.pending_overlays.update(|overlays| {
            overlays.remove(screen);
        });
        match pending {
            PendingOverlay::Drawer => self.open_app_drawer(screen),
            PendingOverlay::Shade { panel } => self.open_shade(screen, &panel),
        }
        self.end_reveal_if_idle(screen);
    }

    /// `setDesktopRaised(screen, up)`.
    pub fn set_desktop_raised(&self, screen: &str, up: bool) {
        if self
            .desktop_raised
            .with(|raised| raised.get(screen).copied() == Some(true))
            == up
        {
            return;
        }
        self.desktop_raised.update(|raised| {
            raised.insert(screen.to_owned(), up);
        });
    }

    /// `holdKeyboard(screen, key, on)`.
    pub fn hold_keyboard(&self, screen: &str, key: &str, on: bool) {
        hold(&self.keyboard_holds, screen, key, on);
    }

    /// `overlayHasKeyboard(screen)` (tracked): an overlay on screen that takes the keyboard is out.
    pub fn overlay_has_keyboard(&self, screen: &str) -> bool {
        self.drawer_holds_keyboard(screen)
            || self.shade_screen.get() == screen
            || self.recents_screen.get() == screen
            || self.power_menu_screen.get() == screen
            || self
                .keyboard_holds
                .with(|holds| holds.get(screen).is_some_and(|list| !list.is_empty()))
    }

    /// `holdOverlay(screen, key, on)`: an overlay besides all apps showing on screen (the shade, from its first frame
    /// out to its last frame back): a reveal over a fullscreen window stays up while one shows, and goes back once the
    /// last is gone.
    pub fn hold_overlay(&self, screen: &str, key: &str, on: bool) {
        if hold(&self.overlay_holds, screen, key, on) && !on {
            self.end_reveal_if_idle(screen);
        }
    }

    /// `drawerHoldsKeyboard(screen)` (tracked): all apps holds the keyboard there (`drawerKeyboard`).
    pub fn drawer_holds_keyboard(&self, screen: &str) -> bool {
        self.drawer_keyboard
            .with(|all| all.get(screen).copied() == Some(true))
    }

    /// `coveredByFullscreen(screen)` (tracked): a window in Hyprland's fullscreen mode (internal mode 2) on the
    /// workspace the screen shows, which Hyprland draws over the frame (a Top layer); a maximized one leaves the frame
    /// shown (`raise::covered`). The windows' modes come from Hyprland's clients (`HyprlandState::fullscreen_modes`,
    /// a missing entry being 0); no monitor, or a workspace id of -1: false.
    pub fn covered_by_fullscreen(&self, screen: &str) -> bool {
        let workspace = self.hyprland.monitor_places.with(|places| {
            places
                .iter()
                .find(|place| place.name == screen)
                .map(|place| place.active_workspace)
        });
        let Some(workspace) = workspace.filter(|&id| id != -1) else {
            return false;
        };
        let windows: Vec<CoverWindow> = self.hyprland.fullscreen_modes.with(|modes| {
            self.hyprland.clients.with(|clients| {
                clients
                    .iter()
                    .map(|client| CoverWindow {
                        workspace: client.workspace,
                        fullscreen: modes.get(&client.address).copied().unwrap_or(0),
                    })
                    .collect()
            })
        });
        raise::covered(&windows, workspace)
    }

    /// `toggleHome(screen)`: the dock's home button and IPC `shell toggleHome`: home on the screen ("" the focused
    /// one), or the windows back if the screen is home already.
    pub fn toggle_home(&self, screen: &str) {
        let name = self.screen_or_focused(screen);
        if hypertk::untracked(|| self.is_home(&name)) {
            self.leave_home(&name);
            return;
        }
        self.close_all();
        self.go_home(&name);
    }

    /// `drawerMetricsOf(screen)` (tracked).
    pub fn drawer_metrics_of(&self, screen: &str) -> DrawerMetrics {
        self.drawer_metrics
            .with(|all| all.get(screen).copied().unwrap_or_default())
    }

    /// `publishDrawerProgress(screen, progress)`.
    fn publish_drawer_progress(&self, screen: &str, progress: f64) {
        if self
            .drawer_progress
            .with(|all| all.get(screen).copied() == Some(progress))
        {
            return;
        }
        self.drawer_progress.update(|all| {
            all.insert(screen.to_owned(), progress);
        });
    }

    /// `setDrawerState(screen, state)`.
    fn set_drawer_state(&self, screen: &str, state: DrawerState) {
        self.with_record(screen, |record| record.state = state);
        if self
            .drawer_states
            .with(|states| states.get(screen).copied() != Some(state))
        {
            self.drawer_states.update(|states| {
                states.insert(screen.to_owned(), state);
            });
        }
        let held = hypertk::untracked(|| self.drawer_holds_keyboard(screen));
        let keyboard = drawer::holds_keyboard(state.name(), held);
        if keyboard != held {
            self.drawer_keyboard.update(|all| {
                all.insert(screen.to_owned(), keyboard);
            });
        }
        // The screen where all apps is open: the one it is open, opening or held on; else one still closing.
        let (mut open, mut closing) = (String::new(), String::new());
        for (name, record) in self.drawer_records.borrow().iter() {
            match record.state {
                DrawerState::Open | DrawerState::Opening | DrawerState::Dragging => {
                    open = name.clone();
                }
                DrawerState::Closing if closing.is_empty() => closing = name.clone(),
                _ => {}
            }
        }
        let drawer_screen = if open.is_empty() { closing } else { open };
        if self.app_drawer_screen.get_untracked() != drawer_screen {
            self.app_drawer_screen.set(drawer_screen);
        }
        // All apps closed over a fullscreen window: the shell goes back after it.
        if state == DrawerState::Closed {
            self.end_reveal_if_idle(screen);
        }
    }

    /// `moveDrawer(screen, target, motion)`: a motion of no length settles at once.
    pub fn move_drawer(&self, screen: &str, target: f64, motion: ReleaseMotion) {
        self.drawer_record(screen);
        if motion.duration <= 0.0 || motion.from == target {
            self.with_record(screen, |record| {
                record.motion = None;
                record.progress = target;
            });
            self.publish_drawer_progress(screen, target);
            self.set_drawer_state(
                screen,
                if target >= 1.0 {
                    DrawerState::Open
                } else {
                    DrawerState::Closed
                },
            );
            return;
        }
        let start = self.now();
        self.with_record(screen, |record| {
            record.progress = motion.from;
            record.motion = Some(DrawerMotion {
                start,
                from: motion.from,
                to: target,
                duration: motion.duration,
                curve: motion.curve,
            });
        });
        self.publish_drawer_progress(screen, motion.from);
        self.set_drawer_state(
            screen,
            if target >= 1.0 {
                DrawerState::Opening
            } else {
                DrawerState::Closing
            },
        );
        if !self.drawer_frames.running().get_untracked() {
            self.drawer_frames.start();
        }
    }

    /// `stepDrawers()`: one frame of every motion.
    pub fn step_drawers(&self) {
        let now = self.now();
        let mut settled = Vec::new();
        let mut progress: Option<BTreeMap<String, f64>> = None;
        {
            let mut records = self.drawer_records.borrow_mut();
            for (screen, record) in records.iter_mut() {
                let Some(motion) = record.motion else {
                    continue;
                };
                let t = (now - motion.start) / motion.duration;
                if t >= 1.0 {
                    record.progress = motion.to;
                    record.motion = None;
                    settled.push(screen.clone());
                } else {
                    record.progress =
                        motion.from + (motion.to - motion.from) * drawer::ease(motion.curve, t);
                }
                progress
                    .get_or_insert_with(|| self.drawer_progress.get_untracked())
                    .insert(screen.clone(), record.progress);
            }
        }
        if let Some(progress) = progress {
            self.drawer_progress.set(progress);
        }
        for screen in settled {
            let open = self
                .existing_record(&screen)
                .is_some_and(|record| record.progress >= 1.0);
            self.set_drawer_state(
                &screen,
                if open {
                    DrawerState::Open
                } else {
                    DrawerState::Closed
                },
            );
        }
        // Asked after the settled ones are told: whatever they started moves on.
        if !self
            .drawer_records
            .borrow()
            .iter()
            .any(|(_, record)| record.motion.is_some())
        {
            self.drawer_frames.stop();
        }
    }

    /// `drawerKind(screen)`.
    pub fn drawer_kind(&self, screen: &str) -> Mode {
        let metrics = self.drawer_metrics_of(screen);
        drawer::kind(metrics.large_screen, metrics.touch_first)
    }

    /// `openAppDrawer(screen)`: "" is the focused screen. All apps opens without a finger (the all apps button, the
    /// Super key, IPC, the navigation gesture): from wherever it is, on Launcher3's motion for the kind of screen. Over
    /// a fullscreen window the shell comes up first.
    pub fn open_app_drawer(&self, screen: &str) {
        if self.locked.get_untracked() {
            return;
        }
        let name = self.screen_or_focused(screen);
        self.close_others(&name);
        if self.needs_reveal(&name) {
            self.reveal(&name, PendingOverlay::Drawer);
            return;
        }
        let record = self.drawer_record(&name);
        if matches!(record.state, DrawerState::Open | DrawerState::Opening) {
            return;
        }
        self.with_record(&name, |record| record.from = 0);
        let motion = drawer::auto_motion(self.drawer_kind(&name).as_str(), true);
        self.move_drawer(
            &name,
            1.0,
            ReleaseMotion {
                from: record.progress,
                duration: motion.duration,
                curve: motion.curve,
            },
        );
    }

    /// `closeAppDrawer(screen)`.
    pub fn close_app_drawer(&self, screen: &str) {
        let name = self.screen_or_focused(screen);
        let Some(record) = self.existing_record(&name) else {
            return;
        };
        if matches!(record.state, DrawerState::Closed | DrawerState::Closing) {
            return;
        }
        self.with_record(&name, |record| record.from = 1);
        let motion = drawer::auto_motion(self.drawer_kind(&name).as_str(), false);
        self.move_drawer(
            &name,
            0.0,
            ReleaseMotion {
                from: record.progress,
                duration: motion.duration,
                curve: motion.curve,
            },
        );
    }

    /// `toggleAppDrawer(screen)`.
    pub fn toggle_app_drawer(&self, screen: &str) {
        if self.locked.get_untracked() {
            return;
        }
        let name = self.screen_or_focused(screen);
        // Still waiting for the shell to come up: it opens no more.
        if self.pending_kind(&name) == Some(false) {
            self.cancel_pending(&name);
            return;
        }
        match hypertk::untracked(|| self.drawer_state(&name)) {
            DrawerState::Open | DrawerState::Opening | DrawerState::Dragging => {
                self.close_app_drawer(&name);
            }
            _ => self.open_app_drawer(&name),
        }
    }

    /// `beginDrawerDrag(screen)`: false when it may not (locked, no screen).
    pub fn begin_drawer_drag(&self, screen: &str) -> bool {
        if self.locked.get_untracked() || screen.is_empty() {
            return false;
        }
        let record = self.drawer_record(screen);
        if record.state == DrawerState::Closed {
            self.close_others(screen);
            self.with_record(screen, |record| record.from = 0);
        } else if record.state == DrawerState::Open {
            self.with_record(screen, |record| record.from = 1);
        }
        self.with_record(screen, |record| {
            record.motion = None;
            record.drag_start = record.progress;
        });
        self.set_drawer_state(screen, DrawerState::Dragging);
        true
    }

    /// `dragDrawer(screen, pixels)`.
    pub fn drag_drawer(&self, screen: &str, pixels: f64) {
        let Some(record) = self.existing_record(screen) else {
            return;
        };
        if record.state != DrawerState::Dragging {
            return;
        }
        let progress = drawer::drag_progress(
            record.drag_start,
            pixels,
            self.drawer_metrics_of(screen).travel,
        );
        self.with_record(screen, |record| record.progress = progress);
        self.publish_drawer_progress(screen, progress);
    }

    /// `endDrawerDrag(screen, velocity)`: velocity in logical px per ms towards opening.
    pub fn end_drawer_drag(&self, screen: &str, velocity: f64) {
        let Some(record) = self.existing_record(screen) else {
            return;
        };
        if record.state != DrawerState::Dragging {
            return;
        }
        let metrics = self.drawer_metrics_of(screen);
        let target = drawer::release_target(
            record.progress,
            velocity,
            record.from,
            drawer::fling_velocity(metrics.px_per_dp),
            drawer::success_progress(metrics.large_screen),
        );
        let motion = drawer::release_motion(
            record.progress,
            velocity,
            metrics.travel,
            target,
            metrics.scale,
        );
        self.move_drawer(screen, f64::from(target), motion);
    }

    /// `pendingOverlays[screen]?.kind`: `Some(false)` for all apps, `Some(true)` for the shade, `None` when nothing
    /// waits.
    fn pending_kind(&self, screen: &str) -> Option<bool> {
        self.pending_overlays.with_untracked(|overlays| {
            overlays
                .get(screen)
                .map(|pending| matches!(pending, PendingOverlay::Shade { .. }))
        })
    }

    /// `screen || focusedScreen()`.
    fn screen_or_focused(&self, screen: &str) -> String {
        if screen.is_empty() {
            self.focused_screen()
        } else {
            screen.to_owned()
        }
    }

    /// `toggleRecents(screen)`.
    pub fn toggle_recents(&self, screen: &str) {
        if self.locked.get_untracked() {
            return;
        }
        let name = self.screen_or_focused(screen);
        let open = self.recents_screen.get_untracked() != name;
        self.close_all();
        if open {
            self.recents_screen.set(name);
        }
    }

    /// `openShade(screen, panel)`: "" panel is "notifications". Already open there, it only switches the panel. Over a
    /// fullscreen window the shell comes up first.
    pub fn open_shade(&self, screen: &str, panel: &str) {
        if self.locked.get_untracked() {
            return;
        }
        let name = self.screen_or_focused(screen);
        if self.shade_screen.get_untracked() != name {
            self.close_all();
        }
        if self.shade_screen.get_untracked() != name && self.needs_reveal(&name) {
            let panel = if panel.is_empty() {
                "notifications"
            } else {
                panel
            };
            self.reveal(
                &name,
                PendingOverlay::Shade {
                    panel: panel.to_owned(),
                },
            );
            return;
        }
        self.set_shade_panel(panel);
        self.shade_screen.set(name);
    }

    /// `setShadePanel(panel)`.
    pub fn set_shade_panel(&self, panel: &str) {
        self.shade_panel.set(if panel.is_empty() {
            "notifications".to_owned()
        } else {
            panel.to_owned()
        });
    }

    /// `toggleShade(screen, panel)`.
    pub fn toggle_shade(&self, screen: &str, panel: &str) {
        let name = self.screen_or_focused(screen);
        // Still waiting for the shell to come up: it opens no more.
        if self.pending_kind(&name) == Some(true) {
            self.cancel_pending(&name);
            return;
        }
        let current = self.shade_panel.get_untracked();
        let wanted = if panel.is_empty() {
            current.as_str()
        } else {
            panel
        };
        if self.shade_screen.get_untracked() == name && current == wanted {
            self.close_all();
        } else {
            self.open_shade(&name, panel);
        }
    }

    /// `togglePowerMenu(screen)`.
    pub fn toggle_power_menu(&self, screen: &str) {
        if self.locked.get_untracked() {
            return;
        }
        let name = self.screen_or_focused(screen);
        let open = self.power_menu_screen.get_untracked() != name;
        self.close_all();
        if open {
            self.power_menu_screen.set(name);
        }
    }

    /// The IPC target `shell` (docs/SHELL.md, "IPC"): `drawer()`, `home()`, `toggleHome()`, `recents()`,
    /// `shade(panel: string)`, `power()`, `lock()`, `close()`, `version(): string`, `wallpaper(path: string): string`.
    pub fn register_ipc(
        self: &Rc<Self>,
        server: &IpcServer,
        settings: &Rc<Settings>,
    ) -> IpcHandler {
        let handler = IpcHandler::new(server, "shell");
        let void =
            |handler: &IpcHandler, name: &str, state: &Rc<ShellState>, f: fn(&ShellState)| {
                let weak = Rc::downgrade(state);
                handler.function(name, &[], IpcType::Void, move |_| {
                    if let Some(state) = weak.upgrade() {
                        f(&state);
                    }
                    IpcValue::Void
                });
            };
        void(&handler, "drawer", self, |state| {
            state.toggle_app_drawer("")
        });
        // The desktop over the windows on the focused screen, as a quick swipe up from the bottom edge leaves it.
        void(&handler, "home", self, |state| {
            state.close_all();
            state.go_home(&state.focused_screen());
        });
        // The desktop over the windows on the focused screen, or the windows back while it is there: the dock's home
        // button, and a lone Super press in HyperDE.
        void(&handler, "toggleHome", self, |state| state.toggle_home(""));
        void(&handler, "recents", self, |state| state.toggle_recents(""));
        let weak = Rc::downgrade(self);
        handler.function(
            "shade",
            &[("panel", IpcType::String)],
            IpcType::Void,
            move |args| {
                if let (Some(state), Some(IpcValue::String(panel))) = (weak.upgrade(), args.first())
                {
                    state.toggle_shade("", panel);
                }
                IpcValue::Void
            },
        );
        void(&handler, "power", self, |state| state.toggle_power_menu(""));
        void(&handler, "lock", self, |state| {
            state.lock_requested.emit(())
        });
        void(&handler, "close", self, ShellState::close_all);
        handler.function("version", &[], IpcType::String, |_| {
            IpcValue::String(VERSION.to_owned())
        });
        // The wallpaper image: an absolute path, or an empty one for the default wallpaper.
        let settings = Rc::downgrade(settings);
        handler.function(
            "wallpaper",
            &[("path", IpcType::String)],
            IpcType::String,
            move |args| {
                let path = match args.first() {
                    Some(IpcValue::String(path)) => path.clone(),
                    _ => String::new(),
                };
                IpcValue::String(set_wallpaper(settings.upgrade().as_deref(), &path))
            },
        );
        handler
    }
}

/// The `shell wallpaper` function: a non-empty path not starting with `/` is refused; else `Settings.wallpaper` is set
/// and the answer names it.
pub fn set_wallpaper(settings: Option<&Settings>, path: &str) -> String {
    if !path.is_empty() && !path.starts_with('/') {
        return "the wallpaper's path must be absolute".to_owned();
    }
    if let Some(settings) = settings {
        settings.wallpaper.set(path.to_owned());
    }
    if path.is_empty() {
        "the default wallpaper".to_owned()
    } else {
        path.to_owned()
    }
}

/// `with` without tracking the read (actions read the state they change, as the QML's functions do).
trait WithUntracked<T> {
    fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R;
}

impl<T: Clone + PartialEq + 'static> WithUntracked<T> for Prop<T> {
    fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        hypertk::untracked(|| self.with(f))
    }
}

/// `holdKeyboard`/`holdOverlay`: adds or removes a key of a screen's list; false when nothing changed (no screen, or
/// the key already there or not).
fn hold(holds: &Prop<BTreeMap<String, Vec<String>>>, screen: &str, key: &str, on: bool) -> bool {
    let has = holds.with_untracked(|all| {
        all.get(screen)
            .is_some_and(|list| list.iter().any(|entry| entry == key))
    });
    if screen.is_empty() || has == on {
        return false;
    }
    holds.update(|all| {
        let list = all.entry(screen.to_owned()).or_default();
        if on {
            list.push(key.to_owned());
        } else {
            list.retain(|entry| entry != key);
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use hyper_shell_logic::core::drawer;
    use hyper_shell_logic::core::profile::Edge;
    use hypertk::core::EventLoop;
    use hypertk::core::testing::ShortTempDir;
    use hypertk::{IpcServer, IpcValue, Prop};
    use hypertk_svc_hyprland::{Address, Event};

    use super::*;
    use crate::core::settings::Settings;
    use crate::ipc::testing::call;
    use crate::services::hyprland::{ClientInfo, HyprlandState, MonitorPlace};

    struct Fixture {
        state: Rc<ShellState>,
        hyprland: Rc<HyprlandState>,
        settings: Rc<Settings>,
        names: Prop<Vec<String>>,
        clock: Rc<Cell<f64>>,
    }

    fn fixture() -> Fixture {
        let settings = Settings::in_memory(true);
        let hyprland = HyprlandState::headless();
        let names = Prop::new(vec!["A".to_owned(), "B".to_owned()]);
        let state = ShellState::new(&settings, &hyprland, names.read_only());
        let clock = Rc::new(Cell::new(1000.0));
        let time = clock.clone();
        state.set_clock(move || time.get());
        Fixture {
            state,
            hyprland,
            settings,
            names,
            clock,
        }
    }

    fn phone() -> DrawerMetrics {
        DrawerMetrics {
            edge: Edge::Bottom,
            travel: 400.0,
            px_per_dp: 2.0,
            scale: 2.0,
            large_screen: false,
            touch_first: true,
        }
    }

    fn desktop() -> DrawerMetrics {
        DrawerMetrics {
            edge: Edge::Right,
            travel: 1000.0,
            px_per_dp: 1.0,
            scale: 1.0,
            large_screen: true,
            touch_first: false,
        }
    }

    fn motion(state: &ShellState, screen: &str) -> Option<DrawerMotion> {
        state
            .existing_record(screen)
            .and_then(|record| record.motion)
    }

    #[test]
    fn all_apps_opens_and_closes_by_launcher3s_motions_on_a_phone() {
        let f = fixture();
        f.state.set_drawer_metrics("A", phone());
        f.state.open_app_drawer("A");
        // drawer.js AUTO_MOTION: a phone opens in 600 ms on EMPHASIZED.
        let opening = motion(&f.state, "A").unwrap();
        assert_eq!((opening.duration, opening.curve), (600.0, "emphasized"));
        assert_eq!(
            (opening.from, opening.to, opening.start),
            (0.0, 1.0, 1000.0)
        );
        assert_eq!(f.state.drawer_state("A"), DrawerState::Opening);
        assert_eq!(f.state.app_drawer_screen.get(), "A");
        // All apps no longer raises the shell: the frame draws its surface over the windows.
        assert!(!f.state.raised("A"));
        assert!(f.state.desktop_raised.get().is_empty());
        f.clock.set(1300.0);
        f.state.step_drawers();
        let half = drawer::ease("emphasized", 0.5);
        assert_eq!(f.state.drawer_progress.get()["A"], half);
        f.clock.set(1600.0);
        f.state.step_drawers();
        assert_eq!(f.state.drawer_progress.get()["A"], 1.0);
        assert_eq!(f.state.drawer_state("A"), DrawerState::Open);
        // Open: opening again does nothing; closing takes 200 ms on ACCELERATE.
        f.state.open_app_drawer("A");
        assert!(motion(&f.state, "A").is_none());
        f.state.close_app_drawer("A");
        let closing = motion(&f.state, "A").unwrap();
        assert_eq!((closing.duration, closing.curve), (200.0, "accelerate"));
        assert_eq!(f.state.drawer_state("A"), DrawerState::Closing);
        assert_eq!(f.state.app_drawer_screen.get(), "A", "still closing there");
        f.clock.set(1700.0);
        f.state.step_drawers();
        assert_eq!(f.state.drawer_progress.get()["A"], 1.0 - 0.25);
        f.clock.set(1800.0);
        f.state.step_drawers();
        assert_eq!(f.state.drawer_state("A"), DrawerState::Closed);
        assert_eq!(f.state.app_drawer_screen.get(), "");
        assert!(!f.state.raised("A"));
    }

    #[test]
    fn a_desktop_opens_in_300_and_closes_in_250_ms() {
        let f = fixture();
        f.state.set_drawer_metrics("A", desktop());
        assert_eq!(f.state.drawer_kind("A").as_str(), "desktop");
        f.state.toggle_app_drawer("A");
        let opening = motion(&f.state, "A").unwrap();
        assert_eq!(
            (opening.duration, opening.curve),
            (300.0, "emphasizedDecelerate")
        );
        f.clock.set(1150.0);
        f.state.step_drawers();
        let progress = drawer::ease("emphasizedDecelerate", 0.5);
        f.state.toggle_app_drawer("A");
        let closing = motion(&f.state, "A").unwrap();
        assert_eq!((closing.duration, closing.curve), (250.0, "emphasized"));
        // Turned back while it moves, it goes on from where it is.
        assert_eq!((closing.from, closing.start), (progress, 1150.0));
        // Asked to close at 0 (closed or only just opening), it settles at once.
        f.state.set_drawer_metrics("B", desktop());
        f.state.open_app_drawer("B");
        f.state.close_app_drawer("B");
        assert!(motion(&f.state, "B").is_none());
        assert_eq!(f.state.drawer_state("B"), DrawerState::Closed);
    }

    #[test]
    fn a_drag_and_release_settle_by_release_target_and_motion() {
        let f = fixture();
        f.state.set_drawer_metrics("A", phone());
        f.state.shade_screen.set("A".into());
        assert!(f.state.begin_drawer_drag("A"));
        assert_eq!(f.state.drawer_state("A"), DrawerState::Dragging);
        assert_eq!(f.state.shade_screen.get(), "", "the others close");
        f.state.drag_drawer("A", 100.0);
        assert_eq!(f.state.drawer_progress.get()["A"], 0.25);
        f.state.drag_drawer("A", 260.0);
        assert_eq!(f.state.drawer_progress.get()["A"], 0.65);
        // Past half the way without a fling: open (drawer.js releaseTarget), on releaseMotion.
        f.state.end_drawer_drag("A", 0.3);
        let expected = drawer::release_motion(0.65, 0.3, 400.0, 1, 2.0);
        let settling = motion(&f.state, "A").unwrap();
        assert_eq!(settling.to, 1.0);
        assert_eq!(
            (settling.from, settling.duration, settling.curve),
            (expected.from, expected.duration, expected.curve)
        );
        assert_eq!(f.state.drawer_state("A"), DrawerState::Opening);
        // A fling back closes from wherever it is.
        assert!(f.state.begin_drawer_drag("A"));
        f.state.drag_drawer("A", -20.0);
        f.state.end_drawer_drag("A", -3.0);
        assert_eq!(motion(&f.state, "A").unwrap().to, 0.0);
        // Locked, no drag.
        f.state.locked.set(true);
        assert!(!f.state.begin_drawer_drag("A"));
        assert!(!f.state.begin_drawer_drag(""));
    }

    #[test]
    fn the_focused_screen_falls_back_to_the_first() {
        let f = fixture();
        assert_eq!(f.state.focused_screen(), "A");
        f.hyprland.focused_monitor.set(Some("B".into()));
        assert_eq!(f.state.focused_screen(), "B");
        f.hyprland.focused_monitor.set(None);
        f.names.set(Vec::new());
        assert_eq!(f.state.focused_screen(), "");
    }

    #[test]
    fn overlays_close_each_other() {
        let f = fixture();
        f.state.toggle_shade("", "quickSettings");
        assert_eq!(f.state.shade_screen.get(), "A");
        assert_eq!(f.state.shade_panel.get(), "quickSettings");
        // The same panel again closes it; another panel switches it.
        f.state.toggle_shade("A", "notifications");
        assert_eq!(f.state.shade_screen.get(), "A");
        assert_eq!(f.state.shade_panel.get(), "notifications");
        f.state.toggle_shade("A", "");
        assert_eq!(f.state.shade_screen.get(), "");
        f.state.toggle_recents("B");
        assert_eq!(f.state.recents_screen.get(), "B");
        f.state.toggle_power_menu("B");
        assert_eq!(
            (
                f.state.recents_screen.get(),
                f.state.power_menu_screen.get()
            ),
            (String::new(), "B".to_owned())
        );
        f.state.open_shade("B", "");
        assert_eq!(f.state.power_menu_screen.get(), "");
        assert_eq!(f.state.shade_panel.get(), "notifications");
        // closeOthers: all apps on A closes the others there and on B.
        f.state.set_drawer_metrics("B", phone());
        f.state.open_app_drawer("B");
        f.clock.set(1100.0);
        f.state.step_drawers();
        f.state.open_app_drawer("A");
        assert_eq!(f.state.shade_screen.get(), "");
        assert_eq!(f.state.drawer_state("B"), DrawerState::Closing);
        assert_eq!(f.state.drawer_state("A"), DrawerState::Opening);
        // The screen where it is open wins over one still closing.
        assert_eq!(f.state.app_drawer_screen.get(), "A");
        // closeAll: A, opening from 0 just now, settles closed at once; B goes on closing.
        f.state.close_all();
        assert_eq!(f.state.drawer_state("A"), DrawerState::Closed);
        assert_eq!(f.state.drawer_state("B"), DrawerState::Closing);
        assert_eq!(f.state.app_drawer_screen.get(), "B");
    }

    #[test]
    fn locking_closes_everything_at_once() {
        let f = fixture();
        f.state.set_drawer_metrics("A", phone());
        f.state.open_app_drawer("A");
        f.state.toggle_recents("B");
        f.state.go_home("B");
        f.state.locked.set(true);
        assert_eq!(f.state.drawer_state("A"), DrawerState::Closed);
        assert_eq!(f.state.drawer_progress.get()["A"], 0.0);
        assert_eq!(f.state.recents_screen.get(), "");
        assert_eq!(f.state.app_drawer_screen.get(), "");
        // Nothing opens while locked.
        f.state.open_app_drawer("A");
        f.state.toggle_recents("A");
        f.state.open_shade("A", "");
        f.state.toggle_power_menu("A");
        f.state.go_home("A");
        assert_eq!(f.state.drawer_state("A"), DrawerState::Closed);
        assert_eq!(f.state.recents_screen.get(), "");
        assert_eq!(f.state.shade_screen.get(), "");
        assert_eq!(f.state.power_menu_screen.get(), "");
        assert!(!f.state.is_home("A"));
    }

    #[test]
    fn home_raise_and_keyboard_holds() {
        let f = fixture();
        f.state.go_home("A");
        assert!(f.state.is_home("A") && f.state.raised("A"));
        f.state.go_home("");
        assert_eq!(f.state.home_screens.get().len(), 1);
        f.state.leave_home("A");
        assert!(!f.state.raised("A"));
        // An overlay's hold keeps a reveal up; it raises nothing by itself.
        f.state.hold_overlay("A", "shade", true);
        assert!(!f.state.raised("A"));
        f.state.hold_overlay("A", "shade", true);
        assert_eq!(f.state.overlay_holds.get()["A"], ["shade"]);
        f.state.hold_overlay("", "shade", true);
        assert!(!f.state.overlay_holds.get().contains_key(""));
        f.state.hold_overlay("A", "shade", false);
        assert!(f.state.overlay_holds.get()["A"].is_empty());
        assert!(!f.state.raised("A"));
        assert!(!f.state.overlay_has_keyboard("A"));
        f.state.hold_keyboard("A", "folder", true);
        assert!(f.state.overlay_has_keyboard("A"));
        f.state.hold_keyboard("", "folder", true);
        f.state.hold_keyboard("A", "folder", false);
        assert!(!f.state.overlay_has_keyboard("A"));
        f.state.recents_screen.set("A".into());
        assert!(f.state.overlay_has_keyboard("A"));
        f.state.set_desktop_raised("A", true);
        f.state.set_desktop_raised("A", true);
        assert!(f.state.desktop_raised.get()["A"]);
        f.state.set_desktop_raised("B", false);
        assert!(!f.state.desktop_raised.get().contains_key("B"));
        // Published rects and metrics change only when they differ.
        let rect = Rect::new(0.0, 0.0, 10.0, 20.0);
        f.state.set_dock_rect("A", rect);
        let changes = Rc::new(Cell::new(0));
        let counter = changes.clone();
        let _subscription = f
            .state
            .dock_rects
            .on_change(move |_| counter.set(counter.get() + 1));
        f.state.set_dock_rect("A", rect);
        assert_eq!(changes.get(), 0);
        assert_eq!(f.state.drawer_metrics_of("Z"), DrawerMetrics::default());
    }

    #[test]
    fn hyprland_events_end_home() {
        let f = fixture();
        f.state.go_home("A");
        // activewindowv2 with no window (",") keeps home.
        f.hyprland
            .raw_event
            .emit(Event::ActiveWindowV2 { address: None });
        assert!(f.state.is_home("A"));
        f.hyprland.raw_event.emit(Event::ActiveWindowV2 {
            address: Some(Address(0x55d0_c0ff_ee00)),
        });
        assert!(!f.state.is_home("A"));
        f.state.go_home("A");
        f.hyprland.raw_event.emit(Event::WorkspaceV2 {
            address: "2".into(),
            name: "2".into(),
        });
        assert!(!f.state.is_home("A"));
        // A window that opens ends home on the screens showing its workspace (ADDRESS,WORKSPACENAME,CLASS,TITLE),
        // whoever opened it, and on the focused one when none does.
        show_workspaces(&f, &[("A", 1, "1"), ("B", 2, "2")]);
        f.hyprland.focused_monitor.set(Some("A".into()));
        f.state.go_home("A");
        f.state.go_home("B");
        let open_window = |workspace: &str| Event::OpenWindow {
            address: Address(0x55d0_c0ff_ee01),
            workspace: workspace.into(),
            class: "foot".into(),
            title: "foot".into(),
        };
        f.hyprland.raw_event.emit(open_window("2"));
        assert!(f.state.is_home("A"));
        assert!(!f.state.is_home("B"));
        f.state.go_home("B");
        f.hyprland.raw_event.emit(open_window("7"));
        assert!(!f.state.is_home("A"), "none shows it: the focused screen");
        assert!(f.state.is_home("B"));
        // As of the event: the focused monitor then.
        f.state.go_home("A");
        f.hyprland
            .emit_raw(open_window("special:scratch"), Some("B".into()));
        assert!(f.state.is_home("A"));
        assert!(!f.state.is_home("B"));
        // Other events keep home.
        f.hyprland.raw_event.emit(Event::ConfigReloaded);
        assert!(f.state.is_home("A"));
    }

    /// Hyprland's monitors (`name`, active workspace's id and name).
    fn show_workspaces(f: &Fixture, monitors: &[(&str, i64, &str)]) {
        f.hyprland.monitor_places.set(
            monitors
                .iter()
                .map(|&(name, id, _)| MonitorPlace {
                    name: name.to_owned(),
                    active_workspace: id,
                    ..MonitorPlace::default()
                })
                .collect(),
        );
        f.hyprland.active_workspace_names.set(
            monitors
                .iter()
                .map(|&(name, _, workspace)| (name.to_owned(), workspace.to_owned()))
                .collect(),
        );
    }

    /// Hyprland's windows: (address, workspace id, internal fullscreen mode; `None` leaves the mode out).
    fn windows(f: &Fixture, windows: &[(&str, i64, Option<u8>)]) {
        f.hyprland.clients.set(
            windows
                .iter()
                .map(|&(address, workspace, _)| ClientInfo {
                    address: address.to_owned(),
                    workspace,
                    ..ClientInfo::default()
                })
                .collect(),
        );
        f.hyprland.fullscreen_modes.set(
            windows
                .iter()
                .filter_map(|&(address, _, mode)| Some((address.to_owned(), mode?)))
                .collect(),
        );
    }

    /// A window in Hyprland's fullscreen mode on A's workspace 1; B shows workspace 2.
    fn cover_a(f: &Fixture) {
        show_workspaces(f, &[("A", 1, "1"), ("B", 2, "2")]);
        windows(f, &[("a1", 1, Some(2))]);
        assert!(f.state.covered_by_fullscreen("A"));
    }

    fn raise_progress(f: &Fixture, screen: &str) -> Option<f64> {
        f.state.raise_progress.get().get(screen).copied()
    }

    fn desktop_raised(f: &Fixture, screen: &str) -> bool {
        f.state.desktop_raised.get().get(screen).copied() == Some(true)
    }

    // raise.js: the whole way up takes 300 ms on emphasized decelerate, down 300 ms on emphasized accelerate; the shell
    // is in the overlay layer from the start of its way up to the end of its way down.
    #[test]
    fn the_shell_comes_up_and_goes_back_on_the_clock() {
        let f = fixture();
        assert_eq!(raise::DURATION_MS, 300.0);
        f.state.go_home("A");
        assert!(desktop_raised(&f, "A"), "into the overlay layer at once");
        assert_eq!(raise_progress(&f, "A"), None, "published by the frames");
        assert!(f.state.raise_frames.running().get());
        f.clock.set(1150.0);
        f.state.step_raises();
        assert_eq!(
            raise_progress(&f, "A"),
            Some(drawer::ease("emphasizedDecelerate", 0.5))
        );
        assert!(!f.state.raised_fully("A"));
        f.clock.set(1300.0);
        f.state.step_raises();
        assert_eq!(raise_progress(&f, "A"), Some(1.0));
        assert!(f.state.raised_fully("A"));
        assert!(desktop_raised(&f, "A"));
        assert!(!f.state.raise_frames.running().get(), "nothing moves");
        // Down: still in the overlay layer until it has gone back.
        f.state.leave_home("A");
        assert!(desktop_raised(&f, "A"));
        assert!(f.state.raise_frames.running().get());
        f.clock.set(1450.0);
        f.state.step_raises();
        assert_eq!(
            raise_progress(&f, "A"),
            Some(1.0 - drawer::ease("emphasizedAccelerate", 0.5))
        );
        assert!(desktop_raised(&f, "A"));
        f.clock.set(1600.0);
        f.state.step_raises();
        assert_eq!(raise_progress(&f, "A"), Some(0.0));
        assert!(!desktop_raised(&f, "A"));
        assert!(!f.state.raise_frames.running().get());
        // The other screen never moved.
        assert_eq!(raise_progress(&f, "B"), None);
        assert!(!desktop_raised(&f, "B"));
    }

    // A way cut short turns back from where it is and takes its part of the time.
    #[test]
    fn a_way_cut_short_turns_back_from_where_it_is() {
        let f = fixture();
        f.state.go_home("A");
        f.clock.set(1100.0);
        f.state.step_raises();
        let reached = drawer::ease("emphasizedDecelerate", 100.0 / 300.0);
        assert_eq!(raise_progress(&f, "A"), Some(reached));
        f.state.leave_home("A");
        let back = f.state.existing_raise("A").unwrap();
        let way = back.motion.unwrap();
        assert_eq!((way.from, way.to, way.start), (reached, 0.0, 1100.0));
        assert_eq!(way.duration, raise::motion(reached, 0.0).duration);
        assert_eq!(way.curve, raise::CURVE_DOWN);
        f.clock.set(1100.0 + way.duration / 2.0);
        f.state.step_raises();
        assert_eq!(
            raise_progress(&f, "A"),
            Some(reached - reached * drawer::ease("emphasizedAccelerate", 0.5))
        );
        // Up again on the way down: from where it is, the rest of the time.
        f.state.go_home("A");
        let up = f.state.existing_raise("A").unwrap().motion.unwrap();
        let from = raise_progress(&f, "A").unwrap();
        assert_eq!((up.from, up.to), (from, 1.0));
        assert_eq!(
            up.duration,
            hyper_shell_logic::js::round(300.0 * (1.0 - from))
        );
        assert_eq!(up.curve, raise::CURVE_UP);
        assert!(desktop_raised(&f, "A"));
        f.clock.set(1100.0 + way.duration / 2.0 + up.duration);
        f.state.step_raises();
        assert_eq!(raise_progress(&f, "A"), Some(1.0));
        assert!(desktop_raised(&f, "A"));
    }

    // The dock's home button: home on its screen (closing everything), the windows back if it is home already.
    #[test]
    fn toggle_home_goes_home_and_back() {
        let f = fixture();
        f.state.open_shade("B", "");
        f.state.toggle_home("A");
        assert_eq!(f.state.shade_screen.get(), "", "everything closes");
        assert!(f.state.is_home("A") && f.state.raised("A"));
        assert!(desktop_raised(&f, "A"));
        f.state.recents_screen.set("B".into());
        f.state.toggle_home("A");
        assert!(!f.state.is_home("A") && !f.state.raised("A"));
        assert_eq!(
            f.state.recents_screen.get(),
            "B",
            "leaving home closes nothing"
        );
        // "" is the focused screen.
        f.hyprland.focused_monitor.set(Some("B".into()));
        f.state.toggle_home("");
        assert!(f.state.is_home("B"));
        f.state.toggle_home("");
        assert!(!f.state.is_home("B"));
        // Locked: no home.
        f.state.locked.set(true);
        f.state.toggle_home("A");
        assert!(!f.state.is_home("A"));
    }

    // Only Hyprland's fullscreen mode (2) on the workspace a screen shows covers it.
    #[test]
    fn only_a_fullscreen_window_on_the_active_workspace_covers_the_screen() {
        let f = fixture();
        assert!(!f.state.covered_by_fullscreen("A"), "no monitor");
        show_workspaces(&f, &[("A", 1, "1"), ("B", 2, "2")]);
        windows(&f, &[("a1", 1, Some(0)), ("b1", 2, Some(2))]);
        assert!(!f.state.covered_by_fullscreen("A"));
        assert!(f.state.covered_by_fullscreen("B"));
        // Maximized (1) leaves the frame shown; a missing mode is 0.
        windows(&f, &[("a1", 1, Some(1)), ("a2", 1, None)]);
        assert!(!f.state.covered_by_fullscreen("A"));
        windows(&f, &[("a1", 1, Some(1)), ("a2", 1, Some(2))]);
        assert!(f.state.covered_by_fullscreen("A"));
        assert!(!f.state.covered_by_fullscreen("B"), "another workspace");
        assert!(!f.state.covered_by_fullscreen("Z"), "no such monitor");
        // A monitor showing no workspace.
        show_workspaces(&f, &[("A", -1, "")]);
        windows(&f, &[("a1", -1, Some(2))]);
        assert!(!f.state.covered_by_fullscreen("A"));
        // Tracked: a memo follows the windows' modes.
        cover_a(&f);
        let state = f.state.clone();
        let covered = hypertk::Memo::new(move || state.covered_by_fullscreen("A"));
        assert!(covered.get());
        windows(&f, &[("a1", 1, Some(1))]);
        assert!(!covered.get());
    }

    // Over a covered screen all apps waits for the shell: it comes up first, all apps opens once it is up, and the
    // shell goes back once all apps has settled closed.
    #[test]
    fn all_apps_over_a_fullscreen_window_waits_for_the_shell() {
        let f = fixture();
        f.state.set_drawer_metrics("A", phone());
        cover_a(&f);
        f.state.open_app_drawer("A");
        assert_eq!(
            f.state.pending_overlays.get().get("A"),
            Some(&PendingOverlay::Drawer)
        );
        assert!(f.state.reveal_screens.get().contains("A"));
        assert!(f.state.raised("A") && !f.state.is_home("A"));
        assert!(desktop_raised(&f, "A"));
        assert_eq!(f.state.drawer_state("A"), DrawerState::Closed, "not yet");
        f.clock.set(1150.0);
        f.state.step_raises();
        assert_eq!(f.state.drawer_state("A"), DrawerState::Closed, "not yet");
        f.clock.set(1300.0);
        f.state.step_raises();
        // Up: all apps comes in, on its own motion from now.
        assert_eq!(f.state.drawer_state("A"), DrawerState::Opening);
        assert_eq!(motion(&f.state, "A").unwrap().start, 1300.0);
        assert!(f.state.pending_overlays.get().is_empty());
        assert!(f.state.reveal_screens.get().contains("A"));
        f.clock.set(1900.0);
        f.state.step_drawers();
        assert_eq!(f.state.drawer_state("A"), DrawerState::Open);
        // Open again while up: no reveal, it is open.
        f.state.open_app_drawer("A");
        assert!(f.state.pending_overlays.get().is_empty());
        f.state.close_app_drawer("A");
        assert!(
            f.state.reveal_screens.get().contains("A"),
            "all apps goes first"
        );
        f.clock.set(2100.0);
        f.state.step_drawers();
        assert_eq!(f.state.drawer_state("A"), DrawerState::Closed);
        // Settled closed: the shell goes back, out of the overlay layer at the end.
        assert!(!f.state.reveal_screens.get().contains("A"));
        assert!(!f.state.raised("A"));
        assert!(desktop_raised(&f, "A"));
        f.clock.set(2400.0);
        f.state.step_raises();
        assert_eq!(raise_progress(&f, "A"), Some(0.0));
        assert!(!desktop_raised(&f, "A"));
        // Over the windows that are not fullscreen all apps opens at once.
        f.state.open_app_drawer("B");
        assert_eq!(f.state.drawer_state("B"), DrawerState::Opening);
        assert!(!f.state.reveal_screens.get().contains("B"));
        assert!(!desktop_raised(&f, "B"));
    }

    // The shade too; the reveal stays up while the shade's hold is there and goes back once it is released.
    #[test]
    fn the_shade_over_a_fullscreen_window_waits_for_the_shell_and_holds_it() {
        let f = fixture();
        cover_a(&f);
        // ShadeScreen's `onShownChanged: holdOverlay(name, "shade", shown)`, as its binding follows shadeScreen.
        let weak = Rc::downgrade(&f.state);
        let _shade = f.state.shade_screen.on_change(move |screen| {
            if let Some(state) = weak.upgrade() {
                state.hold_overlay("A", "shade", screen == "A");
            }
        });
        f.state.open_shade("A", "quickSettings");
        assert_eq!(f.state.shade_screen.get(), "", "not yet");
        assert_eq!(
            f.state.pending_overlays.get().get("A"),
            Some(&PendingOverlay::Shade {
                panel: "quickSettings".into()
            })
        );
        f.clock.set(1300.0);
        f.state.step_raises();
        assert_eq!(f.state.shade_screen.get(), "A");
        assert_eq!(f.state.shade_panel.get(), "quickSettings");
        assert!(
            f.state.reveal_screens.get().contains("A"),
            "the shade holds it"
        );
        // Already open: only the panel switches.
        f.state.open_shade("A", "");
        assert_eq!(f.state.shade_panel.get(), "notifications");
        assert!(f.state.pending_overlays.get().is_empty());
        f.state.close_all();
        assert!(!f.state.reveal_screens.get().contains("A"));
        f.clock.set(1600.0);
        f.state.step_raises();
        assert!(!desktop_raised(&f, "A"));
        // A pending shade asked for without a panel opens notifications.
        f.state.open_shade("A", "");
        assert_eq!(
            f.state.pending_overlays.get().get("A"),
            Some(&PendingOverlay::Shade {
                panel: "notifications".into()
            })
        );
    }

    // As in the shell, where the frame's tick is one batch and ShadeScreen's hold (`onShownChanged`) only comes in its
    // settle step, after raiseSettled has opened the shade: the shell stays up under the shade all the same, as the
    // QML's synchronous hold keeps it (review-next).
    #[test]
    fn the_pending_shade_opened_in_a_frames_batch_keeps_the_shell_up() {
        let f = fixture();
        cover_a(&f);
        let weak = Rc::downgrade(&f.state);
        let _shade = f.state.shade_screen.on_change(move |screen| {
            if let Some(state) = weak.upgrade() {
                state.hold_overlay("A", "shade", screen == "A");
            }
        });
        hypertk::batch(|| f.state.open_shade("A", "notifications"));
        assert!(f.state.pending_overlays.get().contains_key("A"));
        f.clock.set(1300.0);
        hypertk::batch(|| f.state.step_raises());
        assert_eq!(f.state.shade_screen.get(), "A");
        assert_eq!(f.state.overlay_holds.get()["A"], ["shade"]);
        assert!(
            f.state.reveal_screens.get().contains("A"),
            "the shade is out: the reveal stays"
        );
        assert!(f.state.raised("A"));
        f.clock.set(1600.0);
        hypertk::batch(|| f.state.step_raises());
        assert_eq!(raise_progress(&f, "A"), Some(1.0), "the shell stays up");
        assert!(desktop_raised(&f, "A"));
        // The shade closes and lets go of its hold: the shell goes back.
        hypertk::batch(|| f.state.close_all());
        assert!(!f.state.reveal_screens.get().contains("A"));
        f.clock.set(1900.0);
        hypertk::batch(|| f.state.step_raises());
        assert!(!desktop_raised(&f, "A"));
    }

    // Toggling or closing everything while the overlay still waits cancels it, and the shell goes back.
    #[test]
    fn a_pending_overlay_is_cancelled_by_toggling_or_closing() {
        let f = fixture();
        cover_a(&f);
        f.state.open_app_drawer("A");
        f.clock.set(1100.0);
        f.state.step_raises();
        f.state.toggle_app_drawer("A");
        assert!(f.state.pending_overlays.get().is_empty());
        assert!(!f.state.reveal_screens.get().contains("A"));
        assert_eq!(f.state.drawer_state("A"), DrawerState::Closed);
        f.clock.set(1400.0);
        f.state.step_raises();
        assert!(!desktop_raised(&f, "A"));
        assert_eq!(
            f.state.drawer_state("A"),
            DrawerState::Closed,
            "it never opens"
        );
        // Cancelled at once (the shell had not moved): out of the overlay layer at once.
        f.state.toggle_shade("A", "");
        assert!(f.state.pending_overlays.get().contains_key("A"));
        f.state.toggle_shade("A", "quickSettings");
        assert!(f.state.pending_overlays.get().is_empty());
        assert!(!desktop_raised(&f, "A"));
        assert_eq!(f.state.shade_screen.get(), "");
        // closeAll.
        f.state.open_app_drawer("A");
        assert!(f.state.pending_overlays.get().contains_key("A"));
        f.state.close_all();
        assert!(f.state.pending_overlays.get().is_empty());
        assert!(!f.state.reveal_screens.get().contains("A"));
        // Fully up already (home): all apps opens at once, no reveal.
        f.state.go_home("A");
        f.clock.set(2000.0);
        f.state.step_raises();
        f.state.open_app_drawer("A");
        assert_eq!(f.state.drawer_state("A"), DrawerState::Opening);
        assert!(f.state.pending_overlays.get().is_empty());
    }

    // tst_drawer's keyboardWaitsForTheFingerPullingAllAppsIn on ShellState: all apps takes the keyboard once it comes
    // in or is open, gives it up once it goes, and keeps what it had while a finger holds it.
    #[test]
    fn all_apps_holds_the_keyboard_only_once_it_comes_in() {
        let f = fixture();
        f.state.set_drawer_metrics("A", phone());
        let step = |expected_state: DrawerState, expected: bool| {
            assert_eq!(f.state.drawer_state("A"), expected_state);
            assert_eq!(
                f.state.drawer_holds_keyboard("A"),
                expected,
                "{expected_state:?}"
            );
            assert_eq!(f.state.overlay_has_keyboard("A"), expected);
        };
        assert!(f.state.begin_drawer_drag("A"));
        step(DrawerState::Dragging, false);
        f.state.drag_drawer("A", 300.0);
        f.state.end_drawer_drag("A", 0.0);
        step(DrawerState::Opening, true);
        assert!(f.state.begin_drawer_drag("A"));
        step(DrawerState::Dragging, true);
        f.state.end_drawer_drag("A", 3.0);
        f.clock.set(5000.0);
        f.state.step_drawers();
        step(DrawerState::Open, true);
        assert!(f.state.begin_drawer_drag("A"));
        step(DrawerState::Dragging, true);
        f.state.drag_drawer("A", -300.0);
        f.state.end_drawer_drag("A", -3.0);
        step(DrawerState::Closing, false);
        assert!(f.state.begin_drawer_drag("A"));
        step(DrawerState::Dragging, false);
        f.state.move_drawer(
            "A",
            0.0,
            ReleaseMotion {
                from: 0.0,
                duration: 0.0,
                curve: "linear",
            },
        );
        step(DrawerState::Closed, false);
    }

    // An overlay that takes the keyboard: all apps while it holds it, the shade, the overview, the power menu, and the
    // home overlay's holds.
    #[test]
    fn overlays_with_the_keyboard() {
        let f = fixture();
        f.state.set_drawer_metrics("A", phone());
        assert!(!f.state.overlay_has_keyboard("A"));
        assert!(f.state.begin_drawer_drag("A"));
        assert!(
            !f.state.overlay_has_keyboard("A"),
            "a finger pulls it in from closed"
        );
        f.state.open_app_drawer("A");
        assert!(f.state.overlay_has_keyboard("A"));
        assert!(!f.state.overlay_has_keyboard("B"));
        f.state.close_all();
        f.clock.set(5000.0);
        f.state.step_drawers();
        assert!(!f.state.overlay_has_keyboard("A"));
        for set in [
            |state: &ShellState| state.shade_screen.set("A".into()),
            |state: &ShellState| state.recents_screen.set("A".into()),
            |state: &ShellState| state.power_menu_screen.set("A".into()),
            |state: &ShellState| state.hold_keyboard("A", "folder", true),
        ] {
            set(&f.state);
            assert!(f.state.overlay_has_keyboard("A"));
            assert!(!f.state.overlay_has_keyboard("B"));
            f.state.close_all();
            f.state.hold_keyboard("A", "folder", false);
            assert!(!f.state.overlay_has_keyboard("A"));
        }
    }

    #[test]
    fn home_ends_on_the_monitor_focused_as_of_the_event() {
        // A layer with the keyboard closes on B: Hyprland sends focusedmon>>A, activewindowv2 (A's window) and
        // focusedmon>>B in one read; QML's handler runs with focusedMonitor A and leaves home on A (observed in the
        // rig). The adapter's props may already show B when the event is passed on.
        let f = fixture();
        f.state.go_home("A");
        f.hyprland.focused_monitor.set(Some("B".into()));
        f.hyprland.emit_raw(
            Event::ActiveWindowV2 {
                address: Some(Address(0x55d0_c0ff_ee00)),
            },
            Some("A".into()),
        );
        assert!(!f.state.is_home("A"));
        assert_eq!(f.hyprland.event_focused_monitor().as_deref(), Some("B"));
    }

    #[test]
    fn the_shell_target_answers_every_function() {
        let f = fixture();
        let event_loop = EventLoop::new().unwrap();
        let dir = ShortTempDir::new("hsshell").unwrap();
        let server = IpcServer::bind_at(&dir.path().join("ipc.sock")).unwrap();
        let _handler = f.state.register_ipc(&server, &f.settings);
        let path = server.path();
        let info = server.targets();
        assert_eq!(info.len(), 1);
        let signatures: Vec<String> = info[0]
            .functions
            .iter()
            .map(|function| {
                let params: Vec<String> = function
                    .params
                    .iter()
                    .map(|(name, ty)| format!("{name}: {}", ty.name()))
                    .collect();
                format!(
                    "{}({}): {}",
                    function.name,
                    params.join(", "),
                    function.returns.name()
                )
            })
            .collect();
        assert_eq!(
            signatures,
            [
                "drawer(): void",
                "home(): void",
                "toggleHome(): void",
                "recents(): void",
                "shade(panel: string): void",
                "power(): void",
                "lock(): void",
                "close(): void",
                "version(): string",
                "wallpaper(path: string): string",
            ]
        );
        let ok = |function: &str, args: &[&str]| call(&event_loop, &path, "shell", function, args);
        assert_eq!(ok("version", &[]), Ok(IpcValue::String("0.0.1".into())));
        assert_eq!(ok("drawer", &[]), Ok(IpcValue::Void));
        assert_eq!(f.state.drawer_state("A"), DrawerState::Opening);
        assert_eq!(ok("recents", &[]), Ok(IpcValue::Void));
        assert_eq!(f.state.recents_screen.get(), "A");
        assert_eq!(ok("shade", &["quickSettings"]), Ok(IpcValue::Void));
        assert_eq!(
            (f.state.shade_screen.get(), f.state.shade_panel.get()),
            ("A".to_owned(), "quickSettings".to_owned())
        );
        assert_eq!(ok("power", &[]), Ok(IpcValue::Void));
        assert_eq!(f.state.power_menu_screen.get(), "A");
        assert_eq!(ok("close", &[]), Ok(IpcValue::Void));
        assert_eq!(f.state.power_menu_screen.get(), "");
        assert_eq!(ok("home", &[]), Ok(IpcValue::Void));
        assert!(f.state.is_home("A"));
        assert_eq!(ok("toggleHome", &[]), Ok(IpcValue::Void));
        assert!(!f.state.is_home("A"));
        assert_eq!(ok("toggleHome", &[]), Ok(IpcValue::Void));
        assert!(f.state.is_home("A"));
        let locks = Rc::new(RefCell::new(0));
        let counter = locks.clone();
        let _subscription = f
            .state
            .lock_requested
            .connect(move |()| *counter.borrow_mut() += 1);
        assert_eq!(ok("lock", &[]), Ok(IpcValue::Void));
        assert_eq!(*locks.borrow(), 1);
        // wallpaper(path): an absolute path or "".
        assert_eq!(
            ok("wallpaper", &["pictures/a.png"]),
            Ok(IpcValue::String(
                "the wallpaper's path must be absolute".into()
            ))
        );
        assert_eq!(f.settings.wallpaper.get(), "");
        assert_eq!(
            ok("wallpaper", &["/usr/share/backgrounds/a.png"]),
            Ok(IpcValue::String("/usr/share/backgrounds/a.png".into()))
        );
        assert_eq!(f.settings.wallpaper.get(), "/usr/share/backgrounds/a.png");
        assert_eq!(
            ok("wallpaper", &[""]),
            Ok(IpcValue::String("the default wallpaper".into()))
        );
        assert_eq!(f.settings.wallpaper.get(), "");
        assert!(ok("nothing", &[]).is_err());
    }
}
