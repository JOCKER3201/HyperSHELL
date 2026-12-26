// Ported from hyper-shell (Apache-2.0):
//   Modules/Recents/RecentsWindow.qml
// See LICENSES/Apache-2.0.txt.
//
// The overview follows Launcher3's RecentsView, DesktopTaskView, AddDesktopButton, ClearAllButton, AbsSwipeUpHandler
// and TaskViewDragController, and GNOME's workspace scrolling, as the QML file describes them.
//
// PORT: the window's content (everything inside the `PanelWindow`) is `RecentsOverview` on the window's content item,
// so that it also lives in a headless window for the tests; the window binds its keyboard focus, margins and
// visibility to it. Hyprland's toplevels, workspaces and monitors come from the adapter's `clients`, `workspaces` and
// `monitor_places` (docs/SHELL-P3.md section 12, R3); `refresh()` is `refresh_monitors()`, which fetches every model
// again. The `Repeater` of tiles (a `ScriptModel` keyed by the desk's `key`) is a list of `DeskTile`s kept by key, each
// with its index as a prop, inserted among the content's children where the Repeater stands. The `MouseArea` is an
// exclusive `PointHandler` of the left button (its own point tells a finger or a pen from a mouse, which is what the
// passive `touchWatch` answered) and a `WheelHandler`; Qt's `angleDelta` is made from HyperTK's wheel event (a
// wheel's notches; a touchpad's pixels times 12, as Qt's Wayland plugin makes them; Qt's signs, positive up and left,
// and Qt does not undo natural scrolling). Qt's `startDragDistance` is 8 (the QML runtime's, docs/SHELL-P3.md section
// 3). The carried window's flight animates a 0-to-1 fraction with the QML's easing and places the window along the
// straight line (the logic's `Point` is not animatable). The `Binding` of `OverviewGesture.length` saves the value it
// replaces and gives it back when the swipe's phase ends (Qt's `RestoreBindingOrValue`). `Qt.callLater(followSwitch)`
// is the loop's idle callback.
//
// Owner: p3-recents.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::drawer::Sample;
use hyper_shell_logic::core::raise;
use hyper_shell_logic::core::workspace_rules::Range;
use hyper_shell_logic::geometry::{Point, Rect, Size};
use hyper_shell_logic::navigation::gesture::Outcome;
use hyper_shell_logic::recents::motion::{self, CarryOutcome};
use hyper_shell_logic::recents::recents_layout::{
    self, Buttons, Desk, Key, Layout, PendingDesk, Shown, Side, Sides, Window, Workspace,
};
use hyper_shell_logic::recents::transition::{self, Easing as SettleEasing, Settle, Target};
use hypertk::anim::{Easing, Interpolator, PathInterpolator};
use hypertk::core::geom::{Color, Insets, Point as TkPoint, Size as TkSize, Transform};
use hypertk::handlers::{PointEvent, WheelEvent};
use hypertk::input::{
    Button, Buttons as TkButtons, CursorShape, DeviceClass, DeviceSet, KeyState, Keysym,
};
use hypertk::text::Weight;
use hypertk::{
    Anchors, Anim, Animation, CaptureView, ClippingRectangle, HoverHandler, Item,
    KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions, Memo, ParallelAnimation,
    PauseAnimation, PointHandler, Prop, PropertyAnimation, Rectangle, Screen, ScriptAction,
    SequentialAnimation, Shadow, Signal, TapHandler, Text, Timer, WheelHandler,
};
use hypertk_svc_hyprland::Event;

use crate::context::Shell;
use crate::core::now_ms;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::core::shell_state::ShellState;
use crate::core::theme::Theme;
use crate::recents::desk_tile::{DeskTile, tint};
use crate::recents::overview_gesture::OverviewGesture;
use crate::recents::recents::Recents;
use crate::recents::spring::Spring;
use crate::recents::thumbnails::{Thumbnail, Thumbnails};
use crate::services::hyprland::{CANCEL_LONG_PRESS_DISPATCH, HyprlandState};
use crate::widgets::icon::{self, CallLater, Icon};
use crate::widgets::wallpaper_view::WallpaperView;

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// The namespace of the windows.
pub const NAMESPACE: &str = "hyper-shell:recents";

/// Qt's `startDragDistance` under the QML runtime (Android's TOUCH_SLOP; docs/SHELL-P3.md section 3).
pub const START_DRAG_DISTANCE: f64 = 8.0;

/// The long press that picks a window up (ViewConfiguration's 400 ms).
pub const LONG_PRESS_MS: u64 = 400;

/// Where the tiles stand among the content's children: after the backdrop and the pointer area (the `Repeater`).
const TILE_BASE: usize = 2;

/// A window of `windowList`: Hyprland's client (`Window` for `Layout.desks`) placed in the area windows get on this
/// screen (`at - monitor origin - area origin`, `size`), with its app id (`class`) and title.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowEntry {
    pub window: Window,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub app_id: String,
    pub title: String,
}

/// A desk as the tiles draw it: `Layout.desks(...)`'s desk with its windows' entries, bottom to top as `desk.windows`.
#[derive(Clone, Debug, PartialEq)]
pub struct DeskEntry {
    pub desk: Desk,
    pub windows: Vec<WindowEntry>,
}

/// A window closed or sent to another desk from the overview, kept out of a tile until Hyprland has dealt with it:
/// `key` the desk it left or "*" for every desk, `until` when to show it again (ms, `core::now_ms`).
#[derive(Clone, Debug, PartialEq)]
pub struct HiddenWindow {
    pub key: String,
    pub until: f64,
}

/// `phase`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecentsPhase {
    #[default]
    Closed,
    /// A finger drags the running desk.
    Gesture,
    /// After it lifted.
    Settling,
    /// Opening by itself (a key or a command).
    Opening,
    Open,
    /// A tile grows into the screen.
    Launching,
    /// A swipe that went home shrinks the running desk over the desktop coming in.
    Homing,
    /// The overview fades out.
    Closing,
}

impl RecentsPhase {
    /// The QML's name (`recents state`): "closed", "gesture", "settling", "opening", "open", "launching", "homing",
    /// "closing".
    pub fn name(self) -> &'static str {
        match self {
            RecentsPhase::Closed => "closed",
            RecentsPhase::Gesture => "gesture",
            RecentsPhase::Settling => "settling",
            RecentsPhase::Opening => "opening",
            RecentsPhase::Open => "open",
            RecentsPhase::Launching => "launching",
            RecentsPhase::Homing => "homing",
            RecentsPhase::Closing => "closing",
        }
    }
}

/// `pointerState.mode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerMode {
    /// `""`: the press has not moved far enough yet.
    #[default]
    Undecided,
    Scroll,
    Dismiss,
    /// A mouse's drag that is no window's.
    None,
    /// A window is picked up.
    Carry,
}

/// `pointerState`: a finger or a mouse button down on the overview (positions in the window, times in ms).
pub struct PointerState {
    pub start_x: Prop<f64>,
    pub start_y: Prop<f64>,
    pub start_scroll: Prop<f64>,
    /// `pressed`: the tile under the press, -1 for none.
    pub pressed: Prop<i64>,
    /// `pressedWindow`: the window under the press, "" for none.
    pub pressed_window: Prop<String>,
    /// `finger`: a finger's or a pen's press (a mouse only clicks and carries windows).
    pub finger: Prop<bool>,
    pub mode: Prop<PointerMode>,
    /// `carriedFrom`: the carried window's desk, -1 for none.
    pub carried_from: Prop<i64>,
    /// `carried`: the carried window's address, "" for none.
    pub carried: Prop<String>,
    pub grip: Prop<Point>,
    pub carried_size: Prop<Size>,
    pub position: Prop<Point>,
    /// `dropIndex`: the desk the carried window would go to, -1 for none.
    pub drop_index: Prop<i64>,
    pub pick_top: Prop<f64>,
    pub flying: Prop<bool>,
    pub flight_close: Prop<f64>,
    /// `closeProgress`: `Motion.carryCloseProgress` while a finger carries, the kept value in flight.
    pub close_progress: Memo<f64>,
    /// `blocked`: not open, clearing or flying.
    pub blocked: Memo<bool>,
    /// `tracking`: a press this pointer took: one ignored while the overview settled moves and lifts for nothing.
    pub tracking: Prop<bool>,
    /// `caughtRow`: the press stopped the row while it scrolled or settled: its lift only stops it, as a touch on
    /// Launcher3's moving RecentsView only catches it (no task opens).
    pub caught_row: Prop<bool>,
    /// `edgeDirection`: 1 near the left edge (`dp(72)`), -1 near the right one, 0 elsewhere.
    pub edge_direction: Memo<i32>,
    /// `edgeDepth`: 0 to 1.
    pub edge_depth: Memo<f64>,
}

/// The overview's window on one screen: overlay layer, all anchors with margins to the area windows get (rounded),
/// exclusive zone -1, namespace `hyper-shell:recents`, transparent, the whole window taking input; keyboard exclusive
/// while open and neither launching nor closing, on demand while it hands the keyboard back, else none; mapped while
/// open or not closed.
pub struct RecentsWindow {
    pub window: LayerWindow,
    #[allow(
        dead_code,
        reason = "the window's profile (the per-screen Scope's ScreenProfile), shared with its content"
    )]
    pub profile: Rc<ScreenProfile>,
    /// Everything the window shows and does.
    pub overview: Rc<RecentsOverview>,
}

impl RecentsWindow {
    /// The window of a screen (with its own profile; the per-screen `Scope` of Recents.qml).
    pub fn new(
        shell: &Shell,
        store: &Rc<Recents>,
        screen: &Screen,
    ) -> Result<Rc<RecentsWindow>, hypertk::Error> {
        let profile = ScreenProfile::new(shell, ScreenInfo::from_screen(screen));
        let window = LayerWindow::new(
            shell.app(),
            LayerWindowOptions {
                layer: Layer::Overlay,
                anchors: Anchors::ALL,
                size: TkSize::new(0.0, 0.0),
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::None,
                namespace: NAMESPACE.to_owned(),
                output: Some(profile.screen.name.clone()),
                ..LayerWindowOptions::default()
            },
        )?;
        window.color().set(Color::TRANSPARENT);
        // The whole window takes input.
        window.input_region().set(None);
        let overview = RecentsOverview::new(shell, store, profile.clone(), &window.content_item());
        {
            let keyboard = overview.keyboard.clone();
            window.props().keyboard.bind(move || keyboard.get());
        }
        {
            // Over the area windows get: the panel and the dock stay in sight and usable.
            let (area, screen) = (overview.area.clone(), profile.screen.clone());
            window.props().margins.bind(move || {
                let area = area.get();
                let (width, height) = (screen.width.get(), screen.height.get());
                Insets {
                    left: area.x.round() as f32,
                    top: area.y.round() as f32,
                    right: (width - area.x - area.width).round() as f32,
                    bottom: (height - area.y - area.height).round() as f32,
                }
            });
        }
        {
            let shown = overview.shown.clone();
            window.visible().bind(move || shown.get());
        }
        Ok(Rc::new(RecentsWindow {
            window,
            profile,
            overview,
        }))
    }

    pub fn close(&self) {
        self.window.close();
    }
}

/// The tiles in the desks' order (compared by identity), for the bindings that read them.
#[derive(Clone, Default)]
struct TileList(Vec<Rc<DeskTile>>);

impl PartialEq for TileList {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len() && self.0.iter().zip(&other.0).all(|(a, b)| Rc::ptr_eq(a, b))
    }
}

/// A tile with its index (the Repeater's `index`).
#[derive(Clone)]
struct TileSlot {
    key: String,
    tile: Rc<DeskTile>,
    index: Prop<i64>,
}

/// `carryFlight`'s properties: the window flown, the desk it goes to (none: it is closed), the desk it left.
#[derive(Default)]
struct Flight {
    address: String,
    desk: Option<DeskEntry>,
    from: String,
}

/// The curve of a settling (`runSettle`'s easing names).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Curve {
    Emphasized,
    AccelerateDecelerate,
    Overshoot,
    Launch,
    Decelerate,
}

impl From<SettleEasing> for Curve {
    fn from(easing: SettleEasing) -> Curve {
        match easing {
            SettleEasing::Emphasized => Curve::Emphasized,
            SettleEasing::AccelerateDecelerate => Curve::AccelerateDecelerate,
            SettleEasing::Overshoot => Curve::Overshoot,
            SettleEasing::Decelerate => Curve::Decelerate,
        }
    }
}

/// `{to, duration, easing}` of `runSettle`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Timing {
    to: f64,
    duration: f64,
    curve: Curve,
}

impl From<Settle> for Timing {
    fn from(settle: Settle) -> Timing {
        Timing {
            to: settle.to,
            duration: settle.duration,
            curve: settle.easing.into(),
        }
    }
}

/// The interpolator of a settling's curve (`runSettle`): emphasized → the `EMPHASIZED` Bézier spline,
/// accelerateDecelerate → InOutSine, overshoot → OutBack 1.2, launch → OutCubic, otherwise OutQuad.
fn curve_interpolator(curve: Curve) -> Interpolator {
    match curve {
        Curve::Emphasized => {
            let points: Vec<f32> = transition::EMPHASIZED.iter().map(|&v| v as f32).collect();
            PathInterpolator::from_qml_bezier_curve(&points)
                .map(Interpolator::from)
                .unwrap_or_else(|_| Interpolator::from(Easing::OutCubic))
        }
        Curve::AccelerateDecelerate => Easing::InOutSine.into(),
        Curve::Overshoot => Easing::OutBack { overshoot: 1.2 }.into(),
        Curve::Launch => Easing::OutCubic.into(),
        Curve::Decelerate => Easing::OutQuad.into(),
    }
}

/// QML's `wheel.angleDelta` of a HyperTK wheel event (eighths of a degree, positive upwards or to the left; Qt keeps
/// natural scrolling's signs): a wheel's notches, else a touchpad's pixels times 12 (Qt's Wayland plugin).
pub fn qt_angle_delta(event: &WheelEvent) -> (f64, f64) {
    let (mut x, mut y) = if event.angle_delta != (0, 0) {
        (
            -f64::from(event.angle_delta.0),
            f64::from(event.angle_delta.1),
        )
    } else {
        (
            -12.0 * f64::from(event.pixel_delta.x),
            12.0 * f64::from(event.pixel_delta.y),
        )
    };
    if event.inverted {
        x = -x;
        y = -y;
    }
    (x, y)
}

/// An add-desk button (AddDesktopButton).
#[allow(
    dead_code,
    reason = "kept with the overview: the elements and handlers live as long as it"
)]
struct AddButton {
    side: Side,
    item: Rectangle,
    hover: HoverHandler,
}

/// What RecentsWindow.qml's `PanelWindow` holds, on the window's content item: the desks' state, the transition, the
/// tiles, the buttons, the carried window and the pointer and keys. The window binds its keyboard focus to
/// `keyboard` and its margins to `area`.
#[allow(
    dead_code,
    reason = "RecentsWindow.qml's properties are the contract's public items (the bindings hold their handles, the \
              tests read the fields); the elements and handlers are kept with the overview"
)]
pub struct RecentsOverview {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `screenName`.
    pub screen_name: String,
    /// `open`: `ShellState.recentsScreen === screenName`.
    pub open: Memo<bool>,
    /// `dp`: `profile.pxPerDp`.
    pub dp: Memo<f64>,
    /// `windowRadius`: `HyprlandDecoration.rounding` when known, else `dp * 16`.
    pub window_radius: Memo<f64>,
    /// `area`: `profile.workArea`.
    pub area: Memo<Rect>,
    /// `activeWorkspaceId`: the monitor's active workspace, -1 for none.
    pub active_workspace_id: Memo<i64>,
    /// `workspaceList` (the store's).
    pub workspace_list: Memo<Vec<Workspace>>,
    /// `windowList`.
    pub window_list: Memo<Vec<WindowEntry>>,
    /// `pending`: the store's resolved desks of this screen.
    pub pending: Memo<Vec<PendingDesk>>,
    /// `dismissedDesks`.
    pub dismissed_desks: Prop<Vec<String>>,
    /// `desks`: `Layout.desks(workspaceList, windowList, screenName, activeWorkspaceId, pending, dismissedDesks)`.
    pub desks: Memo<Vec<DeskEntry>>,
    /// `currentIndex`.
    pub current_index: Memo<usize>,
    /// `clearAllSize`.
    pub clear_all_size: Memo<Size>,
    /// `deskRange`: `WorkspaceRules.range(screenName)`.
    pub desk_range: Memo<Option<Range>>,
    /// `rightDeskId`, `leftDeskId`: 0 for none.
    pub right_desk_id: Memo<i64>,
    pub left_desk_id: Memo<i64>,
    /// `result`: `Layout.layout(...)`.
    pub result: Memo<Layout>,
    /// `scrollValue`.
    pub scroll_value: Memo<f64>,
    pub phase: Prop<RecentsPhase>,
    pub anchor_key: Prop<String>,
    pub anchor_id: Prop<i64>,
    pub frozen_anchor: Prop<Option<Rect>>,
    pub follow_current: Prop<bool>,
    pub anchor_index: Memo<usize>,
    pub anchor_rect: Memo<Rect>,
    /// `progress`, `resist`, `attach`, `shift`, `chrome`, `contentOpacity`.
    pub progress: Prop<f64>,
    pub resist: Prop<f64>,
    pub attach: Prop<f64>,
    pub shift: Prop<f64>,
    pub chrome: Prop<f64>,
    pub content_opacity: Prop<f64>,
    /// `revealed`.
    pub revealed: Prop<bool>,
    /// `hiddenWindows`: address → why and until when.
    pub hidden_windows: Prop<BTreeMap<String, HiddenWindow>>,
    /// `anchorPictured`.
    pub anchor_pictured: Memo<bool>,
    /// `maxShift`, `dragLength`.
    pub max_shift: Memo<f64>,
    pub drag_length: Memo<f64>,
    pub launch_workspace: Prop<i64>,
    pub launch_window: Prop<String>,
    pub launch_pending: Prop<Option<PendingDesk>>,
    pub hand_back_on_demand: Prop<bool>,
    pub moved_windows: Prop<bool>,
    pub switched_desks: Prop<bool>,
    pub wheel_desk_id: Prop<i64>,
    pub wheel_remainder: Prop<f64>,
    pub wheel_kept: Prop<Vec<String>>,
    pub clearing: Prop<bool>,
    pub spawn_key: Prop<String>,
    /// `focusIndex`: -1 the add-desk button, a tile's index, `desks.length` the left add-desk button, more Clear all.
    pub focus_index: Prop<i64>,
    pub keyboard_used: Prop<bool>,
    pub adding_side: Prop<Option<Side>>,
    pub add_alpha: Prop<f64>,
    /// `WlrLayershell.keyboardFocus`.
    pub keyboard: Memo<KeyboardInteractivity>,
    /// `opened`: the tiles go straight to their places.
    pub opened: Signal<()>,
    /// `pointerState`.
    pub pointer: PointerState,
    /// `scroller`.
    pub scroller: Rc<Spring>,
    /// The tiles, in the desks' order.
    pub tiles: RefCell<Vec<Rc<DeskTile>>>,
    shell: Shell,
    store: Weak<Recents>,
    this: Weak<RecentsOverview>,
    /// `visible`: `open || phase !== "closed"`.
    shown: Memo<bool>,
    /// The window's size (`width`, `height`).
    view_width: Memo<f64>,
    view_height: Memo<f64>,
    hyprland: Rc<HyprlandState>,
    shell_state: Rc<ShellState>,
    gesture: Rc<OverviewGesture>,
    thumbnails: Rc<Thumbnails>,
    /// The store's `allPending()`, tracked.
    all_pending: Memo<Vec<PendingDesk>>,
    /// The tiles as a prop, for `anchorPictured`.
    tile_list: Prop<TileList>,
    slots: RefCell<Vec<TileSlot>>,
    touch: Item,
    pointer_handler: PointHandler,
    wheel: WheelHandler,
    backdrop: ClippingRectangle,
    wallpaper: Rc<WallpaperView>,
    add_buttons: Vec<AddButton>,
    clear_all_button: Rectangle,
    clear_all_label: Text,
    clear_all_hover: HoverHandler,
    scrim: Rectangle,
    empty_text: Text,
    carried_copy: Item,
    carried_picture: ClippingRectangle,
    carried_capture: CaptureView,
    carried_thumbnail: RefCell<Option<Thumbnail>>,
    lift: Prop<f64>,
    copy_fade: Prop<f64>,
    shrink: Prop<f64>,
    samples: RefCell<Vec<Sample>>,
    flight: RefCell<Flight>,
    flight_fraction: Prop<f64>,
    flight_from: Cell<Point>,
    flight_to: Cell<Point>,
    settle_animation: ParallelAnimation,
    progress_animation: PropertyAnimation<f64>,
    shift_animation: PropertyAnimation<f64>,
    resist_animation: PropertyAnimation<f64>,
    attach_animation: PropertyAnimation<f64>,
    chrome_animation: PropertyAnimation<f64>,
    home_shrink: PropertyAnimation<f64>,
    fade_animation: PropertyAnimation<f64>,
    add_fade: SequentialAnimation,
    carry_flight: SequentialAnimation,
    lift_animation: PropertyAnimation<f64>,
    edge_scroll: Timer,
    hidden_prune: Timer,
    long_press: Timer,
    home_fade_timer: Timer,
    reveal_timer: Timer,
    reveal_ticks: Cell<u32>,
    focus_timer: Timer,
    refuse_timer: Timer,
    close_all_timer: Timer,
    wheel_guard: Timer,
    /// The `Binding` of `OverviewGesture.length`: the value it replaced while active.
    gesture_binding: RefCell<Option<f64>>,
    follow_switch_later: CallLater,
}

fn timer(ms: u64) -> Timer {
    Timer::with_interval(Duration::from_millis(ms))
}

fn duration_of(ms: f64) -> Duration {
    Duration::from_secs_f64(ms.max(0.0) / 1000.0)
}

impl RecentsOverview {
    /// The overview on a window's content item (`root`), with the module's store.
    pub fn new(
        shell: &Shell,
        store: &Rc<Recents>,
        profile: Rc<ScreenProfile>,
        root: &Item,
    ) -> Rc<RecentsOverview> {
        let overview = Rc::new_cyclic(|this| {
            RecentsOverview::build(shell, store, profile, root, this.clone())
        });
        overview.connect();
        overview.sync_tiles();
        overview
    }

    #[allow(
        clippy::too_many_lines,
        reason = "RecentsWindow.qml's properties and items, in its order"
    )]
    fn build(
        shell: &Shell,
        store: &Rc<Recents>,
        profile: Rc<ScreenProfile>,
        root: &Item,
        this: Weak<RecentsOverview>,
    ) -> RecentsOverview {
        let theme = shell.theme.clone();
        let hyprland = shell.services.hyprland.clone();
        let shell_state = shell.shell_state.clone();
        let screen_name = profile.screen.name.clone();
        let screen = profile.screen.clone();
        let decoration = shell.hyprland_decoration.clone();

        let view_width = cloned!(root => Memo::new(move || f64::from(root.width.get())));
        let view_height = cloned!(root => Memo::new(move || f64::from(root.height.get())));
        let open = cloned!(shell_state, screen_name => Memo::new(move || {
            shell_state.recents_screen.with(|on| *on == screen_name)
        }));
        let dp = cloned!(profile => Memo::new(move || profile.px_per_dp.get()));
        // The windows' corners in the tiles, as the windows have them on the desk: Hyprland's decoration:rounding,
        // 16 dp while that is unknown.
        let window_radius = cloned!(decoration, dp => Memo::new(move || {
            let rounding = decoration.rounding.get();
            if rounding >= 0.0 { rounding } else { dp.get() * 16.0 }
        }));
        let area = cloned!(profile => Memo::new(move || profile.work_area.get()));
        let monitor_place = cloned!(hyprland, screen_name => Memo::new(move || {
            hyprland
                .monitor_places
                .with(|places| places.iter().find(|place| place.name == screen_name).cloned())
        }));
        let active_workspace_id = cloned!(monitor_place => Memo::new(move || {
            monitor_place.with(|place| place.as_ref().map_or(-1, |place| place.active_workspace))
        }));
        let workspace_list = store.workspace_list.clone();
        // Hyprland's windows with their places in the area windows get on this screen.
        let window_list = cloned!(hyprland, monitor_place, area => Memo::<Vec<WindowEntry>>::new(move || {
            let Some(monitor) = monitor_place.get() else {
                return Vec::new();
            };
            let area = area.get();
            hyprland.clients.with(|clients| {
                clients
                    .iter()
                    .map(|client| WindowEntry {
                        window: Window {
                            address: client.address.clone(),
                            workspace: client.workspace,
                            hidden: client.hidden,
                            floating: client.floating,
                            fullscreen: client.fullscreen,
                            focus_history_id: Some(client.focus_history_id),
                        },
                        x: client.at.0 - monitor.x - area.x,
                        y: client.at.1 - monitor.y - area.y,
                        width: client.size.0,
                        height: client.size.1,
                        app_id: client.class.clone(),
                        title: client.title.clone(),
                    })
                    .collect()
            })
        }));
        let resolved = store.resolved_desks.clone();
        let pending = cloned!(resolved, screen_name => Memo::new(move || {
            resolved.with(|all| all.get(&screen_name).cloned().unwrap_or_default())
        }));
        let all_pending = cloned!(resolved => Memo::new(move || {
            resolved.with(|all| all.values().flatten().cloned().collect::<Vec<_>>())
        }));
        let dismissed_desks: Prop<Vec<String>> = Prop::new(Vec::new());
        let desks = cloned!(workspace_list, window_list, screen_name, active_workspace_id, pending, dismissed_desks => Memo::<Vec<DeskEntry>>::new(move || {
            let entries = window_list.get();
            let windows: Vec<Window> = entries.iter().map(|entry| entry.window.clone()).collect();
            let desks = recents_layout::desks(
                &workspace_list.get(),
                &windows,
                &screen_name,
                active_workspace_id.get(),
                &pending.get(),
                &dismissed_desks.get(),
            );
            desks
                .into_iter()
                .map(|desk| DeskEntry {
                    windows: desk
                        .windows
                        .iter()
                        .filter_map(|window| entries.iter().find(|entry| entry.window.address == window.address).cloned())
                        .collect(),
                    desk,
                })
                .collect()
        }));
        let current_index = cloned!(desks => Memo::new(move || {
            desks.with(|desks| desks.iter().position(|desk| desk.desk.current).unwrap_or(0))
        }));

        // Clear all's label, measured for its size.
        let clear_all_label = icon::text(shell);
        clear_all_label.text.set("Clear all".to_owned());
        clear_all_label
            .font_size
            .bind(cloned!(dp => move || icon::pixel_size(dp.get() * 14.0)));
        clear_all_label.font_weight.set(icon::MEDIUM);
        let clear_all_size = {
            let implicit = clear_all_label.implicit_width.clone();
            cloned!(dp, profile => Memo::new(move || {
                Size::new(
                    f64::from(implicit.get()) + dp.get() * 48.0,
                    dp.get() * if profile.touch_first.get() { 48.0 } else { 40.0 },
                )
            }))
        };
        let rules = store.workspace_rules.clone();
        let desk_range =
            cloned!(rules, screen_name => Memo::new(move || rules.range(&screen_name)));
        let side_id = |side: Side| {
            cloned!(desks, workspace_list, all_pending, desk_range => Memo::new(move || {
                let ids: Vec<i64> = desks.with(|desks| desks.iter().map(|desk| desk.desk.id).collect());
                recents_layout::side_desk_id(
                    &ids,
                    &workspace_list.get(),
                    &all_pending.get(),
                    side,
                    desk_range.get().as_ref(),
                )
            }))
        };
        let right_desk_id = side_id(Side::Right);
        let left_desk_id = side_id(Side::Left);
        let result = cloned!(profile, view_width, view_height, area, desks, dp, clear_all_size, left_desk_id, right_desk_id => Memo::new(move || {
            let area = area.get();
            recents_layout::layout(
                profile.large_screen.get(),
                &Size::new(view_width.get(), view_height.get()),
                &Size::new(area.width, area.height),
                desks.with(Vec::len),
                dp.get(),
                profile.metrics.with(|metrics| metrics.smallest_dp),
                Some(&Buttons {
                    clear_all: clear_all_size.get(),
                }),
                Some(&Sides {
                    left: left_desk_id.get() > 0,
                    right: right_desk_id.get() > 0,
                }),
            )
        }));
        let scroller = Spring::new();
        scroller.use_spring(motion::SCROLL);
        let scroll_value = scroller.value.read_only();

        let phase = Prop::new(RecentsPhase::Closed);
        let anchor_key = Prop::new(String::new());
        let anchor_id = Prop::new(0);
        let frozen_anchor: Prop<Option<Rect>> = Prop::new(None);
        let follow_current = Prop::new(false);
        let anchor_index = cloned!(follow_current, current_index, desks, anchor_key, anchor_id => Memo::new(move || {
            if follow_current.get() {
                return current_index.get();
            }
            let key = anchor_key.get();
            let id = anchor_id.get();
            desks.with(|desks| {
                desks
                    .iter()
                    .position(|desk| desk.desk.key == key)
                    .or_else(|| desks.iter().position(|desk| desk.desk.id == id))
            })
            .unwrap_or_else(|| current_index.get())
        }));
        let anchor_rect = cloned!(frozen_anchor, result, anchor_index, scroll_value, view_width, view_height => Memo::new(move || {
            if let Some(frozen) = frozen_anchor.get() {
                return frozen;
            }
            match result.with(|result| result.tiles.get(anchor_index.get()).copied()) {
                Some(tile) => Rect::new(tile.x + scroll_value.get(), tile.y, tile.width, tile.height),
                None => Rect::new(0.0, 0.0, view_width.get(), view_height.get()),
            }
        }));
        let progress = Prop::new(0.0);
        let resist = Prop::new(0.0);
        let attach = Prop::new(1.0);
        let shift = Prop::new(0.0);
        let chrome = Prop::new(0.0);
        let content_opacity = Prop::new(1.0);
        let revealed = Prop::new(false);
        let hidden_windows: Prop<BTreeMap<String, HiddenWindow>> = Prop::new(BTreeMap::new());
        let tile_list: Prop<TileList> = Prop::new(TileList::default());
        let anchor_pictured = cloned!(tile_list, anchor_index => Memo::new(move || {
            tile_list.with(|tiles| {
                !tiles.0.is_empty() && tiles.0.get(anchor_index.get()).is_some_and(|tile| tile.pictured.get())
            })
        }));
        let drag_length = cloned!(view_height, anchor_rect, screen, area => Memo::new(move || {
            let anchor = anchor_rect.get();
            let area = area.get();
            transition::drag_length(
                view_height.get(),
                anchor.y + anchor.height,
                screen.height.get() - area.y - area.height,
            )
        }));
        let max_shift = cloned!(screen, drag_length => Memo::new(move || {
            transition::max_shift(screen.height.get(), drag_length.get())
        }));
        let launch_workspace = Prop::new(0);
        let launch_window = Prop::new(String::new());
        let launch_pending: Prop<Option<PendingDesk>> = Prop::new(None);
        let hand_back_on_demand = Prop::new(false);
        let moved_windows = Prop::new(false);
        let switched_desks = Prop::new(false);
        let wheel_desk_id = Prop::new(0);
        let wheel_remainder = Prop::new(0.0);
        let wheel_kept: Prop<Vec<String>> = Prop::new(Vec::new());
        let clearing = Prop::new(false);
        let spawn_key = Prop::new(String::new());
        let focus_index = Prop::new(0);
        let keyboard_used = Prop::new(false);
        let adding_side: Prop<Option<Side>> = Prop::new(None);
        let add_alpha = Prop::new(1.0);
        let keyboard = cloned!(open, phase, hand_back_on_demand => Memo::new(move || {
            let phase = phase.get();
            if open.get() && phase != RecentsPhase::Launching && phase != RecentsPhase::Closing {
                KeyboardInteractivity::Exclusive
            } else if hand_back_on_demand.get() {
                KeyboardInteractivity::OnDemand
            } else {
                KeyboardInteractivity::None
            }
        }));
        let shown = cloned!(open, phase => Memo::new(move || open.get() || phase.get() != RecentsPhase::Closed));

        // pointerState
        let mode = Prop::new(PointerMode::Undecided);
        let finger = Prop::new(true);
        let start_y = Prop::new(0.0);
        let position = Prop::new(Point::default());
        let pick_top = Prop::new(0.0);
        let carried_size = Prop::new(Size::default());
        let flying = Prop::new(false);
        let flight_close = Prop::new(0.0);
        let close_progress = cloned!(flying, flight_close, mode, finger, start_y, position, pick_top, carried_size => Memo::new(move || {
            if flying.get() {
                flight_close.get()
            } else if mode.get() == PointerMode::Carry && finger.get() {
                motion::carry_close_progress(
                    start_y.get() - position.with(|p| p.y),
                    pick_top.get() + carried_size.with(|s| s.height),
                )
            } else {
                0.0
            }
        }));
        let blocked = cloned!(phase, clearing, flying => Memo::new(move || {
            phase.get() != RecentsPhase::Open || clearing.get() || flying.get()
        }));
        let edge_zone = cloned!(dp => Memo::new(move || dp.get() * 72.0));
        let edge_direction = cloned!(mode, flying, position, edge_zone, view_width => Memo::new(move || {
            if mode.get() != PointerMode::Carry || flying.get() {
                return 0;
            }
            let x = position.with(|p| p.x);
            if x < edge_zone.get() {
                1
            } else if x > view_width.get() - edge_zone.get() {
                -1
            } else {
                0
            }
        }));
        let edge_depth = cloned!(edge_direction, position, edge_zone, view_width => Memo::new(move || {
            let x = position.with(|p| p.x);
            match edge_direction.get() {
                d if d > 0 => 1.0 - x / edge_zone.get(),
                d if d < 0 => 1.0 - (view_width.get() - x) / edge_zone.get(),
                _ => 0.0,
            }
        }));
        let carried = Prop::new(String::new());
        let drop_index = Prop::new(-1);
        let pointer = PointerState {
            start_x: Prop::new(0.0),
            start_y,
            start_scroll: Prop::new(0.0),
            pressed: Prop::new(-1),
            pressed_window: Prop::new(String::new()),
            finger,
            mode,
            carried_from: Prop::new(-1),
            carried: carried.clone(),
            grip: Prop::new(Point::default()),
            carried_size,
            position,
            drop_index: drop_index.clone(),
            pick_top,
            flying,
            flight_close,
            close_progress,
            blocked,
            tracking: Prop::new(false),
            caught_row: Prop::new(false),
            edge_direction,
            edge_depth,
        };

        // keys: the item the keys are on; shown at once, not faded in, when revealed (a fade would show the real
        // windows through it).
        let item = Item::new();
        item.set_debug_name("RecentsWindow.keys");
        root.add_child(&item);
        item.anchors().fill(Some(root));
        item.opacity
            .bind(cloned!(revealed, content_opacity => move || {
                if revealed.get() { content_opacity.get() as f32 } else { 0.0 }
            }));

        // The backdrop: the wallpaper where it lies behind the area windows get; opaque, so the real windows never
        // show through.
        let backdrop = ClippingRectangle::new();
        item.add_child(&backdrop);
        backdrop.anchors().fill(Some(&item));
        backdrop
            .radius
            .bind(cloned!(profile => move || profile.cutout_radius.get() as f32));
        backdrop
            .color
            .bind(cloned!(theme => move || theme.surface.get()));
        let wallpaper = WallpaperView::new(shell);
        backdrop.add_child(&wallpaper.item);
        {
            let settings = shell.settings.clone();
            wallpaper
                .item
                .visible
                .bind(move || settings.draw_wallpaper.get());
        }
        wallpaper
            .item
            .x
            .bind(cloned!(area => move || -area.get().x as f32));
        wallpaper
            .item
            .y
            .bind(cloned!(area => move || -area.get().y as f32));
        wallpaper
            .item
            .width
            .bind(cloned!(screen => move || screen.width.get() as f32));
        wallpaper
            .item
            .height
            .bind(cloned!(screen => move || screen.height.get() as f32));

        // Presses anywhere (the MouseArea `touch`).
        let touch = Item::new();
        touch.set_debug_name("RecentsWindow.touch");
        item.add_child(&touch);
        touch.anchors().fill(Some(&item));
        let pointer_handler = PointHandler::new(&touch);
        pointer_handler.exclusive.set(true);
        pointer_handler.accepted_devices.set(DeviceSet::ALL);
        pointer_handler
            .accepted_buttons
            .set(TkButtons::default().with(Button::Primary));
        let wheel = WheelHandler::new(&touch);
        wheel
            .accepted_devices
            .set(DeviceSet::of(DeviceClass::Mouse) | DeviceSet::of(DeviceClass::TouchPad));

        // The add-desk buttons (AddDesktopButton: 56 dp, a 10 dp padding around the icon, the outline as its focus
        // border), at the row's ends.
        let mut add_buttons = Vec::new();
        for side in [Side::Right, Side::Left] {
            let button = Rectangle::new();
            item.add_child(&button);
            let at_right = side == Side::Right;
            let rect = cloned!(result => Memo::new(move || {
                result.with(|result| if at_right { result.add_desk } else { result.add_desk_left })
            }));
            let focused = cloned!(keyboard_used, focus_index, desks => Memo::new(move || {
                let at = if at_right { -1 } else { desks.with(Vec::len) as i64 };
                keyboard_used.get() && focus_index.get() == at
            }));
            button
                .opacity
                .bind(cloned!(chrome, adding_side, add_alpha => move || {
                    let alpha = if adding_side.get() == Some(side) { add_alpha.get() } else { 1.0 };
                    (chrome.get() * alpha) as f32
                }));
            {
                let opacity = button.opacity.clone();
                button
                    .visible
                    .bind(cloned!(desks, right_desk_id, left_desk_id => move || {
                        let id = if at_right { right_desk_id.get() } else { left_desk_id.get() };
                        !desks.with(Vec::is_empty) && id > 0 && opacity.get() > 0.0
                    }));
            }
            button.x.bind(
                cloned!(rect, scroll_value => move || (rect.get().x + scroll_value.get()) as f32),
            );
            button.y.bind(cloned!(rect => move || rect.get().y as f32));
            button
                .width
                .bind(cloned!(rect => move || rect.get().width as f32));
            button
                .height
                .bind(cloned!(rect => move || rect.get().height as f32));
            button
                .radius
                .bind(cloned!(button => move || button.width.get() / 2.0));
            let hover_area = Item::new();
            button.add_child(&hover_area);
            hover_area.anchors().fill(Some(&button));
            hover_area
                .enabled
                .bind(cloned!(phase => move || phase.get() == RecentsPhase::Open));
            let hover = HoverHandler::new(&hover_area);
            hover.cursor_shape.set(Some(CursorShape::Pointer));
            {
                let hovered = hover.hovered.clone();
                button.color.bind(cloned!(theme => move || {
                    if hovered.get() {
                        tint(theme.surface_container_high.get(), Theme::with_alpha(theme.surface_text.get(), 0.08))
                    } else {
                        theme.surface_container_high.get()
                    }
                }));
            }
            button.border_width.bind(cloned!(focused, dp => move || {
                if focused.get() { (dp.get() * 3.0) as f32 } else { 0.0 }
            }));
            button
                .border_color
                .bind(cloned!(theme => move || theme.outline.get()));
            let plus = Icon::new(shell);
            button.add_child(&plus.item);
            plus.item.anchors().center_in(Some(&button));
            plus.name.set("add".to_owned());
            plus.size.bind(cloned!(button, dp => move || {
                f64::from(button.width.get()) - dp.get() * 20.0
            }));
            plus.color
                .bind(cloned!(theme => move || theme.surface_text.get()));
            let tap = TapHandler::new(&hover_area);
            {
                let this = this.clone();
                hover_area.scope().add(tap.tapped.connect(move |_| {
                    if let Some(overview) = this.upgrade() {
                        overview.add_desk(side);
                    }
                }));
            }
            button.scope().on_drop(move || drop(plus));
            add_buttons.push(AddButton {
                side,
                item: button,
                hover,
            });
        }

        // Clear all (ClearAllButton), above the row in its middle, where it stays as the row scrolls.
        let clear_all_button = Rectangle::new();
        item.add_child(&clear_all_button);
        let clear_focused = cloned!(keyboard_used, focus_index, desks => Memo::new(move || {
            let count = desks.with(Vec::len) as i64;
            keyboard_used.get() && focus_index.get() > count && count > 0
        }));
        {
            let opacity = clear_all_button.opacity.clone();
            clear_all_button
                .visible
                .bind(cloned!(desks => move || !desks.with(Vec::is_empty) && opacity.get() > 0.0));
        }
        clear_all_button
            .x
            .bind(cloned!(result => move || result.with(|r| r.clear_all.x) as f32));
        clear_all_button
            .y
            .bind(cloned!(result => move || result.with(|r| r.clear_all.y) as f32));
        clear_all_button
            .width
            .bind(cloned!(result => move || result.with(|r| r.clear_all.width) as f32));
        clear_all_button
            .height
            .bind(cloned!(result => move || result.with(|r| r.clear_all.height) as f32));
        clear_all_button
            .radius
            .bind(cloned!(clear_all_button => move || clear_all_button.height.get() / 2.0));
        clear_all_button
            .opacity
            .bind(cloned!(chrome => move || chrome.get() as f32));
        clear_all_button
            .border_width
            .bind(cloned!(clear_focused, dp => move || {
                if clear_focused.get() { (dp.get() * 3.0) as f32 } else { 0.0 }
            }));
        clear_all_button
            .border_color
            .bind(cloned!(theme => move || theme.primary.get()));
        clear_all_button.add_child(&clear_all_label);
        clear_all_label.anchors().center_in(Some(&clear_all_button));
        clear_all_label
            .color
            .bind(cloned!(theme => move || theme.secondary_container_text.get()));
        let clear_area = Item::new();
        clear_all_button.add_child(&clear_area);
        clear_area.anchors().fill(Some(&clear_all_button));
        {
            let opacity = clear_all_button.opacity.clone();
            clear_area.enabled.bind(move || opacity.get() > 0.5);
        }
        let clear_all_hover = HoverHandler::new(&clear_area);
        clear_all_hover.cursor_shape.set(Some(CursorShape::Pointer));
        {
            let hovered = clear_all_hover.hovered.clone();
            clear_all_button.color.bind(cloned!(theme => move || {
                if hovered.get() {
                    tint(
                        theme.secondary_container.get(),
                        Theme::with_alpha(theme.secondary_container_text.get(), 0.08),
                    )
                } else {
                    theme.secondary_container.get()
                }
            }));
        }
        let clear_tap = TapHandler::new(&clear_area);
        {
            let this = this.clone();
            clear_area.scope().add(clear_tap.tapped.connect(move |_| {
                if let Some(overview) = this.upgrade() {
                    overview.clear_all();
                }
            }));
        }

        // While a window is held, the rest of the overview dims under a scrim; the desk it would go to rises above.
        let scrim = Rectangle::new();
        item.add_child(&scrim);
        scrim.anchors().fill(Some(&item));
        scrim.z.set(5.0);
        scrim
            .radius
            .bind(cloned!(profile => move || profile.cutout_radius.get() as f32));
        scrim
            .color
            .bind(cloned!(theme => move || theme.scrim.get()));
        let _ = scrim
            .opacity
            .behavior(Anim::duration_ms(200).easing(Easing::OutCubic));
        scrim.opacity.bind(
            cloned!(carried => move || if carried.with(String::is_empty) { 0.0 } else { 0.45 }),
        );
        {
            let opacity = scrim.opacity.clone();
            scrim.visible.bind(move || opacity.get() > 0.0);
        }

        // The window held, lifted out of its desk under the finger (TaskViewDragController's drag shadow) and lit up
        // over the dimmed overview; raised far enough to close when let go, it fades a little and its outline turns
        // to the error colour.
        let carried_copy = Item::new();
        carried_copy.set_debug_name("RecentsWindow.carriedCopy");
        item.add_child(&carried_copy);
        let lift = Prop::new(0.0);
        let copy_fade = Prop::new(1.0);
        let shrink = Prop::new(1.0);
        let _ = shrink.behavior(Anim::duration_ms(200).easing(Easing::OutCubic));
        shrink.bind(cloned!(drop_index => move || if drop_index.get() >= 0 { 0.55 } else { 1.0 }));
        let held = cloned!(carried => Memo::new(move || !carried.with(String::is_empty)));
        let closes = {
            let close_progress = pointer.close_progress.clone();
            Memo::new(move || close_progress.get() >= 1.0)
        };
        carried_copy
            .visible
            .bind(cloned!(held => move || held.get()));
        {
            let (position, grip, size) = (
                pointer.position.clone(),
                pointer.grip.clone(),
                pointer.carried_size.clone(),
            );
            carried_copy.x.bind(cloned!(position, grip => move || {
                (position.with(|p| p.x) - grip.with(|g| g.x)) as f32
            }));
            carried_copy.y.bind(cloned!(position, grip => move || {
                (position.with(|p| p.y) - grip.with(|g| g.y)) as f32
            }));
            carried_copy
                .width
                .bind(cloned!(size => move || size.with(|s| s.width) as f32));
            carried_copy
                .height
                .bind(cloned!(size => move || size.with(|s| s.height) as f32));
            // Lifted and shrunk around the point the finger holds, which stays under the finger.
            carried_copy
                .transform
                .bind(cloned!(grip, lift, shrink => move || {
                    let (gx, gy) = grip.with(|g| (g.x as f32, g.y as f32));
                    let scale = ((1.0 + 0.05 * lift.get()) * shrink.get()) as f32;
                    Transform::translate(-gx, -gy)
                        .then(Transform::scale(scale, scale))
                        .then(Transform::translate(gx, gy))
                }));
        }
        carried_copy.z.set(10.0);
        {
            let close_progress = pointer.close_progress.clone();
            carried_copy.opacity.bind(cloned!(copy_fade => move || {
                (copy_fade.get() * (1.0 - 0.3 * close_progress.get())) as f32
            }));
        }
        // Material's level 4 elevation while lifted.
        let carried_shadow = Shadow::new();
        carried_copy.add_child(&carried_shadow);
        carried_shadow.anchors().fill(Some(&carried_copy));
        let carried_picture = ClippingRectangle::new();
        carried_copy.add_child(&carried_picture);
        carried_picture.anchors().fill(Some(&carried_copy));
        {
            let (width, height) = (
                carried_picture.width.clone(),
                carried_picture.height.clone(),
            );
            carried_picture
                .radius
                .bind(cloned!(window_radius => move || {
                    (window_radius.get() as f32).min(width.get() / 2.0).min(height.get() / 2.0)
                }));
        }
        carried_picture
            .color
            .bind(cloned!(theme => move || theme.surface_container_high.get()));
        carried_picture
            .border_width
            .bind(cloned!(dp => move || (dp.get() * 2.0) as f32));
        carried_picture
            .border_color
            .bind(cloned!(theme, closes => move || {
                if closes.get() { theme.error.get() } else { theme.primary.get() }
            }));
        {
            let radius = carried_picture.radius.clone();
            carried_shadow.radius.bind(move || radius.get());
        }
        carried_shadow.offset.bind(cloned!(dp, lift => move || {
            TkPoint::new(0.0, (dp.get() * 6.0 * lift.get()) as f32)
        }));
        carried_shadow
            .blur
            .bind(cloned!(dp, lift => move || (dp.get() * 16.0 * lift.get()) as f32));
        carried_shadow.color.bind(cloned!(theme, lift => move || {
            Theme::with_alpha(theme.shadow.get(), (0.5 * lift.get()) as f32)
        }));
        let carried_capture = CaptureView::new();
        carried_picture.add_child(&carried_capture);
        carried_capture.anchors().fill(Some(&carried_picture));

        // No desks left (EmptyRecentsMessageView).
        let empty_text = icon::text(shell);
        item.add_child(&empty_text);
        empty_text.anchors().center_in(Some(&item));
        empty_text
            .visible
            .bind(cloned!(desks => move || desks.with(Vec::is_empty)));
        empty_text.text.set("No recent items".to_owned());
        empty_text
            .color
            .bind(cloned!(theme => move || theme.surface_variant_text.get()));
        empty_text
            .font_size
            .bind(cloned!(dp => move || icon::pixel_size(dp.get() * 16.0)));
        empty_text.font_weight.set(Weight::NORMAL);

        // The animations.
        let progress_animation = PropertyAnimation::new(&progress, Anim::duration_ms(0));
        let shift_animation = PropertyAnimation::new(&shift, Anim::duration_ms(0));
        let resist_animation = PropertyAnimation::new(&resist, Anim::duration_ms(0));
        let settle_animation = ParallelAnimation::new();
        settle_animation.add(progress_animation.clone());
        settle_animation.add(shift_animation.clone());
        settle_animation.add(resist_animation.clone());
        // The other tiles come in from the sides (RECENTS_ATTACH_DURATION, accelerate-decelerate).
        let attach_animation = PropertyAnimation::new(
            &attach,
            Anim::duration(duration_of(transition::ATTACH_DURATION)).easing(Easing::InOutSine),
        );
        // The buttons fade in once the overview has settled.
        let chrome_animation =
            PropertyAnimation::new(&chrome, Anim::duration_ms(150).easing(Easing::Linear));
        chrome_animation.set_to(1.0);
        let home_shrink =
            PropertyAnimation::new(&resist, Anim::duration_ms(200).easing(Easing::OutCubic));
        home_shrink.set_to(1.0);
        let fade_animation = PropertyAnimation::new(
            &content_opacity,
            Anim::duration_ms(200).easing(Easing::InCubic),
        );
        fade_animation.set_from(Some(1.0));
        fade_animation.set_to(0.0);
        // An add-desk button's content fades out (50 ms after 33 ms), the desk is made, and it fades back in.
        let add_fade = SequentialAnimation::new();
        add_fade.add(PauseAnimation::new(Duration::from_millis(33)));
        let add_out = PropertyAnimation::new(&add_alpha, Anim::duration_ms(50));
        add_out.set_to(0.0);
        add_fade.add(add_out);
        add_fade.add(ScriptAction::new(cloned!(this => move || {
            if let Some(overview) = this.upgrade() {
                overview.create_desk();
            }
        })));
        add_fade.add(PauseAnimation::new(Duration::from_millis(33)));
        let add_in = PropertyAnimation::new(&add_alpha, Anim::duration_ms(50));
        add_in.set_to(1.0);
        add_fade.add(add_in);
        // A window let go flies to the desk it was thrown onto, or up and off to be closed, fading out on the way.
        let flight_fraction = Prop::new(0.0);
        let carry_flight = SequentialAnimation::new();
        let flight_parallel = ParallelAnimation::new();
        let flight_position = PropertyAnimation::new(
            &flight_fraction,
            Anim::duration_ms(250).easing(Easing::OutCubic),
        );
        flight_position.set_from(Some(0.0));
        flight_position.set_to(1.0);
        flight_parallel.add(flight_position);
        let flight_fade =
            PropertyAnimation::new(&copy_fade, Anim::duration_ms(250).easing(Easing::InCubic));
        flight_fade.set_from(Some(1.0));
        flight_fade.set_to(0.0);
        flight_parallel.add(flight_fade);
        carry_flight.add(flight_parallel);
        carry_flight.add(ScriptAction::new(cloned!(this => move || {
            if let Some(overview) = this.upgrade() {
                overview.land();
            }
        })));
        let lift_animation =
            PropertyAnimation::new(&lift, Anim::duration_ms(150).easing(Easing::OutCubic));
        lift_animation.set_from(Some(0.0));
        lift_animation.set_to(1.0);

        // The timers.
        let edge_scroll = timer(16);
        edge_scroll.repeat.set(true);
        {
            let direction = pointer.edge_direction.clone();
            edge_scroll.running.bind(move || direction.get() != 0);
        }
        let hidden_prune = timer(500);
        hidden_prune.repeat.set(true);
        hidden_prune
            .running
            .bind(cloned!(hidden_windows => move || !hidden_windows.with(BTreeMap::is_empty)));
        let reveal_timer = timer(50);
        reveal_timer.repeat.set(true);

        RecentsOverview {
            item,
            profile,
            screen_name,
            open,
            dp,
            window_radius,
            area,
            active_workspace_id,
            workspace_list,
            window_list,
            pending,
            dismissed_desks,
            desks,
            current_index,
            clear_all_size,
            desk_range,
            right_desk_id,
            left_desk_id,
            result,
            scroll_value,
            phase,
            anchor_key,
            anchor_id,
            frozen_anchor,
            follow_current,
            anchor_index,
            anchor_rect,
            progress,
            resist,
            attach,
            shift,
            chrome,
            content_opacity,
            revealed,
            hidden_windows,
            anchor_pictured,
            max_shift,
            drag_length,
            launch_workspace,
            launch_window,
            launch_pending,
            hand_back_on_demand,
            moved_windows,
            switched_desks,
            wheel_desk_id,
            wheel_remainder,
            wheel_kept,
            clearing,
            spawn_key,
            focus_index,
            keyboard_used,
            adding_side,
            add_alpha,
            keyboard,
            opened: Signal::new(),
            pointer,
            scroller,
            tiles: RefCell::new(Vec::new()),
            shell: shell.clone(),
            store: Rc::downgrade(store),
            this,
            shown,
            view_width,
            view_height,
            hyprland,
            shell_state,
            gesture: store.overview.clone(),
            thumbnails: store.thumbnails.clone(),
            all_pending,
            tile_list,
            slots: RefCell::new(Vec::new()),
            touch,
            pointer_handler,
            wheel,
            backdrop,
            wallpaper,
            add_buttons,
            clear_all_button,
            clear_all_label,
            clear_all_hover,
            scrim,
            empty_text,
            carried_copy,
            carried_picture,
            carried_capture,
            carried_thumbnail: RefCell::new(None),
            lift,
            copy_fade,
            shrink,
            samples: RefCell::new(Vec::new()),
            flight: RefCell::new(Flight::default()),
            flight_fraction,
            flight_from: Cell::new(Point::default()),
            flight_to: Cell::new(Point::default()),
            settle_animation,
            progress_animation,
            shift_animation,
            resist_animation,
            attach_animation,
            chrome_animation,
            home_shrink,
            fade_animation,
            add_fade,
            carry_flight,
            lift_animation,
            edge_scroll,
            hidden_prune,
            long_press: timer(LONG_PRESS_MS),
            // The shell's own way in (Modules/Wallpaper, raise.js) before the overview fades out over it.
            home_fade_timer: timer(raise::DURATION_MS as u64),
            reveal_timer,
            reveal_ticks: Cell::new(0),
            focus_timer: timer(120),
            refuse_timer: timer(2500),
            close_all_timer: timer(300),
            wheel_guard: timer(150),
            gesture_binding: RefCell::new(None),
            follow_switch_later: CallLater::new(),
        }
    }

    /// The handlers that need the finished overview, held in the content item's scope.
    #[allow(
        clippy::too_many_lines,
        reason = "RecentsWindow.qml's handlers and Connections, in its order"
    )]
    fn connect(self: &Rc<Self>) {
        let scope = self.item.scope();
        let this = self.this.clone();
        macro_rules! on {
            ($source:expr, |$overview:ident, $value:pat_param| $body:block) => {
                scope.add(cloned!(this => $source.on_change(move |$value| {
                    if let Some($overview) = this.upgrade() $body
                })))
            };
        }
        macro_rules! signal {
            ($source:expr, |$overview:ident, $value:pat_param| $body:block) => {
                scope.add(cloned!(this => $source.connect(move |$value| {
                    if let Some($overview) = this.upgrade() $body
                })))
            };
        }
        on!(self.anchor_pictured, |overview, &pictured| {
            if pictured && overview.phase.get_untracked() != RecentsPhase::Closed {
                overview.revealed.set(true);
            }
        });
        on!(self.open, |overview, &open| {
            overview.open_changed(open);
        });
        on!(self.workspace_list, |overview, _| {
            overview.drop_opened_desks();
        });
        on!(self.result, |overview, _| {
            overview.follow_current_desk();
        });
        on!(self.current_index, |overview, _| {
            overview.follow_current_desk();
        });
        on!(self.desks, |overview, _| {
            overview.sync_tiles();
            overview.desks_changed();
        });
        // The Binding of OverviewGesture.length while a swipe drives this overview.
        on!(self.phase, |overview, _| {
            overview.update_gesture_binding();
        });
        on!(self.drag_length, |overview, _| {
            overview.update_gesture_binding();
        });
        // Connections { target: OverviewGesture }
        signal!(self.gesture.began, |overview, name| {
            if *name == overview.screen_name {
                overview.begin_gesture();
            }
        });
        on!(self.gesture.up, |overview, _| {
            overview.follow_finger();
        });
        on!(self.gesture.dx, |overview, _| {
            overview.follow_finger();
        });
        on!(self.gesture.follows, |overview, _| {
            overview.follow_finger();
        });
        on!(self.gesture.attached, |overview, _| {
            overview.follow_finger();
        });
        signal!(
            self.gesture.released,
            |overview, (name, outcome, velocity)| {
                if *name == overview.screen_name {
                    overview.end_gesture(*outcome, *velocity);
                }
            }
        );
        // Connections { target: Hyprland }: a window opening takes over from the overview.
        signal!(self.hyprland.raw_event, |overview, event| {
            if overview.open.get_untracked()
                && overview.phase.get_untracked() == RecentsPhase::Open
                && matches!(event, Event::OpenWindow { .. })
            {
                overview.fade_out();
            }
        });
        // The animations' and timers' ends.
        signal!(self.settle_animation.finished(), |overview, ()| {
            overview.settled();
        });
        signal!(self.fade_animation.finished(), |overview, ()| {
            overview.finish_hide();
        });
        signal!(self.edge_scroll.triggered, |overview, ()| {
            overview.edge_scroll_step();
        });
        signal!(self.hidden_prune.triggered, |overview, ()| {
            let now = now_ms();
            let kept: BTreeMap<String, HiddenWindow> = overview
                .hidden_windows
                .get_untracked()
                .into_iter()
                .filter(|(_, why)| why.until > now)
                .collect();
            overview.hidden_windows.set(kept);
        });
        signal!(self.long_press.triggered, |overview, ()| {
            if overview.pointer.mode.get_untracked() == PointerMode::Undecided
                && !overview.pointer.pressed_window.get_untracked().is_empty()
            {
                overview.pick_up();
            }
        });
        signal!(self.home_fade_timer.triggered, |overview, ()| {
            overview.fade_out();
        });
        signal!(self.reveal_timer.triggered, |overview, ()| {
            overview.reveal_tick();
        });
        signal!(self.focus_timer.triggered, |overview, ()| {
            let window = overview.launch_window.get_untracked();
            let address = if window.is_empty() {
                overview.recent_window_on(overview.launch_workspace.get_untracked())
            } else {
                window
            };
            overview.launch_window.set(String::new());
            if !address.is_empty() {
                overview.hyprland.dispatch(&focus_window_dispatch(&address));
            }
        });
        signal!(self.refuse_timer.triggered, |overview, ()| {
            let all = overview.compute_desks(Some(&overview.pending.get_untracked()), &[]);
            let kept: Vec<String> = overview
                .dismissed_desks
                .get_untracked()
                .into_iter()
                .filter(|key| {
                    !all.iter()
                        .any(|desk| desk.key == *key && !desk.windows.is_empty())
                })
                .collect();
            overview.dismissed_desks.set(kept);
        });
        signal!(self.close_all_timer.triggered, |overview, ()| {
            for desk in overview.compute_desks(None, &[]) {
                for window in &desk.windows {
                    overview.close_window(&window.address);
                }
            }
            if let Some(store) = overview.store.upgrade() {
                store.clear_desks(&overview.screen_name);
            }
            overview.clearing.set(false);
            overview.fade_out();
        });
        // The flight's position along its line.
        on!(self.flight_fraction, |overview, &t| {
            let (from, to) = (overview.flight_from.get(), overview.flight_to.get());
            overview.pointer.position.set(Point::new(
                from.x + (to.x - from.x) * t,
                from.y + (to.y - from.y) * t,
            ));
        });
        // carriedCopy.onHeldChanged
        on!(self.pointer.carried, |overview, carried| {
            overview.held_changed(!carried.is_empty());
        });
        // The MouseArea.
        signal!(self.pointer_handler.pressed, |overview, point| {
            let point: &PointEvent = point;
            let finger = matches!(point.device, DeviceClass::TouchScreen | DeviceClass::Stylus);
            let at = point.window_position;
            overview.pointer_press(f64::from(at.x), f64::from(at.y), now_ms(), finger);
        });
        signal!(self.pointer_handler.moved, |overview, point| {
            let point: &PointEvent = point;
            let at = point.window_position;
            overview.pointer_move(f64::from(at.x), f64::from(at.y), now_ms());
        });
        signal!(self.pointer_handler.released, |overview, point| {
            let point: &PointEvent = point;
            let at = point.window_position;
            overview.pointer_release(f64::from(at.x), f64::from(at.y), now_ms());
        });
        signal!(self.pointer_handler.canceled, |overview, ()| {
            overview.pointer_cancel();
        });
        signal!(self.wheel.wheel, |overview, event| {
            if overview.phase.get_untracked() == RecentsPhase::Open {
                let (x, y) = qt_angle_delta(event);
                overview.wheel_by(if x.abs() > y.abs() { x } else { y });
            }
        });
        // Keys.onPressed
        let keys = {
            let this = this.clone();
            self.item.on_key(move |event| {
                // Keys.onPressed also hears the key-repeat's presses.
                if event.state == KeyState::Released {
                    return false;
                }
                this.upgrade()
                    .is_some_and(|overview| overview.press_key(event.keysym))
            })
        };
        scope.add(keys);
        self.item.focus().set(true);
    }

    // ---- Helpers -------------------------------------------------------------------------------------------------

    fn store(&self) -> Option<Rc<Recents>> {
        self.store.upgrade()
    }

    fn dp_now(&self) -> f64 {
        self.dp.get_untracked()
    }

    fn desk_at(&self, index: i64) -> Option<DeskEntry> {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.desks.with_untracked(|desks| desks.get(index).cloned()))
    }

    fn snap_of(&self, index: i64) -> Option<f64> {
        usize::try_from(index).ok().and_then(|index| {
            self.result
                .with_untracked(|result| result.snaps.get(index).copied())
        })
    }

    fn desks_len(&self) -> i64 {
        self.desks.with_untracked(Vec::len) as i64
    }

    fn workspaces_now(&self) -> Vec<Workspace> {
        self.workspace_list.get_untracked()
    }

    /// `store.allPending().filter(entry => entry.key !== key)`.
    fn pending_except(&self, key: &str) -> Vec<PendingDesk> {
        self.all_pending
            .get_untracked()
            .into_iter()
            .filter(|entry| entry.key != key)
            .collect()
    }

    /// `Layout.desks(workspaceList, windowList, screenName, activeWorkspaceId, pending, dismissed)` now (`pending`
    /// `None`: none).
    fn compute_desks(&self, pending: Option<&[PendingDesk]>, dismissed: &[String]) -> Vec<Desk> {
        let windows: Vec<Window> = self
            .window_list
            .get_untracked()
            .into_iter()
            .map(|entry| entry.window)
            .collect();
        recents_layout::desks(
            &self.workspaces_now(),
            &windows,
            &self.screen_name,
            self.active_workspace_id.get_untracked(),
            pending.unwrap_or(&[]),
            dismissed,
        )
    }

    /// `onResultChanged`, `onCurrentIndexChanged`.
    fn follow_current_desk(&self) {
        if self.follow_current.get_untracked() {
            let snap = self
                .snap_of(self.current_index.get_untracked() as i64)
                .unwrap_or(0.0);
            self.scroller.jump(Some(snap));
        }
    }

    /// `onDesksChanged`.
    fn desks_changed(&self) {
        let count = self.desks_len();
        if self.focus_index.get_untracked() > count + 1 {
            self.focus_index.set(count + 1);
        }
        let max_scroll = self.result.with_untracked(|result| result.max_scroll);
        if self.phase.get_untracked() == RecentsPhase::Open
            && self.scroller.target.get_untracked() > max_scroll
        {
            self.scroll_to(max_scroll, None);
        }
        if self.wheel_desk_id.get_untracked() != 0 {
            let this = self.this.clone();
            self.follow_switch_later.call(move || {
                if let Some(overview) = this.upgrade() {
                    overview.follow_switch();
                }
            });
        }
    }

    /// `Binding { target: OverviewGesture; property: "length"; value: dragLength; when: phase === "gesture" }`.
    fn update_gesture_binding(&self) {
        let active = self.phase.get_untracked() == RecentsPhase::Gesture;
        let mut saved = self.gesture_binding.borrow_mut();
        if active {
            if saved.is_none() {
                *saved = Some(self.gesture.length.get_untracked());
            }
            drop(saved);
            self.gesture.length.set(self.drag_length.get_untracked());
        } else if let Some(previous) = saved.take() {
            drop(saved);
            self.gesture.length.set(previous);
        }
    }

    /// The Repeater of tiles: one `DeskTile` per desk, kept by key, at the Repeater's place among the children.
    fn sync_tiles(self: &Rc<Self>) {
        let desks = self.desks.get_untracked();
        let old: Vec<TileSlot> = self.slots.borrow().clone();
        let mut slots: Vec<TileSlot> = Vec::with_capacity(desks.len());
        let mut created: Vec<TileSlot> = Vec::new();
        for (index, desk) in desks.iter().enumerate() {
            let slot = match old.iter().find(|slot| slot.key == desk.desk.key) {
                Some(slot) => {
                    slot.tile.desk.set(desk.clone());
                    slot.index.set(index as i64);
                    slot.clone()
                }
                None => {
                    let slot = self.make_tile(desk.clone(), index as i64);
                    created.push(slot.clone());
                    slot
                }
            };
            self.item.insert_child(TILE_BASE + index, &slot.tile.item);
            slots.push(slot);
        }
        for slot in &old {
            if !slots.iter().any(|kept| Rc::ptr_eq(&kept.tile, &slot.tile)) {
                slot.tile.item.destroy();
            }
        }
        let tiles: Vec<Rc<DeskTile>> = slots.iter().map(|slot| slot.tile.clone()).collect();
        *self.slots.borrow_mut() = slots;
        *self.tiles.borrow_mut() = tiles.clone();
        self.tile_list.set(TileList(tiles));
        // Component.onCompleted: the new desk springs in.
        for slot in created {
            if slot.key == self.spawn_key.get_untracked() && !slot.key.is_empty() {
                self.spawn_key.set(String::new());
                let placed = slot.tile.placed.get_untracked();
                slot.tile.spawn(
                    self.view_width.get_untracked() - placed.x
                        + self.dp_now() * motion::NEW_DESK_OFFSCREEN_DP,
                );
            }
        }
    }

    /// A tile (the Repeater's delegate) with the bindings RecentsWindow.qml gives it.
    #[allow(
        clippy::too_many_lines,
        reason = "the delegate's bindings, in the QML's order"
    )]
    fn make_tile(self: &Rc<Self>, desk: DeskEntry, index: i64) -> TileSlot {
        let key = desk.desk.key.clone();
        let tile = DeskTile::new(&self.shell, self.profile.clone(), &self.thumbnails, desk);
        let index = Prop::new(index);
        let this = self.this.clone();
        let is_anchor = {
            let anchor_index = self.anchor_index.clone();
            cloned!(index => Memo::new(move || index.get() == anchor_index.get() as i64))
        };
        {
            let result = self.result.clone();
            tile.layout_rect.bind(cloned!(index => move || {
                let index = index.get();
                result.with(|result| {
                    usize::try_from(index)
                        .ok()
                        .and_then(|index| result.tiles.get(index).copied())
                        .unwrap_or_default()
                })
            }));
        }
        {
            let phase = self.phase.clone();
            tile.animate_moves
                .bind(move || phase.get() == RecentsPhase::Open);
        }
        {
            let (layout_x, layout_y, layout_rect) = (
                tile.layout_x.clone(),
                tile.layout_y.clone(),
                tile.layout_rect.clone(),
            );
            let scroll = self.scroller.value.clone();
            let (progress, attach, shift, anchor, resist) = (
                self.progress.clone(),
                self.attach.clone(),
                self.shift.clone(),
                self.anchor_rect.clone(),
                self.resist.clone(),
            );
            tile.placed.bind(cloned!(this, index => move || {
                let Some(overview) = this.upgrade() else {
                    return Rect::default();
                };
                let rect = layout_rect.get();
                overview.place(
                    usize::try_from(index.get()).unwrap_or(usize::MAX),
                    layout_x.get(),
                    layout_y.get(),
                    rect.width,
                    rect.height,
                    scroll.get(),
                    progress.get(),
                    attach.get(),
                    shift.get(),
                    anchor.get(),
                    resist.get(),
                )
            }));
        }
        {
            let (layout_x, layout_rect) = (tile.layout_x.clone(), tile.layout_rect.clone());
            let (result, scroll, progress, width) = (
                self.result.clone(),
                self.scroller.value.clone(),
                self.progress.clone(),
                self.view_width.clone(),
            );
            tile.curve_scale.bind(move || {
                let (large, page) = result.with(|result| (result.large, result.page_size));
                if large {
                    return 1.0;
                }
                let centre =
                    layout_x.get() + layout_rect.with(|rect| rect.width) / 2.0 + scroll.get()
                        - width.get() / 2.0;
                1.0 - (1.0 - recents_layout::curve_scale(centre / page)) * progress.get()
            });
        }
        {
            let area = self.area.clone();
            tile.area_size.bind(
                cloned!(area => move || area.with(|area| Size::new(area.width, area.height))),
            );
            tile.area_origin
                .bind(move || area.with(|area| Point::new(area.x, area.y)));
            let screen = self.profile.screen.clone();
            tile.screen_size
                .bind(move || Size::new(screen.width.get(), screen.height.get()));
        }
        {
            // The radius of a task (28 dp, never more than a sixth of the tile's short side); filling the screen, the
            // frame's rounded corners.
            let (dp, layout_rect, profile, progress) = (
                self.dp.clone(),
                tile.layout_rect.clone(),
                self.profile.clone(),
                self.progress.clone(),
            );
            tile.corner_radius.bind(move || {
                let tile_radius = (dp.get() * 28.0)
                    .min(layout_rect.with(|rect| rect.width.min(rect.height)) / 6.0);
                let frame = profile.frame_radius.get();
                frame + (tile_radius - frame) * progress.get().min(1.0)
            });
        }
        {
            let window_radius = self.window_radius.clone();
            tile.window_radius.bind(move || window_radius.get());
            let progress = self.progress.clone();
            tile.decorations
                .bind(move || (progress.get() * 2.0 - 1.0).clamp(0.0, 1.0));
            let shown = self.shown.clone();
            tile.live.bind(move || shown.get());
        }
        {
            let (used, focus, phase) = (
                self.keyboard_used.clone(),
                self.focus_index.clone(),
                self.phase.clone(),
            );
            tile.keyboard_focused.bind(cloned!(index => move || {
                used.get() && focus.get() == index.get() && phase.get() == RecentsPhase::Open
            }));
            let drop_index = self.pointer.drop_index.clone();
            tile.drop_target
                .bind(cloned!(index, drop_index => move || drop_index.get() == index.get()));
            let carried = self.pointer.carried.clone();
            tile.carried_window.bind(move || carried.get());
            let hidden = self.hidden_windows.clone();
            tile.hidden_windows.bind(move || hidden.get());
            let (phase, progress) = (self.phase.clone(), self.progress.clone());
            tile.fade.bind(cloned!(is_anchor => move || {
                if phase.get() == RecentsPhase::Launching && !is_anchor.get() {
                    progress.get()
                } else {
                    1.0
                }
            }));
            tile.item.z.bind(cloned!(index, is_anchor => move || {
                if drop_index.get() == index.get() {
                    6.0
                } else if is_anchor.get() {
                    1.0
                } else {
                    0.0
                }
            }));
        }
        let scope = tile.item.scope();
        {
            let (this, weak_tile) = (this.clone(), Rc::downgrade(&tile));
            scope.add(tile.dismissed.connect(move |()| {
                if let (Some(overview), Some(tile)) = (this.upgrade(), weak_tile.upgrade()) {
                    let key = tile.desk.with_untracked(|desk| desk.desk.key.clone());
                    overview.desk_dismissed(&key);
                }
            }));
        }
        {
            let weak_tile = Rc::downgrade(&tile);
            scope.add(tile.dismiss_clicked.connect(move |()| {
                if let Some(tile) = weak_tile.upgrade() {
                    tile.dismiss(0.0);
                }
            }));
        }
        {
            let this = this.clone();
            scope.add(tile.close_window_clicked.connect(move |address| {
                if let Some(overview) = this.upgrade() {
                    overview.close_window(address);
                }
            }));
        }
        {
            // Connections { target: root; onOpened: deskTile.jumpToPlace() }
            let weak_tile = Rc::downgrade(&tile);
            scope.add(self.opened.connect(move |()| {
                if let Some(tile) = weak_tile.upgrade() {
                    tile.jump_to_place();
                }
            }));
        }
        // The springs' Component.onCompleted: jump() (after the bindings, at the layout's place).
        tile.x_spring.jump(None);
        tile.y_spring.jump(None);
        TileSlot { key, tile, index }
    }

    /// `tile(index)`.
    pub fn tile(&self, index: i64) -> Option<Rc<DeskTile>> {
        let index = usize::try_from(index).ok()?;
        self.tiles.borrow().get(index).cloned()
    }

    /// `tileAt(x, y)`: the tile under a point of the window (not one swiped away), -1 for none.
    pub fn tile_at(&self, x: f64, y: f64) -> i64 {
        let tiles = self.tiles.borrow().clone();
        for (index, tile) in tiles.iter().enumerate() {
            if tile.committed.get_untracked() {
                continue;
            }
            let p = tile
                .item
                .map_from_item(TkPoint::new(x as f32, y as f32), Some(&self.touch));
            let (width, height) = (
                tile.item.width.get_untracked(),
                tile.item.height.get_untracked(),
            );
            if p.x >= 0.0 && p.y >= 0.0 && p.x <= width && p.y <= height {
                return index as i64;
            }
        }
        -1
    }

    /// `place(index, ...)`: where tile `index` is drawn, from its place in the layout (on its springs) and the
    /// transition (`Transition.place`, `resisted`, `resistance`).
    #[allow(
        clippy::too_many_arguments,
        reason = "RecentsWindow.qml's place() takes these eleven values"
    )]
    pub fn place(
        &self,
        index: usize,
        layout_x: f64,
        layout_y: f64,
        width: f64,
        height: f64,
        scroll: f64,
        progress: f64,
        attach: f64,
        shift: f64,
        anchor: Rect,
        resistance: f64,
    ) -> Rect {
        let view = Size::new(self.view_width.get(), self.view_height.get());
        let desk_id = self
            .desks
            .with(|desks| desks.get(index).map(|desk| desk.desk.id));
        if let (Some(frozen), Some(id)) = (self.frozen_anchor.get(), desk_id)
            && id == self.anchor_id.get()
        {
            return transition::place(&frozen, &anchor, &view, progress, 1.0, 0.0, view.width);
        }
        let rect = transition::place(
            &Rect::new(layout_x + scroll, layout_y, width, height),
            &anchor,
            &view,
            progress,
            attach,
            shift,
            view.width,
        );
        transition::resisted(
            &rect,
            &anchor,
            &transition::resistance(
                resistance,
                &anchor,
                &view,
                self.drag_length.get(),
                self.profile.large_screen.get(),
            ),
        )
    }

    /// `refresh()`: Hyprland's toplevels, workspaces and monitors fetched again.
    pub fn refresh(&self) {
        self.hyprland.refresh_monitors();
    }

    /// `resetState()`.
    pub fn reset_state(&self) {
        self.settle_animation.stop();
        self.attach_animation.stop();
        self.fade_animation.stop();
        self.home_shrink.stop();
        self.home_fade_timer.stop();
        self.focus_timer.stop();
        self.dismissed_desks.set(Vec::new());
        self.frozen_anchor.set(None);
        self.launch_window.set(String::new());
        self.launch_pending.set(None);
        self.hand_back_on_demand.set(false);
        self.moved_windows.set(false);
        self.switched_desks.set(false);
        self.wheel_desk_id.set(0);
        self.wheel_remainder.set(0.0);
        self.wheel_kept.set(Vec::new());
        self.clearing.set(false);
        self.content_opacity.set(1.0);
        self.shift.set(0.0);
        self.resist.set(0.0);
        self.chrome.set(0.0);
        let current = self.current_index.get_untracked() as i64;
        let desk = self.desk_at(current);
        self.anchor_key.set(
            desk.as_ref()
                .map(|desk| desk.desk.key.clone())
                .unwrap_or_default(),
        );
        self.anchor_id
            .set(desk.as_ref().map_or(0, |desk| desk.desk.id));
        self.focus_index.set(current);
        self.keyboard_used.set(false);
        self.follow_current.set(true);
        self.scroller
            .jump(Some(self.snap_of(current).unwrap_or(0.0)));
        // Only now does anchorPictured look at this opening's desk; its pictures arrive once the window is shown.
        self.revealed.set(self.anchor_pictured.get_untracked());
        self.reveal_ticks.set(0);
        self.reveal_timer.restart();
        self.opened.emit(());
    }

    /// `runSettle(timing)`: the transition to `to` (and the finger's offset back to none) with settle's timing.
    fn run_settle(&self, timing: Timing) {
        self.settle_animation.stop();
        self.progress_animation.set_to(timing.to);
        self.shift_animation.set_to(0.0);
        self.resist_animation.set_to(0.0);
        let anim =
            Anim::duration(duration_of(timing.duration)).easing(curve_interpolator(timing.curve));
        for animation in [
            &self.progress_animation,
            &self.shift_animation,
            &self.resist_animation,
        ] {
            animation.set_from(None);
            animation.set_anim(anim.clone());
        }
        self.settle_animation.start();
    }

    /// `attachTo(value)`.
    fn attach_to(&self, value: f64) {
        if (self.attach.get_untracked() - value).abs() < 0.001 {
            return;
        }
        self.attach_animation.set_to(value);
        self.attach_animation.start();
    }

    /// `beginGesture()`.
    pub fn begin_gesture(&self) {
        if self.open.get_untracked()
            || self.shell_state.locked.get_untracked()
            || self.phase.get_untracked() == RecentsPhase::Launching
        {
            return;
        }
        self.refresh();
        self.reset_state();
        self.attach.set(0.0);
        self.progress.set(0.0);
        self.phase.set(RecentsPhase::Gesture);
    }

    /// `followFinger()`.
    pub fn follow_finger(&self) {
        if self.phase.get_untracked() != RecentsPhase::Gesture {
            return;
        }
        let gesture = &self.gesture;
        let follows = gesture.follows.get_untracked();
        // Up to the overview the running tile shrinks into its place; past it the whole overview goes on following
        // the finger with resistance.
        let max_shift = self.max_shift.get_untracked();
        let swiped = if follows {
            transition::swipe_shift(
                gesture.up.get_untracked(),
                self.drag_length.get_untracked(),
                max_shift,
            )
        } else {
            0.0
        };
        self.progress.set(swiped.min(1.0));
        self.resist
            .set(transition::resist_fraction(swiped, max_shift));
        self.shift.set(if follows {
            gesture.dx.get_untracked()
        } else {
            0.0
        });
        self.attach_to(if gesture.attached.get_untracked() {
            1.0
        } else {
            0.0
        });
    }

    /// `endGesture(outcome, velocity)`.
    pub fn end_gesture(&self, outcome: Outcome, velocity: f64) {
        if self.phase.get_untracked() != RecentsPhase::Gesture {
            return;
        }
        if outcome == Outcome::Home {
            self.go_home();
            return;
        }
        self.phase.set(RecentsPhase::Settling);
        let progress = self.progress.get_untracked();
        let timing = transition::settle(
            if outcome == Outcome::Recents {
                Target::Recents
            } else {
                Target::None
            },
            progress,
            velocity,
            self.drag_length.get_untracked(),
            self.profile.large_screen.get_untracked(),
            false,
            Some(self.dp_now()),
        );
        if timing.to == 1.0 {
            self.attach_to(1.0);
        }
        if timing.duration <= 0.0 || (timing.to == 0.0 && progress <= 0.001) {
            self.progress.set(timing.to);
            self.shift.set(0.0);
            self.resist.set(0.0);
            self.settled();
        } else {
            self.run_settle(timing.into());
        }
    }

    /// `goHome()`: a quick swipe up went home: the desktop comes over the windows under this window, the running desk
    /// shrinks on (Launcher3's swipe up to home shrinks the app away as the home screen comes in), and once the desktop
    /// has grown in under it (`raise::DURATION_MS`) the overview fades out over it. The desktop has taken the keyboard
    /// by the time this window lets go of it, so Hyprland focuses no window, which would end home.
    pub fn go_home(&self) {
        self.phase.set(RecentsPhase::Homing);
        self.chrome.set(0.0);
        self.shell_state.go_home(&self.screen_name);
        self.home_shrink.set_from(Some(self.resist.get_untracked()));
        self.home_shrink.start();
        self.home_fade_timer.restart();
    }

    /// `settled()`: a transition ended.
    pub fn settled(&self) {
        self.follow_current.set(false);
        let phase = self.phase.get_untracked();
        let progress = self.progress.get_untracked();
        let open = self.open.get_untracked();
        if phase == RecentsPhase::Launching {
            self.finish_hide();
        } else if progress >= 0.999 && open {
            self.phase.set(RecentsPhase::Open);
            self.chrome_animation.start();
        } else if progress >= 0.999 && phase == RecentsPhase::Settling {
            // Settled into the overview before ShellState says it is open: it opens now.
            self.phase.set(RecentsPhase::Open);
            self.chrome_animation.start();
            if !self.open.get_untracked() {
                self.shell_state.toggle_recents(&self.screen_name);
            }
        } else if !open {
            self.phase.set(RecentsPhase::Closed);
            self.progress.set(0.0);
        }
    }

    /// `openAtomically()`.
    pub fn open_atomically(&self) {
        self.refresh();
        self.reset_state();
        self.attach.set(1.0);
        self.progress.set(0.0);
        self.phase.set(RecentsPhase::Opening);
        self.run_settle(
            transition::settle(
                Target::Recents,
                0.0,
                0.0,
                self.drag_length.get_untracked(),
                self.profile.large_screen.get_untracked(),
                true,
                Some(self.dp_now()),
            )
            .into(),
        );
    }

    /// `launch(index, window)`: opens the desk of tile `index`, focusing `window` there when not "".
    pub fn launch(&self, index: i64, window: &str) {
        let Some(desk) = self.desk_at(index) else {
            return;
        };
        if self.phase.get_untracked() == RecentsPhase::Launching {
            return;
        }
        self.follow_current.set(false);
        let placed = self.tile(index).map(|tile| tile.placed.get_untracked());
        let frozen = placed.unwrap_or_else(|| {
            let rect = usize::try_from(index)
                .ok()
                .and_then(|index| {
                    self.result
                        .with_untracked(|result| result.tiles.get(index).copied())
                })
                .unwrap_or_default();
            Rect::new(
                rect.x + self.scroller.value.get_untracked(),
                rect.y,
                rect.width,
                rect.height,
            )
        });
        self.frozen_anchor.set(Some(frozen));
        self.anchor_key.set(desk.desk.key.clone());
        self.anchor_id.set(desk.desk.id);
        self.launch_window.set(window.to_owned());
        self.launch_workspace.set(desk.desk.id);
        self.launch_pending.set(None);
        self.hand_back_on_demand.set(
            !window.is_empty()
                || !desk.desk.current
                || self.moved_windows.get_untracked()
                || self.switched_desks.get_untracked(),
        );
        if desk.desk.pending {
            // A desk made here but not yet opened gets its workspace now, on this screen: the number it shows, unless
            // a workspace took it a moment ago.
            let workspaces = self.workspaces_now();
            let taken = workspaces.iter().any(|ws| ws.id == desk.desk.id);
            let id = if taken {
                recents_layout::new_workspace_id(
                    &workspaces,
                    &self.pending_except(&desk.desk.key),
                    self.desk_range.get_untracked().as_ref(),
                )
            } else {
                desk.desk.id
            };
            self.launch_workspace.set(id);
            self.launch_pending.set(Some(PendingDesk {
                key: desk.desk.key.clone(),
                token: 0,
                id: desk.desk.id,
                screen: Some(self.screen_name.clone()),
            }));
            self.focus_this_screen();
            self.hyprland.dispatch(&focus_workspace_dispatch(id));
        } else if !desk.desk.current {
            self.hyprland
                .dispatch(&focus_workspace_dispatch(desk.desk.id));
        }
        self.phase.set(RecentsPhase::Launching);
        self.chrome.set(0.0);
        if self.open.get_untracked() {
            self.shell_state.close_all();
        }
        self.run_settle(Timing {
            to: 0.0,
            duration: transition::LAUNCH_DURATION,
            curve: Curve::Launch,
        });
    }

    /// `returnToDesk()`.
    pub fn return_to_desk(&self) {
        let index = self.current_index.get_untracked();
        let rect = self
            .result
            .with_untracked(|result| result.tiles.get(index).copied());
        let current = self
            .desk_at(index as i64)
            .is_some_and(|desk| desk.desk.current);
        match rect {
            Some(rect)
                if current
                    && recents_layout::fully_visible(
                        &rect,
                        self.scroller.value.get_untracked(),
                        self.view_width.get_untracked(),
                    ) =>
            {
                self.launch(index as i64, "");
            }
            _ => self.fade_out(),
        }
    }

    /// `back()`.
    pub fn back(&self) {
        let index = self.current_index.get_untracked();
        let rect = self
            .result
            .with_untracked(|result| result.tiles.get(index).copied());
        let visible = rect.is_none_or(|rect| {
            recents_layout::fully_visible(
                &rect,
                self.scroller.value.get_untracked(),
                self.view_width.get_untracked(),
            )
        });
        if visible {
            self.return_to_desk();
        } else {
            self.scroll_to(self.snap_of(index as i64).unwrap_or(0.0), None);
        }
    }

    /// `fadeOut()`.
    pub fn fade_out(&self) {
        let phase = self.phase.get_untracked();
        if phase == RecentsPhase::Closed || phase == RecentsPhase::Closing {
            return;
        }
        self.follow_current.set(false);
        self.settle_animation.stop();
        self.launch_workspace
            .set(self.active_workspace_id.get_untracked());
        self.launch_window.set(String::new());
        self.hand_back_on_demand
            .set(self.moved_windows.get_untracked() || self.switched_desks.get_untracked());
        self.phase.set(RecentsPhase::Closing);
        self.chrome.set(0.0);
        if self.open.get_untracked() {
            self.shell_state.close_all();
        }
        self.fade_animation.start();
    }

    /// `leave()`.
    #[allow(
        dead_code,
        reason = "RecentsWindow.qml's leave(), which nothing in the QML shell calls"
    )]
    pub fn leave(&self) {
        if self.open.get_untracked() {
            self.return_to_desk();
        }
    }

    /// `finishHide()`.
    pub fn finish_hide(&self) {
        self.phase.set(RecentsPhase::Closed);
        self.progress.set(0.0);
        self.resist.set(0.0);
        self.frozen_anchor.set(None);
        self.content_opacity.set(1.0);
        self.revealed.set(false);
        self.reveal_timer.stop();
        if let Some(pending) = self.launch_pending.get_untracked() {
            if let Some(store) = self.store() {
                store.remove_desk(&self.screen_name, &pending.key);
            }
            self.launch_pending.set(None);
        }
        // A desk made here that the wheel switched to is opened now if the overview leaves on it.
        self.wheel_kept.set(Vec::new());
        self.drop_opened_desks();
        if self.hand_back_on_demand.get_untracked() {
            self.focus_timer.restart();
        }
    }

    /// `focusThisScreen()`.
    pub fn focus_this_screen(&self) {
        let focused = self.hyprland.focused_monitor.get_untracked();
        if focused.as_deref() != Some(self.screen_name.as_str()) {
            self.hyprland
                .dispatch(&focus_monitor_dispatch(&self.screen_name));
        }
    }

    /// `hideWindow(address, deskKey, ms)`.
    pub fn hide_window(&self, address: &str, desk_key: &str, ms: f64) {
        let mut hidden = self.hidden_windows.get_untracked();
        hidden.insert(
            address.to_owned(),
            HiddenWindow {
                key: desk_key.to_owned(),
                until: now_ms() + ms,
            },
        );
        self.hidden_windows.set(hidden);
        // hiddenPrune.restart(): running follows its binding (the map is not empty now), so this only starts the
        // interval over (Qt's restart() leaves the binding in place; HyperTK's would replace it when stopped).
        if self.hidden_prune.running.get_untracked() {
            self.hidden_prune.restart();
        }
    }

    /// `closeWindow(address)`: Hyprland's close request (never a kill).
    pub fn close_window(&self, address: &str) {
        self.hyprland.dispatch(&close_window_dispatch(address));
    }

    /// `recentWindowOn(workspace)`: the window Hyprland focused last there, "" for none.
    pub fn recent_window_on(&self, workspace: i64) -> String {
        let mut best: Option<(i64, String)> = None;
        for entry in self.window_list.get_untracked() {
            if entry.window.workspace != workspace || entry.window.hidden {
                continue;
            }
            let order = entry.window.focus_history_id.unwrap_or(-1);
            if order < 0 {
                continue;
            }
            if best.as_ref().is_none_or(|(best, _)| order < *best) {
                best = Some((order, entry.window.address.clone()));
            }
        }
        best.map(|(_, address)| address).unwrap_or_default()
    }

    /// `moveWindow(address, desk)`.
    pub fn move_window(&self, address: &str, desk: &DeskEntry) {
        let mut id = desk.desk.id;
        if desk.desk.pending {
            let workspaces = self.workspaces_now();
            if workspaces
                .iter()
                .any(|ws| ws.id == id && ws.monitor.as_deref() != Some(self.screen_name.as_str()))
            {
                id = recents_layout::new_workspace_id(
                    &workspaces,
                    &self.pending_except(&desk.desk.key),
                    self.desk_range.get_untracked().as_ref(),
                );
            }
            self.focus_this_screen();
        }
        self.hyprland.dispatch(&move_window_dispatch(id, address));
        self.moved_windows.set(true);
        self.refresh();
    }

    /// `deskDismissed(key)`.
    pub fn desk_dismissed(&self, key: &str) {
        let desks = self.desks.get_untracked();
        let clearing = self.clearing.get_untracked();
        // Clearing all, the windows close together once every tile has gone.
        if let Some(desk) = desks.iter().find(|desk| desk.desk.key == key)
            && !clearing
        {
            for window in &desk.windows {
                self.close_window(&window.window.address);
            }
            if desk.desk.pending
                && let Some(store) = self.store()
            {
                store.remove_desk(&self.screen_name, key);
            }
        }
        // A tile gone before the one in the middle: the middle one stays, and the tiles before it close the gap.
        let index = desks.iter().position(|desk| desk.desk.key == key);
        let (snaps, page) = self
            .result
            .with_untracked(|result| (result.snaps.clone(), result.page_size));
        let target = self.scroller.target.get_untracked();
        let middle = snaps.iter().enumerate().fold(0, |best, (i, s)| {
            if (s - target).abs() < (snaps[best] - target).abs() {
                i
            } else {
                best
            }
        });
        if let Some(index) = index
            && index < middle
            && !clearing
        {
            self.scroller
                .jump(Some((self.scroller.value.get_untracked() - page).max(0.0)));
            for tile in self.tiles.borrow().clone() {
                tile.shift_layout(page);
            }
        }
        let mut dismissed = self.dismissed_desks.get_untracked();
        dismissed.push(key.to_owned());
        self.dismissed_desks.set(dismissed);
        self.refuse_timer.restart();
        // The keys go on to the tile that takes the gone one's place.
        let count = self.desks_len();
        self.focus_index
            .set(self.focus_index.get_untracked().min((count - 1).max(0)));
        // Android goes home once the last tile is gone.
        if count == 0 && !self.clearing.get_untracked() {
            self.fade_out();
        }
    }

    /// `clearAll()`.
    pub fn clear_all(&self) {
        if self.clearing.get_untracked()
            || self.desks_len() == 0
            || self.phase.get_untracked() != RecentsPhase::Open
        {
            return;
        }
        self.clearing.set(true);
        for tile in self.tiles.borrow().clone() {
            tile.dismiss(0.0);
        }
        self.close_all_timer.restart();
    }

    /// `addDesk(side)`.
    pub fn add_desk(&self, side: Side) {
        let id = match side {
            Side::Left => self.left_desk_id.get_untracked(),
            Side::Right => self.right_desk_id.get_untracked(),
        };
        if self.phase.get_untracked() != RecentsPhase::Open
            || self.add_fade.running().get_untracked()
            || id <= 0
        {
            return;
        }
        self.adding_side.set(Some(side));
        self.add_fade.start();
    }

    /// `createDesk()`.
    pub fn create_desk(&self) {
        let side = self.adding_side.get_untracked();
        let id = match side {
            Some(Side::Left) => self.left_desk_id.get_untracked(),
            _ => self.right_desk_id.get_untracked(),
        };
        if id <= 0 {
            return;
        }
        let Some(store) = self.store() else {
            return;
        };
        self.spawn_key
            .set(format!("new:{}", store.next_desk_token.get_untracked()));
        store.add_desk(&self.screen_name, id);
        // The Repeater makes the new desk's tile at once (it springs in from where the row is now).
        if let Some(this) = self.this.upgrade() {
            this.sync_tiles();
        }
        if side == Some(Side::Left) {
            return;
        }
        // At the right end the new desk is the row's first: the tiles already there stay where they are on the
        // screen, the row scrolling by a page as each of them moves a page on, both at once.
        let page = self.result.with_untracked(|result| result.page_size);
        self.scroller
            .jump(Some(self.scroller.value.get_untracked() + page));
        for tile in self.tiles.borrow().clone() {
            tile.settle_layout();
        }
        if self.focus_index.get_untracked() >= 0 {
            self.focus_index.set(self.focus_index.get_untracked() + 1);
        }
    }

    /// `scrollTo(target, velocity)`: velocity in px per second.
    pub fn scroll_to(&self, target: f64, velocity: Option<f64>) {
        let max = self.result.with_untracked(|result| result.max_scroll);
        self.scroller.animate(target.min(max).max(0.0), velocity);
    }

    /// `focusRect(index)`.
    pub fn focus_rect(&self, index: i64) -> Option<Rect> {
        let count = self.desks_len();
        self.result.with_untracked(|result| {
            if index < 0 {
                Some(result.add_desk)
            } else if index == count {
                Some(result.add_desk_left)
            } else if index > count {
                None
            } else {
                result.tiles.get(index as usize).copied()
            }
        })
    }

    /// `showFocus()`.
    pub fn show_focus(&self) {
        if let Some(rect) = self.focus_rect(self.focus_index.get_untracked()) {
            let target = self.result.with_untracked(|result| {
                recents_layout::scroll_to_show(result, &rect, self.view_width.get_untracked())
            });
            self.scroll_to(target, None);
        }
    }

    /// `moveFocus(key)`.
    pub fn move_focus(&self, key: Key) {
        self.keyboard_used.set(true);
        self.wheel_desk_id.set(0);
        self.focus_index.set(recents_layout::neighbour(
            self.focus_index.get_untracked(),
            key,
            self.desks_len() as usize,
            Some(&Shown {
                left: self.left_desk_id.get_untracked() > 0,
                right: self.right_desk_id.get_untracked() > 0,
            }),
        ));
        self.show_focus();
    }

    /// `switchDesk(index)`.
    pub fn switch_desk(&self, index: i64) {
        let Some(desk) = self.desk_at(index) else {
            return;
        };
        if self.phase.get_untracked() != RecentsPhase::Open {
            return;
        }
        let mut id = desk.desk.id;
        if desk.desk.pending {
            let workspaces = self.workspaces_now();
            if workspaces.iter().any(|ws| ws.id == id) {
                id = recents_layout::new_workspace_id(
                    &workspaces,
                    &self.pending_except(&desk.desk.key),
                    self.desk_range.get_untracked().as_ref(),
                );
            }
            if let Some(store) = self.store() {
                store.keep_desk_number(&self.screen_name, &desk.desk.key, id);
            }
            let mut kept = self.wheel_kept.get_untracked();
            if !kept.contains(&desk.desk.key) {
                kept.push(desk.desk.key.clone());
                self.wheel_kept.set(kept);
            }
            self.focus_this_screen();
        }
        if id != self.active_workspace_id.get_untracked() {
            self.hyprland.dispatch(&focus_workspace_dispatch(id));
        }
        self.wheel_desk_id.set(id);
        self.switched_desks.set(true);
        self.focus_index.set(index);
        self.scroll_to(self.snap_of(index).unwrap_or(0.0), None);
    }

    /// `followSwitch()`.
    pub fn follow_switch(&self) {
        let wheel = self.wheel_desk_id.get_untracked();
        if wheel == 0 || self.phase.get_untracked() != RecentsPhase::Open {
            return;
        }
        let Some(index) = self
            .desks
            .with_untracked(|desks| desks.iter().position(|desk| desk.desk.id == wheel))
        else {
            return;
        };
        let Some(target) = self.snap_of(index as i64) else {
            return;
        };
        self.focus_index.set(index as i64);
        if (self.scroller.target.get_untracked() - target).abs() > 0.5 {
            self.scroll_to(target, None);
        }
    }

    /// `wheelBy(delta)`: eighths of a degree, positive upwards or to the left (`angleDelta`).
    pub fn wheel_by(&self, delta: f64) {
        if self.phase.get_untracked() != RecentsPhase::Open {
            return;
        }
        let notch = recents_layout::wheel_step(
            self.wheel_remainder.get_untracked(),
            delta,
            self.wheel_guard.running.get_untracked(),
        );
        self.wheel_remainder.set(notch.remainder);
        if notch.step == 0 {
            return;
        }
        let wheel = self.wheel_desk_id.get_untracked();
        let from = if wheel != 0 {
            self.desks
                .with_untracked(|desks| desks.iter().position(|desk| desk.desk.id == wheel))
                .map_or(-1, |index| index as i64)
        } else {
            -1
        };
        // The row lays its first tile at the right: the lower numbers have the higher indices.
        let base = if from >= 0 {
            from
        } else {
            self.current_index.get_untracked() as i64
        };
        let index = base + i64::from(notch.step);
        if index < 0 || index >= self.desks_len() {
            return;
        }
        self.switch_desk(index);
        self.wheel_guard.restart();
    }

    /// `pointerState.sample(x, y, t)`: the last 12 samples.
    fn sample(&self, x: f64, y: f64, t: f64) {
        let mut samples = self.samples.borrow_mut();
        samples.push(Sample { t, x, y });
        let excess = samples.len().saturating_sub(12);
        samples.drain(..excess);
    }

    fn slop(&self) -> f64 {
        START_DRAG_DISTANCE * self.dp_now().max(1.0)
    }

    /// `pointerState.press(x, y, t, byFinger)`.
    pub fn pointer_press(&self, x: f64, y: f64, t: f64, finger: bool) {
        let state = &self.pointer;
        state.tracking.set(false);
        if state.blocked.get_untracked() {
            return;
        }
        state.tracking.set(true);
        // A press takes the row over from the wheel.
        self.wheel_desk_id.set(0);
        state.finger.set(finger);
        state.start_x.set(x);
        state.start_y.set(y);
        let value = self.scroller.value.get_untracked();
        state.caught_row.set(
            self.scroller.running.get_untracked()
                || (value - self.scroller.target.get_untracked()).abs() > 1.0,
        );
        state.start_scroll.set(value);
        self.scroller
            .jump(Some(self.scroller.value.get_untracked()));
        let pressed = self.tile_at(x, y);
        state.pressed.set(pressed);
        let window = self.tile(pressed).map_or_else(String::new, |tile| {
            let p = tile
                .item
                .map_from_item(TkPoint::new(x as f32, y as f32), Some(&self.touch));
            tile.window_at(f64::from(p.x), f64::from(p.y))
        });
        state.pressed_window.set(window.clone());
        state.mode.set(PointerMode::Undecided);
        self.samples.borrow_mut().clear();
        self.sample(x, y, t);
        if finger {
            // A finger held on a window picks it up here, and one resting anywhere before it drags the row still drags
            // it; HyperDE's Hyprland would right-click for a finger resting half a second, cancelling the touch first:
            // hl.dsp.cancel_long_press stops that for this touch.
            self.hyprland.dispatch(CANCEL_LONG_PRESS_DISPATCH);
            if !window.is_empty() {
                self.long_press.restart();
            }
        }
    }

    /// `pointerState.move(x, y, t)`.
    pub fn pointer_move(&self, x: f64, y: f64, t: f64) {
        let state = &self.pointer;
        if state.blocked.get_untracked() || !state.tracking.get_untracked() {
            return;
        }
        self.sample(x, y, t);
        if state.mode.get_untracked() == PointerMode::Carry {
            self.carry(x, y);
            return;
        }
        let dx = x - state.start_x.get_untracked();
        let dy = y - state.start_y.get_untracked();
        if state.mode.get_untracked() == PointerMode::Undecided {
            if dx.hypot(dy) < self.slop() {
                return;
            }
            self.long_press.stop();
            if !state.finger.get_untracked() {
                // A mouse dragging a window picks it up at once, as a pointer drags an icon at once.
                if !state.pressed_window.get_untracked().is_empty() {
                    self.pick_up();
                    if state.mode.get_untracked() == PointerMode::Carry {
                        self.carry(x, y);
                    }
                    return;
                }
                state.mode.set(PointerMode::None);
                return;
            }
            state.mode.set(
                if dy.abs() > dx.abs() && state.pressed.get_untracked() >= 0 {
                    PointerMode::Dismiss
                } else {
                    PointerMode::Scroll
                },
            );
        }
        match state.mode.get_untracked() {
            PointerMode::None => {}
            PointerMode::Dismiss => {
                if let Some(tile) = self.tile(state.pressed.get_untracked()) {
                    tile.drag(dy);
                }
            }
            _ => {
                // Beyond the ends the row follows the finger only a little.
                let raw = state.start_scroll.get_untracked() + dx;
                let max = self.result.with_untracked(|result| result.max_scroll);
                let over = if raw < 0.0 {
                    raw
                } else if raw > max {
                    raw - max
                } else {
                    0.0
                };
                self.scroller.jump(Some(raw - over + over * 0.25));
            }
        }
    }

    /// `pointerState.pickUp()`: the long press (or a mouse's drag) on a window picks it up.
    fn pick_up(&self) {
        let state = &self.pointer;
        let pressed = state.pressed.get_untracked();
        let window = state.pressed_window.get_untracked();
        let Some(picture) = self
            .tile(pressed)
            .and_then(|tile| tile.window_item(&window))
        else {
            return;
        };
        let corner = picture.map_to_item(TkPoint::new(0.0, 0.0), Some(&self.touch));
        let far = picture.map_to_item(
            TkPoint::new(
                picture.width.get_untracked(),
                picture.height.get_untracked(),
            ),
            Some(&self.touch),
        );
        let (start_x, start_y) = (state.start_x.get_untracked(), state.start_y.get_untracked());
        state.grip.set(Point::new(
            start_x - f64::from(corner.x),
            start_y - f64::from(corner.y),
        ));
        state.carried_size.set(Size::new(
            f64::from(far.x - corner.x),
            f64::from(far.y - corner.y),
        ));
        state.pick_top.set(f64::from(corner.y));
        state.carried_from.set(pressed);
        state.carried.set(window);
        state.mode.set(PointerMode::Carry);
        self.carry(start_x, start_y);
    }

    /// `pointerState.carry(x, y)`: over another desk, the window would go there, and that desk lights up.
    fn carry(&self, x: f64, y: f64) {
        let state = &self.pointer;
        state.position.set(Point::new(x, y));
        let over = self.tile_at(x, y);
        state
            .drop_index
            .set(if over != state.carried_from.get_untracked() {
                over
            } else {
                -1
            });
    }

    /// `edgeScroll.onTriggered`: a window carried near an end of the row scrolls the row that way.
    fn edge_scroll_step(&self) {
        let state = &self.pointer;
        let max = self.result.with_untracked(|result| result.max_scroll);
        let value = self.scroller.value.get_untracked();
        let next = (value
            + self.dp_now()
                * 14.0
                * state.edge_depth.get_untracked().max(0.2)
                * f64::from(state.edge_direction.get_untracked()))
        .min(max)
        .max(0.0);
        if next != value {
            self.scroller.jump(Some(next));
            let position = state.position.get_untracked();
            self.carry(position.x, position.y);
        }
    }

    /// `pointerState.endCarry()`.
    fn end_carry(&self) {
        let state = &self.pointer;
        state.carried.set(String::new());
        state.carried_from.set(-1);
        state.drop_index.set(-1);
        state.flying.set(false);
    }

    /// `pointerState.letGo(x, y, v)`: onto the desk under it, thrown onto the next desk the way it was thrown, flown
    /// off upwards and closed, or back into its desk.
    fn let_go(&self, x: f64, y: f64, v: Point) {
        let state = &self.pointer;
        let address = state.carried.get_untracked();
        if address.is_empty() {
            self.end_carry();
            return;
        }
        let desks = self.desks.get_untracked();
        let centres: Vec<f64> = (0..desks.len())
            .map(|index| {
                self.tile(index as i64).map_or(f64::NAN, |tile| {
                    let width = tile.item.width.get_untracked();
                    f64::from(
                        tile.item
                            .map_to_item(TkPoint::new(width / 2.0, 0.0), Some(&self.touch))
                            .x,
                    )
                })
            })
            .collect();
        let carried_from = state.carried_from.get_untracked();
        let toward = recents_layout::nearest_toward(
            &centres,
            x,
            if v.x > 0.0 { 1.0 } else { -1.0 },
            usize::try_from(carried_from).ok(),
        );
        let drop_index = state.drop_index.get_untracked();
        let carried_size = state.carried_size.get_untracked();
        let grip = state.grip.get_untracked();
        let outcome = if state.finger.get_untracked() {
            motion::carry_outcome(
                usize::try_from(drop_index).ok(),
                &v,
                state.start_y.get_untracked() - y,
                state.pick_top.get_untracked() + carried_size.height,
                self.dp_now(),
                self.slop(),
                toward.is_some(),
            )
        } else if drop_index >= 0 {
            CarryOutcome::Move
        } else {
            CarryOutcome::Back
        };
        let from = usize::try_from(carried_from)
            .ok()
            .and_then(|index| desks.get(index))
            .map(|desk| desk.desk.key.clone())
            .unwrap_or_default();
        match outcome {
            CarryOutcome::Move => {
                let target = self.desk_at(drop_index);
                self.hide_window(&address, &from, 1000.0);
                self.end_carry();
                if let Some(target) = target {
                    self.move_window(&address, &target);
                }
            }
            CarryOutcome::Throw => {
                let Some(toward) = toward else {
                    self.end_carry();
                    return;
                };
                // The desk it goes to lights up and comes into the middle as the window flies into it.
                state.drop_index.set(toward as i64);
                let scroll = self.scroller.value.get_untracked();
                let snap = self.snap_of(toward as i64).unwrap_or(scroll);
                let centre = self.tile(toward as i64).map_or(Point::new(x, y), |tile| {
                    let (w, h) = (
                        tile.item.width.get_untracked(),
                        tile.item.height.get_untracked(),
                    );
                    let p = tile
                        .item
                        .map_to_item(TkPoint::new(w / 2.0, h / 2.0), Some(&self.touch));
                    Point::new(f64::from(p.x), f64::from(p.y))
                });
                let landing = Point::new(centre.x + snap - scroll, centre.y);
                self.scroll_to(snap, None);
                state.flight_close.set(0.0);
                self.fly_away(
                    Point::new(
                        landing.x - carried_size.width / 2.0 + grip.x,
                        landing.y - carried_size.height / 2.0 + grip.y,
                    ),
                    desks.get(toward).cloned(),
                    from,
                );
            }
            CarryOutcome::Close => {
                // Up and out of the overview, then Hyprland's close request (never a kill).
                state.flight_close.set(1.0);
                let position = state.position.get_untracked();
                self.fly_away(
                    Point::new(
                        position.x,
                        grip.y - carried_size.height - self.dp_now() * 16.0,
                    ),
                    None,
                    from,
                );
            }
            CarryOutcome::Back => self.end_carry(),
        }
    }

    /// `pointerState.flyAway(to, desk, from)`.
    fn fly_away(&self, to: Point, desk: Option<DeskEntry>, from: String) {
        let state = &self.pointer;
        state.flying.set(true);
        *self.flight.borrow_mut() = Flight {
            address: state.carried.get_untracked(),
            desk,
            from,
        };
        self.flight_from.set(state.position.get_untracked());
        self.flight_to.set(to);
        self.flight_fraction.set(0.0);
        self.carry_flight.start();
    }

    /// `pointerState.land()`: the flight is over: the window goes to its desk or is asked to close.
    fn land(&self) {
        let flight = std::mem::take(&mut *self.flight.borrow_mut());
        match &flight.desk {
            Some(desk) => {
                self.hide_window(&flight.address, &flight.from, 1000.0);
                self.move_window(&flight.address, desk);
            }
            None => {
                self.hide_window(&flight.address, "*", 2500.0);
                self.close_window(&flight.address);
            }
        }
        self.end_carry();
    }

    /// `carriedCopy.onHeldChanged`, and its picture: a second live capture of the carried window while held.
    fn held_changed(&self, held: bool) {
        self.copy_fade.set(1.0);
        if held {
            self.lift_animation.start();
        } else {
            self.lift_animation.stop();
            self.lift.set(0.0);
        }
        let address = self.pointer.carried.get_untracked();
        let known = self
            .window_list
            .with_untracked(|list| list.iter().any(|entry| entry.window.address == address));
        let thumbnail = if held && known {
            self.thumbnails.window(&address, true)
        } else {
            None
        };
        self.carried_capture.source.set(
            thumbnail
                .as_ref()
                .map(|thumbnail| thumbnail.texture.clone()),
        );
        *self.carried_thumbnail.borrow_mut() = thumbnail;
    }

    /// `pointerState.release(x, y, t)`.
    pub fn pointer_release(&self, x: f64, y: f64, t: f64) {
        let state = &self.pointer;
        self.long_press.stop();
        let tracked = state.tracking.get_untracked();
        state.tracking.set(false);
        if state.blocked.get_untracked() || !tracked {
            self.end_carry();
            state.mode.set(PointerMode::Undecided);
            return;
        }
        self.sample(x, y, t);
        let v = motion::velocity(&self.samples.borrow(), 80.0);
        let pressed = state.pressed.get_untracked();
        match state.mode.get_untracked() {
            PointerMode::Carry => self.let_go(x, y, v),
            PointerMode::Dismiss => {
                if let Some(tile) = self.tile(pressed) {
                    tile.release(v.y);
                }
            }
            PointerMode::Scroll => {
                let (snaps, page) = self
                    .result
                    .with_untracked(|result| (result.snaps.clone(), result.page_size));
                let target = recents_layout::snap_target(
                    &snaps,
                    state.start_scroll.get_untracked(),
                    self.scroller.value.get_untracked(),
                    v.x,
                    page,
                    self.dp_now(),
                );
                self.scroll_to(target, Some(v.x * 1000.0));
            }
            // A mouse's drag that was no window's does nothing.
            PointerMode::None => {}
            // A tap that caught the moving row only stops it.
            PointerMode::Undecided if state.caught_row.get_untracked() => {}
            PointerMode::Undecided => {
                if pressed >= 0 {
                    // A desk chosen here comes over the desktop if it was home.
                    self.shell_state.leave_home(&self.screen_name);
                    self.launch(pressed, &state.pressed_window.get_untracked());
                } else {
                    self.return_to_desk();
                }
            }
        }
        state.mode.set(PointerMode::Undecided);
        state.pressed.set(-1);
        state.pressed_window.set(String::new());
    }

    /// `pointerState.cancel()`.
    pub fn pointer_cancel(&self) {
        let state = &self.pointer;
        self.long_press.stop();
        state.tracking.set(false);
        match state.mode.get_untracked() {
            PointerMode::Dismiss => {
                if let Some(tile) = self.tile(state.pressed.get_untracked()) {
                    tile.release(0.0);
                }
            }
            PointerMode::Scroll => {
                let (snaps, page) = self
                    .result
                    .with_untracked(|result| (result.snaps.clone(), result.page_size));
                let target = recents_layout::snap_target(
                    &snaps,
                    state.start_scroll.get_untracked(),
                    self.scroller.value.get_untracked(),
                    0.0,
                    page,
                    self.dp_now(),
                );
                self.scroll_to(target, None);
            }
            _ => {}
        }
        self.end_carry();
        state.mode.set(PointerMode::Undecided);
        state.pressed.set(-1);
        state.pressed_window.set(String::new());
    }

    /// `pressKey(key)`: whether the key did something.
    pub fn press_key(&self, keysym: Keysym) -> bool {
        if self.phase.get_untracked() != RecentsPhase::Open {
            return keysym == Keysym::ESCAPE;
        }
        match keysym {
            Keysym::ESCAPE => self.back(),
            Keysym::LEFT => self.move_focus(Key::Left),
            Keysym::RIGHT => self.move_focus(Key::Right),
            Keysym::TAB => self.move_focus(Key::Next),
            Keysym::ISO_LEFT_TAB => self.move_focus(Key::Previous),
            Keysym::RETURN | Keysym::KP_ENTER | Keysym::SPACE => {
                let focus = self.focus_index.get_untracked();
                let count = self.desks_len();
                if focus < 0 {
                    self.add_desk(Side::Right);
                } else if focus == count {
                    self.add_desk(Side::Left);
                } else if focus > count {
                    self.clear_all();
                } else {
                    self.shell_state.leave_home(&self.screen_name);
                    self.launch(focus, "");
                }
            }
            Keysym::DELETE | Keysym::BACKSPACE => {
                let focus = self.focus_index.get_untracked();
                if focus >= 0 && focus < self.desks_len() {
                    self.keyboard_used.set(true);
                    if let Some(tile) = self.tile(focus) {
                        tile.dismiss(0.0);
                    }
                }
            }
            _ => return false,
        }
        true
    }

    /// `onOpenChanged`.
    fn open_changed(&self, open: bool) {
        let phase = self.phase.get_untracked();
        if open {
            if phase == RecentsPhase::Settling || phase == RecentsPhase::Gesture {
                // The finger lifted on the overview: the settling goes on, and the overview takes the keyboard.
            } else if phase != RecentsPhase::Open {
                self.open_atomically();
            }
            self.item.force_active_focus();
        } else if matches!(
            phase,
            RecentsPhase::Open | RecentsPhase::Opening | RecentsPhase::Settling
        ) {
            self.return_to_desk();
        }
    }

    /// `dropOpenedDesks()`: a desk made here that has since got its workspace on this screen is that workspace's
    /// desk now; not the one being launched, nor those the wheel switched to while the overview is open.
    fn drop_opened_desks(&self) {
        let Some(store) = self.store() else {
            return;
        };
        let entries = store
            .pending_desks
            .with_untracked(|all| all.get(&self.screen_name).cloned().unwrap_or_default());
        let workspaces = self.workspaces_now();
        let launching = self.launch_pending.get_untracked().map(|desk| desk.key);
        let kept = self.wheel_kept.get_untracked();
        for entry in entries {
            if workspaces.iter().any(|ws| {
                ws.id == entry.id && ws.monitor.as_deref() == Some(self.screen_name.as_str())
            }) && launching.as_deref() != Some(entry.key.as_str())
                && !kept.contains(&entry.key)
            {
                store.remove_desk(&self.screen_name, &entry.key);
            }
        }
    }

    /// `revealTimer.onTriggered`.
    fn reveal_tick(&self) {
        let ticks = self.reveal_ticks.get() + 1;
        self.reveal_ticks.set(ticks);
        let phase = self.phase.get_untracked();
        let anchor_empty = self
            .desk_at(self.anchor_index.get_untracked() as i64)
            .is_some_and(|desk| desk.windows.is_empty());
        if phase != RecentsPhase::Closed && (ticks >= 3 || anchor_empty) {
            self.revealed.set(true);
        }
        if self.revealed.get_untracked() || ticks >= 3 || phase == RecentsPhase::Closed {
            self.reveal_timer.stop();
        }
    }

    /// `visible`, for the window (tests).
    #[cfg(test)]
    fn is_shown(&self) -> bool {
        self.shown.get()
    }
}

/// `luaString(value)`: a Lua string literal (`"` and `\` escaped).
pub fn lua_string(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `hl.dsp.focus({ workspace = ID })`.
pub fn focus_workspace_dispatch(id: i64) -> String {
    format!("hl.dsp.focus({{ workspace = {id} }})")
}

/// `hl.dsp.focus({ monitor = "NAME" })` (`lua_string`).
pub fn focus_monitor_dispatch(name: &str) -> String {
    format!("hl.dsp.focus({{ monitor = {} }})", lua_string(name))
}

/// `hl.dsp.focus({ window = "address:0xADDRESS" })`.
pub fn focus_window_dispatch(address: &str) -> String {
    format!("hl.dsp.focus({{ window = \"address:0x{address}\" }})")
}

/// `hl.dsp.window.close({ window = "address:0xADDRESS" })`.
pub fn close_window_dispatch(address: &str) -> String {
    format!("hl.dsp.window.close({{ window = \"address:0x{address}\" }})")
}

/// `hl.dsp.window.move({ workspace = ID, window = "address:0xADDRESS", follow = false })`.
pub fn move_window_dispatch(id: i64, address: &str) -> String {
    format!(
        "hl.dsp.window.move({{ workspace = {id}, window = \"address:0x{address}\", follow = false }})"
    )
}

/// Untracked reads of a prop's or memo's value by reference (`untracked(|| x.with(f))`).
pub(crate) trait Peek<T> {
    fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R;
}

impl<T: Clone + PartialEq + 'static> Peek<T> for Memo<T> {
    fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        hypertk::untracked(|| self.with(f))
    }
}

impl<T: Clone + PartialEq + 'static> Peek<T> for Prop<T> {
    fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        hypertk::untracked(|| self.with(f))
    }
}

#[cfg(test)]
mod tests;
