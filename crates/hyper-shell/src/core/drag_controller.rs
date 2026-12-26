// Ported from hyper-shell (Apache-2.0):
//   Core/DragController.qml
// See LICENSES/Apache-2.0.txt.
//
// The drag follows Launcher3's dragndrop/DragController with its drop targets (AOSP android17-qpr2-release) as the QML
// file describes it.
//
// PORT: the QML singleton reaches ShellState, HomeItems, FolderState and Quickshell.screens by name; here
// `DragController::connect` takes them (the context calls it, docs/SHELL-P3.md "Requests to the shared files").
// `DragController::new` is P1's inert controller (it refuses every drag), kept for tests that need none. The JS objects
// `item`, `source`, `target`, `lastResult` and `pendingUninstall` are `DragItem`, the logic's `Source` and `Target`,
// `DropOutcome` and `PendingUninstall`; `plain()` (a deep copy through JSON) is a clone. Their JSON for `home state`
// is written by `item_json`, `source_json`, `target_json` and `outcome_json` with the members in the order the QML
// builds them. A result's `to` that the QML takes from a zone as a plain object is a `Rect` here.
//
// Owner: p3-home.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::drag_motion;
use hyper_shell_logic::core::drag_targets::{
    self, AllAppsCell, AllAppsZone, DesktopGridZone, DesktopZone, DockZone, DropBarZone,
    FolderPanelZone, Source, Target, Zones,
};
use hyper_shell_logic::core::home_grid::{self, Dragged, Placement};
use hyper_shell_logic::core::home_items::{self as items, Container, Kind, Model, Where};
use hyper_shell_logic::core::uninstall::{self, Classified};
use hyper_shell_logic::geometry::Rect;
use hyper_shell_logic::home::home_desktop::DropAnimationKind;
use hypertk::{Memo, Prop, Screens, Signal, Subscription, Timer};
use serde_json::{Value, json};

use crate::core::folder_state::FolderState;
use crate::core::home_items::HomeItems;
use crate::core::shell_state::{DrawerState, ShellState};
use crate::widgets::folder_icon::PreviewItem;

/// `phase`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DragPhase {
    #[default]
    Idle,
    PreDrag,
    Dragging,
    Dropping,
}

impl DragPhase {
    /// The QML's name (`home state`): "idle", "preDrag", "dragging", "dropping".
    pub fn name(self) -> &'static str {
        match self {
            DragPhase::Idle => "idle",
            DragPhase::PreDrag => "preDrag",
            DragPhase::Dragging => "dragging",
            DragPhase::Dropping => "dropping",
        }
    }
}

/// `item`: the dragged item `{ id, kind, app, name, items }` (`id` "" for an app lifted from all apps).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DragItem {
    pub id: String,
    pub kind: Kind,
    pub app: String,
    pub name: String,
    /// A folder's apps (the dock passes them resolved, the desktop by id only).
    pub items: Vec<PreviewItem>,
}

/// One zone published for a screen (`publishZone(screen, name, geometry)`); `None` removes it.
#[derive(Clone, Debug, PartialEq)]
#[allow(
    dead_code,
    reason = "`AllApps` is all apps' zone (app_drawer/drawer_content.rs, p3-drawer-navigation)"
)]
pub enum Zone {
    DropBar(Option<DropBarZone>),
    FolderPanel(Option<FolderPanelZone>),
    Dock(Option<DockZone>),
    AllApps(Option<AllAppsZone>),
    Desktop(Option<DesktopZone>),
    DesktopGrid(Option<DesktopGridZone>),
}

/// `lastResult.action`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropAction {
    Placed,
    Inserted,
    FolderCreated,
    AddedToFolder,
    TakenOut,
    Removed,
    UninstallAsked,
    Cancelled,
}

impl DropAction {
    /// The QML's name: "placed", "inserted", "folderCreated", "addedToFolder", "takenOut", "removed",
    /// "uninstallAsked", "cancelled".
    pub fn name(self) -> &'static str {
        match self {
            DropAction::Placed => "placed",
            DropAction::Inserted => "inserted",
            DropAction::FolderCreated => "folderCreated",
            DropAction::AddedToFolder => "addedToFolder",
            DropAction::TakenOut => "takenOut",
            DropAction::Removed => "removed",
            DropAction::UninstallAsked => "uninstallAsked",
            DropAction::Cancelled => "cancelled",
        }
    }
}

/// `lastResult`: `{ action, itemId, target, animation, to, duration }` (`to` in the screen's px, `duration` ms).
#[derive(Clone, Debug, PartialEq)]
pub struct DropOutcome {
    pub action: DropAction,
    pub item_id: String,
    pub target: Target,
    pub animation: DropAnimationKind,
    pub to: Rect,
    pub duration: f64,
}

/// `pendingUninstall`: `{ screen, item, info }` while the uninstall dialog is up.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingUninstall {
    pub screen: String,
    pub item: DragItem,
    pub info: Classified,
}

/// The logical size of a screen by name (`Quickshell.screens.find(...)`'s width and height), `None` for no such screen.
pub type ScreenSizeOf = Rc<dyn Fn(&str) -> Option<(f64, f64)>>;

/// The screen sizes the controller clamps the finger to: from the app's `Screens`, none without them (headless: no
/// clamping, as the QML without a screen of that name).
pub fn screen_size_of(screens: Option<Screens>) -> ScreenSizeOf {
    Rc::new(move |name: &str| {
        screens
            .as_ref()?
            .by_name(name)
            .map(|screen| (f64::from(screen.width()), f64::from(screen.height())))
    })
}

/// What the live controller reaches (the QML singleton's collaborators) and its timers.
struct Live {
    shell_state: Rc<ShellState>,
    home_items: Rc<HomeItems>,
    folder_state: Rc<FolderState>,
    screen_size: ScreenSizeOf,
    /// `springLoad`: SpringLoadedDragController's hover over the desktop button.
    spring_load: Timer,
    /// `reorderTimer`: Workspace.REORDER_TIMEOUT.
    reorder_timer: Timer,
    /// `folderExit`: Folder.ON_EXIT_CLOSE_DELAY.
    folder_exit: Timer,
    /// `springExit`: the spring-loaded desktop's exit after the drop.
    spring_exit: Timer,
    /// `settle`: ends a drop nobody animated.
    settle: Timer,
    _subscriptions: RefCell<Vec<Subscription>>,
}

/// The drag of an icon, one at a time for every window and screen (Core/DragController.qml): a long press lifts an icon
/// with its popup (the pre-drag) or a pointer's drag lifts it at once; past 16 dp it follows the finger over the drop
/// target bar, an open folder, the dock, all apps and the desktop; the drop applies to `HomeItems`. The source window
/// feeds the finger (`begin`, `move_to`, `release`, `cancel`, in its screen's logical px); every window publishes where
/// its targets are (`publish_zone`); the home overlay animates the drop and calls `animation_done`.
pub struct DragController {
    /// `screen`: the output the drag is on, "" when idle.
    pub screen: Prop<String>,
    /// `phase`.
    pub phase: Prop<DragPhase>,
    /// `active`: `phase !== "idle"`.
    pub active: Memo<bool>,
    /// `item`.
    pub item: Prop<Option<DragItem>>,
    /// `source`: where the item comes from (`rect`: the icon in screen px, where a cancelled drag flies back).
    pub source: Prop<Option<Source>>,
    /// `fromTouch`.
    pub from_touch: Prop<bool>,
    /// `x`, `y`: the finger, the screen's logical px (clamped to the screen).
    pub x: Prop<f64>,
    pub y: Prop<f64>,
    /// `grabX`, `grabY`: the icon's top-left relative to the finger at pickup.
    pub grab_x: Prop<f64>,
    pub grab_y: Prop<f64>,
    /// `iconSize`.
    pub icon_size: Prop<f64>,
    /// `distance`: the path length since the press, px.
    pub distance: Prop<f64>,
    /// `target`: the target under the finger, `Target::None` before the drag starts.
    pub target: Prop<Target>,
    /// `acceptingItem`: the icon whose folder ring accepts the drop, "" for none.
    pub accepting_item: Prop<String>,
    /// `zones`: per output, as published.
    pub zones: Prop<BTreeMap<String, Zones>>,
    /// `desktopVisible`.
    pub desktop_visible: Prop<bool>,
    /// `desktopScreen`.
    pub desktop_screen: Prop<String>,
    /// `reorderPreview`: the desktop's placements after the pending reorder, `None` otherwise.
    pub reorder_preview: Prop<Option<Vec<Placement>>>,
    /// `lastResult`.
    pub last_result: Prop<Option<DropOutcome>>,
    /// `pendingUninstall`.
    pub pending_uninstall: Prop<Option<PendingUninstall>>,
    /// `uninstallInfo`: the dragged app's (`None`: no Uninstall button).
    pub uninstall_info: Prop<Option<Classified>>,
    /// `dropButtons`: `DragTargets.dropButtons(source, uninstallInfo)`.
    pub drop_buttons: Prop<Vec<String>>,
    /// `pxPerDp`: `ShellState.drawerMetricsOf(screen).pxPerDp`.
    pub px_per_dp: Memo<f64>,
    /// `preDragStarted(screen)`.
    pub pre_drag_started: Signal<String>,
    /// `dragStarted(screen)`: popups close.
    pub drag_started: Signal<String>,
    /// `preDragEnded(screen)`: `ended` follows at once.
    pub pre_drag_ended: Signal<String>,
    /// `dropped(screen, target, result)`.
    pub dropped: Signal<(String, Target, DropOutcome)>,
    /// `uninstallRequested(screen, item, info)`.
    pub uninstall_requested: Signal<(String, DragItem, Classified)>,
    /// `uninstallConfirmed(screen, item, info)`.
    pub uninstall_confirmed: Signal<(String, DragItem, Classified)>,
    /// `noRoom(screen)`.
    pub no_room: Signal<String>,
    /// `ended(screen)`.
    pub ended: Signal<String>,
    /// `flyBack(to, fade)`.
    pub fly_back: Signal<(Rect, bool)>,
    /// `lastX`, `lastY`.
    last_x: Cell<f64>,
    last_y: Cell<f64>,
    /// `reorderKey`.
    reorder_key: RefCell<String>,
    /// `None` for P1's inert controller.
    live: Option<Live>,
}

/// `squareAt(cx, cy, size)`.
fn square_at(cx: f64, cy: f64, size: f64) -> Rect {
    Rect::new(cx - size / 2.0, cy - size / 2.0, size, size)
}

/// `Items.place(model, id, where)` when it hands back a new model, `None` when it hands back `model` itself (the QML's
/// `next === model`). homeItems.js copies the model for every placement its checks let through, also one that leaves
/// the item where it was (an icon dropped back on its own cell or dock slot, an app added to the folder it is first
/// in), and the QML commits and reports that drop; the logic's `place` returns an equal value in both cases, so its
/// checks decide here, in its order: the item exists; all apps takes folders only; a folder takes apps only (and must
/// be a folder); a desktop cell needs an output and whole numbers; only the dock, all apps, the desktop and folders.
fn place_new(model: &Model, id: &str, place: &Where) -> Option<Model> {
    let found = items::item(model, id)?;
    let whole = |value: Option<f64>| {
        value.is_some_and(|number| number.is_finite() && number == number.trunc())
    };
    let goes_through = match place.container {
        Container::AllApps => found.kind() == Kind::Folder,
        Container::Folder => {
            matches!(
                items::item(model, &place.folder_id),
                Some(items::Item::Folder { .. })
            ) && found.kind() == Kind::App
        }
        Container::Desktop => !place.output.is_empty() && whole(place.col) && whole(place.row),
        Container::Dock => true,
        _ => false,
    };
    goes_through.then(|| items::place(model, id, place))
}

/// `Items.addToFolder(model, folderId, id, index)` (`place` into the folder at `index`), as `place_new`.
fn add_to_folder_new(model: &Model, folder_id: &str, id: &str, index: i64) -> Option<Model> {
    place_new(
        model,
        id,
        &Where {
            container: Container::Folder,
            folder_id: folder_id.to_owned(),
            index: Some(index),
            ..Where::default()
        },
    )
}

/// `{ model, action, itemId, folderId }` of a fold (`foldOnto`) or of all apps' folder.
struct Folded {
    model: Model,
    action: DropAction,
    item_id: String,
    folder_id: String,
}

impl DragController {
    /// The props and signals, idle.
    fn build(live: Option<Live>, px_per_dp: Memo<f64>, screen: Prop<String>) -> DragController {
        let phase = Prop::new(DragPhase::Idle);
        let active = {
            let phase = phase.clone();
            Memo::new(move || phase.get() != DragPhase::Idle)
        };
        DragController {
            screen,
            phase,
            active,
            item: Prop::new(None),
            source: Prop::new(None),
            from_touch: Prop::new(false),
            x: Prop::new(0.0),
            y: Prop::new(0.0),
            grab_x: Prop::new(0.0),
            grab_y: Prop::new(0.0),
            icon_size: Prop::new(0.0),
            distance: Prop::new(0.0),
            target: Prop::new(Target::None),
            accepting_item: Prop::new(String::new()),
            zones: Prop::new(BTreeMap::new()),
            desktop_visible: Prop::new(false),
            desktop_screen: Prop::new(String::new()),
            reorder_preview: Prop::new(None),
            last_result: Prop::new(None),
            pending_uninstall: Prop::new(None),
            uninstall_info: Prop::new(None),
            drop_buttons: Prop::new(Vec::new()),
            px_per_dp,
            pre_drag_started: Signal::new(),
            drag_started: Signal::new(),
            pre_drag_ended: Signal::new(),
            dropped: Signal::new(),
            uninstall_requested: Signal::new(),
            uninstall_confirmed: Signal::new(),
            no_room: Signal::new(),
            ended: Signal::new(),
            fly_back: Signal::new(),
            last_x: Cell::new(0.0),
            last_y: Cell::new(0.0),
            reorder_key: RefCell::new(String::new()),
            live,
        }
    }

    /// An inert controller (P1's seam): idle, keeps the zones published to it, refuses every drag.
    #[allow(
        dead_code,
        reason = "P1's inert controller, kept for tests that need no live one (docs/SHELL-P3.md section 2)"
    )]
    pub fn new() -> Rc<DragController> {
        Rc::new(DragController::build(
            None,
            Prop::new(1.0).read_only(),
            Prop::new(String::new()),
        ))
    }

    /// The live controller (what the context makes): it reads `ShellState` (locked, drawer states, drawer metrics,
    /// closing all apps), commits drops to `HomeItems`, closes `FolderState`'s folder, and clamps the finger to the
    /// screen's size. Its timers (spring load 500 ms, reorder 650 ms, folder exit 400 ms, spring-loaded exit 500 ms,
    /// settle `duration + 250` ms) are `hypertk::Timer`s.
    pub fn connect(
        shell_state: &Rc<ShellState>,
        home_items: &Rc<HomeItems>,
        folder_state: &Rc<FolderState>,
        screen_size: ScreenSizeOf,
    ) -> Rc<DragController> {
        let ms = |value: f64| Duration::from_millis(value as u64);
        let screen = Prop::new(String::new());
        let px_per_dp = {
            let (shell_state, screen) = (shell_state.clone(), screen.clone());
            Memo::new(move || shell_state.drawer_metrics_of(&screen.get()).px_per_dp)
        };
        let live = Live {
            shell_state: shell_state.clone(),
            home_items: home_items.clone(),
            folder_state: folder_state.clone(),
            screen_size,
            spring_load: Timer::with_interval(ms(drag_motion::SPRING_LOAD_HOVER_MS)),
            reorder_timer: Timer::with_interval(ms(drag_motion::REORDER_TIMEOUT_MS)),
            folder_exit: Timer::with_interval(ms(drag_motion::FOLDER_EXIT_MS)),
            spring_exit: Timer::with_interval(ms(drag_motion::SPRING_LOADED_EXIT_MS)),
            settle: Timer::new(),
            _subscriptions: RefCell::new(Vec::new()),
        };
        let controller = Rc::new(DragController::build(Some(live), px_per_dp, screen));
        controller.wire();
        controller
    }

    /// The timers' handlers and the `Connections` to ShellState.
    fn wire(self: &Rc<Self>) {
        let Some(live) = &self.live else {
            return;
        };
        let weak = Rc::downgrade(self);
        let on = |f: fn(&DragController)| {
            let weak: Weak<DragController> = weak.clone();
            move |_: &()| {
                if let Some(controller) = weak.upgrade() {
                    f(&controller);
                }
            }
        };
        let mut subscriptions = vec![
            live.spring_load.triggered.connect(on(Self::spring_loaded)),
            live.reorder_timer.triggered.connect(on(Self::reorder_due)),
            live.folder_exit.triggered.connect(on(Self::folder_exited)),
            live.spring_exit.triggered.connect(on(Self::spring_exited)),
            live.settle.triggered.connect(on(Self::animation_done)),
        ];
        // onLockedChanged
        let this = weak.clone();
        subscriptions.push(live.shell_state.locked.on_change(move |&locked| {
            let Some(controller) = this.upgrade() else {
                return;
            };
            if !locked {
                return;
            }
            if controller.active.get_untracked() {
                controller.cancel();
            }
            controller.confirm_uninstall(false);
        }));
        // onDrawerStatesChanged
        let this = weak;
        subscriptions.push(live.shell_state.drawer_states.on_change(move |_| {
            let Some(controller) = this.upgrade() else {
                return;
            };
            if controller.phase.get_untracked() != DragPhase::Dragging {
                return;
            }
            controller.update_desktop_visible();
            controller.update_timers();
        }));
        *live._subscriptions.borrow_mut() = subscriptions;
    }

    /// `springLoad.onTriggered`.
    fn spring_loaded(&self) {
        let Some(live) = &self.live else {
            return;
        };
        let over_desktop = self
            .target
            .with(|target| matches!(target, Target::DropButton { name } if name == "desktop"));
        if self.phase.get_untracked() == DragPhase::Dragging && over_desktop {
            live.shell_state
                .close_app_drawer(&self.screen.get_untracked());
        }
    }

    /// `reorderTimer.onTriggered`.
    fn reorder_due(&self) {
        let screen = self.screen.get_untracked();
        let desktop_zone = self
            .zones
            .with(|zones| zones.get(&screen).and_then(|zone| zone.desktop.clone()));
        let target = self.target.get_untracked();
        let Target::Desktop(drop) = target else {
            return;
        };
        let Some(desktop_zone) = desktop_zone else {
            return;
        };
        if self.phase.get_untracked() != DragPhase::Dragging
            || drop.mode != home_grid::DropKind::Reorder
        {
            return;
        }
        let Some(layout) = desktop_zone.layout else {
            return;
        };
        // Workspace.ReorderAlarmListener: performReorder finds no room on a full grid (mTargetCell -1, -1, the
        // temporary state reverted and no outline), so the occupant stays and a drop there cancels.
        let item_id = self.item.with(|item| {
            item.as_ref()
                .map(|item| item.id.clone())
                .unwrap_or_default()
        });
        let preview = home_grid::reorder(
            &desktop_zone.placements,
            &drop.occupant,
            layout.columns,
            layout.rows,
            Some(&item_id),
        );
        let dragged_id = (!item_id.is_empty()).then_some(item_id.as_str());
        let blocked = home_grid::placement_at(&preview, drop.col, drop.row, dragged_id).is_some();
        self.reorder_preview
            .set(if blocked { None } else { Some(preview) });
    }

    /// `folderExit.onTriggered`.
    fn folder_exited(&self) {
        let Some(live) = &self.live else {
            return;
        };
        if self.phase.get_untracked() == DragPhase::Dragging
            && self.target.with(|target| target.kind() != "folderPanel")
            && self.folder_open_here()
        {
            live.folder_state.close();
            self.update_desktop_visible();
        }
    }

    /// `springExit.onTriggered`.
    fn spring_exited(&self) {
        if matches!(
            self.phase.get_untracked(),
            DragPhase::Dragging | DragPhase::PreDrag
        ) {
            return;
        }
        self.desktop_visible.set(false);
        self.desktop_screen.set(String::new());
    }

    /// `FolderState.isOpenOn(screen, "")`, untracked.
    fn folder_open_here(&self) -> bool {
        let Some(live) = &self.live else {
            return false;
        };
        hypertk::untracked(|| {
            live.folder_state
                .is_open_on(&self.screen.get_untracked(), None)
        })
    }

    /// `ShellState.drawerState(screen)`.
    fn drawer_state(&self) -> DrawerState {
        self.live.as_ref().map_or(DrawerState::Closed, |live| {
            hypertk::untracked(|| live.shell_state.drawer_state(&self.screen.get_untracked()))
        })
    }

    /// `clampX(value)`.
    fn clamp_x(&self, value: f64) -> f64 {
        match self.screen_found() {
            Some((width, _)) => value.min(width).max(0.0),
            None => value,
        }
    }

    /// `clampY(value)`.
    fn clamp_y(&self, value: f64) -> f64 {
        match self.screen_found() {
            Some((_, height)) => value.min(height).max(0.0),
            None => value,
        }
    }

    /// `screenOf(screen)`'s size.
    fn screen_found(&self) -> Option<(f64, f64)> {
        let live = self.live.as_ref()?;
        (live.screen_size)(&self.screen.get_untracked())
    }

    /// The dragged item as the logic's drop rules take it (`{ id, kind, app }`).
    fn dragged(&self) -> Option<Dragged> {
        self.item.with(|item| {
            item.as_ref().map(|item| Dragged {
                id: item.id.clone(),
                kind: item.kind,
                app: item.app.clone(),
            })
        })
    }

    /// `hidesItem(screen, itemId)`: the item is being dragged there, or flies to its new place (tracked).
    pub fn hides_item(&self, screen: &str, item_id: &str) -> bool {
        if !self.active.get() || self.screen.get() != screen || item_id.is_empty() {
            return false;
        }
        if self
            .item
            .with(|item| item.as_ref().is_some_and(|item| item.id == item_id))
        {
            return true;
        }
        self.phase.get() == DragPhase::Dropping
            && self.last_result.with(|result| {
                result
                    .as_ref()
                    .is_some_and(|result| result.item_id == item_id)
            })
    }

    /// `hidesApp(screen, appId)`: all apps' cell of an app hides its icon while the app is lifted from it (tracked).
    #[allow(
        dead_code,
        reason = "all apps' cells read it (app_drawer/app_cell.rs, p3-drawer-navigation)"
    )]
    pub fn hides_app(&self, screen: &str, app_id: &str) -> bool {
        self.active.get()
            && self.screen.get() == screen
            && self.source.with(|source| {
                source
                    .as_ref()
                    .is_some_and(|source| source.container == Container::AllApps)
            })
            && self.item.with(|item| {
                item.as_ref()
                    .is_some_and(|item| item.kind == Kind::App && item.app == app_id)
            })
    }

    /// `uninstallInfoOf(appId)`: `Uninstall.classify` of the app's desktop entry, `None` without one.
    pub fn uninstall_info_of(&self, app_id: &str) -> Option<Classified> {
        let live = self.live.as_ref()?;
        let entry = live.home_items.entry_of(app_id)?;
        uninstall::classify(Some(&uninstall::Entry {
            id: entry.id().to_owned(),
            exec_string: entry.exec_string().to_owned(),
            command: entry.command(),
        }))
    }

    /// `begin(screen, item, source, x, y, grabX, grabY, size, touch, withPopup)`: starts a drag; false while another
    /// one is on, the session is locked, or for an empty screen.
    #[allow(clippy::too_many_arguments)]
    pub fn begin(
        &self,
        screen: &str,
        item: DragItem,
        source: Source,
        x: f64,
        y: f64,
        grab_x: f64,
        grab_y: f64,
        size: f64,
        touch: bool,
        with_popup: bool,
    ) -> bool {
        let Some(live) = &self.live else {
            return false;
        };
        if self.active.get_untracked()
            || live.shell_state.locked.get_untracked()
            || screen.is_empty()
        {
            return false;
        }
        let item = DragItem {
            kind: if item.kind == Kind::Folder {
                Kind::Folder
            } else {
                Kind::App
            },
            ..item
        };
        let source = Source {
            output: if source.output.is_empty() {
                screen.to_owned()
            } else {
                source.output
            },
            index: Some(source.index.unwrap_or(-1)),
            col: Some(source.col.unwrap_or(-1)),
            row: Some(source.row.unwrap_or(-1)),
            rect: Some(source.rect.unwrap_or_default()),
            ..source
        };
        let is_app = item.kind == Kind::App;
        let app = item.app.clone();
        self.item.set(Some(item));
        self.source.set(Some(source.clone()));
        live.spring_exit.stop();
        if self.desktop_screen.get_untracked() != screen {
            self.desktop_visible.set(false);
            self.desktop_screen.set(String::new());
        }
        self.screen.set(screen.to_owned());
        self.from_touch.set(touch);
        let (x, y) = (self.clamp_x(x), self.clamp_y(y));
        self.x.set(x);
        self.y.set(y);
        self.last_x.set(x);
        self.last_y.set(y);
        self.grab_x.set(grab_x);
        self.grab_y.set(grab_y);
        self.icon_size.set(size);
        self.distance.set(0.0);
        self.target.set(Target::None);
        self.reorder_preview.set(None);
        self.reorder_key.borrow_mut().clear();
        self.accepting_item.set(String::new());
        let info = if is_app {
            self.uninstall_info_of(&app)
        } else {
            None
        };
        self.uninstall_info.set(info.clone());
        self.drop_buttons.set(
            drag_targets::drop_buttons(Some(&source), info.as_ref())
                .into_iter()
                .map(str::to_owned)
                .collect(),
        );
        if with_popup {
            self.phase.set(DragPhase::PreDrag);
            self.pre_drag_started.emit(screen.to_owned());
        } else {
            self.start_dragging();
        }
        true
    }

    /// `startDragging()`.
    fn start_dragging(&self) {
        self.phase.set(DragPhase::Dragging);
        self.drag_started.emit(self.screen.get_untracked());
        self.update_desktop_visible();
        self.update_target();
    }

    /// `move(x, y, t)`: the finger, the screen's logical px, t in ms.
    pub fn move_to(&self, x: f64, y: f64, _t: f64) {
        let phase = self.phase.get_untracked();
        if phase != DragPhase::PreDrag && phase != DragPhase::Dragging {
            return;
        }
        let (nx, ny) = (self.clamp_x(x), self.clamp_y(y));
        let distance = drag_motion::add_distance(
            self.distance.get_untracked(),
            self.last_x.get(),
            self.last_y.get(),
            nx,
            ny,
        );
        self.distance.set(distance);
        self.last_x.set(nx);
        self.last_y.set(ny);
        self.x.set(nx);
        self.y.set(ny);
        if phase == DragPhase::PreDrag {
            if drag_motion::starts_drag(distance, self.px_per_dp.get_untracked()) {
                self.start_dragging();
            }
            return;
        }
        self.update_target();
    }

    /// `release(x, y, t)`.
    pub fn release(&self, x: f64, y: f64, t: f64) {
        let phase = self.phase.get_untracked();
        if phase != DragPhase::PreDrag && phase != DragPhase::Dragging {
            return;
        }
        self.move_to(x, y, t);
        if self.phase.get_untracked() == DragPhase::PreDrag {
            self.end_pre_drag();
        } else {
            self.drop();
        }
    }

    /// `cancel()`: a cancelled touch, as a release over nothing (a pre-drag ends as released in place).
    pub fn cancel(&self) {
        match self.phase.get_untracked() {
            DragPhase::PreDrag => self.end_pre_drag(),
            DragPhase::Dragging => {
                self.target.set(Target::None);
                self.accepting_item.set(String::new());
                self.drop();
            }
            _ => {}
        }
    }

    /// `endPreDrag()`.
    fn end_pre_drag(&self) {
        let name = self.screen.get_untracked();
        self.phase.set(DragPhase::Idle);
        self.pre_drag_ended.emit(name.clone());
        self.finish(&name);
    }

    /// `publishZone(screen, name, geometry)`: an equal zone changes nothing; a new one re-resolves the target while
    /// dragging on that screen.
    pub fn publish_zone(&self, screen: &str, zone: Zone) {
        if screen.is_empty() {
            return;
        }
        let current = self
            .zones
            .with(|zones| zones.get(screen).cloned())
            .unwrap_or_default();
        let mut next = current.clone();
        match zone {
            Zone::DropBar(value) => next.drop_bar = value,
            Zone::FolderPanel(value) => next.folder_panel = value,
            Zone::Dock(value) => next.dock = value,
            Zone::AllApps(value) => next.all_apps = value,
            Zone::Desktop(value) => next.desktop = value,
            Zone::DesktopGrid(value) => next.desktop_grid = value,
        }
        // The same zone again, or the removal of one that is not there.
        if next == current {
            return;
        }
        self.zones.update(|zones| {
            zones.insert(screen.to_owned(), next);
        });
        if self.phase.get_untracked() == DragPhase::Dragging
            && self.screen.get_untracked() == screen
        {
            self.update_target();
        }
    }

    /// `updateTarget()`.
    fn update_target(&self) {
        let screen = self.screen.get_untracked();
        let dragged = self.dragged();
        let source = self.source.get_untracked();
        let next = self.zones.with(|zones| {
            drag_targets::resolve(
                zones.get(&screen),
                self.x.get_untracked(),
                self.y.get_untracked(),
                dragged.as_ref(),
                source.as_ref(),
            )
        });
        if !self
            .target
            .with(|target| drag_targets::same(Some(&next), Some(target)))
        {
            self.target.set(next);
        }
        let accepting = self.target.with(|target| match target {
            Target::Dock {
                folder: true,
                over_item,
                ..
            } => over_item.clone(),
            Target::AllApps {
                folder: true,
                over_entry: Some(entry),
            } => entry_own_id(entry),
            Target::Desktop(drop) if drop.mode == home_grid::DropKind::Folder => {
                drop.occupant.clone()
            }
            _ => String::new(),
        });
        if self.accepting_item.get_untracked() != accepting {
            self.accepting_item.set(accepting);
        }
        self.update_timers();
    }

    /// `updateTimers()`.
    fn update_timers(&self) {
        let Some(live) = &self.live else {
            return;
        };
        let target = self.target.get_untracked();
        // SpringLoadedDragController: an icon from all apps (its cells or one of its folders) hovering the drop bar's
        // desktop button closes all apps, and the desktop shows for the drop. The dock beside all apps only takes drops.
        let from_all_apps = self.source.with(|source| {
            source
                .as_ref()
                .is_some_and(|source| source.host == Container::AllApps)
        });
        let drawer = self.drawer_state();
        let over_desktop = matches!(&target, Target::DropButton { name } if name == "desktop")
            && from_all_apps
            && drawer != DrawerState::Closed
            && drawer != DrawerState::Closing;
        if over_desktop && !live.spring_load.running.get_untracked() {
            live.spring_load.restart();
        } else if !over_desktop {
            live.spring_load.stop();
        }
        // Workspace.REORDER_TIMEOUT on an occupied cell.
        let key = match &target {
            Target::Desktop(drop) if drop.mode == home_grid::DropKind::Reorder => {
                format!("{},{},{}", drop.col, drop.row, drop.occupant)
            }
            _ => String::new(),
        };
        if key != *self.reorder_key.borrow() {
            let start = !key.is_empty();
            *self.reorder_key.borrow_mut() = key;
            self.reorder_preview.set(None);
            if start {
                live.reorder_timer.restart();
            } else {
                live.reorder_timer.stop();
            }
        }
        // Folder.ON_EXIT_CLOSE_DELAY: an open folder the icon has left.
        let left_folder = self.folder_open_here() && target.kind() != "folderPanel";
        if left_folder && !live.folder_exit.running.get_untracked() {
            live.folder_exit.restart();
        } else if !left_folder {
            live.folder_exit.stop();
        }
    }

    /// `updateDesktopVisible()`.
    fn update_desktop_visible(&self) {
        let Some(live) = &self.live else {
            return;
        };
        if self.phase.get_untracked() == DragPhase::Dragging
            && self.drawer_state() == DrawerState::Closed
        {
            live.spring_exit.stop();
            self.desktop_screen.set(self.screen.get_untracked());
            self.desktop_visible.set(true);
        }
    }

    /// `iconRectNow()`.
    fn icon_rect_now(&self) -> Rect {
        let size = self.icon_size.get_untracked();
        Rect::new(
            self.x.get_untracked() + self.grab_x.get_untracked(),
            self.y.get_untracked() + self.grab_y.get_untracked(),
            size,
            size,
        )
    }

    /// `flyDuration(to)`.
    fn fly_duration(&self, to: &Rect) -> f64 {
        let from = self.icon_rect_now();
        drag_motion::drop_duration(
            (to.x - from.x).hypot(to.y - from.y),
            self.px_per_dp.get_untracked(),
        )
    }

    /// `ensureItem(base)`: the dragged item's id in `base`, made first for an app from all apps.
    fn ensure_item(&self, base: &Model) -> items::Made {
        let item = self.item.get_untracked().unwrap_or_default();
        if !item.id.is_empty() {
            return items::Made {
                model: base.clone(),
                id: item.id,
            };
        }
        items::create_app(base, &item.app)
    }

    /// `cancelledResult()`.
    fn cancelled_result(&self) -> DropOutcome {
        let drawer = self.drawer_state();
        let drawer_open = matches!(
            drawer,
            DrawerState::Open | DrawerState::Opening | DrawerState::Dragging
        );
        let source = self.source.get_untracked().unwrap_or_default();
        let rect = source.rect.unwrap_or_default();
        let folder_id = self
            .live
            .as_ref()
            .map(|live| live.folder_state.folder_id.get_untracked())
            .unwrap_or_default();
        let gone = (source.container == Container::AllApps && !drawer_open)
            || (source.container == Container::Folder && !self.folder_open_here())
            || (source.container == Container::Folder && folder_id != source.folder_id)
            || rect.width <= 0.0;
        let item_id = self.item_id();
        if gone {
            DropOutcome {
                action: DropAction::Cancelled,
                item_id,
                target: Target::None,
                animation: DropAnimationKind::Fade,
                to: self.icon_rect_now(),
                duration: drag_motion::BUTTON_DROP_MS,
            }
        } else {
            DropOutcome {
                action: DropAction::Cancelled,
                item_id,
                target: Target::None,
                animation: DropAnimationKind::FlyBack,
                to: rect,
                duration: self.fly_duration(&rect),
            }
        }
    }

    fn item_id(&self) -> String {
        self.item.with(|item| {
            item.as_ref()
                .map(|item| item.id.clone())
                .unwrap_or_default()
        })
    }

    /// A result of the drop.
    fn outcome(
        action: DropAction,
        item_id: String,
        animation: DropAnimationKind,
        to: Rect,
        duration: f64,
    ) -> DropOutcome {
        DropOutcome {
            action,
            item_id,
            target: Target::None,
            animation,
            to,
            duration,
        }
    }

    /// `foldOnto(base, targetId)`: a folder made of (or an app added to) the item at `target_id`.
    fn fold_onto(&self, live: &Live, base: &Model, target_id: &str) -> Option<Folded> {
        let target_item = items::item(base, target_id)?.clone();
        let made = self.ensure_item(base);
        if target_item.kind() == Kind::Folder {
            // The newest app first (Launcher3's FolderIcon.onDrop appends).
            let next = add_to_folder_new(&made.model, target_id, &made.id, 0);
            return next.map(|next| Folded {
                model: next,
                action: DropAction::AddedToFolder,
                item_id: made.id,
                folder_id: String::new(),
            });
        }
        let folder = live
            .home_items
            .folder_made(&made.model, target_id, &made.id);
        (!folder.folder_id.is_empty()).then(|| Folded {
            model: folder.model,
            action: DropAction::FolderCreated,
            item_id: made.id,
            folder_id: String::new(),
        })
    }

    /// `applyDrop(t)`: applies the drop to the model and says how the icon goes.
    fn apply_drop(&self, t: &Target) -> DropOutcome {
        let Some(live) = &self.live else {
            return self.cancelled_result();
        };
        let base: Model = (*live.home_items.model.get_untracked()).clone();
        let screen = self.screen.get_untracked();
        let zone = self
            .zones
            .with(|zones| zones.get(&screen).cloned())
            .unwrap_or_default();
        let item = self.item.get_untracked().unwrap_or_default();
        let source = self.source.get_untracked().unwrap_or_default();
        let icon_size = self.icon_size.get_untracked();
        match t {
            Target::Desktop(drop) if zone.desktop.is_some() => {
                let desktop = zone.desktop.as_ref().expect("checked");
                let Some(layout) = desktop.layout.as_ref() else {
                    return self.cancelled_result();
                };
                if drop.mode == home_grid::DropKind::Folder {
                    return match self.fold_onto(live, &base, &drop.occupant) {
                        Some(folded) if live.home_items.commit(folded.model.clone()) => {
                            Self::outcome(
                                folded.action,
                                folded.item_id,
                                DropAnimationKind::Shrink,
                                home_grid::icon_rect(layout, drop.col, drop.row),
                                drag_motion::FOLDER_DROP_IN_MS,
                            )
                        }
                        _ => self.cancelled_result(),
                    };
                }
                // A reorder lands only once its preview has freed the cell (the occupant had somewhere to go).
                let preview = self.reorder_preview.get_untracked();
                let dragged_id = (!item.id.is_empty()).then_some(item.id.as_str());
                if drop.mode == home_grid::DropKind::Reorder {
                    match &preview {
                        None => return self.cancelled_result(),
                        Some(preview)
                            if home_grid::placement_at(preview, drop.col, drop.row, dragged_id)
                                .is_some() =>
                        {
                            return self.cancelled_result();
                        }
                        _ => {}
                    }
                }
                let start = match (&drop.mode, &preview) {
                    (home_grid::DropKind::Reorder, Some(preview)) => {
                        items::move_on_desktop(&base, &screen, preview)
                    }
                    _ => base.clone(),
                };
                let made = self.ensure_item(&start);
                let Some(next) = place_new(
                    &made.model,
                    &made.id,
                    &Where {
                        container: Container::Desktop,
                        output: screen.clone(),
                        col: Some(f64::from(drop.col)),
                        row: Some(f64::from(drop.row)),
                        ..Where::default()
                    },
                ) else {
                    return self.cancelled_result();
                };
                if !live.home_items.commit(next) {
                    return self.cancelled_result();
                }
                let to = home_grid::icon_rect(layout, drop.col, drop.row);
                let duration = self.fly_duration(&to);
                Self::outcome(
                    DropAction::Placed,
                    made.id,
                    DropAnimationKind::Fly,
                    to,
                    duration,
                )
            }
            Target::Dock {
                index,
                over_item,
                folder,
            } if zone.dock.is_some() => {
                let dock = zone.dock.as_ref().expect("checked");
                if *folder {
                    let over = dock.items.iter().find(|entry| entry.id == *over_item);
                    return match self.fold_onto(live, &base, over_item) {
                        Some(folded) if live.home_items.commit(folded.model.clone()) => {
                            let to = match over {
                                Some(over) => {
                                    square_at(over.center.x, over.center.y, dock.icon_size)
                                }
                                None => self.icon_rect_now(),
                            };
                            Self::outcome(
                                folded.action,
                                folded.item_id,
                                DropAnimationKind::Shrink,
                                to,
                                drag_motion::FOLDER_DROP_IN_MS,
                            )
                        }
                        _ => self.cancelled_result(),
                    };
                }
                let made = self.ensure_item(&base);
                let Some(next) = place_new(
                    &made.model,
                    &made.id,
                    &Where {
                        container: Container::Dock,
                        index: Some(*index as i64),
                        ..Where::default()
                    },
                ) else {
                    return self.cancelled_result();
                };
                if !live.home_items.commit(next) {
                    return self.cancelled_result();
                }
                // The dock centres its row, so with the dropped icon in it the first slot starts where dropFirstSlot
                // says.
                let along = dock.drop_first_slot.unwrap_or(dock.first_slot)
                    + *index as f64 * dock.slot
                    + dock.icon_size / 2.0;
                let across = if dock.vertical {
                    dock.rect.x + dock.rect.width / 2.0
                } else {
                    dock.rect.y + dock.rect.height / 2.0
                };
                let to = if dock.vertical {
                    square_at(across, along, dock.icon_size)
                } else {
                    square_at(along, across, dock.icon_size)
                };
                let duration = self.fly_duration(&to);
                Self::outcome(
                    DropAction::Inserted,
                    made.id,
                    DropAnimationKind::Fly,
                    to,
                    duration,
                )
            }
            Target::AllApps { over_entry, folder } => {
                if let (true, Some(entry)) = (*folder, over_entry) {
                    let size = zone
                        .all_apps
                        .as_ref()
                        .and_then(|zone| zone.icon_size)
                        .unwrap_or(icon_size);
                    let center = entry
                        .icon_center
                        .unwrap_or(hyper_shell_logic::geometry::Point {
                            x: entry.rect.x + entry.rect.width / 2.0,
                            y: entry.rect.y + entry.rect.height / 2.0,
                        });
                    let to = square_at(center.x, center.y, size);
                    let result = if entry.kind == Kind::Folder {
                        self.fold_onto(live, &base, &entry_own_id(entry))
                    } else {
                        // The app's cell becomes a folder in all apps: an item is made for it first.
                        let target_app = items::create_app(&base, &entry.app);
                        self.fold_onto(live, &target_app.model, &target_app.id)
                            .and_then(|folded| {
                                let folder_id =
                                    items::container_of(&folded.model, &folded.item_id).folder_id;
                                let next = place_new(
                                    &folded.model,
                                    &folder_id,
                                    &Where {
                                        container: Container::AllApps,
                                        ..Where::default()
                                    },
                                )?;
                                Some(Folded {
                                    model: next,
                                    action: folded.action,
                                    item_id: folded.item_id,
                                    folder_id,
                                })
                            })
                    };
                    return match result {
                        Some(result) if live.home_items.commit(result.model.clone()) => {
                            // A new folder counts as just used: first among the folders, which come first in all
                            // apps.
                            if !result.folder_id.is_empty() {
                                live.home_items.record_folder_use(&result.folder_id);
                            }
                            Self::outcome(
                                result.action,
                                result.item_id,
                                DropAnimationKind::Shrink,
                                to,
                                drag_motion::FOLDER_DROP_IN_MS,
                            )
                        }
                        _ => self.cancelled_result(),
                    };
                }
                if source.container == Container::Folder
                    && source.host == Container::AllApps
                    && !item.id.is_empty()
                {
                    let next = items::remove(&items::take_out_of_folder(&base, &item.id), &item.id);
                    if next != base && live.home_items.commit(next) {
                        return Self::outcome(
                            DropAction::TakenOut,
                            String::new(),
                            DropAnimationKind::Fade,
                            self.icon_rect_now(),
                            drag_motion::BUTTON_DROP_MS,
                        );
                    }
                }
                self.cancelled_result()
            }
            Target::FolderPanel { folder_id, index } if zone.folder_panel.is_some() => {
                let panel = zone.folder_panel.as_ref().expect("checked");
                let made = self.ensure_item(&base);
                let Some(next) = add_to_folder_new(&made.model, folder_id, &made.id, *index as i64)
                else {
                    return self.cancelled_result();
                };
                if !live.home_items.commit(next) {
                    return self.cancelled_result();
                }
                let cells: Vec<_> = panel
                    .cells
                    .iter()
                    .filter(|cell| cell.item_id != item.id)
                    .cloned()
                    .collect();
                let to = self.folder_cell_icon(panel, &cells, *index);
                let duration = self.fly_duration(&to);
                Self::outcome(
                    DropAction::AddedToFolder,
                    made.id,
                    DropAnimationKind::Fly,
                    to,
                    duration,
                )
            }
            Target::DropButton { name } => {
                let button = zone
                    .drop_bar
                    .as_ref()
                    .and_then(|bar| bar.buttons.iter().find(|entry| entry.name == *name));
                let to = match button {
                    Some(button) => square_at(
                        button.rect.x + button.rect.width / 2.0,
                        button.rect.y + button.rect.height / 2.0,
                        icon_size * 0.5,
                    ),
                    None => self.icon_rect_now(),
                };
                if name == "remove" && !item.id.is_empty() {
                    if live.home_items.commit(items::remove(&base, &item.id)) {
                        return Self::outcome(
                            DropAction::Removed,
                            String::new(),
                            DropAnimationKind::Shrink,
                            to,
                            drag_motion::BUTTON_DROP_MS,
                        );
                    }
                } else if name == "desktop" {
                    // The desktop's first free cell (WorkspaceItemSpaceFinder.findSpaceForItem): the icon flies there
                    // when the desktop shows, else it goes into the button; with no free cell, Launcher3's
                    // out_of_space.
                    let grid = zone.desktop_grid.as_ref();
                    let ignore = (!item.id.is_empty()).then_some(item.id.as_str());
                    let free = grid.and_then(|grid| {
                        home_grid::first_free_cell(
                            &grid.placements,
                            grid.layout.columns,
                            grid.layout.rows,
                            ignore,
                        )
                    });
                    let (Some(grid), Some(free)) = (grid, free) else {
                        if grid.is_some() {
                            self.no_room.emit(screen.clone());
                        }
                        return self.cancelled_result();
                    };
                    let made = self.ensure_item(&base);
                    let Some(next) = place_new(
                        &made.model,
                        &made.id,
                        &Where {
                            container: Container::Desktop,
                            output: screen.clone(),
                            col: Some(f64::from(free.col)),
                            row: Some(f64::from(free.row)),
                            ..Where::default()
                        },
                    ) else {
                        return self.cancelled_result();
                    };
                    if !live.home_items.commit(next) {
                        return self.cancelled_result();
                    }
                    if self.desktop_visible.get_untracked()
                        && self.desktop_screen.get_untracked() == screen
                    {
                        let cell = home_grid::icon_rect(&grid.layout, free.col, free.row);
                        let duration = self.fly_duration(&cell);
                        return Self::outcome(
                            DropAction::Placed,
                            made.id,
                            DropAnimationKind::Fly,
                            cell,
                            duration,
                        );
                    }
                    return Self::outcome(
                        DropAction::Placed,
                        made.id,
                        DropAnimationKind::Shrink,
                        to,
                        drag_motion::BUTTON_DROP_MS,
                    );
                } else if name == "uninstall"
                    && let Some(info) = self.uninstall_info.get_untracked()
                {
                    let pending = PendingUninstall {
                        screen: screen.clone(),
                        item: item.clone(),
                        info: info.clone(),
                    };
                    self.pending_uninstall.set(Some(pending));
                    self.uninstall_requested.emit((screen.clone(), item, info));
                    return Self::outcome(
                        DropAction::UninstallAsked,
                        String::new(),
                        DropAnimationKind::Shrink,
                        to,
                        drag_motion::BUTTON_DROP_MS,
                    );
                }
                self.cancelled_result()
            }
            _ => self.cancelled_result(),
        }
    }

    /// `folderCellIcon(panel, cells, index)`: the icon of a folder panel's cell at `index`, or of the slot after the
    /// last one.
    fn folder_cell_icon(
        &self,
        panel: &FolderPanelZone,
        cells: &[drag_targets::FolderCell],
        index: usize,
    ) -> Rect {
        let icon_size = self.icon_size.get_untracked();
        let cell_icon = |cell: &drag_targets::FolderCell| {
            cell.icon_rect.unwrap_or_else(|| {
                square_at(
                    cell.rect.x + cell.rect.width / 2.0,
                    cell.rect.y + cell.rect.height / 2.0,
                    icon_size,
                )
            })
        };
        if index < cells.len() {
            return cell_icon(&cells[index]);
        }
        let columns = panel.columns.unwrap_or(1).max(1) as usize;
        let (ox, oy) = match cells.first() {
            Some(first) => {
                let icon = cell_icon(first);
                (icon.x - first.rect.x, icon.y - first.rect.y)
            }
            None => (0.0, 0.0),
        };
        let origin = panel.origin.unwrap_or_default();
        let slot = panel.slot.unwrap_or(drag_targets::Slot { w: 0.0, h: 0.0 });
        Rect::new(
            origin.x + (index % columns) as f64 * slot.w + ox,
            origin.y + (index / columns) as f64 * slot.h + oy,
            icon_size,
            icon_size,
        )
    }

    /// `drop()`.
    fn drop(&self) {
        let Some(live) = &self.live else {
            return;
        };
        live.spring_load.stop();
        live.reorder_timer.stop();
        live.folder_exit.stop();
        let drop_target = self.target.get_untracked();
        let mut result = self.apply_drop(&drop_target);
        result.target = drop_target.clone();
        let screen = self.screen.get_untracked();
        self.phase.set(DragPhase::Dropping);
        self.last_result.set(Some(result.clone()));
        self.accepting_item.set(String::new());
        self.dropped.emit((screen, drop_target, result.clone()));
        match result.animation {
            DropAnimationKind::FlyBack => self.fly_back.emit((result.to, false)),
            DropAnimationKind::Fade => self.fly_back.emit((result.to, true)),
            _ => {}
        }
        if self.desktop_visible.get_untracked() {
            live.spring_exit.restart();
        }
        // Whoever animates the drop calls animationDone(); without one the drag still ends.
        live.settle.interval.set(Duration::from_millis(
            (result.duration + 250.0).max(0.0) as u64
        ));
        live.settle.restart();
    }

    /// `animationDone()`: the drop's animation finished (the drag ends).
    pub fn animation_done(&self) {
        if self.phase.get_untracked() != DragPhase::Dropping {
            return;
        }
        let name = self.screen.get_untracked();
        self.finish(&name);
    }

    /// `finish(name)`.
    fn finish(&self, name: &str) {
        if let Some(live) = &self.live {
            live.settle.stop();
        }
        self.phase.set(DragPhase::Idle);
        self.target.set(Target::None);
        self.reorder_preview.set(None);
        self.reorder_key.borrow_mut().clear();
        self.accepting_item.set(String::new());
        self.item.set(None);
        self.source.set(None);
        self.screen.set(String::new());
        self.ended.emit(name.to_owned());
    }

    /// `confirmUninstall(yes)`: the dialog's answer.
    pub fn confirm_uninstall(&self, yes: bool) {
        let Some(pending) = self.pending_uninstall.get_untracked() else {
            return;
        };
        self.pending_uninstall.set(None);
        if yes {
            self.uninstall_confirmed
                .emit((pending.screen, pending.item, pending.info));
        }
    }
}

/// An all apps cell's own id: the folder id of a folder, else its id (`String(entry.folderId || entry.id)`).
fn entry_own_id(entry: &AllAppsCell) -> String {
    if entry.kind == Kind::Folder && !entry.folder_id.is_empty() {
        entry.folder_id.clone()
    } else {
        entry.id.clone()
    }
}

/// A rect as JSON: `{x, y, width, height}`.
pub(crate) fn rect_json(rect: &Rect) -> Value {
    json!({ "x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height })
}

/// A drag item as JSON (`{ id, kind, app, name, items }`): an app of a folder the desktop passed by id alone is its id,
/// a resolved one `{ id, kind, app, iconName, name }`.
pub(crate) fn item_json(item: &DragItem) -> Value {
    let items: Vec<Value> = item
        .items
        .iter()
        .map(|member| {
            if member.kind.is_empty()
                && member.app.is_empty()
                && member.icon_name.is_empty()
                && member.name.is_empty()
            {
                Value::String(member.id.clone())
            } else {
                json!({
                    "id": member.id,
                    "kind": member.kind,
                    "app": member.app,
                    "iconName": member.icon_name,
                    "name": member.name,
                })
            }
        })
        .collect();
    json!({
        "id": item.id,
        "kind": item.kind.as_str(),
        "app": item.app,
        "name": item.name,
        "items": items,
    })
}

/// A source as JSON (`{ container, host, output, folderId, index, col, row, rect }`).
pub(crate) fn source_json(source: &Source) -> Value {
    let rect = source.rect.unwrap_or_default();
    json!({
        "container": source.container.as_str(),
        "host": source.host.as_str(),
        "output": source.output,
        "folderId": source.folder_id,
        "index": source.index.unwrap_or(-1),
        "col": source.col.unwrap_or(-1),
        "row": source.row.unwrap_or(-1),
        "rect": rect_json(&rect),
    })
}

/// An all apps cell as JSON, as `appsModel.js zoneCell` builds it.
fn cell_json(cell: &AllAppsCell) -> Value {
    let mut value = json!({
        "id": cell.id,
        "kind": cell.kind.as_str(),
        "app": cell.app,
        "folderId": cell.folder_id,
        "rect": rect_json(&cell.rect),
    });
    if let (Some(center), Value::Object(members)) = (cell.icon_center, &mut value) {
        members.insert("iconCenter".into(), json!({ "x": center.x, "y": center.y }));
    }
    value
}

/// A target as JSON, with the members `dragTargets.js` gives it.
pub(crate) fn target_json(target: &Target) -> Value {
    match target {
        Target::DropButton { name } => json!({ "kind": "dropButton", "name": name }),
        Target::FolderPanel { folder_id, index } => {
            json!({ "kind": "folderPanel", "folderId": folder_id, "index": index })
        }
        Target::Dock {
            index,
            over_item,
            folder,
        } => json!({ "kind": "dock", "index": index, "overItem": over_item, "folder": folder }),
        Target::AllApps { over_entry, folder } => json!({
            "kind": "allApps",
            "overEntry": over_entry.as_ref().map_or(Value::Null, cell_json),
            "folder": folder,
        }),
        Target::Desktop(drop) => json!({
            "kind": "desktop",
            "col": drop.col,
            "row": drop.row,
            "occupant": drop.occupant,
            "distance": drop.distance,
            "mode": drop.mode.as_str(),
        }),
        Target::None => json!({ "kind": "none" }),
    }
}

/// The name of a drop animation (`lastResult.animation`): "fly", "flyBack", "shrink", "fade".
pub(crate) fn animation_name(animation: DropAnimationKind) -> &'static str {
    match animation {
        DropAnimationKind::Fly => "fly",
        DropAnimationKind::FlyBack => "flyBack",
        DropAnimationKind::Shrink => "shrink",
        DropAnimationKind::Fade => "fade",
    }
}

/// A drop's result as JSON: `{ action, itemId, animation, to, duration, target }`.
pub(crate) fn outcome_json(outcome: &DropOutcome) -> Value {
    json!({
        "action": outcome.action.name(),
        "itemId": outcome.item_id,
        "animation": animation_name(outcome.animation),
        "to": rect_json(&outcome.to),
        "duration": outcome.duration,
        "target": target_json(&outcome.target),
    })
}

/// Fixtures the home screen's tests share (core/drag_controller.rs, home/*.rs, the P1 files P3 changes).
#[cfg(test)]
pub(crate) mod testing {
    use std::path::Path;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use hyper_shell_logic::core::home_items::{Container, Where};
    use hypertk::core::EventLoop;
    use hypertk_svc_desktop::DesktopEntry;

    use crate::context::{HeadlessOptions, Shell, ShellContext};
    use crate::services::desktop_entries::AppEntry;

    pub const SCREEN: &str = "HEADLESS-1";

    /// A desktop entry `id` named `name` running `exec`.
    pub fn entry(id: &str, name: &str, exec: &str) -> AppEntry {
        let text = format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\n");
        let parsed =
            DesktopEntry::parse(&text, &format!("{id}.desktop"), Path::new("/fixture"), None)
                .expect("a fixture entry");
        AppEntry::new(Arc::new(parsed))
    }

    /// A headless context (settings ready) with a pointer, and the entries `org.example.Files` (a Flatpak app),
    /// `org.example.Browser`, `org.example.Notes` (an AppImage) and `org.example.Terminal`.
    pub fn shell() -> Shell {
        // Timers start their countdowns on the thread's loop: it is made (and kept) first.
        event_loop();
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(
                r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#
                    .to_owned(),
            ),
            ..HeadlessOptions::default()
        });
        shell.services.desktop_entries.set_entries(vec![
            entry(
                "org.example.Files",
                "Files",
                "flatpak run org.example.Files %U",
            ),
            entry("org.example.Browser", "Browser", "browser-b %u"),
            entry("org.example.Notes", "Notes", "/opt/apps/Notes.AppImage"),
            entry("org.example.Terminal", "Terminal", "term-a"),
        ]);
        shell
    }

    /// The desktop's cell (col, row) of `SCREEN`.
    pub fn on_desktop(col: i32, row: i32) -> Where {
        Where {
            container: Container::Desktop,
            output: SCREEN.to_owned(),
            col: Some(f64::from(col)),
            row: Some(f64::from(row)),
            ..Where::default()
        }
    }

    /// The dock at `index`.
    pub fn in_dock(index: i64) -> Where {
        Where {
            container: Container::Dock,
            index: Some(index),
            ..Where::default()
        }
    }

    thread_local! {
        /// The test thread's loop (`EventLoop::current` holds it weakly).
        static LOOP: std::cell::RefCell<Option<EventLoop>> = const { std::cell::RefCell::new(None) };
    }

    /// The test thread's loop, made on first use and kept for the thread's life.
    pub fn event_loop() -> EventLoop {
        let event_loop =
            EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"));
        LOOP.with(|kept| *kept.borrow_mut() = Some(event_loop.clone()));
        event_loop
    }

    /// Runs the loop until `done` holds, at most `limit`; whether it held.
    pub fn run_until(limit: Duration, done: impl Fn() -> bool) -> bool {
        let event_loop = event_loop();
        let deadline = Instant::now() + limit;
        while !done() {
            if Instant::now() > deadline {
                return false;
            }
            event_loop
                .dispatch(Some(Duration::from_millis(5)))
                .expect("the loop");
        }
        true
    }

    /// Runs the loop for `duration`.
    pub fn run_for(duration: Duration) {
        let event_loop = event_loop();
        let deadline = Instant::now() + duration;
        while Instant::now() < deadline {
            event_loop
                .dispatch(Some(Duration::from_millis(5)))
                .expect("the loop");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    use hyper_shell_logic::core::drag_targets::{
        AllAppsCell, DockZoneItem, DropBarButton, FolderCell, Slot,
    };
    use hyper_shell_logic::core::home_grid::{DropKind, Layout, LayoutInput};
    use hyper_shell_logic::geometry::Point;

    use super::testing::{SCREEN, in_dock, on_desktop, run_for, run_until, shell};
    use super::*;
    use crate::context::Shell;
    use crate::core::folder_state::FolderHost;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    /// A 4 × 5 desktop grid of 100 px cells at (0, 100), icons 48 px.
    fn layout() -> Layout {
        home_grid::layout(&LayoutInput::new(
            Rect::new(0.0, 100.0, 400.0, 500.0),
            4,
            5,
            48.0,
        ))
    }

    fn app_item(id: &str, app: &str) -> DragItem {
        DragItem {
            id: id.to_owned(),
            kind: Kind::App,
            app: app.to_owned(),
            name: String::new(),
            items: Vec::new(),
        }
    }

    fn source(container: Container, host: Container, rect: Rect) -> Source {
        Source {
            output: SCREEN.to_owned(),
            rect: Some(rect),
            ..Source::new(container, host)
        }
    }

    /// The model's desktop zone of `SCREEN` as the home overlay publishes it while the desktop shows.
    fn publish_desktop(shell: &Shell) {
        let placements = home_desktop_placements(shell);
        shell.drag_controller.publish_zone(
            SCREEN,
            Zone::Desktop(Some(DesktopZone {
                layout: Some(layout()),
                icon_size: 48.0,
                placements: placements.clone(),
            })),
        );
        shell.drag_controller.publish_zone(
            SCREEN,
            Zone::DesktopGrid(Some(DesktopGridZone {
                layout: layout(),
                placements,
            })),
        );
    }

    fn home_desktop_placements(shell: &Shell) -> Vec<Placement> {
        hyper_shell_logic::home::home_desktop::zone_placements(&shell.home_items.desktop(SCREEN))
    }

    /// Records the controller's signals in order.
    fn record(shell: &Shell) -> Rc<RefCell<Vec<String>>> {
        let log = Rc::new(RefCell::new(Vec::new()));
        let drag = &shell.drag_controller;
        let push = |name: &'static str| {
            let log = log.clone();
            move |screen: &String| log.borrow_mut().push(format!("{name}:{screen}"))
        };
        drag.pre_drag_started
            .connect(push("preDragStarted"))
            .detach();
        drag.drag_started.connect(push("dragStarted")).detach();
        drag.pre_drag_ended.connect(push("preDragEnded")).detach();
        drag.ended.connect(push("ended")).detach();
        drag.no_room.connect(push("noRoom")).detach();
        {
            let log = log.clone();
            drag.dropped
                .connect(move |(screen, _, result)| {
                    log.borrow_mut()
                        .push(format!("dropped:{screen}:{}", result.action.name()))
                })
                .detach();
        }
        log
    }

    #[test]
    fn the_inert_controller_refuses_every_drag() {
        let drag = DragController::new();
        assert!(!drag.begin(
            SCREEN,
            app_item("1", "a"),
            Source::default(),
            0.0,
            0.0,
            0.0,
            0.0,
            48.0,
            true,
            true
        ));
        assert!(!drag.active.get());
        drag.publish_zone(SCREEN, Zone::DropBar(Some(DropBarZone::default())));
        assert!(
            drag.zones.get()[SCREEN].drop_bar.is_some(),
            "it keeps the zones"
        );
    }

    #[test]
    fn begin_refuses_while_active_locked_or_without_a_screen() {
        let shell = shell();
        let drag = &shell.drag_controller;
        let rect = Rect::new(10.0, 10.0, 48.0, 48.0);
        let begin = || {
            drag.begin(
                SCREEN,
                app_item("", "org.example.Files"),
                source(Container::AllApps, Container::AllApps, rect),
                30.0,
                30.0,
                -20.0,
                -20.0,
                48.0,
                true,
                true,
            )
        };
        assert!(!drag.begin(
            "",
            app_item("", "a"),
            Source::default(),
            0.0,
            0.0,
            0.0,
            0.0,
            48.0,
            true,
            true
        ));
        shell.shell_state.locked.set(true);
        assert!(!begin(), "locked");
        shell.shell_state.locked.set(false);
        assert!(begin());
        assert!(!begin(), "another drag is on");
        assert_eq!(drag.phase.get(), DragPhase::PreDrag);
        // The source is completed as the QML's begin() does: output, -1 for index, col and row.
        let source = drag.source.get().expect("a source");
        assert_eq!(source.output, SCREEN);
        assert_eq!(
            (source.index, source.col, source.row),
            (Some(-1), Some(-1), Some(-1))
        );
        // An app from all apps: Cancel, Add to desktop and (a Flatpak app) Uninstall.
        assert_eq!(drag.drop_buttons.get(), ["cancel", "desktop", "uninstall"]);
        assert_eq!(
            drag.uninstall_info.get(),
            Some(Classified::Flatpak {
                app_id: "org.example.Files".to_owned()
            })
        );
        drag.cancel();
        assert!(!drag.active.get());
    }

    #[test]
    fn a_pre_drag_becomes_a_drag_past_16_dp_of_path() {
        let shell = shell();
        let log = record(&shell);
        let drag = &shell.drag_controller;
        let id = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        assert!(drag.begin(
            SCREEN,
            app_item(&id, "org.example.Browser"),
            source(
                Container::Desktop,
                Container::Desktop,
                Rect::new(26.0, 112.0, 48.0, 48.0)
            ),
            50.0,
            136.0,
            -24.0,
            -24.0,
            48.0,
            true,
            true
        ));
        assert_eq!(*log.borrow(), [format!("preDragStarted:{SCREEN}")]);
        // There and back: 8 + 8 = 16 px of path, not past 16 dp (1 px/dp).
        drag.move_to(58.0, 136.0, 16.0);
        drag.move_to(50.0, 136.0, 32.0);
        assert_eq!(drag.distance.get(), 16.0);
        assert!(!drag_motion::starts_drag(16.0, 1.0));
        assert_eq!(drag.phase.get(), DragPhase::PreDrag);
        drag.move_to(50.0, 137.0, 48.0);
        assert_eq!(drag.distance.get(), 17.0);
        assert_eq!(drag.phase.get(), DragPhase::Dragging);
        assert_eq!(
            log.borrow().last().cloned(),
            Some(format!("dragStarted:{SCREEN}"))
        );
    }

    #[test]
    fn a_pre_drag_released_in_place_ends_at_once() {
        let shell = shell();
        let log = record(&shell);
        let drag = &shell.drag_controller;
        let id = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        assert!(drag.begin(
            SCREEN,
            app_item(&id, "org.example.Browser"),
            source(
                Container::Desktop,
                Container::Desktop,
                Rect::new(26.0, 112.0, 48.0, 48.0)
            ),
            50.0,
            136.0,
            -24.0,
            -24.0,
            48.0,
            true,
            true
        ));
        drag.release(54.0, 136.0, 100.0);
        assert_eq!(
            *log.borrow(),
            [
                format!("preDragStarted:{SCREEN}"),
                format!("preDragEnded:{SCREEN}"),
                format!("ended:{SCREEN}")
            ]
        );
        assert_eq!(drag.phase.get(), DragPhase::Idle);
        assert_eq!(drag.screen.get(), "");
        assert!(drag.item.get().is_none() && drag.source.get().is_none());
        assert!(drag.last_result.get().is_none(), "no drop");
    }

    #[test]
    fn the_finger_is_clamped_to_its_screen() {
        let shell = shell();
        let size: ScreenSizeOf = Rc::new(|name| (name == SCREEN).then_some((1280.0, 720.0)));
        let drag = DragController::connect(
            &shell.shell_state,
            &shell.home_items,
            &shell.folder_state,
            size,
        );
        assert!(drag.begin(
            SCREEN,
            app_item("", "org.example.Files"),
            source(
                Container::AllApps,
                Container::AllApps,
                Rect::new(0.0, 0.0, 48.0, 48.0)
            ),
            -40.0,
            900.0,
            0.0,
            0.0,
            48.0,
            false,
            false
        ));
        assert_eq!((drag.x.get(), drag.y.get()), (0.0, 720.0));
        drag.move_to(2000.0, -5.0, 16.0);
        assert_eq!((drag.x.get(), drag.y.get()), (1280.0, 0.0));
        // Another screen's size is unknown: no clamping (the QML without a screen of that name).
        drag.cancel();
        run_until(ms(2000), || !drag.active.get());
        assert!(drag.begin(
            "OTHER-1",
            app_item("", "org.example.Files"),
            source(
                Container::AllApps,
                Container::AllApps,
                Rect::new(0.0, 0.0, 48.0, 48.0)
            ),
            -40.0,
            900.0,
            0.0,
            0.0,
            48.0,
            false,
            false
        ));
        assert_eq!((drag.x.get(), drag.y.get()), (-40.0, 900.0));
    }

    #[test]
    fn targets_are_resolved_from_the_published_zones() {
        let shell = shell();
        let drag = &shell.drag_controller;
        let a = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(1, 1));
        publish_desktop(&shell);
        let bar = DropBarZone {
            buttons: vec![DropBarButton {
                name: "remove".to_owned(),
                rect: Rect::new(100.0, 10.0, 120.0, 60.0),
            }],
        };
        drag.publish_zone(SCREEN, Zone::DropBar(Some(bar)));
        let dragged = shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(3, 4));
        publish_desktop(&shell);
        assert!(drag.begin(
            SCREEN,
            app_item(&dragged, "org.example.Terminal"),
            source(
                Container::Desktop,
                Container::Desktop,
                Rect::new(326.0, 512.0, 48.0, 48.0)
            ),
            350.0,
            536.0,
            -24.0,
            -24.0,
            48.0,
            false,
            false
        ));
        let check = |x: f64, y: f64| {
            drag.move_to(x, y, 0.0);
            let zones = drag.zones.get();
            let expected = drag_targets::resolve(
                zones.get(SCREEN),
                x,
                y,
                Some(&Dragged {
                    id: dragged.clone(),
                    kind: Kind::App,
                    app: "org.example.Terminal".to_owned(),
                }),
                drag.source.get().as_ref(),
            );
            assert_eq!(drag.target.get(), expected, "at ({x}, {y})");
            expected
        };
        assert_eq!(
            check(150.0, 30.0),
            Target::DropButton {
                name: "remove".to_owned()
            }
        );
        // On the occupant's icon centre (cell 1,1): a folder drop, its ring accepts.
        let center = home_grid::icon_center(&layout(), 1, 1);
        let target = check(center.x, center.y);
        assert!(
            matches!(&target, Target::Desktop(drop) if drop.mode == DropKind::Folder && drop.occupant == a)
        );
        assert_eq!(drag.accepting_item.get(), a);
        // A free cell: place.
        let free = home_grid::icon_center(&layout(), 2, 3);
        assert!(
            matches!(check(free.x, free.y), Target::Desktop(drop) if drop.mode == DropKind::Place)
        );
        assert_eq!(drag.accepting_item.get(), "");
        // A zone published while dragging re-resolves: the bar goes, the point over it is the desktop's band.
        check(150.0, 30.0);
        drag.publish_zone(SCREEN, Zone::DropBar(None));
        assert_eq!(
            drag.target.get(),
            Target::None,
            "above the grid is no target"
        );
    }

    #[test]
    fn accepting_item_follows_dock_and_all_apps_folders() {
        let shell = shell();
        let drag = &shell.drag_controller;
        let files = shell.home_items.place_app("org.example.Files", &in_dock(0));
        drag.publish_zone(
            SCREEN,
            Zone::Dock(Some(DockZone {
                rect: Rect::new(1200.0, 0.0, 80.0, 720.0),
                vertical: true,
                first_slot: 100.0,
                drop_first_slot: None,
                slot: 60.0,
                icon_size: 48.0,
                pinned_count: 1,
                items: vec![DockZoneItem {
                    id: files.clone(),
                    kind: Kind::App,
                    app: "org.example.Files".to_owned(),
                    center: Point {
                        x: 1240.0,
                        y: 124.0,
                    },
                }],
            })),
        );
        drag.publish_zone(
            SCREEN,
            Zone::AllApps(Some(AllAppsZone {
                rect: Rect::new(0.0, 0.0, 1100.0, 720.0),
                icon_size: Some(48.0),
                cells: vec![AllAppsCell {
                    id: "org.example.Notes".to_owned(),
                    kind: Kind::App,
                    app: "org.example.Notes".to_owned(),
                    folder_id: String::new(),
                    rect: Rect::new(100.0, 100.0, 100.0, 100.0),
                    icon_center: Some(Point { x: 150.0, y: 140.0 }),
                    icon_size: None,
                }],
            })),
        );
        assert!(drag.begin(
            SCREEN,
            app_item("", "org.example.Browser"),
            source(
                Container::AllApps,
                Container::AllApps,
                Rect::new(500.0, 500.0, 48.0, 48.0)
            ),
            524.0,
            524.0,
            -24.0,
            -24.0,
            48.0,
            false,
            false
        ));
        drag.move_to(1240.0, 126.0, 16.0);
        assert!(matches!(
            drag.target.get(),
            Target::Dock { folder: true, .. }
        ));
        assert_eq!(drag.accepting_item.get(), files);
        drag.move_to(152.0, 141.0, 32.0);
        assert!(matches!(
            drag.target.get(),
            Target::AllApps { folder: true, .. }
        ));
        assert_eq!(drag.accepting_item.get(), "org.example.Notes");
        drag.move_to(800.0, 600.0, 48.0);
        assert_eq!(drag.accepting_item.get(), "");
    }

    #[test]
    fn hovering_add_to_desktop_for_500_ms_closes_all_apps() {
        let shell = shell();
        let state = &shell.shell_state;
        let drag = &shell.drag_controller;
        state.open_app_drawer(SCREEN);
        assert_ne!(state.drawer_state(SCREEN), DrawerState::Closed);
        drag.publish_zone(
            SCREEN,
            Zone::DropBar(Some(DropBarZone {
                buttons: vec![DropBarButton {
                    name: "desktop".to_owned(),
                    rect: Rect::new(500.0, 10.0, 200.0, 60.0),
                }],
            })),
        );
        assert!(drag.begin(
            SCREEN,
            app_item("", "org.example.Browser"),
            source(
                Container::AllApps,
                Container::AllApps,
                Rect::new(500.0, 500.0, 48.0, 48.0)
            ),
            524.0,
            524.0,
            -24.0,
            -24.0,
            48.0,
            false,
            false
        ));
        let start = Instant::now();
        drag.move_to(600.0, 40.0, 0.0);
        assert!(run_until(ms(2000), || matches!(
            state.drawer_state(SCREEN),
            DrawerState::Closing | DrawerState::Closed
        )));
        let waited = start.elapsed();
        assert!(waited >= ms(490), "SPRING_LOAD_HOVER_MS: {waited:?}");
        drag.cancel();
    }

    #[test]
    fn the_reorder_preview_comes_after_650_ms_and_not_on_a_full_grid() {
        let shell = shell();
        let drag = &shell.drag_controller;
        let occupant = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        let dragged = shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(3, 4));
        publish_desktop(&shell);
        assert!(drag.begin(
            SCREEN,
            app_item(&dragged, "org.example.Terminal"),
            source(
                Container::Desktop,
                Container::Desktop,
                Rect::new(326.0, 512.0, 48.0, 48.0)
            ),
            350.0,
            536.0,
            -24.0,
            -24.0,
            48.0,
            false,
            false
        ));
        // On cell 0,0 outside the folder radius (0.55 × 48): reorder.
        let center = home_grid::icon_center(&layout(), 0, 0);
        let start = Instant::now();
        drag.move_to(center.x + 40.0, center.y + 30.0, 0.0);
        assert!(
            matches!(drag.target.get(), Target::Desktop(drop) if drop.mode == DropKind::Reorder)
        );
        assert!(drag.reorder_preview.get().is_none());
        assert!(run_until(ms(2000), || drag.reorder_preview.get().is_some()));
        assert!(start.elapsed() >= ms(640), "{:?}", start.elapsed());
        let expected = home_grid::reorder(
            &home_desktop_placements(&shell),
            &occupant,
            4,
            5,
            Some(&dragged),
        );
        assert_eq!(drag.reorder_preview.get(), Some(expected.clone()));
        // Released there: the occupant moves out of the way, the icon lands in its cell.
        let duration = drag_motion::drop_duration(
            (home_grid::icon_rect(&layout(), 0, 0).x - drag.icon_rect_now().x)
                .hypot(home_grid::icon_rect(&layout(), 0, 0).y - drag.icon_rect_now().y),
            1.0,
        );
        drag.release(center.x + 40.0, center.y + 30.0, 10.0);
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.action, DropAction::Placed);
        assert_eq!(result.to, home_grid::icon_rect(&layout(), 0, 0));
        assert_eq!(result.duration, duration);
        let location = shell.home_items.container_of(&dragged);
        assert_eq!((location.col, location.row), (0, 0));
        let moved = expected
            .iter()
            .find(|placement| placement.item == occupant)
            .unwrap();
        let occupant_now = shell.home_items.container_of(&occupant);
        assert_eq!((occupant_now.col, occupant_now.row), (moved.col, moved.row));
    }

    #[test]
    fn a_full_grid_gives_no_reorder_and_a_drop_there_flies_back() {
        let shell = shell();
        let drag = &shell.drag_controller;
        // A 1 × 1 grid holding the occupant: no free cell (the dragged one comes from all apps).
        let occupant = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        let tiny = home_grid::layout(&LayoutInput::new(
            Rect::new(0.0, 0.0, 100.0, 100.0),
            1,
            1,
            48.0,
        ));
        drag.publish_zone(
            SCREEN,
            Zone::Desktop(Some(DesktopZone {
                layout: Some(tiny),
                icon_size: 48.0,
                placements: home_desktop_placements(&shell),
            })),
        );
        let from = Rect::new(500.0, 500.0, 48.0, 48.0);
        shell.shell_state.open_app_drawer(SCREEN);
        assert!(drag.begin(
            SCREEN,
            app_item("", "org.example.Terminal"),
            source(Container::AllApps, Container::AllApps, from),
            524.0,
            524.0,
            -24.0,
            -24.0,
            48.0,
            false,
            false
        ));
        drag.move_to(90.0, 90.0, 0.0);
        assert!(
            matches!(drag.target.get(), Target::Desktop(drop) if drop.mode == DropKind::Reorder && drop.occupant == occupant)
        );
        run_for(ms(800));
        assert!(drag.reorder_preview.get().is_none(), "no room: no preview");
        drag.release(90.0, 90.0, 0.0);
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.action, DropAction::Cancelled);
        // All apps still open: the icon flies back to its cell.
        assert_eq!(result.animation, DropAnimationKind::FlyBack);
        assert_eq!(result.to, from);
    }

    #[test]
    fn a_drop_ends_by_the_settle_timer_without_an_animation() {
        let shell = shell();
        let log = record(&shell);
        let drag = &shell.drag_controller;
        let from = Rect::new(500.0, 500.0, 48.0, 48.0);
        shell.shell_state.open_app_drawer(SCREEN);
        assert!(drag.begin(
            SCREEN,
            app_item("", "org.example.Terminal"),
            source(Container::AllApps, Container::AllApps, from),
            524.0,
            524.0,
            -24.0,
            -24.0,
            48.0,
            false,
            false
        ));
        drag.move_to(424.0, 524.0, 0.0);
        let start = Instant::now();
        drag.release(424.0, 524.0, 16.0);
        assert_eq!(drag.phase.get(), DragPhase::Dropping);
        let result = drag.last_result.get().expect("a result");
        // Nothing under the finger: cancelled, flying back 100 px (drop_duration).
        assert_eq!(result.animation, DropAnimationKind::FlyBack);
        assert_eq!(result.duration, drag_motion::drop_duration(100.0, 1.0));
        assert!(run_until(ms(3000), || drag.phase.get() == DragPhase::Idle));
        let waited = start.elapsed();
        let settle = ms((result.duration + 250.0) as u64);
        assert!(waited >= settle - ms(10), "{waited:?} < {settle:?}");
        assert_eq!(
            log.borrow().last().cloned(),
            Some(format!("ended:{SCREEN}"))
        );
    }

    #[test]
    fn the_spring_loaded_desktop_shows_during_the_drag_and_500_ms_after() {
        let shell = shell();
        let drag = &shell.drag_controller;
        let id = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        publish_desktop(&shell);
        assert!(drag.begin(
            SCREEN,
            app_item(&id, "org.example.Browser"),
            source(
                Container::Desktop,
                Container::Desktop,
                Rect::new(26.0, 112.0, 48.0, 48.0)
            ),
            50.0,
            136.0,
            -24.0,
            -24.0,
            48.0,
            false,
            false
        ));
        assert!(
            drag.desktop_visible.get(),
            "all apps closed: the desktop shows"
        );
        assert_eq!(drag.desktop_screen.get(), SCREEN);
        drag.release(50.0, 136.0, 0.0);
        drag.animation_done();
        assert_eq!(drag.phase.get(), DragPhase::Idle);
        assert!(drag.desktop_visible.get(), "SPRING_LOADED_EXIT_MS");
        let start = Instant::now();
        assert!(run_until(ms(2000), || !drag.desktop_visible.get()));
        assert!(start.elapsed() >= ms(480), "{:?}", start.elapsed());
        assert_eq!(drag.desktop_screen.get(), "");
    }

    #[test]
    fn leaving_an_open_folder_closes_it_after_400_ms() {
        let shell = shell();
        let drag = &shell.drag_controller;
        let a = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        let b = shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(1, 0));
        let folder = shell.home_items.create_folder(&a, &b);
        assert!(!folder.is_empty());
        assert!(shell.folder_state.open(
            SCREEN,
            &folder,
            FolderHost::Desktop,
            Rect::new(0.0, 0.0, 48.0, 48.0)
        ));
        drag.publish_zone(
            SCREEN,
            Zone::FolderPanel(Some(FolderPanelZone {
                folder_id: folder.clone(),
                rect: Rect::new(400.0, 200.0, 300.0, 300.0),
                columns: Some(3),
                origin: Some(Point { x: 408.0, y: 216.0 }),
                slot: Some(Slot { w: 96.0, h: 100.0 }),
                cells: vec![
                    FolderCell {
                        item_id: b.clone(),
                        rect: Rect::new(408.0, 216.0, 96.0, 100.0),
                        icon_rect: None,
                    },
                    FolderCell {
                        item_id: a.clone(),
                        rect: Rect::new(504.0, 216.0, 96.0, 100.0),
                        icon_rect: None,
                    },
                ],
            })),
        );
        assert!(drag.begin(
            SCREEN,
            app_item(&a, "org.example.Browser"),
            Source {
                folder_id: folder.clone(),
                ..source(
                    Container::Folder,
                    Container::Desktop,
                    Rect::new(528.0, 228.0, 48.0, 48.0)
                )
            },
            552.0,
            252.0,
            -24.0,
            -24.0,
            48.0,
            false,
            false
        ));
        assert!(matches!(drag.target.get(), Target::FolderPanel { .. }));
        assert!(shell.folder_state.is_open.get());
        let start = Instant::now();
        drag.move_to(900.0, 600.0, 16.0);
        assert!(run_until(ms(2000), || !shell.folder_state.is_open.get()));
        assert!(
            start.elapsed() >= ms(390),
            "FOLDER_EXIT_MS: {:?}",
            start.elapsed()
        );
        drag.cancel();
    }

    /// Begins a drag of `item` from `source` at (x, y) with the icon centred on the finger.
    fn lift(shell: &Shell, item: DragItem, from: Source, x: f64, y: f64) {
        assert!(
            shell
                .drag_controller
                .begin(SCREEN, item, from, x, y, -24.0, -24.0, 48.0, false, false)
        );
    }

    #[test]
    fn a_drop_onto_a_desktop_app_makes_a_folder() {
        let shell = shell();
        let drag = &shell.drag_controller;
        let target = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(1, 1));
        publish_desktop(&shell);
        let base = (*shell.home_items.model.get()).clone();
        let center = home_grid::icon_center(&layout(), 1, 1);
        lift(
            &shell,
            app_item("", "org.example.Terminal"),
            source(
                Container::AllApps,
                Container::AllApps,
                Rect::new(600.0, 600.0, 48.0, 48.0),
            ),
            624.0,
            624.0,
        );
        drag.move_to(center.x, center.y, 0.0);
        drag.release(center.x, center.y, 16.0);
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.action, DropAction::FolderCreated);
        assert_eq!(result.animation, DropAnimationKind::Shrink);
        assert_eq!(result.duration, drag_motion::FOLDER_DROP_IN_MS);
        assert_eq!(result.to, home_grid::icon_rect(&layout(), 1, 1));
        // The model: P0's createApp then folderMade.
        let made = items::create_app(&base, "org.example.Terminal");
        let folder = shell.home_items.folder_made(&made.model, &target, &made.id);
        assert_eq!(result.item_id, made.id);
        let location = shell.home_items.container_of(&folder.folder_id);
        assert_eq!(
            (location.container, location.col, location.row),
            (Container::Desktop, 1, 1)
        );
        assert_eq!(
            shell.home_items.container_of(&made.id).folder_id,
            folder.folder_id
        );
    }

    #[test]
    fn a_drop_that_leaves_an_item_where_it_was_is_still_the_qml_s_drop() {
        // homeItems.js place copies the model for every placement it lets through, so the QML's `next === model` is
        // false and the drop is applied and reported even when nothing moves.
        let shell = shell();
        let drag = &shell.drag_controller;
        let id = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(1, 1));
        publish_desktop(&shell);
        let rect = home_grid::icon_rect(&layout(), 1, 1);
        let center = home_grid::icon_center(&layout(), 1, 1);
        // An icon put back on its own cell is placed there (fly), not cancelled (flyBack).
        lift(
            &shell,
            app_item(&id, "org.example.Browser"),
            source(Container::Desktop, Container::Desktop, rect),
            center.x,
            center.y,
        );
        drag.move_to(center.x + 40.0, center.y, 0.0);
        drag.move_to(center.x, center.y, 16.0);
        drag.release(center.x, center.y, 32.0);
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.action, DropAction::Placed);
        assert_eq!(result.animation, DropAnimationKind::Fly);
        assert_eq!(result.item_id, id);
        assert_eq!(result.to, rect);
        drag.animation_done();

        // An app dropped on the icon of the folder it is first in goes back in at index 0 (shrink into the folder),
        // not a cancel (the folder's panel is closed: a fade).
        let a = shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(2, 1));
        let b = shell
            .home_items
            .place_app("org.example.Notes", &on_desktop(3, 1));
        let folder = shell.home_items.create_folder(&a, &b);
        let first = match shell.home_items.item(&folder) {
            Some(items::Item::Folder { items, .. }) => items[0].clone(),
            other => panic!("a folder: {other:?}"),
        };
        let where_folder = shell.home_items.container_of(&folder);
        publish_desktop(&shell);
        let folder_rect = home_grid::icon_rect(&layout(), where_folder.col, where_folder.row);
        let folder_center = home_grid::icon_center(&layout(), where_folder.col, where_folder.row);
        let mut from = source(Container::Folder, Container::Desktop, folder_rect);
        from.folder_id = folder.clone();
        lift(
            &shell,
            app_item(&first, "org.example.Terminal"),
            from,
            folder_center.x + 200.0,
            folder_center.y + 200.0,
        );
        drag.move_to(folder_center.x, folder_center.y, 0.0);
        assert!(
            matches!(drag.target.get(), Target::Desktop(ref drop) if drop.mode == home_grid::DropKind::Folder),
            "over the folder: {:?}",
            drag.target.get()
        );
        drag.release(folder_center.x, folder_center.y, 16.0);
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.action, DropAction::AddedToFolder);
        assert_eq!(result.animation, DropAnimationKind::Shrink);
        assert_eq!(result.duration, drag_motion::FOLDER_DROP_IN_MS);
        assert_eq!(result.to, folder_rect);
        assert_eq!(shell.home_items.container_of(&first).folder_id, folder);
    }

    #[test]
    fn a_drop_into_the_dock_inserts_at_the_slot() {
        let shell = shell();
        let drag = &shell.drag_controller;
        let files = shell.home_items.place_app("org.example.Files", &in_dock(0));
        let zone = DockZone {
            rect: Rect::new(0.0, 640.0, 1280.0, 80.0),
            vertical: false,
            first_slot: 500.0,
            drop_first_slot: Some(470.0),
            slot: 60.0,
            icon_size: 48.0,
            pinned_count: 1,
            items: vec![DockZoneItem {
                id: files.clone(),
                kind: Kind::App,
                app: "org.example.Files".to_owned(),
                center: Point { x: 524.0, y: 680.0 },
            }],
        };
        drag.publish_zone(SCREEN, Zone::Dock(Some(zone)));
        lift(
            &shell,
            app_item("", "org.example.Browser"),
            source(
                Container::AllApps,
                Container::AllApps,
                Rect::new(600.0, 300.0, 48.0, 48.0),
            ),
            624.0,
            324.0,
        );
        // Past the Files item's folder radius, after it: index 1.
        drag.move_to(590.0, 680.0, 0.0);
        assert_eq!(
            drag.target.get(),
            Target::Dock {
                index: 1,
                over_item: String::new(),
                folder: false
            }
        );
        let before = drag.icon_rect_now();
        drag.release(590.0, 680.0, 16.0);
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.action, DropAction::Inserted);
        let along = 470.0 + 60.0 + 24.0;
        let to = Rect::new(along - 24.0, 680.0 - 24.0, 48.0, 48.0);
        assert_eq!(result.to, to);
        assert_eq!(
            result.duration,
            drag_motion::drop_duration((to.x - before.x).hypot(to.y - before.y), 1.0)
        );
        let model = shell.home_items.model.get();
        assert_eq!(model.dock.len(), 2);
        assert_eq!(model.dock[0], files);
        assert_eq!(shell.home_items.container_of(&result.item_id).index, 1);
    }

    #[test]
    fn a_drop_on_an_all_apps_app_makes_a_folder_in_all_apps() {
        let shell = shell();
        let drag = &shell.drag_controller;
        shell.shell_state.open_app_drawer(SCREEN);
        drag.publish_zone(
            SCREEN,
            Zone::AllApps(Some(AllAppsZone {
                rect: Rect::new(0.0, 0.0, 1100.0, 720.0),
                icon_size: Some(48.0),
                cells: vec![AllAppsCell {
                    id: "org.example.Notes".to_owned(),
                    kind: Kind::App,
                    app: "org.example.Notes".to_owned(),
                    folder_id: String::new(),
                    rect: Rect::new(100.0, 100.0, 100.0, 100.0),
                    icon_center: Some(Point { x: 150.0, y: 140.0 }),
                    icon_size: None,
                }],
            })),
        );
        let base = (*shell.home_items.model.get()).clone();
        lift(
            &shell,
            app_item("", "org.example.Browser"),
            source(
                Container::AllApps,
                Container::AllApps,
                Rect::new(500.0, 500.0, 48.0, 48.0),
            ),
            524.0,
            524.0,
        );
        drag.move_to(150.0, 140.0, 0.0);
        drag.release(150.0, 140.0, 16.0);
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.action, DropAction::FolderCreated);
        assert_eq!(result.to, Rect::new(126.0, 116.0, 48.0, 48.0));
        // P0: createApp(target), createApp(dragged), folderMade, place the folder in all apps.
        let target = items::create_app(&base, "org.example.Notes");
        let made = items::create_app(&target.model, "org.example.Browser");
        let folder = shell
            .home_items
            .folder_made(&made.model, &target.id, &made.id);
        let model = shell.home_items.model.get();
        assert_eq!(model.all_apps, std::slice::from_ref(&folder.folder_id));
        assert_eq!(result.item_id, made.id);
    }

    #[test]
    fn an_app_dragged_out_of_an_all_apps_folder_onto_all_apps_leaves_it() {
        let shell = shell();
        let drag = &shell.drag_controller;
        shell.shell_state.open_app_drawer(SCREEN);
        let a = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        let b = shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(1, 0));
        let c = shell
            .home_items
            .place_app("org.example.Notes", &on_desktop(2, 0));
        let folder = shell.home_items.create_folder(&a, &b);
        assert!(shell.home_items.add_to_folder(&folder, &c, 0));
        assert!(shell.home_items.place(
            &folder,
            &Where {
                container: Container::AllApps,
                ..Where::default()
            }
        ));
        drag.publish_zone(
            SCREEN,
            Zone::AllApps(Some(AllAppsZone {
                rect: Rect::new(0.0, 0.0, 1100.0, 720.0),
                icon_size: Some(48.0),
                cells: Vec::new(),
            })),
        );
        let base = (*shell.home_items.model.get()).clone();
        lift(
            &shell,
            app_item(&a, "org.example.Browser"),
            Source {
                folder_id: folder.clone(),
                ..source(
                    Container::Folder,
                    Container::AllApps,
                    Rect::new(500.0, 300.0, 48.0, 48.0),
                )
            },
            524.0,
            324.0,
        );
        drag.move_to(800.0, 600.0, 0.0);
        drag.release(800.0, 600.0, 16.0);
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.action, DropAction::TakenOut);
        assert_eq!(result.animation, DropAnimationKind::Fade);
        assert_eq!(result.duration, drag_motion::BUTTON_DROP_MS);
        assert_eq!(result.item_id, "");
        let expected = items::remove(&items::take_out_of_folder(&base, &a), &a);
        assert_eq!(
            items::item(&shell.home_items.model.get(), &a),
            items::item(&expected, &a)
        );
        assert!(shell.home_items.item(&a).is_none(), "its item is removed");
    }

    #[test]
    fn a_drop_on_a_folder_panel_adds_at_the_index() {
        let shell = shell();
        let drag = &shell.drag_controller;
        let a = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        let b = shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(1, 0));
        let folder = shell.home_items.create_folder(&a, &b);
        assert!(shell.folder_state.open(
            SCREEN,
            &folder,
            FolderHost::Desktop,
            Rect::new(0.0, 0.0, 48.0, 48.0)
        ));
        drag.publish_zone(
            SCREEN,
            Zone::FolderPanel(Some(FolderPanelZone {
                folder_id: folder.clone(),
                rect: Rect::new(400.0, 200.0, 300.0, 300.0),
                columns: Some(3),
                origin: Some(Point { x: 408.0, y: 216.0 }),
                slot: Some(Slot { w: 96.0, h: 100.0 }),
                cells: vec![
                    FolderCell {
                        item_id: b.clone(),
                        rect: Rect::new(408.0, 216.0, 96.0, 100.0),
                        icon_rect: Some(Rect::new(432.0, 228.0, 48.0, 48.0)),
                    },
                    FolderCell {
                        item_id: a.clone(),
                        rect: Rect::new(504.0, 216.0, 96.0, 100.0),
                        icon_rect: Some(Rect::new(528.0, 228.0, 48.0, 48.0)),
                    },
                ],
            })),
        );
        lift(
            &shell,
            app_item("", "org.example.Notes"),
            source(
                Container::AllApps,
                Container::AllApps,
                Rect::new(900.0, 600.0, 48.0, 48.0),
            ),
            924.0,
            624.0,
        );
        // Below the two cells, the slot after them: index 2 by position (row 0, col 2).
        drag.move_to(640.0, 250.0, 0.0);
        assert_eq!(
            drag.target.get(),
            Target::FolderPanel {
                folder_id: folder.clone(),
                index: 2
            }
        );
        drag.release(640.0, 250.0, 16.0);
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.action, DropAction::AddedToFolder);
        // folderCellIcon: the slot after the last, offset like the first cell's icon.
        assert_eq!(
            result.to,
            Rect::new(408.0 + 2.0 * 96.0 + 24.0, 216.0 + 12.0, 48.0, 48.0)
        );
        match shell.home_items.item(&folder) {
            Some(items::Item::Folder { items, .. }) => assert_eq!(items[2], result.item_id),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_drop_bar_removes_places_and_asks_to_uninstall() {
        let shell = shell();
        let log = record(&shell);
        let drag = &shell.drag_controller;
        let bar = |names: &[&str]| DropBarZone {
            buttons: names
                .iter()
                .enumerate()
                .map(|(index, name)| DropBarButton {
                    name: (*name).to_owned(),
                    rect: Rect::new(100.0 + 200.0 * index as f64, 10.0, 160.0, 60.0),
                })
                .collect(),
        };
        // Remove: a desktop item goes.
        let id = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        publish_desktop(&shell);
        drag.publish_zone(SCREEN, Zone::DropBar(Some(bar(&["remove"]))));
        lift(
            &shell,
            app_item(&id, "org.example.Browser"),
            source(
                Container::Desktop,
                Container::Desktop,
                Rect::new(26.0, 112.0, 48.0, 48.0),
            ),
            50.0,
            136.0,
        );
        drag.move_to(180.0, 40.0, 0.0);
        drag.release(180.0, 40.0, 16.0);
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.action, DropAction::Removed);
        assert_eq!(
            result.to,
            Rect::new(180.0 - 12.0, 40.0 - 12.0, 24.0, 24.0),
            "into the button at half size"
        );
        assert_eq!(result.duration, drag_motion::BUTTON_DROP_MS);
        assert!(shell.home_items.item(&id).is_none());
        drag.animation_done();
        // The spring-loaded desktop goes 500 ms after the drop (SPRING_LOADED_EXIT_MS).
        assert!(run_until(ms(2000), || !drag.desktop_visible.get()));
        // Add to desktop: the first free cell; the desktop does not show (all apps open), so it goes into the button.
        shell.shell_state.open_app_drawer(SCREEN);
        publish_desktop(&shell);
        let blocker = shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(0, 0));
        publish_desktop(&shell);
        drag.publish_zone(
            SCREEN,
            Zone::DropBar(Some(bar(&["cancel", "desktop", "uninstall"]))),
        );
        lift(
            &shell,
            app_item("", "org.example.Files"),
            source(
                Container::AllApps,
                Container::AllApps,
                Rect::new(600.0, 500.0, 48.0, 48.0),
            ),
            624.0,
            524.0,
        );
        drag.move_to(380.0, 40.0, 0.0);
        drag.release(380.0, 40.0, 16.0);
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.action, DropAction::Placed);
        assert_eq!(result.animation, DropAnimationKind::Shrink);
        let free =
            home_grid::first_free_cell(&[Placement::new(&blocker, 0, 0)], 4, 5, None).unwrap();
        let placed = shell.home_items.container_of(&result.item_id);
        assert_eq!((placed.col, placed.row), (free.col, free.row));
        drag.animation_done();
        // Uninstall: the pending uninstall and its signal; the dialog's yes confirms.
        let asked = Rc::new(RefCell::new(Vec::new()));
        {
            let asked = asked.clone();
            drag.uninstall_requested
                .connect(move |request| asked.borrow_mut().push(request.clone()))
                .detach();
        }
        let confirmed = Rc::new(RefCell::new(Vec::new()));
        {
            let confirmed = confirmed.clone();
            drag.uninstall_confirmed
                .connect(move |request| confirmed.borrow_mut().push(request.clone()))
                .detach();
        }
        lift(
            &shell,
            app_item("", "org.example.Notes"),
            source(
                Container::AllApps,
                Container::AllApps,
                Rect::new(600.0, 500.0, 48.0, 48.0),
            ),
            624.0,
            524.0,
        );
        drag.move_to(580.0, 40.0, 0.0);
        drag.release(580.0, 40.0, 16.0);
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.action, DropAction::UninstallAsked);
        let info = Classified::AppImage {
            path: "/opt/apps/Notes.AppImage".to_owned(),
        };
        assert_eq!(asked.borrow().len(), 1);
        assert_eq!(asked.borrow()[0].2, info);
        let pending = drag.pending_uninstall.get().expect("pending");
        assert_eq!(
            (pending.screen.as_str(), pending.info.clone()),
            (SCREEN, info.clone())
        );
        drag.confirm_uninstall(true);
        assert!(drag.pending_uninstall.get().is_none());
        assert_eq!(confirmed.borrow().len(), 1);
        assert_eq!(confirmed.borrow()[0].1.app, "org.example.Notes");
        drag.confirm_uninstall(true);
        assert_eq!(confirmed.borrow().len(), 1, "answered once");
        assert!(
            log.borrow()
                .iter()
                .all(|entry| !entry.starts_with("noRoom"))
        );
    }

    #[test]
    fn add_to_desktop_on_a_full_grid_says_no_room() {
        let shell = shell();
        let log = record(&shell);
        let drag = &shell.drag_controller;
        let only = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        let tiny = home_grid::layout(&LayoutInput::new(
            Rect::new(0.0, 0.0, 100.0, 100.0),
            1,
            1,
            48.0,
        ));
        drag.publish_zone(
            SCREEN,
            Zone::DesktopGrid(Some(DesktopGridZone {
                layout: tiny,
                placements: vec![Placement::new(&only, 0, 0)],
            })),
        );
        drag.publish_zone(
            SCREEN,
            Zone::DropBar(Some(DropBarZone {
                buttons: vec![DropBarButton {
                    name: "desktop".to_owned(),
                    rect: Rect::new(300.0, 10.0, 160.0, 60.0),
                }],
            })),
        );
        shell.shell_state.open_app_drawer(SCREEN);
        let from = Rect::new(600.0, 500.0, 48.0, 48.0);
        lift(
            &shell,
            app_item("", "org.example.Files"),
            source(Container::AllApps, Container::AllApps, from),
            624.0,
            524.0,
        );
        drag.move_to(380.0, 40.0, 0.0);
        drag.release(380.0, 40.0, 16.0);
        assert!(log.borrow().contains(&format!("noRoom:{SCREEN}")));
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.action, DropAction::Cancelled);
    }

    #[test]
    fn a_cancelled_drop_fades_where_its_source_is_gone() {
        let shell = shell();
        let drag = &shell.drag_controller;
        // From all apps, all apps closed meanwhile: fade where the icon is.
        lift(
            &shell,
            app_item("", "org.example.Files"),
            source(
                Container::AllApps,
                Container::AllApps,
                Rect::new(600.0, 500.0, 48.0, 48.0),
            ),
            624.0,
            524.0,
        );
        drag.move_to(700.0, 400.0, 0.0);
        drag.release(700.0, 400.0, 16.0);
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.animation, DropAnimationKind::Fade);
        assert_eq!(result.to, Rect::new(676.0, 376.0, 48.0, 48.0));
        assert_eq!(result.duration, drag_motion::BUTTON_DROP_MS);
        drag.animation_done();
        // An empty source rect: fade too.
        let id = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        lift(
            &shell,
            app_item(&id, "org.example.Browser"),
            source(Container::Desktop, Container::Desktop, Rect::default()),
            50.0,
            136.0,
        );
        drag.release(800.0, 400.0, 16.0);
        assert_eq!(
            drag.last_result.get().unwrap().animation,
            DropAnimationKind::Fade
        );
    }

    #[test]
    fn locking_cancels_the_drag_and_answers_no() {
        let shell = shell();
        let drag = &shell.drag_controller;
        let confirmed = Rc::new(RefCell::new(0));
        {
            let confirmed = confirmed.clone();
            drag.uninstall_confirmed
                .connect(move |_| *confirmed.borrow_mut() += 1)
                .detach();
        }
        drag.pending_uninstall.set(Some(PendingUninstall {
            screen: SCREEN.to_owned(),
            item: app_item("", "org.example.Notes"),
            info: Classified::AppImage {
                path: "/opt/apps/Notes.AppImage".to_owned(),
            },
        }));
        let id = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        assert!(drag.begin(
            SCREEN,
            app_item(&id, "org.example.Browser"),
            source(
                Container::Desktop,
                Container::Desktop,
                Rect::new(26.0, 112.0, 48.0, 48.0)
            ),
            50.0,
            136.0,
            -24.0,
            -24.0,
            48.0,
            true,
            true
        ));
        shell.shell_state.locked.set(true);
        assert!(!drag.active.get(), "the pre-drag ended");
        assert!(drag.pending_uninstall.get().is_none());
        assert_eq!(*confirmed.borrow(), 0);
    }

    #[test]
    fn hides_item_and_hides_app() {
        let shell = shell();
        let drag = &shell.drag_controller;
        let id = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        assert!(!drag.hides_item(SCREEN, &id));
        lift(
            &shell,
            app_item(&id, "org.example.Browser"),
            source(
                Container::Desktop,
                Container::Desktop,
                Rect::new(26.0, 112.0, 48.0, 48.0),
            ),
            50.0,
            136.0,
        );
        assert!(drag.hides_item(SCREEN, &id));
        assert!(!drag.hides_item("OTHER-1", &id));
        assert!(!drag.hides_item(SCREEN, ""));
        assert!(
            !drag.hides_app(SCREEN, "org.example.Browser"),
            "not from all apps"
        );
        drag.cancel();
        drag.animation_done();
        lift(
            &shell,
            app_item("", "org.example.Files"),
            source(
                Container::AllApps,
                Container::AllApps,
                Rect::new(600.0, 500.0, 48.0, 48.0),
            ),
            624.0,
            524.0,
        );
        assert!(drag.hides_app(SCREEN, "org.example.Files"));
        assert!(!drag.hides_app(SCREEN, "org.example.Browser"));
        // Dropping, the item that flies to its new place stays hidden (its id from the result).
        publish_desktop(&shell);
        let free = home_grid::icon_center(&layout(), 2, 2);
        drag.move_to(free.x, free.y, 0.0);
        drag.release(free.x, free.y, 16.0);
        let result = drag.last_result.get().expect("a result");
        assert_eq!(result.action, DropAction::Placed);
        assert!(drag.hides_item(SCREEN, &result.item_id));
        drag.animation_done();
        assert!(!drag.hides_item(SCREEN, &result.item_id));
    }

    #[test]
    fn the_json_of_targets_and_results_has_the_qml_members() {
        let json = target_json(&Target::Dock {
            index: 2,
            over_item: "7".to_owned(),
            folder: true,
        });
        assert_eq!(
            crate::ipc::js_json(&json),
            r#"{"kind":"dock","index":2,"overItem":"7","folder":true}"#
        );
        let outcome = DropOutcome {
            action: DropAction::Placed,
            item_id: "3".to_owned(),
            target: Target::None,
            animation: DropAnimationKind::Fly,
            to: Rect::new(1.0, 2.5, 48.0, 48.0),
            duration: 210.0,
        };
        assert_eq!(
            crate::ipc::js_json(&outcome_json(&outcome)),
            r#"{"action":"placed","itemId":"3","animation":"fly","to":{"x":1,"y":2.5,"width":48,"height":48},"duration":210,"target":{"kind":"none"}}"#
        );
    }
}
